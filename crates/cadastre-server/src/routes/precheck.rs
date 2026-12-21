//! System check before a sketched parcel moves on, and again at commit: nothing is committed onto
//! land that is taken. Read-only towards Aumentum and the Registry.
//!
//! | check            | looks at                                                                   | result |
//! |------------------|----------------------------------------------------------------------------|--------|
//! | `fabric_overlap` | parcels committed in this Cadastre                                         | fail   |
//! | `aumentum`       | Aumentum's live parcel layer (`gis.gate/0/0/query`, through the bridge)    | fail   |
//! | `drop_point`     | the plot's position (Easting/Northing): already digitised here or in Aumentum? | fail |
//! | `title`          | a title on the land: a parcel there linked to a Registry property, or the job's Registry property already holding a UPIN | fail |
//! | `transaction`    | the job's Registry transaction is still Active                             | fail   |
//! | `near_miss`      | gaps under 10 cm against committed neighbours                              | warn   |
//! | `long_side`      | sides over 1 km: a corner with a mistyped Easting or Northing (PL36233, 14 Dec 2026: one Easting 10 km out) | warn |
//! | `near_corner`    | sketch corners 5 mm to 15 cm from a committed neighbour's corner (the same beacon typed differently?), with the fix | warn |
//!
//! An overlap counts only when it is wider than `editor.overlap_min_width_m` (5 cm): a thinner one
//! is a shared boundary drawn a little differently (the same beacons, typed from the survey plan,
//! against a neighbour's stored line), not land taken twice. It is named in the check's detail.
//!
//! A neighbour stored twice (two UPINs, the same shape: an Aumentum duplicate) is named as such
//! in the overlap checks, so one plot does not read as two neighbours.
//!
//! Parcels this job's mutations replace (split, merge, re-survey …) are not counted against it.
//! An Aumentum parcel of another file that this Cadastre also holds is judged by this Cadastre's
//! shape (in `fabric_overlap`), not Aumentum's: Aumentum's copy does not follow corrections made here.
//! A source that cannot be reached is a warning, not a pass: the officer must say why to go on.

use axum::extract::{Path, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Row;
use utoipa::ToSchema;

use crate::audit;
use crate::auth::AuthUser;
use crate::error::{ApiResult, AppError};
use crate::routes::gisviewer_passthrough::{aumentum_get, pct_encode};
use crate::state::AppState;

/// Overlaps smaller than this (m²) are drawing noise, as in the commit's rule.
const MIN_OVERLAP_M2: f64 = 0.01;
/// Overlaps narrower than this (m) are a shared boundary drawn a little differently, not an
/// overlap (`editor.overlap_min_width_m`).
const OVERLAP_MIN_WIDTH_M: f64 = 0.05;

/// The width an overlap must exceed to count (`editor.overlap_min_width_m`, 0 to 1 m; default 5 cm).
pub async fn overlap_min_width(conn: &mut sqlx::PgConnection) -> ApiResult<f64> {
    let v: Option<String> = sqlx::query_scalar("SELECT value FROM cadastre.app_setting WHERE key = 'editor.overlap_min_width_m'")
        .fetch_optional(conn).await?;
    Ok(v.and_then(|v| v.trim().parse().ok()).filter(|w: &f64| (0.0..1.0).contains(w)).unwrap_or(OVERLAP_MIN_WIDTH_M))
}

/// SQL: whether the overlap of `a` and `b` counts: more than 0.01 m² and, somewhere, wider than
/// `width` (a SQL expression, in metres). Shrinking the overlap by half the width on every side
/// leaves nothing of a strip thinner than that.
pub fn counts_sql(a: &str, b: &str, width: &str) -> String {
    // Through cadastre.valid_geom: an invalid stored shape is repaired for the test, not fatal.
    format!("(ST_Area(ST_Intersection(cadastre.valid_geom({a}), cadastre.valid_geom({b}))) > {MIN_OVERLAP_M2} \
             AND NOT ST_IsEmpty(ST_Buffer(ST_CollectionExtract(ST_Intersection(cadastre.valid_geom({a}), cadastre.valid_geom({b})), 3), -({width}) / 2.0)))")
}
/// Gaps narrower than this (m) to a committed neighbour are reported as near misses.
const NEAR_MISS_M: f64 = 0.10;
/// A sketch corner this close (m) to a committed neighbour's corner, but not on it, is probably
/// the same beacon typed a little differently.
const NEAR_CORNER_M: f64 = 0.15;
/// A side longer than this (m) is almost always a corner with a mistyped coordinate: on 14 Dec
/// 2026 PL36233's sketch had one Easting about 10 km too large, and the check named 41 Aumentum
/// parcels and 28 titles along a thin spike running east, but not the corner.
const LONG_SIDE_M: f64 = 1000.0;
/// Closer than this (m) the corner is on the beacon (plan coordinates to mm against stored ones).
const ON_CORNER_M: f64 = 0.005;

/// A sketch corner near a neighbour's beacon, and where that beacon is.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CornerFix {
    /// The corner's position in the sketch (0-based).
    pub index: usize,
    /// The corner as sketched (UTM 32N metres).
    pub from: [f64; 2],
    /// The neighbour's corner (UTM 32N metres).
    pub to: [f64; 2],
    /// How far apart they are (m).
    pub distance_m: f64,
    /// The neighbour.
    pub upin: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PrecheckItem {
    /// `shape`, `long_side`, `fabric_overlap`, `aumentum`, `drop_point`, `title`, `transaction`, `near_miss`, `near_corner`, `pull_back`.
    pub check: String,
    pub label: String,
    /// `pass`, `warn`, `fail` or `skipped`.
    pub result: String,
    pub detail: String,
    /// The parcels concerned.
    pub upins: Vec<String>,
    /// `near_corner`: the corners to move onto the neighbours' beacons.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<CornerFix>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PrecheckReport {
    /// No check failed.
    pub ok: bool,
    /// At least one warning (going on needs a reason).
    pub warnings: bool,
    pub items: Vec<PrecheckItem>,
    pub checked_at: String,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct PrecheckRequest {
    /// The sketch to check (UTM 32N metres, ring order). Empty: the job's draft parcels.
    #[serde(default)]
    pub vertices: Vec<[f64; 2]>,
    /// The id of the draft being reshaped, which is not checked against itself.
    #[serde(default)]
    pub editing_id: Option<uuid::Uuid>,
    /// The officer's reason for going on despite warnings (recorded in the audit log).
    #[serde(default)]
    pub acknowledge: Option<String>,
}

fn item(check: &str, label: &str, result: &str, detail: impl Into<String>, upins: Vec<String>) -> PrecheckItem {
    PrecheckItem { check: check.into(), label: label.into(), result: result.into(), detail: detail.into(), upins, fixes: Vec::new() }
}

/// The pull-back notice: the live duplicates this commit archives.
fn item_pull_back(items: &mut Vec<PrecheckItem>, detail: String, upins: Vec<String>) {
    items.push(item("pull_back", "Duplicate retired", "warn",
        format!("Committing archives {detail}. The file keeps the Registry's UPIN; nothing is written to the Registry."), upins));
}

/// For a passing overlap check: the shared-boundary differences it let through, if any.
fn sliver_note(slivers: &[(String, f64)], width: f64) -> String {
    if slivers.is_empty() {
        return String::new();
    }
    let d = slivers.iter().take(6).map(|(u, a)| format!("{u} ({a:.2} m²)")).collect::<Vec<_>>().join(", ");
    format!(" Boundary differences narrower than {:.0} cm with {d} are not counted as overlaps.", width * 100.0)
}

fn list(u: &[String]) -> String {
    if u.len() > 6 { format!("{} and {} more", u[..6].join(", "), u.len() - 6) } else { u.join(", ") }
}

/// Aumentum's live parcels in an envelope (UTM 32N): UPIN (may be empty) and the shape as GeoJSON.
/// `None`: the link is not configured; an error is a sentence for the officer.
/// One parcel from Aumentum's map: its UPIN (empty when it has none), its property (file) number
/// (empty when none) and its shape as GeoJSON in EPSG:32632.
#[derive(Debug, Clone)]
pub(crate) struct AumentumParcel {
    pub upin: String,
    pub property_no: String,
    pub geometry: String,
}

/// What an Aumentum parcel found on the land means for this check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AumentumHit {
    /// The parcel this job corrects or replaces: not counted.
    Own,
    /// Another UPIN of the same file, in a job correcting that file: Aumentum's earlier shape of
    /// this plot (archived and digitised again there). Not counted; reported as a warning.
    OwnEarlier,
    /// The same file, in a job digitising it anew: the plot is already digitised in Aumentum.
    /// Counted, with the advice to correct it instead.
    OwnFileAgain,
    /// Another file's parcel that this Cadastre also holds (committed, historic or archived): this
    /// Cadastre's shape is the one that counts, and the check against it is "Overlap with this
    /// Cadastre". Aumentum's copy is not changed by commits here, so after a correction it keeps the
    /// old shape: PL53326 (3 Dec 2026) was refused for 109.62 m² of PL54737's (PL000000013477)
    /// shape from before its correction, though it only shares beacons with the corrected one.
    HeldHere,
    /// Another file's land.
    Other,
}

/// Classify one Aumentum parcel against the job: `job_file` is the job's property (file) number,
/// `mutated` the UPINs the job corrects or replaces, `correcting` whether the job corrects a parcel,
/// `held_here` whether this Cadastre holds the UPIN (committed, historic or archived).
pub(crate) fn classify_aumentum_hit(upin: &str, property_no: &str, job_file: Option<&str>, mutated: &[String], correcting: bool, held_here: bool) -> AumentumHit {
    let upin = upin.trim();
    if !upin.is_empty() && mutated.iter().any(|m| m.trim().eq_ignore_ascii_case(upin)) {
        return AumentumHit::Own;
    }
    let same_file = job_file.map(str::trim).filter(|f| !f.is_empty()).is_some_and(|f| f.eq_ignore_ascii_case(property_no.trim()));
    match (same_file, correcting) {
        (true, true) => AumentumHit::OwnEarlier,
        (true, false) => AumentumHit::OwnFileAgain,
        (false, _) if held_here && !upin.is_empty() => AumentumHit::HeldHere,
        (false, _) => AumentumHit::Other,
    }
}

/// Aumentum's parcel status (`Status`, `cadastre_import::status::ParcelStatus`): 3 Historic
/// (replaced by newer parcels) and 4 Archived (taken out of use) are no longer on the land.
/// Aumentum's map returns them too: PL54737's correction (3 Dec 2026) was refused for overlapping
/// its own archived shapes PL000000011883 and PL000000007054.
fn is_retired_status(status: &Value) -> bool {
    let code = status.as_i64().or_else(|| status.as_str().and_then(|s| s.trim().parse().ok()));
    matches!(code, Some(3) | Some(4))
}

/// The parcels of an answer from Aumentum's map that are still on the land (Pending or Active, or
/// with no status given), with a polygon.
pub(crate) fn live_aumentum_parcels(v: &Value) -> Vec<AumentumParcel> {
    v["features"].as_array().into_iter().flatten()
        .filter(|f| f["geometry"]["rings"].is_array() && !is_retired_status(&f["attributes"]["Status"]))
        .map(|f| AumentumParcel {
            upin: f["attributes"]["UPIN"].as_str().unwrap_or("").trim().to_string(),
            property_no: f["attributes"]["propertyNo"].as_str().unwrap_or("").trim().to_string(),
            geometry: json!({ "type": "Polygon", "coordinates": f["geometry"]["rings"] }).to_string(),
        })
        .collect()
}

pub(crate) async fn aumentum_parcels(env: (f64, f64, f64, f64)) -> Option<Result<Vec<AumentumParcel>, String>> {
    let geometry = format!("{},{},{},{}", env.0, env.1, env.2, env.3);
    let q = format!(
        "/GISViewer/gis.gate/0/0/query?geometry={}&geometryType=esriGeometryEnvelope&inSR=32632&spatialRel=esriSpatialRelIntersects&outFields=UPIN,propertyNo,Status&returnGeometry=true&outSR=32632&f=json",
        pct_encode(&geometry));
    Some(match aumentum_get(&q).await? {
        Err(e) => Err(format!("Aumentum's parcels could not be checked: {e}.")),
        Ok(body) => match serde_json::from_slice::<Value>(&body) {
            Err(_) => Err("Aumentum's answer could not be read.".into()),
            Ok(v) if v.get("error").is_some() => Err(format!("Aumentum refused the search: {}", v["error"])),
            Ok(v) => Ok(live_aumentum_parcels(&v)),
        },
    })
}

/// The sketch's corners that lie 5 mm to 15 cm from a committed neighbour's corner, each with the
/// nearest such corner. A corner on a beacon (within 5 mm) is not reported.
async fn near_corners(conn: &mut sqlx::PgConnection, vertices: &[[f64; 2]], skip: &[String]) -> ApiResult<PrecheckItem> {
    let es: Vec<f64> = vertices.iter().map(|v| v[0]).collect();
    let ns: Vec<f64> = vertices.iter().map(|v| v[1]).collect();
    let rows: Vec<(i64, String, f64, f64, f64)> = sqlx::query_as(
        "SELECT s.i, b.upin, b.e, b.n, b.d FROM unnest($1::float8[], $2::float8[]) WITH ORDINALITY AS s(e, n, i) \
         CROSS JOIN LATERAL ( \
           SELECT p.parcel_number AS upin, ST_X(q.geom) AS e, ST_Y(q.geom) AS n, \
                  ST_Distance(q.geom, ST_SetSRID(ST_MakePoint(s.e, s.n), 32632)) AS d \
           FROM cadastre.parcel p, ST_DumpPoints(p.geom) q \
           WHERE p.status = 'posted' AND p.parcel_number IS NOT NULL AND NOT (p.parcel_number = ANY($3)) \
             AND ST_DWithin(p.geom, ST_SetSRID(ST_MakePoint(s.e, s.n), 32632), $4) \
           ORDER BY d, p.parcel_number LIMIT 1) b \
         WHERE b.d > $5 AND b.d <= $4 ORDER BY s.i")
        .bind(&es).bind(&ns).bind(skip).bind(NEAR_CORNER_M).bind(ON_CORNER_M)
        .fetch_all(&mut *conn).await?;
    if rows.is_empty() {
        return Ok(item("near_corner", "Corners near a neighbour's beacon", "pass",
            format!("No corner is within {:.0} cm of a neighbour's corner without being on it.", NEAR_CORNER_M * 100.0), vec![]));
    }
    let fixes: Vec<CornerFix> = rows.iter().map(|(i, u, e, n, d)| {
        let index = (*i - 1) as usize;
        CornerFix { index, from: vertices[index], to: [*e, *n], distance_m: *d, upin: u.clone() }
    }).collect();
    let d = fixes.iter().map(|f| format!("corner {} is {:.1} cm from {}'s corner (E {:.3}, N {:.3})",
        f.index + 1, f.distance_m * 100.0, f.upin, f.to[0], f.to[1])).collect::<Vec<_>>().join("; ");
    let mut upins: Vec<String> = Vec::new();
    for f in &fixes { if !upins.contains(&f.upin) { upins.push(f.upin.clone()); } }
    let mut it = item("near_corner", "Corners near a neighbour's beacon", "warn",
        format!("{}. If the survey plan has the same beacon, use the neighbour's position.", capitalise(&d)), upins);
    it.fixes = fixes;
    Ok(it)
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Pairs (kept, copy) among `upins` with the same shape: a parcel stored twice.
async fn duplicates_among(conn: &mut sqlx::PgConnection, upins: &[String]) -> ApiResult<Vec<(String, String)>> {
    if upins.len() < 2 { return Ok(Vec::new()); }
    Ok(sqlx::query_as(
        "SELECT a.parcel_number, b.parcel_number FROM cadastre.parcel a JOIN cadastre.parcel b \
           ON b.status = 'posted' AND b.parcel_number = ANY($1) AND a.parcel_number < b.parcel_number \
          AND a.geom && b.geom AND ST_Equals(a.geom, b.geom) \
         WHERE a.status = 'posted' AND a.parcel_number = ANY($1) ORDER BY 1, 2")
        .bind(upins).fetch_all(&mut *conn).await?)
}

/// Run every check for job instance `id`, on `vertices` (a sketch) or on the job's draft parcels.
/// With no job (the Checking and Data Verification unit's check-only mode) only the land is
/// checked: overlaps, drop point, title on the overlapped land and gaps; there is no Registry
/// transaction or property, and nothing of a job is left out.
pub async fn run(state: &AppState, id: Option<i32>, vertices: &[[f64; 2]], editing_id: Option<uuid::Uuid>) -> ApiResult<PrecheckReport> {
    let mut conn = state.pool.acquire().await?;
    let (cadastre_job, txn, property_number, mut mutated) = match id {
        Some(id) => {
            let job: Option<(Option<uuid::Uuid>, Option<String>)> =
                sqlx::query_as("SELECT cadastre_job_id, lrs_transaction_number FROM cadastre.wf_job_instance WHERE id = $1")
                    .bind(id).fetch_optional(&mut *conn).await?;
            let (cadastre_job, txn) = job.ok_or_else(|| AppError::NotFound(format!("job instance {id}")))?;
            let property_number: Option<String> = sqlx::query_scalar("SELECT property_number FROM cadastre.wf_job_linkage WHERE wf_job_instance_id = $1")
                .bind(id).fetch_optional(&mut *conn).await?.flatten();
            let mutated = crate::routes::mutations::pending_parents(&mut conn, id).await?;
            (cadastre_job, txn, property_number, mutated)
        }
        None => (None, None, None, Vec::new()),
    };
    // Corrections (drafts carrying their UPIN): the parcel's own committed shape, here and in
    // Aumentum, and its own Registry property are not counted against it.
    let (corrected, only_corrections) = match cadastre_job {
        Some(j) => {
            let c = crate::routes::correction::correcting_upins(&mut conn, j, &mutated).await?;
            let fresh: i64 = sqlx::query_scalar("SELECT count(*) FROM cadastre.parcel WHERE job_id = $1 AND status = 'draft' AND parcel_number IS NULL")
                .bind(j).fetch_one(&mut *conn).await?;
            let only = !c.is_empty() && fresh == 0;
            (c, only)
        }
        None => (Vec::new(), false),
    };
    mutated.extend(corrected.iter().cloned());
    // Parcels this same job committed earlier (a job with several parcels): not a title clash.
    let mut own_posted: Vec<String> = match cadastre_job {
        Some(j) => sqlx::query_scalar("SELECT parcel_number FROM cadastre.parcel WHERE job_id = $1 AND status = 'posted' AND parcel_number IS NOT NULL")
            .bind(j).fetch_all(&mut *conn).await?,
        None => Vec::new(),
    };
    own_posted.extend(corrected.iter().cloned());
    // A pull-back (an archived UPIN the Registry holds, brought back over its live duplicate):
    // the duplicate is retired at the commit, so it is not an overlap, a taken plot or a title.
    let pulled_back = crate::routes::correction::pulled_back_duplicates(&mut conn, &corrected).await?;
    for (dup, _) in &pulled_back {
        if !mutated.contains(dup) { mutated.push(dup.clone()); }
        if !own_posted.contains(dup) { own_posted.push(dup.clone()); }
    }

    // The shape to check, as GeoJSON in EPSG:32632.
    let shape: Option<String> = if vertices.len() >= 3 {
        if vertices.iter().flatten().any(|v| !v.is_finite()) {
            return Err(AppError::BadRequest("vertices must be numbers (UTM 32N metres)".into()));
        }
        let mut ring: Vec<[f64; 2]> = vertices.to_vec();
        ring.push(vertices[0]);
        Some(json!({ "type": "Polygon", "coordinates": [ring] }).to_string())
    } else if let Some(j) = cadastre_job {
        sqlx::query_scalar("SELECT ST_AsGeoJSON(ST_Union(geom)) FROM cadastre.parcel WHERE job_id = $1 AND status = 'draft' AND ($2::uuid IS NULL OR id <> $2)")
            .bind(j).bind(editing_id).fetch_one(&mut *conn).await?
    } else {
        None
    };
    let Some(shape) = shape else {
        return Ok(PrecheckReport { ok: true, warnings: false, checked_at: chrono::Utc::now().to_rfc3339(),
            items: vec![item("fabric_overlap", "Overlap with this Cadastre", "skipped", "Nothing to check: no sketch and no draft parcels.", vec![])] });
    };
    let g = "ST_MakeValid(ST_SetSRID(ST_GeomFromGeoJSON($1), 32632))";
    let mut items = Vec::new();

    // 0. The shape itself. The overlap tests below repair it (ST_MakeValid), so a boundary that
    //    crosses itself would pass them and be committed as it is: PL000000024077 (PL67808) and
    //    PL000000024175 (PL67700), committed 12-13 Nov 2026, later broke every check near them.
    let crossings: Vec<(Option<String>, String, f64, f64)> = if vertices.len() >= 3 {
        sqlx::query_as("SELECT NULL::text, d.reason, ST_X(d.location), ST_Y(d.location) \
                        FROM ST_IsValidDetail(ST_SetSRID(ST_GeomFromGeoJSON($1), 32632)) d WHERE NOT d.valid AND d.location IS NOT NULL")
            .bind(&shape).fetch_all(&mut *conn).await?
    } else if let Some(j) = cadastre_job {
        sqlx::query_as("SELECT p.parcel_number, d.reason, ST_X(d.location), ST_Y(d.location) \
                        FROM cadastre.parcel p, ST_IsValidDetail(p.geom) d \
                        WHERE p.job_id = $1 AND p.status = 'draft' AND ($2::uuid IS NULL OR p.id <> $2) AND NOT d.valid AND d.location IS NOT NULL")
            .bind(j).bind(editing_id).fetch_all(&mut *conn).await?
    } else {
        Vec::new()
    };
    if !crossings.is_empty() {
        let d = crossings.iter().map(|(u, why, e, n)| {
            let what = if why.contains("Self-intersection") { "the boundary crosses itself" } else { why.as_str() };
            format!("{}{what} near E {e:.3}, N {n:.3}", u.as_ref().map(|u| format!("{u}: ")).unwrap_or_default())
        }).collect::<Vec<_>>().join("; ");
        items.push(item("shape", "Shape", "fail",
            format!("{d}. A corner is out of order or typed twice: fix the corner list (Edit Sketch Properties) and check again."),
            crossings.iter().filter_map(|c| c.0.clone()).collect()));
    }

    // 0b. Sides over a kilometre: name the corner that is out of place, before the overlaps it causes.
    let rings: Vec<(Option<String>, Vec<[f64; 2]>)> = if vertices.len() >= 3 {
        vec![(None, vertices.to_vec())]
    } else if let Some(j) = cadastre_job {
        let rows: Vec<(Option<String>, Vec<f64>, Vec<f64>)> = sqlx::query_as(
            "SELECT p.parcel_number, array_agg(ST_X(pt.geom) ORDER BY pt.path), array_agg(ST_Y(pt.geom) ORDER BY pt.path) \
             FROM cadastre.parcel p, ST_Dump(ST_Multi(p.geom)) poly, ST_DumpPoints(ST_ExteriorRing(poly.geom)) pt \
             WHERE p.job_id = $1 AND p.status = 'draft' AND ($2::uuid IS NULL OR p.id <> $2) \
             GROUP BY p.id, p.parcel_number, poly.path")
            .bind(j).bind(editing_id).fetch_all(&mut *conn).await?;
        rows.into_iter().map(|(u, es, ns)| (u, es.into_iter().zip(ns).map(|(e, n)| [e, n]).collect())).collect()
    } else {
        Vec::new()
    };
    let long: Vec<String> = rings.iter().flat_map(|(u, ring)| {
        long_sides(ring).into_iter().map(move |d| format!("{}{d}", u.as_ref().map(|u| format!("{u}: ")).unwrap_or_default()))
    }).collect();
    if !long.is_empty() {
        items.push(item("long_side", "Long side", "warn",
            format!("{}. A side over {:.0} km is usually a mistyped coordinate: check it against the survey plan (Edit Sketch Properties). Any overlap below may come from it.",
                long.join("; "), LONG_SIDE_M / 1000.0),
            rings.iter().filter_map(|r| r.0.clone()).collect()));
    }

    let width = overlap_min_width(&mut conn).await?;
    let mut slivers: Vec<(String, f64)> = Vec::new();

    // 1. Overlap with parcels committed here.
    let rows: Vec<(String, f64, bool)> = sqlx::query_as(&format!(
        "SELECT p.parcel_number, ST_Area(ST_Intersection(cadastre.valid_geom(p.geom), {g})) AS a, {} AS counts FROM cadastre.parcel p \
         WHERE p.status = 'posted' AND p.geom && {g} AND NOT (p.parcel_number = ANY($2)) \
           AND ST_Area(ST_Intersection(cadastre.valid_geom(p.geom), {g})) > $3 ORDER BY a DESC LIMIT 50", counts_sql("p.geom", g, "$4")))
        .bind(&shape).bind(&mutated).bind(MIN_OVERLAP_M2).bind(width).fetch_all(&mut *conn).await?;
    let ours: Vec<(String, f64)> = rows.iter().filter(|r| r.2).map(|r| (r.0.clone(), r.1)).collect();
    slivers.extend(rows.iter().filter(|r| !r.2).map(|r| (r.0.clone(), r.1)));
    let our_upins: Vec<String> = ours.iter().map(|o| o.0.clone()).collect();
    items.push(if ours.is_empty() {
        item("fabric_overlap", "Overlap with this Cadastre", "pass", format!("No committed parcel is overlapped.{}", sliver_note(&slivers, width)), vec![])
    } else {
        let d = ours.iter().take(6).map(|(u, a)| format!("{u} ({a:.2} m²)")).collect::<Vec<_>>().join(", ");
        // A plot sold out of an existing parcel reads as an overlap: it is a subdivision, not new
        // land. Point the officer at it (the editor offers a one-click Subdivide of the parent).
        let subdivide = if our_upins.len() == 1 {
            format!(" If this plot was carved out of {0} (a part of it was sold), subdivide {0} instead of committing this as new land.", our_upins[0])
        } else {
            " If this plot was carved out of one of these (a part sold), subdivide that parcel instead of committing this as new land.".to_string()
        };
        item("fabric_overlap", "Overlap with this Cadastre", "fail", format!("The parcel overlaps {d}.{subdivide}"), our_upins.clone())
    });

    // 2 + 3. Aumentum's live parcels: overlap, and whether the plot's position is already digitised there.
    let (pe, pn): (f64, f64) = {
        let r = sqlx::query(&format!("SELECT ST_X(p) AS e, ST_Y(p) AS n FROM (SELECT ST_PointOnSurface({g}) AS p) s")).bind(&shape).fetch_one(&mut *conn).await?;
        (r.get("e"), r.get("n"))
    };
    let at_point_here: Vec<String> = sqlx::query_scalar(
        "SELECT parcel_number FROM cadastre.parcel WHERE status = 'posted' AND ST_Contains(geom, ST_SetSRID(ST_MakePoint($1, $2), 32632)) AND NOT (parcel_number = ANY($3))")
        .bind(pe).bind(pn).bind(&mutated).fetch_all(&mut *conn).await?;
    let mut aum_upins: Vec<String> = Vec::new();
    let mut aum_at_point: Vec<String> = Vec::new();
    let mut aum_slivers: Vec<(String, f64)> = Vec::new();
    let aum_item = {
        let env: (f64, f64, f64, f64) = {
            let r = sqlx::query(&format!("SELECT ST_XMin(b) x0, ST_YMin(b) y0, ST_XMax(b) x1, ST_YMax(b) y1 FROM (SELECT Box2D({g}) b) s")).bind(&shape).fetch_one(&mut *conn).await?;
            (r.get("x0"), r.get("y0"), r.get("x1"), r.get("y1"))
        };
        match aumentum_parcels(env).await {
            None => item("aumentum", "Overlap with Aumentum", "warn", "Aumentum's parcels could not be checked: the Aumentum link is not configured on this server.", vec![]),
            Some(Err(e)) => item("aumentum", "Overlap with Aumentum", "warn", e, vec![]),
            Some(Ok(found)) => {
                    let mut hits: Vec<(String, f64)> = Vec::new();
                    let correcting = !corrected.is_empty();
                    // Aumentum's earlier shapes of the plot being corrected, and this file digitised there already.
                    let mut own_earlier: Vec<String> = Vec::new();
                    let mut again: Vec<String> = Vec::new();
                    // Aumentum parcels this Cadastre holds too: its own shape of them was checked above.
                    let upins: Vec<String> = found.iter().map(|p| p.upin.trim().to_string()).filter(|u| !u.is_empty()).collect();
                    let held: Vec<String> = sqlx::query_scalar(
                        "SELECT DISTINCT upper(parcel_number) FROM cadastre.parcel WHERE upper(parcel_number) = ANY(SELECT upper(u) FROM unnest($1::text[]) u) \
                           AND status IN ('posted', 'historic', 'archived')")
                        .bind(&upins).fetch_all(&mut *conn).await?;
                    let mut stale: Vec<String> = Vec::new();
                    for p in found {
                        let held_here = held.contains(&p.upin.trim().to_uppercase());
                        let class = classify_aumentum_hit(&p.upin, &p.property_no, property_number.as_deref(), &mutated, correcting, held_here);
                        if class == AumentumHit::Own { continue; }
                        let upin = p.upin;
                        let r = sqlx::query(&format!(
                            "SELECT ST_Area(ST_Intersection(cadastre.valid_geom(o), {g})) AS a, ST_Contains(o, ST_SetSRID(ST_MakePoint($3, $4), 32632)) AS at_point, {} AS counts \
                             FROM (SELECT ST_MakeValid(ST_SetSRID(ST_GeomFromGeoJSON($2), 32632)) AS o) s", counts_sql("o", g, "$5")))
                            .bind(&shape).bind(&p.geometry).bind(pe).bind(pn).bind(width).fetch_one(&mut *conn).await;
                        let Ok(r) = r else { continue };
                        let a: f64 = r.get::<Option<f64>, _>("a").unwrap_or(0.0);
                        let label = if upin.is_empty() { "an Aumentum parcel without UPIN".to_string() } else { upin.clone() };
                        let at_point = r.get::<Option<bool>, _>("at_point").unwrap_or(false);
                        let counts = r.get::<Option<bool>, _>("counts").unwrap_or(false);
                        if class == AumentumHit::OwnEarlier {
                            if (counts || at_point) && !own_earlier.contains(&label) { own_earlier.push(label); }
                            continue;
                        }
                        if class == AumentumHit::HeldHere {
                            if counts && !stale.contains(&label) { stale.push(label); }
                            continue;
                        }
                        if class == AumentumHit::OwnFileAgain && (counts || at_point) && !again.contains(&label) { again.push(label.clone()); }
                        if at_point && !aum_at_point.contains(&label) { aum_at_point.push(label.clone()); }
                        if counts && !hits.iter().any(|h| h.0 == label) { hits.push((label, a)); }
                        else if !counts && a > MIN_OVERLAP_M2 && !aum_slivers.iter().any(|h: &(String, f64)| h.0 == label) { aum_slivers.push((label, a)); }
                    }
                    hits.sort_by(|a, b| b.1.total_cmp(&a.1));
                    aum_upins = hits.iter().map(|h| h.0.clone()).collect();
                    // Which of them this Cadastre's copy does not hold as a live parcel (the two copies differ).
                    let live_here: Vec<String> = sqlx::query_scalar("SELECT DISTINCT parcel_number FROM cadastre.parcel WHERE status = 'posted' AND parcel_number = ANY($1)")
                        .bind(&aum_upins).fetch_all(&mut *conn).await?;
                    let earlier_note = if own_earlier.is_empty() { String::new() } else {
                        format!(" Aumentum still holds an earlier shape of this file: {} (not counted: this correction replaces the plot here; Aumentum's copy is not changed).", own_earlier.join(", "))
                    };
                    let again_note = if again.is_empty() { String::new() } else {
                        format!(" {} {} this file ({}) already digitised in Aumentum: use Correct on it instead of digitising the plot again.",
                            again.join(", "), if again.len() > 1 { "are" } else { "is" }, property_number.as_deref().unwrap_or("").trim())
                    };
                    let stale_note = if stale.is_empty() { String::new() } else {
                        format!(" Aumentum's shape of {} overlaps, but this Cadastre holds {} with a different shape (corrected here; Aumentum's copy is not changed), and that one is checked under \"Overlap with this Cadastre\".",
                            stale.join(", "), if stale.len() > 1 { "them" } else { "it" })
                    };
                    if hits.is_empty() && own_earlier.is_empty() {
                        item("aumentum", "Overlap with Aumentum", "pass", format!("No parcel in Aumentum is overlapped.{stale_note}{}", sliver_note(&aum_slivers, width)), vec![])
                    } else if hits.is_empty() {
                        item("aumentum", "Overlap with Aumentum", "warn", format!("No other parcel in Aumentum is overlapped.{earlier_note}{stale_note}{}", sliver_note(&aum_slivers, width)), own_earlier.clone())
                    } else {
                        let d = hits.iter().take(6).map(|(u, a)| {
                            let missing = u.starts_with("PL") && !live_here.contains(u);
                            format!("{u} ({a:.2} m²{})", if missing { ", not in this Cadastre's copy" } else { "" })
                        }).collect::<Vec<_>>().join(", ");
                        item("aumentum", "Overlap with Aumentum", "fail", format!("The parcel overlaps Aumentum's {d}.{again_note}{earlier_note}{stale_note}"), aum_upins.clone())
                    }
            }
        }
    };
    let aumentum_checked = aum_item.result != "warn";
    items.push(aum_item);
    let mut taken: Vec<String> = at_point_here.clone();
    for u in &aum_at_point { if !taken.contains(u) { taken.push(u.clone()); } }
    items.push(if !taken.is_empty() {
        item("drop_point", "Drop point (is the plot free?)", "fail",
            format!("The plot at E {pe:.3}, N {pn:.3} is already digitised: {}.", list(&taken)), taken.clone())
    } else if aumentum_checked {
        item("drop_point", "Drop point (is the plot free?)", "pass", format!("Nothing is digitised at E {pe:.3}, N {pn:.3}, here or in Aumentum."), vec![])
    } else {
        item("drop_point", "Drop point (is the plot free?)", "warn", format!("Nothing is digitised at E {pe:.3}, N {pn:.3} here; Aumentum could not be asked."), vec![])
    });

    // 4. A title on the land: overlapped parcels linked to a Registry property, and the job's own
    //    Registry property already holding a UPIN.
    let mut touched: Vec<String> = our_upins.clone();
    for u in aum_upins.iter().chain(taken.iter()) { if u.starts_with("PL") && !touched.contains(u) { touched.push(u.clone()); } }
    let titled: Vec<(String, Option<String>, Option<String>)> = if touched.is_empty() { Vec::new() } else {
        sqlx::query_as(
            "SELECT u.upin, COALESCE(r.su_id, a.lrs_id), r.refnum FROM unnest($1::text[]) AS u(upin) \
             LEFT JOIN cadastre.registry_property r ON r.upin = u.upin \
             LEFT JOIN LATERAL (SELECT lrs_id FROM cadastre.parcel_attribute x WHERE x.upin = u.upin AND x.linkage_status = 1 \
                                AND (x.status = '0' OR x.status IS NULL) LIMIT 1) a ON true \
             WHERE r.su_id IS NOT NULL OR a.lrs_id IS NOT NULL")
            .bind(&touched).fetch_all(&mut *conn).await?
    };
    let mut title_fail: Vec<String> = titled.iter().map(|(u, su, rn)| match (su, rn) {
        (Some(s), Some(r)) => format!("{u} is titled to Registry property {s} ({r})"),
        (Some(s), None) => format!("{u} is titled to Registry property {s}"),
        _ => format!("{u} is linked in the Registry"),
    }).collect();
    let mut title_upins: Vec<String> = titled.iter().map(|t| t.0.clone()).collect();
    let mut title_warn: Option<String> = None;
    let mut txn_item = item("transaction", "Registry transaction", "skipped", "The job has no Registry transaction.", vec![]);
    if let Some(number) = txn.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        let read = async {
            let cfg = crate::routes::registry::config()?;
            let session = crate::lrs::Session::start(&cfg).await.map_err(|e| AppError::Conflict(e.to_string()))?;
            let t = crate::routes::registry::load_transaction(&session, number).await;
            session.end().await;
            t
        }.await;
        match read {
            Ok(Some(t)) => {
                txn_item = match &t.refused {
                    None => item("transaction", "Registry transaction", "pass", format!("{} is {}.", t.transaction_number, t.status), vec![]),
                    // A correction keeps its UPIN and link: a closed file can still have its shape fixed.
                    Some(why) if only_corrections => item("transaction", "Registry transaction", "warn",
                        format!("{why} This is a correction under the same UPIN, so its Registry link stays and it can be committed."), vec![]),
                    Some(why) => item("transaction", "Registry transaction", "fail", why.clone(), vec![]),
                };
                let prop = t.properties.iter()
                    .find(|p| property_number.as_deref().is_some_and(|n| p.refnum.as_deref().is_some_and(|r| r.eq_ignore_ascii_case(n))))
                    .or(t.properties.first());
                if let Some(p) = prop {
                    if let Some(u) = p.upin.as_deref().filter(|u| !mutated.iter().chain(own_posted.iter()).any(|m| m.eq_ignore_ascii_case(u))) {
                        title_fail.push(format!("Registry property {} ({}) already holds UPIN {u}", p.su_id, p.refnum.as_deref().unwrap_or("no property number")));
                        if !title_upins.iter().any(|x| x == u) { title_upins.push(u.to_string()); }
                    }
                }
            }
            Ok(None) => txn_item = item("transaction", "Registry transaction", "fail", format!("The Registry has no transaction {number}."), vec![]),
            Err(e) => {
                let why = match e { AppError::Conflict(m) | AppError::BadRequest(m) | AppError::NotFound(m) => m, other => other.to_string() };
                txn_item = item("transaction", "Registry transaction", "warn", format!("The Registry could not be asked about {number}: {why}."), vec![]);
                title_warn = Some(format!("The job's Registry property could not be checked ({why})."));
            }
        }
    }
    items.push(if !title_fail.is_empty() {
        item("title", "Title on the land", "fail", format!("A title already exists: {}.", title_fail.join("; ")), title_upins)
    } else if let Some(w) = title_warn {
        item("title", "Title on the land", "warn", format!("No title found on the land, but {}", w.to_lowercase()), vec![])
    } else if id.is_none() {
        item("title", "Title on the land", "pass", "No title exists on the land this boundary overlaps.", vec![])
    } else {
        item("title", "Title on the land", "pass", "No title exists on this land, and the Registry property holds no UPIN.", vec![])
    });
    if !pulled_back.is_empty() {
        let d = pulled_back.iter().map(|(dup, kept)| format!("{dup} (live, the same plot as {kept}, which the Registry holds)")).collect::<Vec<_>>().join("; ");
        item_pull_back(&mut items, d, pulled_back.iter().map(|p| p.0.clone()).collect());
    }
    if id.is_some() {
        items.push(txn_item);
    }

    // 5. Near misses: tiny gaps to committed neighbours.
    let near: Vec<(String, f64)> = sqlx::query_as(&format!(
        "SELECT p.parcel_number, ST_Distance(p.geom, {g}) AS d FROM cadastre.parcel p \
         WHERE p.status = 'posted' AND ST_DWithin(p.geom, {g}, $2) AND NOT ST_Intersects(p.geom, {g}) AND NOT (p.parcel_number = ANY($3)) \
         ORDER BY d LIMIT 10"))
        .bind(&shape).bind(NEAR_MISS_M).bind(&mutated).fetch_all(&mut *conn).await?;
    items.push(if near.is_empty() {
        item("near_miss", "Gaps to neighbours", "pass", "No gap under 10 cm to a neighbouring parcel.", vec![])
    } else {
        let d = near.iter().map(|(u, d)| format!("{u} ({:.1} cm)", d * 100.0)).collect::<Vec<_>>().join(", ");
        item("near_miss", "Gaps to neighbours", "warn", format!("Small gaps to {d}: snap the shared corners if they are the same beacons."), near.iter().map(|n| n.0.clone()).collect())
    });

    // 6. Corners near a neighbour's beacon but not on it: the same beacon typed differently?
    if vertices.len() >= 3 {
        items.push(near_corners(&mut conn, vertices, &mutated).await?);
    }

    // A neighbour stored twice (the same shape under two UPINs) is one plot, not two neighbours.
    let mut overlapped: Vec<String> = our_upins.clone();
    for u in &aum_upins { if !overlapped.contains(u) { overlapped.push(u.clone()); } }
    let twins = duplicates_among(&mut conn, &overlapped).await?;
    if !twins.is_empty() {
        let note = format!(" {} {} the same plot stored twice (Geoprocessing → Duplicate Parcels).",
            twins.iter().map(|(a, b)| format!("{a} and {b}")).collect::<Vec<_>>().join("; "), if twins.len() > 1 { "are each" } else { "are" });
        for i in items.iter_mut().filter(|i| (i.check == "fabric_overlap" || i.check == "aumentum") && i.result == "fail") {
            i.detail.push_str(&note);
        }
    }

    let ok = !items.iter().any(|i| i.result == "fail");
    let warnings = items.iter().any(|i| i.result == "warn");
    Ok(PrecheckReport { ok, warnings, items, checked_at: chrono::Utc::now().to_rfc3339() })
}

/// The failures of a report, one line, for refusing a commit.
pub fn failures(r: &PrecheckReport) -> String {
    r.items.iter().filter(|i| i.result == "fail").map(|i| format!("{}: {}", i.label, i.detail)).collect::<Vec<_>>().join(" ")
}

/// Run the system check for a job's sketch (or its draft parcels). With `acknowledge`, the
/// officer's reason for going on despite warnings is recorded in the audit log.
#[utoipa::path(post, path = "/api/v1/wf/jobs/{id}/precheck", tag = "wf", params(("id" = i32, Path, description = "Job instance id")),
    request_body = PrecheckRequest, responses((status = 200, body = PrecheckReport)))]
pub async fn precheck(State(state): State<AppState>, user: AuthUser, Path(id): Path<i32>, Json(req): Json<PrecheckRequest>) -> ApiResult<Json<PrecheckReport>> {
    let report = run(&state, Some(id), &req.vertices, req.editing_id).await?;
    if let Some(reason) = req.acknowledge.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        if !report.ok {
            return Err(AppError::Conflict(format!("The system check failed; this cannot be overridden. {}", failures(&report))));
        }
        let actor = crate::routes::wf::resolve_actor(&state, &user).await?;
        let mut tx = state.pool.begin().await?;
        audit::append(&mut tx, &actor.label, "precheck_acknowledged", "wf_job_instance", Some(&id.to_string()), json!({
            "reason": reason,
            "warnings": report.items.iter().filter(|i| i.result == "warn").map(|i| json!({ "check": i.check, "detail": i.detail })).collect::<Vec<_>>(),
        })).await?;
        tx.commit().await?;
    }
    Ok(Json(report))
}

// ---------------------------------------------------------------------------------------------
// Confirmation from the Registry (10.10.10.5) after a commit: read back, read-only, what the
// Registry holds and will ask for, so the officer knows the commit is visible on the Registry side.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RegistryConfirmation {
    /// Nothing failed.
    pub ok: bool,
    pub items: Vec<PrecheckItem>,
    /// The UPINs this job committed.
    pub upins: Vec<String>,
    pub checked_at: String,
    pub checked_by: Option<String>,
}

async fn confirm_run(state: &AppState, id: i32) -> ApiResult<RegistryConfirmation> {
    let mut items = Vec::new();
    let row: Option<(Option<uuid::Uuid>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT j.cadastre_job_id, j.lrs_transaction_number, l.property_number FROM cadastre.wf_job_instance j \
         LEFT JOIN cadastre.wf_job_linkage l ON l.wf_job_instance_id = j.id WHERE j.id = $1")
        .bind(id).fetch_optional(&state.pool).await?;
    let (cadastre_job, txn, property_number) = row.ok_or_else(|| AppError::NotFound(format!("job instance {id}")))?;
    // What this Cadastre committed for the job, and whether the Registry can read it back.
    let committed: Vec<(String, Option<chrono::DateTime<chrono::Utc>>, bool)> = match cadastre_job {
        Some(j) => sqlx::query_as(
            "SELECT p.parcel_number, p.posted_at, EXISTS (SELECT 1 FROM cadastre.parcel_attribute a WHERE a.upin = p.parcel_number AND (a.status = '0' OR a.status IS NULL)) \
             FROM cadastre.parcel p WHERE p.job_id = $1 AND p.status = 'posted' AND p.parcel_number IS NOT NULL ORDER BY p.posted_at, p.parcel_number")
            .bind(j).fetch_all(&state.pool).await?,
        None => Vec::new(),
    };
    let upins: Vec<String> = committed.iter().map(|c| c.0.clone()).collect();
    items.push(if committed.is_empty() {
        item("committed", "Committed parcels", "fail", "The job has no committed parcel.", vec![])
    } else {
        let d = committed.iter().map(|(u, at, attr)| format!("{u}{}{}",
            at.map(|t| format!(" at {}", t.with_timezone(&chrono::FixedOffset::east_opt(3600).unwrap()).format("%d/%m/%Y %H:%M"))).unwrap_or_default(),
            if *attr { "" } else { " (no attribute record)" })).collect::<Vec<_>>().join(", ");
        let all = committed.iter().all(|c| c.2);
        item("committed", "Committed parcels", if all { "pass" } else { "warn" },
            format!("{d}{}", if all { ": readable by the Registry (GetParcelAttributesByUPIN)." } else { ". A parcel without an attribute record cannot be linked: enter its attributes." }), upins.clone())
    });
    // The job the Registry will find for the transaction (GetJobStatusByTransaction).
    let Some(number) = txn.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string) else {
        items.push(item("transaction", "Registry transaction", "skipped", "The job has no Registry transaction: nothing to confirm with the Registry.", vec![]));
        return Ok(RegistryConfirmation { ok: !items.iter().any(|i| i.result == "fail"), items, upins, checked_at: chrono::Utc::now().to_rfc3339(), checked_by: None });
    };
    let seen: Vec<(i32, String, String)> = sqlx::query_as(
        "SELECT j.id, COALESCE(j.name, ''), s.label FROM cadastre.wf_job_instance j JOIN cadastre.wf_job_status s ON s.code = j.status \
         WHERE j.parameters ILIKE '%@LRS:[Transaction]:[TransactionNumber]=' || $1 || '%' ORDER BY j.id")
        .bind(&number).fetch_all(&state.pool).await?;
    items.push(match seen.iter().find(|s| s.0 == id) {
        Some((_, name, label)) => item("job_service", "Job the Registry reads", "pass",
            format!("Asked for {number}, this Cadastre answers with job {id} {name} ({label})."), vec![]),
        None => item("job_service", "Job the Registry reads", "fail",
            format!("Asked for {number}, this Cadastre would not return job {id}: its parameters do not name the transaction."), vec![]),
    });
    // Read back from the Registry itself.
    let read = async {
        let cfg = crate::routes::registry::config()?;
        let session = crate::lrs::Session::start(&cfg).await.map_err(|e| AppError::Conflict(e.to_string()))?;
        let t = crate::routes::registry::load_transaction(&session, &number).await;
        let mc = match &t {
            Ok(Some(t)) => session.query(&format!(
                "select j.JobInstanceId, j.JobName, j.JobStatus from com.landsystems.lrs.model.McJob j where j.TransactionId = {}", t.id), 50).await.ok(),
            _ => None,
        };
        session.end().await;
        Ok::<_, AppError>((t?, mc))
    }.await;
    match read {
        Err(e) => {
            let why = match e { AppError::Conflict(m) | AppError::BadRequest(m) | AppError::NotFound(m) => m, other => other.to_string() };
            items.push(item("registry", "Registry (10.10.10.5)", "fail", format!("The Registry could not be reached: {why}. Re-check when it is back."), vec![]));
        }
        Ok((None, _)) => items.push(item("registry", "Registry (10.10.10.5)", "fail", format!("The Registry has no transaction {number}."), vec![])),
        Ok((Some(t), mc)) => {
            items.push(item("registry", "Registry (10.10.10.5)", "pass", format!("Reached; transaction {} is {}.", t.transaction_number, t.status), vec![]));
            let prop = t.properties.iter()
                .find(|p| property_number.as_deref().is_some_and(|n| p.refnum.as_deref().is_some_and(|r| r.eq_ignore_ascii_case(n))))
                .or(t.properties.first());
            items.push(match prop {
                None => item("property", "Registry property", "fail", "The transaction has no property to link the parcel to.", vec![]),
                Some(p) => {
                    let name = format!("{} ({})", p.su_id, p.refnum.as_deref().unwrap_or("no property number"));
                    match p.upin.as_deref() {
                        Some(u) if upins.iter().any(|x| x.eq_ignore_ascii_case(u)) => item("property", "Registry property", "pass",
                            format!("{name} is linked to {u}{}.", p.linked_at.as_deref().map(|d| format!(" since {}", d.replace('T', " "))).unwrap_or_default()), vec![u.to_string()]),
                        Some(u) => item("property", "Registry property", "warn", format!("{name} holds another UPIN, {u}, not this job's parcel."), vec![u.to_string()]),
                        None => item("property", "Registry property", "pass", format!("{name} is ready for the Registry admin to link (Map → Connect)."), vec![]),
                    }
                }
            });
            items.push(match mc {
                Some(rows) if !rows.is_empty() => item("registry_job", "Registry's job record", "pass",
                    format!("The Registry records job(s) {} for this transaction.", rows.iter().filter(|r| r.len() >= 2).map(|r| format!("{} {}", r[0].trim(), r[1].trim())).collect::<Vec<_>>().join(", ")), vec![]),
                Some(_) => item("registry_job", "Registry's job record", "pass",
                    "The Registry keeps no job record for this transaction (the job was started in the Cadastre); it finds the job by transaction number, as above.", vec![]),
                None => item("registry_job", "Registry's job record", "skipped", "The Registry's job records could not be read.", vec![]),
            });
        }
    }
    let ok = !items.iter().any(|i| i.result == "fail");
    Ok(RegistryConfirmation { ok, items, upins, checked_at: chrono::Utc::now().to_rfc3339(), checked_by: None })
}

/// Confirm a commit with the Registry (10.10.10.5), read-only, and keep the result on the job.
#[utoipa::path(post, path = "/api/v1/wf/jobs/{id}/registry-confirmation", tag = "wf", params(("id" = i32, Path, description = "Job instance id")),
    responses((status = 200, body = RegistryConfirmation)))]
pub async fn confirm(State(state): State<AppState>, user: AuthUser, Path(id): Path<i32>) -> ApiResult<Json<RegistryConfirmation>> {
    let actor = crate::routes::wf::resolve_actor(&state, &user).await?;
    let mut c = confirm_run(&state, id).await?;
    c.checked_by = Some(actor.label.clone());
    let mut tx = state.pool.begin().await?;
    audit::append(&mut tx, &actor.label, "registry_confirmation", "wf_job_instance", Some(&id.to_string()), serde_json::to_value(&c).unwrap_or_default()).await?;
    tx.commit().await?;
    Ok(Json(c))
}

/// The last Registry confirmation kept for the job (404 when there is none yet).
#[utoipa::path(get, path = "/api/v1/wf/jobs/{id}/registry-confirmation", tag = "wf", params(("id" = i32, Path, description = "Job instance id")),
    responses((status = 200, body = RegistryConfirmation), (status = 404)))]
pub async fn last_confirmation(State(state): State<AppState>, Path(id): Path<i32>) -> ApiResult<Json<Value>> {
    let v: Option<Value> = sqlx::query_scalar(
        "SELECT payload FROM cadastre.audit_log WHERE entity = 'wf_job_instance' AND entity_id = $1 AND action = 'registry_confirmation' ORDER BY id DESC LIMIT 1")
        .bind(id.to_string()).fetch_optional(&state.pool).await?;
    v.map(Json).ok_or_else(|| AppError::NotFound(format!("no Registry confirmation for job {id} yet")))
}

/// Sides of a ring (corners in order, closed or not) longer than `LONG_SIDE_M`, grouped by the
/// corner that is out of place: of a side's two ends, the one farther from the median corner (one
/// mistyped corner makes two long sides, both ending at it). Corners are numbered from 1, as in
/// Edit Sketch Properties; the coordinate named is the one that is off the most.
fn long_sides(ring: &[[f64; 2]]) -> Vec<String> {
    let mut n = ring.len();
    if n > 1 && ring[0] == ring[n - 1] { n -= 1; }
    if n < 3 { return Vec::new(); }
    let v = &ring[..n];
    let median = |k: usize| { let mut xs: Vec<f64> = v.iter().map(|p| p[k]).collect(); xs.sort_by(f64::total_cmp); xs[n / 2] };
    let (me, mn) = (median(0), median(1));
    let off = |p: [f64; 2]| (p[0] - me).hypot(p[1] - mn);
    let km = |m: f64| format!("{:.2} km", m / 1000.0);
    // (suspect corner, its sides)
    let mut found: Vec<(usize, Vec<String>)> = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        let len = (v[j][0] - v[i][0]).hypot(v[j][1] - v[i][1]);
        if len <= LONG_SIDE_M { continue; }
        let k = if off(v[i]) >= off(v[j]) { i } else { j };
        let side = format!("{}-{} {}", i + 1, j + 1, km(len));
        match found.iter_mut().find(|f| f.0 == k) {
            Some(f) => f.1.push(side),
            None => found.push((k, vec![side])),
        }
    }
    found.into_iter().map(|(k, sides)| {
        let p = v[k];
        let coord = if (p[0] - me).abs() >= (p[1] - mn).abs() { "Easting" } else { "Northing" };
        format!("corner {} (E {:.3}, N {:.3}) is {} from the other corners (side{} {}): check its {coord}",
            k + 1, p[0], p[1], km(off(p)), if sides.len() > 1 { "s" } else { "" }, sides.join(", "))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::{classify_aumentum_hit, live_aumentum_parcels, long_sides, AumentumHit};

    #[test]
    fn a_mistyped_easting_names_its_corner() {
        // PL36233 (14 Dec 2026): about 72 x 76 m, with corner 3's Easting typed 492… for 482….
        let good = [[482407.611, 1092623.104], [482479.404, 1092625.0], [482478.0, 1092698.937], [482410.0, 1092697.0]];
        assert!(long_sides(&good).is_empty(), "a normal plot has no long side");
        let mut bad = good.to_vec();
        bad[2][0] += 10_000.0;
        let d = long_sides(&bad);
        assert_eq!(d.len(), 1, "both long sides end at one corner: one message, {d:?}");
        assert!(d[0].starts_with("corner 3 (E 492478.000, N 1092698.937)"), "{}", d[0]);
        assert!(d[0].contains("sides 2-3 ") && d[0].contains("3-4 ") && d[0].ends_with("check its Easting"), "{}", d[0]);
        // Closed rings (as stored) and a wrong Northing on the first corner.
        let mut closed = good.to_vec();
        closed[0][1] -= 5_000.0;
        closed.push(closed[0]);
        let d = long_sides(&closed);
        assert_eq!(d.len(), 1, "{d:?}");
        assert!(d[0].starts_with("corner 1 ") && d[0].contains("sides 1-2 ") && d[0].contains(", 4-1 ") && d[0].ends_with("check its Northing"), "{}", d[0]);
        // Too few corners: nothing to say.
        assert!(long_sides(&[[0.0, 0.0], [5000.0, 0.0], [0.0, 0.0]]).is_empty());
    }

    #[test]
    fn historic_and_archived_aumentum_parcels_are_not_on_the_land() {
        // As Aumentum's map answered for PL54737 on 3 Dec 2026 (Status 4 = archived, 2 = active).
        let ring = serde_json::json!([[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 0.0]]]);
        let f = |upin: &str, status: serde_json::Value| serde_json::json!({ "attributes": { "UPIN": upin, "propertyNo": "PL54737", "Status": status }, "geometry": { "rings": ring } });
        let answer = serde_json::json!({ "features": [
            f("PL000000011883", 4.into()), f("PL000000007054", "4".into()), f("PL000000000003", 3.into()),
            f("PL000000013477", 2.into()), f("PL000000000001", 1.into()), f("PL000000000009", serde_json::Value::Null),
            { "attributes": { "UPIN": "PL000000000010", "Status": 2 } },
        ] });
        let upins: Vec<String> = live_aumentum_parcels(&answer).into_iter().map(|p| p.upin).collect();
        assert_eq!(upins, ["PL000000013477", "PL000000000001", "PL000000000009"], "active, pending and unknown stay; historic, archived and shapeless go");
    }

    #[test]
    fn aumentum_hits_are_classified_against_the_job() {
        let corrected = vec!["PL000000011883".to_string()];
        // The parcel being corrected (any case, stray spaces): never counted.
        assert_eq!(classify_aumentum_hit(" pl000000011883 ", "PL1", Some("PL1"), &corrected, true, false), AumentumHit::Own);
        // Another UPIN of the same file while correcting it: Aumentum's earlier shape.
        assert_eq!(classify_aumentum_hit("PL000000007054", " pl1 ", Some("PL1"), &corrected, true, false), AumentumHit::OwnEarlier);
        // The same file in a new job: digitised there already.
        assert_eq!(classify_aumentum_hit("PL000000001045", "PL2", Some("PL2"), &[], false, false), AumentumHit::OwnFileAgain);
        // Another file, no file number, no job file, no UPIN: other land.
        assert_eq!(classify_aumentum_hit("PL000000001234", "PL3", Some("PL2"), &[], false, false), AumentumHit::Other);
        assert_eq!(classify_aumentum_hit("PL000000001234", "", Some("PL2"), &[], true, false), AumentumHit::Other);
        assert_eq!(classify_aumentum_hit("PL000000001234", "PL2", None, &[], true, false), AumentumHit::Other);
        assert_eq!(classify_aumentum_hit("PL000000001234", "PL2", Some("  "), &[], true, false), AumentumHit::Other);
        assert_eq!(classify_aumentum_hit("", "", Some("PL2"), &corrected, true, false), AumentumHit::Other);
        // Another file's parcel this Cadastre holds: its shape here counts, not Aumentum's.
        assert_eq!(classify_aumentum_hit("PL000000013477", "PL54737", Some("PL53326"), &[], false, true), AumentumHit::HeldHere);
        assert_eq!(classify_aumentum_hit("", "", Some("PL53326"), &[], false, true), AumentumHit::Other);
        // The file's own parcels keep their meaning, whether held here or not.
        assert_eq!(classify_aumentum_hit("PL000000001045", "PL2", Some("PL2"), &[], false, true), AumentumHit::OwnFileAgain);
        assert_eq!(classify_aumentum_hit(" pl000000011883 ", "PL1", Some("PL1"), &corrected, true, true), AumentumHit::Own);
    }
}
