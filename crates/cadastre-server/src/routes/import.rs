//! Import endpoints: format preview and applying an imported survey to a job.
//!
//! The heavy parsers live in `cadastre-import` (pure, dependency-free) so the same code can run in
//! the editor's WASM build. These handlers only adapt JSON/HTTP and, for `POST /jobs/{id}/import`,
//! write validated draft parcels/beacons through PostGIS.

use axum::extract::{Path, State};
use axum::Json;
use cadastre_core::area::polygon_area;
use cadastre_core::types::Point;
use cadastre_import::conversion::{
    self, ImportResult, ImportedBoundary, ImportedSurvey, MAX_IMPORT_BYTES,
};
use cadastre_import::worldfile;
use serde::Deserialize;
use serde_json::{json, Value};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiResult, AppError};
use crate::state::AppState;

/// Preview one imported file without writing anything.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PreviewRequest {
    /// Original file name (selects the parser).
    pub filename: String,
    /// File text. Binary formats must be converted to ASCII first (DXF) or uploaded as text.
    pub contents: String,
    /// CRS to assume when the file does not state one.
    #[serde(default)]
    pub crs: Option<String>,
    /// Sibling `.prj` text, for world-file imports.
    #[serde(default)]
    pub prj: Option<String>,
}

/// Preview a coordinate list joined with an attribute table.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AttributeImportRequest {
    /// Coordinate-list text.
    pub coordinates: String,
    /// Attribute-table text.
    pub attributes: String,
    /// Key column in the attribute table.
    #[serde(default)]
    pub key_column: Option<String>,
    /// CRS to assume when the file does not state one.
    #[serde(default)]
    pub crs: Option<String>,
}

/// Apply an imported survey to a job as draft parcels and beacons.
#[derive(Debug, Deserialize, ToSchema)]
pub struct JobImportRequest {
    /// Original file name (selects the parser).
    pub filename: String,
    /// File text.
    pub contents: String,
    /// CRS to assume when the file does not state one.
    #[serde(default)]
    pub crs: Option<String>,
    /// Whether points become beacons (default `true`).
    #[serde(default)]
    pub create_beacons: Option<bool>,
    /// Optional attribute-table text to join onto a coordinate list before import.
    #[serde(default)]
    pub attributes: Option<String>,
    /// Key column in `attributes` (defaults to the first id-like column).
    #[serde(default)]
    pub key_column: Option<String>,
}

fn import_error(e: conversion::ImportError) -> AppError {
    match e {
        conversion::ImportError::TooLarge { size, limit } => AppError::UnprocessableEntity(
            format!("file is {size} bytes; the preview limit is {limit}"),
        ),
        other => AppError::BadRequest(other.to_string()),
    }
}

fn to_json(value: ImportResult) -> ApiResult<Json<Value>> {
    serde_json::to_value(value)
        .map(Json)
        .map_err(|e| AppError::BadRequest(format!("could not serialise import: {e}")))
}

/// Detect and preview any supported survey/raster file.
#[utoipa::path(
    post, path = "/api/v1/import/preview", tag = "import",
    responses(
        (status = 200, description = "Parsed survey or raster georeference"),
        (status = 400, description = "Unrecognised or malformed file"),
    )
)]
pub async fn preview(Json(req): Json<PreviewRequest>) -> ApiResult<Json<Value>> {
    if req.contents.len() > MAX_IMPORT_BYTES {
        return Err(AppError::UnprocessableEntity(format!(
            "file is {} bytes; the preview limit is {MAX_IMPORT_BYTES}",
            req.contents.len()
        )));
    }
    let lower = req.filename.to_ascii_lowercase();
    let is_prj = lower.ends_with(".prj");
    let is_world = worldfile::is_world_file(&req.filename) && !is_prj;
    if is_prj {
        return Err(AppError::BadRequest(
            "a .prj is a projection sidecar; send it as `prj` alongside the world file".to_string(),
        ));
    }
    if is_world {
        let raster = conversion::import_world_file(&req.contents, req.prj.as_deref())
            .map_err(import_error)?;
        return to_json(ImportResult::Raster(raster));
    }
    let result = conversion::import_text(
        &req.filename,
        &req.contents,
        req.crs.as_deref(),
    )
    .map_err(import_error)?;
    to_json(result)
}

/// Preview a coordinate list with attributes joined onto it.
#[utoipa::path(
    post, path = "/api/v1/import/attributes", tag = "import",
    responses(
        (status = 200, description = "Parsed coordinates with joined attributes"),
        (status = 400, description = "Malformed coordinate or attribute text"),
    )
)]
pub async fn attributes(
    Json(req): Json<AttributeImportRequest>,
) -> ApiResult<Json<ImportedSurvey>> {
    let survey = conversion::import_coordinates_with_attributes(
        &req.coordinates,
        &req.attributes,
        req.key_column.as_deref(),
        req.crs.as_deref(),
    )
    .map_err(import_error)?;
    Ok(Json(survey))
}

fn ring_geojson(ring: &[Point]) -> Option<Value> {
    let mut coords: Vec<[f64; 2]> = ring.iter().map(|p| [p.x, p.y]).collect();
    if coords.len() < 3 {
        return None;
    }
    if coords.first() != coords.last() {
        if let Some(first) = coords.first().copied() {
            coords.push(first);
        }
    }
    // GeoJSON polygons must have at least four positions including the closing vertex.
    if coords.len() < 4 {
        return None;
    }
    Some(json!({ "type": "Polygon", "coordinates": [coords] }))
}

/// Import a file into a job: closed boundaries become draft parcels, points become beacons.
///
/// Nothing is numbered or posted here; the normal workflow (submit/review/post) still applies.
#[utoipa::path(
    post, path = "/api/v1/jobs/{id}/import", tag = "import",
    params(("id" = Uuid, Path, description = "Job id")),
    responses(
        (status = 201, description = "Imported draft parcels/beacons"),
        (status = 400, description = "Malformed file"),
        (status = 403, description = "Requires editor role"),
        (status = 404, description = "Job not found"),
    )
)]
pub async fn import_into_job(
    State(state): State<AppState>,
    user: AuthUser,
    Path(job_id): Path<Uuid>,
    Json(req): Json<JobImportRequest>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    user.require_role("editor")?;

    let exists: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM cadastre.job WHERE id = $1")
        .bind(job_id)
        .fetch_optional(&state.pool)
        .await?;
    if exists.is_none() {
        return Err(AppError::NotFound(format!("job {job_id}")));
    }

    let result = match req.attributes.as_deref() {
        Some(attributes) => {
            let lower = req.filename.to_ascii_lowercase();
            if !(lower.ends_with(".csv")
                || lower.ends_with(".tsv")
                || lower.ends_with(".txt")
                || lower.ends_with(".psv"))
            {
                return Err(AppError::BadRequest(
                    "attributes can only be joined onto a delimited coordinate list".to_string(),
                ));
            }
            ImportResult::Survey(
                conversion::import_coordinates_with_attributes(
                    &req.contents,
                    attributes,
                    req.key_column.as_deref(),
                    req.crs.as_deref(),
                )
                .map_err(import_error)?,
            )
        }
        None => {
            conversion::import_text(&req.filename, &req.contents, req.crs.as_deref())
                .map_err(import_error)?
        }
    };
    let ImportResult::Survey(survey) = result else {
        return Err(AppError::BadRequest(
            "a raster world file cannot be imported as job parcels".to_string(),
        ));
    };

    let mut warnings = survey.warnings.clone();
    if let Some(crs) = survey.crs.as_deref() {
        let normalised = crs.to_ascii_uppercase();
        if !(normalised.contains("32632") || normalised.contains("UTM")) {
            warnings.push(format!(
                "file CRS `{crs}` is stored as EPSG:32632 without reprojection; reproject before import if it is not UTM 32N"
            ));
        }
    }

    // Under an Aumentum workflow job the job's rules apply: every boundary inside the open job
    // area (else nothing is imported), and beacon numbers are entered at commit, so the file's
    // point IDs are returned for the Beacon Numbers window instead of becoming beacons now.
    let workflow_job: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM cadastre.wf_job_instance WHERE cadastre_job_id = $1)")
        .bind(job_id)
        .fetch_one(&state.pool)
        .await?;
    if workflow_job {
        let mut outside = Vec::new();
        for boundary in &survey.boundaries {
            if let Some(g) = ring_geojson(&boundary.ring) {
                match crate::routes::parcels::job_area_guard(&state, job_id, Some(&g)).await {
                    Ok(()) => {}
                    Err(AppError::Conflict(m)) if m == crate::routes::wf::OUTSIDE_JOB_AREA => outside.push(boundary.id.clone()),
                    Err(e) => return Err(e),
                }
            }
        }
        if survey.boundaries.is_empty() {
            crate::routes::parcels::job_area_guard(&state, job_id, None).await?;
        }
        if !outside.is_empty() {
            return Err(AppError::Conflict(format!("{} Outside it: {}.", crate::routes::wf::OUTSIDE_JOB_AREA, outside.join(", "))));
        }
        if !survey.boundaries.is_empty() {
            crate::routes::parcels::refuse_beside_correction(&state, job_id).await?;
        }
    }

    let mut tx = state.pool.begin().await?;
    let mut created_parcels = 0usize;
    let mut created_beacons = 0usize;
    let mut skipped_boundaries = Vec::new();
    let mut skipped_beacons = Vec::new();

    for boundary in &survey.boundaries {
        let ImportedBoundary { id, kind, ring, .. } = boundary;
        let Some(geometry) = ring_geojson(ring) else {
            skipped_boundaries.push(json!({
                "id": id, "kind": kind,
                "reason": "fewer than three distinct boundary vertices",
            }));
            continue;
        };
        let computed_area = polygon_area(ring).ok();
        let stated_area = boundary.stated_area;
        sqlx::query(
            "INSERT INTO cadastre.parcel (job_id, geom, stated_area, computed_area, status) \
             VALUES ($1, ST_SetSRID(ST_GeomFromGeoJSON($2), 32632), $3, $4, 'draft')",
        )
        .bind(job_id)
        .bind(geometry.to_string())
        .bind(stated_area)
        .bind(computed_area)
        .execute(&mut *tx)
        .await
        .map_err(|e| match e.as_database_error().and_then(|d| d.code()) {
            Some(code) if code == "XX000" || code.starts_with("22") => {
                AppError::BadRequest(format!("boundary `{id}` is not a valid polygon"))
            }
            _ => AppError::from(e),
        })?;
        created_parcels += 1;
    }

    let points_for_commit: Vec<Value> = if workflow_job {
        survey.points.iter().filter(|p| !p.id.trim().is_empty())
            .map(|p| json!({"id": p.id.trim(), "easting": p.point.x, "northing": p.point.y})).collect()
    } else {
        Vec::new()
    };
    if !workflow_job && req.create_beacons.unwrap_or(true) {
        for point in &survey.points {
            if point.id.trim().is_empty() {
                skipped_beacons.push(json!({"reason": "empty beacon number"}));
                continue;
            }
            let inserted: Option<(Uuid,)> = sqlx::query_as(
                "INSERT INTO cadastre.beacon (number, geom, accuracy) \
                 VALUES ($1, ST_SetSRID(ST_MakePoint($2, $3), 32632), $4) \
                 ON CONFLICT (number, duplicate_seq) DO NOTHING RETURNING id",
            )
            .bind(&point.id)
            .bind(point.point.x)
            .bind(point.point.y)
            .bind(0.05)
            .fetch_optional(&mut *tx)
            .await?;
            match inserted {
                Some(_) => created_beacons += 1,
                None => skipped_beacons.push(json!({
                    "id": point.id,
                    "reason": "a beacon with this number already exists",
                })),
            }
        }
    }

    tx.commit().await?;

    Ok((
        axum::http::StatusCode::CREATED,
        Json(json!({
            "job_id": job_id,
            "format": survey.format,
            "crs": survey.crs,
            "epsg": survey.epsg,
            "created_parcels": created_parcels,
            "created_beacons": created_beacons,
            "skipped_boundaries": skipped_boundaries,
            "skipped_beacons": skipped_beacons,
            "workflow_job": workflow_job,
            "points_for_commit": points_for_commit,
            "issues": survey.issues,
            "warnings": warnings,
        })),
    ))
}

// ---------------------------------------------------------------------------------------------
// A surveyor's CAD drawing (Checking and Data Verification unit; docs/checking-and-data-verification.md)
// ---------------------------------------------------------------------------------------------

/// The drawing's file name (selects DWG, DXF, KML or EMF) and the CRS to assume.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct CadQuery {
    /// Original file name: `.dwg`, `.dxf`, `.kml` or `.emf`.
    pub filename: String,
    /// CRS to assume when the drawing does not state one.
    #[serde(default)]
    pub crs: Option<String>,
}

/// Lines in one layer, at most this many, are chained into closed rings.
const MAX_RING_SEGMENTS: usize = 20_000;

/// Survey drawings often draw a parcel as loose LINEs (or open polylines) rather than one closed
/// polyline: chain each layer's lines into the closed rings they enclose (PostGIS polygonize,
/// with ends snapped to the millimetre). Faces smaller than 0.5 m² are drawing noise.
async fn rings_from_lines(state: &AppState, boundaries: &[ImportedBoundary], warnings: &mut Vec<String>) -> ApiResult<Vec<ImportedBoundary>> {
    let mut by_layer: std::collections::BTreeMap<&str, Vec<String>> = std::collections::BTreeMap::new();
    for b in boundaries.iter().filter(|b| !b.closed && b.ring.len() >= 2) {
        let coords: Vec<[f64; 2]> = b.ring.iter().map(|p| [p.x, p.y]).collect();
        by_layer.entry(b.kind.as_str()).or_default().push(json!({ "type": "LineString", "coordinates": coords }).to_string());
    }
    let mut out = Vec::new();
    for (layer, lines) in by_layer {
        if lines.len() > MAX_RING_SEGMENTS {
            warnings.push(format!("layer `{layer}` has {} lines; too many to chain into rings", lines.len()));
            continue;
        }
        let rows: Vec<(String, f64)> = sqlx::query_as(
            "WITH n AS (SELECT ST_Node(ST_Collect(ST_SnapToGrid(ST_GeomFromGeoJSON(x), 0.001))) AS g FROM unnest($1::text[]) AS x), \
                  f AS (SELECT (ST_Dump(p)).geom AS poly FROM (SELECT ST_Polygonize(d.geom) AS p FROM n, ST_Dump(n.g) AS d) s) \
             SELECT ST_AsGeoJSON(ST_ExteriorRing(poly), 3), ST_Area(poly) FROM f WHERE ST_Area(poly) > 0.5 ORDER BY 2 DESC LIMIT 200")
            .bind(&lines).fetch_all(&state.pool).await
            .map_err(|e| AppError::BadRequest(format!("the lines of layer `{layer}` could not be chained: {e}")))?;
        for (k, (ring, area)) in rows.into_iter().enumerate() {
            let v: Value = serde_json::from_str(&ring).unwrap_or(Value::Null);
            let mut pts: Vec<Point> = v["coordinates"].as_array().into_iter().flatten()
                .filter_map(|c| Some(Point::new(c[0].as_f64()?, c[1].as_f64()?))).collect();
            if pts.len() > 1 && pts.first() == pts.last() { pts.pop(); }
            if pts.len() < 3 { continue; }
            out.push(ImportedBoundary { id: format!("{layer} ring {} (from lines)", k + 1), kind: layer.to_string(), ring: pts, closed: true, stated_area: Some(area) });
        }
    }
    Ok(out)
}

/// Preview a surveyor's drawing: ASCII or binary DXF, DWG converted to DXF by the ODA File
/// Converter on the server, KML (projected to UTM 32N), or EMF (`unplaced` unless this editor wrote
/// it: page units, to be placed by known points). The body is the file itself. Besides the drawing's own polylines, the
/// closed rings its loose lines enclose are returned (`… ring N (from lines)`). Nothing is saved.
#[utoipa::path(post, path = "/api/v1/import/cad", tag = "import", params(CadQuery),
    request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "The .dwg, .dxf, .kml or .emf file"),
    responses(
        (status = 200, description = "Parsed drawing (as /import/preview), with `source_format` and `rings_from_lines`"),
        (status = 400, description = "Not a DWG, DXF, KML or EMF file, or unreadable"),
        (status = 409, description = "A DWG, and the ODA File Converter (or the virtual display it needs) is not installed on the server"),
        (status = 422, description = "Too large"),
    ))]
pub async fn cad(
    State(state): State<AppState>,
    user: AuthUser,
    axum::extract::Query(q): axum::extract::Query<CadQuery>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    user.require_role("editor")?;
    let lower = q.filename.to_ascii_lowercase();
    let mut unplaced = false;
    let (mut survey, source) = if lower.ends_with(".emf") {
        let d = cadastre_import::emf::parse(&body).map_err(import_error)?;
        unplaced = !d.placed;
        (d.survey, "EMF")
    } else if lower.ends_with(".kml") {
        (cadastre_import::kml::parse(&String::from_utf8_lossy(&body)).map_err(import_error)?, "KML")
    } else if lower.ends_with(".kmz") {
        return Err(AppError::BadRequest("a KMZ is a zipped KML: save it as KML in Google Earth and import that".into()));
    } else {
        read_cad(&q, &lower, &body).await?
    };
    let mut warnings = Vec::new();
    let rings = rings_from_lines(&state, &survey.boundaries, &mut warnings).await?;
    let formed = rings.len();
    survey.boundaries.extend(rings);
    survey.warnings.extend(warnings);
    let mut v = serde_json::to_value(ImportResult::Survey(survey))
        .map_err(|e| AppError::BadRequest(format!("could not serialise import: {e}")))?;
    v["source_format"] = json!(source);
    v["rings_from_lines"] = json!(formed);
    v["unplaced"] = json!(unplaced);
    Ok(Json(v))
}

fn oda_error(e: crate::oda::OdaError) -> AppError {
    match e {
        crate::oda::OdaError::NotInstalled | crate::oda::OdaError::NoDisplay => AppError::Conflict(e.to_string()),
        crate::oda::OdaError::Failed(_) => AppError::BadRequest(e.to_string()),
    }
}

async fn read_cad(q: &CadQuery, lower: &str, body: &[u8]) -> ApiResult<(ImportedSurvey, &'static str)> {
    let (bytes, source) = if lower.ends_with(".dwg") {
        if !body.starts_with(b"AC10") {
            return Err(AppError::BadRequest(format!("{} is not an AutoCAD DWG file", q.filename)));
        }
        let dxf = crate::oda::dwg_to_dxf(body).await.map_err(oda_error)?;
        (dxf, "DWG")
    } else if lower.ends_with(".dxf") {
        let binary = body.starts_with(cadastre_import::dxf::BINARY_SENTINEL);
        (body.to_vec(), if binary { "binary DXF" } else { "DXF" })
    } else {
        return Err(AppError::BadRequest("choose a drawing: .dwg, .dxf, .kml or .emf".into()));
    };
    let ImportResult::Survey(survey) = conversion::import_bytes("drawing.dxf", &bytes, q.crs.as_deref()).map_err(import_error)? else {
        return Err(AppError::BadRequest("not a drawing".into()));
    };
    Ok((survey, source))
}

/// The most a scanned plan may weigh.
pub const MAX_PICTURE_BYTES: usize = 64 * 1024 * 1024;
/// One scan is decoded at a time: a large one takes a few hundred megabytes while it is read.
static ONE_PICTURE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A scanned plan (TIFF) as a PNG for the browser, with where it lies if the file says so
/// (GeoTIFF). BMP is read by the browser itself. Nothing is saved.
#[utoipa::path(post, path = "/api/v1/import/picture", tag = "import",
    request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "The .tif file"),
    responses(
        (status = 200, description = "width, height (of the scan), png (base64), transform (pixel to map, from the top-left corner; null when the file does not say), epsg, warnings"),
        (status = 400, description = "Not a TIFF, or one that cannot be read"),
    ))]
pub async fn picture(user: AuthUser, body: axum::body::Bytes) -> ApiResult<Json<Value>> {
    use base64::Engine as _;
    user.require_role("editor")?;
    let one = ONE_PICTURE.lock().await;
    // The lock goes with the work: a browser that goes away does not let a second scan start beside it.
    let p = tokio::task::spawn_blocking(move || { let _one = one; crate::picture::read_tiff(body.to_vec()) }).await
        .map_err(|e| AppError::BadRequest(format!("the TIFF could not be read: {e}")))?
        .map_err(AppError::BadRequest)?;
    Ok(Json(json!({
        "width": p.width, "height": p.height, "transform": p.transform, "epsg": p.epsg, "warnings": p.warnings,
        "png": base64::engine::general_purpose::STANDARD.encode(&p.png),
    })))
}

/// The formats a boundary and its drawing are written in on the server (TIFF and BMP pictures are
/// made in the browser).
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat { Dxf, Dwg, Kml, Emf }

#[derive(Debug, Deserialize, ToSchema)]
pub struct ExportRequest {
    pub format: ExportFormat,
    /// `title`, `shapes` (`layer`, `name`, `points` [[e, n], …], `closed`) and `labels` (`layer`,
    /// `text`, `point` [e, n]), in UTM 32N metres.
    #[schema(value_type = Object)]
    pub drawing: cadastre_import::export::Drawing,
}

/// Write a drawing as DXF, DWG (through the ODA File Converter), KML or EMF. Nothing is saved.
#[utoipa::path(post, path = "/api/v1/export/drawing", tag = "import", request_body = ExportRequest,
    responses(
        (status = 200, description = "The file", content_type = "application/octet-stream"),
        (status = 400, description = "Nothing to export, or it could not be converted"),
        (status = 409, description = "DWG, and the ODA File Converter (or its display) is not installed on the server"),
    ))]
pub async fn export_drawing(user: AuthUser, Json(req): Json<ExportRequest>) -> ApiResult<([(axum::http::HeaderName, &'static str); 1], Vec<u8>)> {
    use cadastre_import::export;
    user.require_role("editor")?;
    if let Some(why) = req.drawing.problem() {
        return Err(AppError::BadRequest(why.into()));
    }
    let (mime, bytes) = match req.format {
        ExportFormat::Dxf => ("image/vnd.dxf", export::dxf(&req.drawing).into_bytes()),
        ExportFormat::Dwg => {
            let dwg = crate::oda::dxf_to_dwg(export::dxf(&req.drawing).as_bytes()).await.map_err(|e| match e {
                // The converter's own advice is about importing.
                crate::oda::OdaError::Failed(_) => AppError::BadRequest("the DWG could not be made. Export DXF instead and save it as DWG in AutoCAD.".into()),
                _ => AppError::Conflict("DWG export needs the ODA File Converter and the xvfb package on the server, and one is not installed \
                    (see docs/checking-and-data-verification.md). Export DXF instead.".into()),
            })?;
            ("image/vnd.dwg", dwg)
        }
        ExportFormat::Kml => ("application/vnd.google-earth.kml+xml", export::kml(&req.drawing).into_bytes()),
        ExportFormat::Emf => ("image/emf", export::emf(&req.drawing)),
    };
    Ok(([(axum::http::header::CONTENT_TYPE, mime)], bytes))
}
