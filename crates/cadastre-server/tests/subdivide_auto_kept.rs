//! Subdivide with only the land sold surveyed (BP224, part sold as PL69097): the land kept is worked
//! out as the parcel minus the land sold. The two parts meet exactly and cover the parcel; slivers
//! along the old edge are left out; a sale that is not on the parcel, reaches well past it, takes it
//! all, or cuts it in two is refused.

use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use sqlx::PgPool;
use tower::ServiceExt;

use cadastre_server::config::{AuthMode, Config};
use cadastre_server::state::AppState;
use cadastre_server::{db, routes};

async fn send(router: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let b = Request::builder().method(method).uri(uri);
    let req = match body {
        Some(v) => b.header(header::CONTENT_TYPE, "application/json").body(Body::from(v.to_string())).unwrap(),
        None => b.body(Body::empty()).unwrap(),
    };
    let r = router.clone().oneshot(req).await.unwrap();
    let st = r.status();
    let bytes = to_bytes(r.into_body(), usize::MAX).await.unwrap();
    (st, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

fn poly(pts: &[(f64, f64)]) -> Value {
    let mut ring: Vec<[f64; 2]> = pts.iter().map(|&(x, y)| [x, y]).collect();
    ring.push(ring[0]);
    json!({ "type": "Polygon", "coordinates": [ring] })
}
fn rect(x: f64, y: f64, w: f64, h: f64) -> Value {
    poly(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)])
}

#[tokio::test]
async fn the_land_kept_is_worked_out_from_the_land_sold() {
    let Ok(url) = std::env::var("CADASTRE_TEST_DATABASE_URL") else {
        eprintln!("skipped: CADASTRE_TEST_DATABASE_URL not set");
        return;
    };
    std::env::remove_var("CADASTRE_REGISTRY_URL");
    std::env::remove_var("CADASTRE_AUMENTUM_JOBSERVICE_URL");
    let pool: PgPool = db::connect_and_migrate(&url).await.expect("migrate");
    let config = Config {
        database_url: url, bind_addr: "127.0.0.1:0".into(), auth_mode: AuthMode::Disabled,
        keycloak_issuer: None, keycloak_audience: None, keycloak_jwks_json: None, keycloak_jwks_path: None,
        catalog_folders: Vec::new(), catalog_databases: Vec::new(), registry_sql: None,
    };
    let app = routes::router(AppState { pool: pool.clone(), config, jwks: None::<Arc<_>> });
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() % 1_000_000_000;

    // A job type: Subdivide → Commit Parcel → Generate Title Deed Plan.
    let b = 3_100_000 + (n % 80_000) as i32 * 10;
    for (tid, name) in [(b, "Subdivide"), (b + 1, "Commit Parcel"), (b + 2, "Generate Title Deed Plan")] {
        sqlx::query("INSERT INTO cadastre.wf_task (id, name) VALUES ($1, $2)").bind(tid).bind(name).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO cadastre.wf_job_type (id, name, start_task_id, end_task_id) VALUES ($1, 'Subdivide auto kept (test)', $2, $3)")
        .bind(b).bind(b).bind(b + 2).execute(&pool).await.unwrap();
    for (f, t) in [(b, b + 1), (b + 1, b + 2)] {
        sqlx::query("INSERT INTO cadastre.wf_task_flow (job_type_id, task_id, next_task_id) VALUES ($1, $2, $3)").bind(b).bind(f).bind(t).execute(&pool).await.unwrap();
    }

    // Three 40 x 40 m parcels (1600 m²), far apart.
    let (x0, y0) = (420_000.0 + (n % 4_000) as f64 * 150.0, 9_400_000.0);
    let tag = format!("PLS{}", n % 1_000_000_000);
    let upin = |k: &str| format!("{tag}{k}");
    for (k, dx) in [("A", 0.0), ("B", 100.0), ("C", 200.0)] {
        sqlx::query("INSERT INTO cadastre.parcel (parcel_number, geom, computed_area, status) VALUES ($1, ST_MakeEnvelope($2, $3, $2 + 40, $3 + 40, 32632), 1600, 'posted')")
            .bind(upin(k)).bind(x0 + dx).bind(y0).execute(&pool).await.unwrap();
    }
    let (_, d) = send(&app, "POST", "/api/v1/wf/jobs", Some(json!({ "job_type_id": b, "name": "Job-SUBAUTO" }))).await;
    let id = d["job"]["id"].as_i64().expect("job created");
    let murl = format!("/api/v1/wf/jobs/{id}/mutations");
    send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/editing"), None).await;
    // No job area yet: Subdivide creates it to cover the parcel and its parts.
    let sub = |u: String, sold: Value| json!({ "kind": "separate", "upins": [u], "sold": sold });

    // Refused, nothing recorded: mostly off the parcel; well past its edge; all of it; cut in two.
    let (st, r) = send(&app, "POST", &murl, Some(sub(upin("A"), rect(x0 + 35.0, y0, 20.0, 20.0)))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{r}");
    assert!(r.to_string().contains("mostly outside"), "{r}");
    let (st, r) = send(&app, "POST", &murl, Some(sub(upin("A"), rect(x0 - 3.0, y0, 23.0, 20.0)))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{r}");
    assert!(r.to_string().contains("beyond"), "{r}");
    let (st, r) = send(&app, "POST", &murl, Some(sub(upin("A"), rect(x0, y0, 40.0, 40.0)))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{r}");
    assert!(r.to_string().contains("covers all"), "{r}");
    let (st, r) = send(&app, "POST", &murl, Some(sub(upin("A"), rect(x0, y0 + 15.0, 40.0, 10.0)))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{r}");
    assert!(r.to_string().contains("2 separate pieces"), "{r}");
    let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM cadastre.parcel_lineage WHERE wf_job_instance_id = $1").bind(id as i32).fetch_one(&pool).await.unwrap();
    assert_eq!(pending, 0, "a refusal records nothing");

    // A corner of A sold: kept 1200 m², sold 400 m², meeting exactly, together all of A.
    let (st, r) = send(&app, "POST", &murl, Some(sub(upin("A"), rect(x0, y0, 20.0, 20.0)))).await;
    assert_eq!(st, StatusCode::CREATED, "{r}");
    assert!(r["note"].as_str().unwrap_or("").contains("worked out"), "{r}");
    let drafts: Vec<String> = r["drafts"].as_array().unwrap().iter().map(|d| d.as_str().unwrap().to_string()).collect();
    assert_eq!(drafts.len(), 2);
    let (kept_a, sold_a, overlap, union_a): (f64, f64, f64, f64) = sqlx::query_as(
        "SELECT ST_Area(k.geom), ST_Area(s.geom), ST_Area(ST_Intersection(k.geom, s.geom)), ST_Area(ST_Union(k.geom, s.geom)) \
         FROM cadastre.parcel k, cadastre.parcel s WHERE k.id = $1::uuid AND s.id = $2::uuid")
        .bind(&drafts[0]).bind(&drafts[1]).fetch_one(&pool).await.unwrap();
    assert!((kept_a - 1200.0).abs() < 0.01 && (sold_a - 400.0).abs() < 0.01, "kept {kept_a}, sold {sold_a}");
    assert!(overlap < 1e-6 && (union_a - 1600.0).abs() < 0.01, "overlap {overlap}, union {union_a}");
    let area: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM cadastre.job_area WHERE wf_job_instance_id = $1)").bind(id as i32).fetch_one(&pool).await.unwrap();
    assert!(area, "Subdivide created the job area");
    // The land kept keeps A's UPIN.
    let (st, k) = send(&app, "PUT", &format!("{murl}/{}/keep-upin", r["group"].as_str().unwrap()), Some(json!({ "draft": drafts[0] }))).await;
    assert_eq!(st, StatusCode::OK, "{k}");

    // The sold plot re-surveyed 0.1 m inside B's old edge: the strip is a sliver, left out.
    let (st, r) = send(&app, "POST", &murl, Some(sub(upin("B"), rect(x0 + 100.1, y0 + 10.0, 15.0, 30.0)))).await;
    assert_eq!(st, StatusCode::CREATED, "{r}");
    let note = r["note"].as_str().unwrap_or("");
    assert!(note.contains("slivers"), "{r}");
    let kept_b: f64 = sqlx::query_scalar("SELECT ST_Area(geom) FROM cadastre.parcel WHERE id = $1::uuid").bind(r["drafts"][0].as_str().unwrap()).fetch_one(&pool).await.unwrap();
    assert!((kept_b - (1600.0 - 450.0 - 0.1 * 30.0)).abs() < 0.05, "kept {kept_b}: {note}");

    // Keying both parts still works as before (C, re-surveyed land kept).
    let (st, r) = send(&app, "POST", &murl, Some(json!({ "kind": "separate", "upins": [upin("C")],
        "shapes": [rect(x0 + 200.0, y0 + 20.0, 40.0, 20.0), rect(x0 + 200.0, y0, 40.0, 20.0)] }))).await;
    assert_eq!(st, StatusCode::CREATED, "{r}");
    assert!(r.get("note").is_none(), "{r}");
}
