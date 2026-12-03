//! The digitising unit's failures of 3 Dec 2026: a correction moved to its true place, and sketches
//! past the job area. The job area grows to hold the sketch and the job's drafts (at once when the
//! editor made it, after the officer agrees when it was drawn by hand), and a correction job takes
//! no second parcel: the new shape goes onto the correction's draft and keeps the UPIN.

use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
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
    (st, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// A 20 m square at (x, y) as a GeoJSON polygon (UTM 32N).
fn square(x: f64, y: f64) -> Value {
    json!({ "type": "Polygon", "coordinates": [[[x, y], [x + 20.0, y], [x + 20.0, y + 20.0], [x, y + 20.0], [x, y]]] })
}

#[tokio::test]
async fn a_moved_correction_grows_the_job_area_and_keeps_its_upin() {
    let Ok(url) = std::env::var("CADASTRE_TEST_DATABASE_URL") else {
        eprintln!("skipped: CADASTRE_TEST_DATABASE_URL not set");
        return;
    };
    std::env::remove_var("CADASTRE_REGISTRY_URL");
    std::env::remove_var("CADASTRE_AUMENTUM_JOBSERVICE_URL");
    std::env::remove_var("CADASTRE_GISVIEWER_UPSTREAM");
    let pool = db::connect_and_migrate(&url).await.expect("migrate");
    let config = Config {
        database_url: url.clone(), bind_addr: "127.0.0.1:0".into(), auth_mode: AuthMode::Disabled,
        keycloak_issuer: None, keycloak_audience: None, keycloak_jwks_json: None, keycloak_jwks_path: None,
        catalog_folders: Vec::new(), catalog_databases: Vec::new(), registry_sql: None,
    };
    let app = routes::router(AppState { pool: pool.clone(), config, jwks: None::<Arc<_>> });
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() % 1_000_000;
    // A job type like Aumentum's: Construct Parcel → Commit Parcel → Generate Title Deed Plan.
    let b = 1_100_000 + (n as i32 % 800_000) * 10;
    let (construct, commit_t, plan) = (b, b + 1, b + 2);
    for (tid, name) in [(construct, "Construct Parcel"), (commit_t, "Commit Parcel"), (plan, "Generate Title Deed Plan")] {
        sqlx::query("INSERT INTO cadastre.wf_task (id, name) VALUES ($1, $2)").bind(tid).bind(name).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO cadastre.wf_step (id, name, commands) VALUES ($1, 'Commit Parcel', ARRAY[$2])")
        .bind(b).bind(cadastre_server::routes::wf::COMMIT_TOOL).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO cadastre.wf_task_step (task_id, step_id) VALUES ($1, $2)").bind(commit_t).bind(b).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO cadastre.wf_job_type (id, name, start_task_id, end_task_id) VALUES ($1, 'Correction area (test)', $2, $3)")
        .bind(b).bind(construct).bind(plan).execute(&pool).await.unwrap();
    for (f, t) in [(construct, commit_t), (commit_t, plan)] {
        sqlx::query("INSERT INTO cadastre.wf_task_flow (job_type_id, task_id, next_task_id) VALUES ($1, $2, $3)").bind(b).bind(f).bind(t).execute(&pool).await.unwrap();
    }
    // Far from real data and from the other tests' plots.
    let (x0, y0) = (310_000.0 + (n % 2_500) as f64 * 200.0, 9_200_000.0);
    let file = format!("PLJA{n}");
    let typed = |ring: &Value, tag: &str| -> Value {
        let pts = ring["coordinates"][0].as_array().unwrap();
        json!({"beacons": pts[..4].iter().enumerate().map(|(i, p)| json!({"easting": p[0], "northing": p[1], "number": format!("TJ{n}{tag}{i}")})).collect::<Vec<_>>()})
    };

    // The file digitised and committed at the wrong place (x0).
    let (_, d) = send(&app, "POST", "/api/v1/wf/jobs", Some(json!({"job_type_id": b, "name": format!("Job-{file}")}))).await;
    let id = d["job"]["id"].as_i64().unwrap();
    let (st, e) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/editing"), None).await;
    assert_eq!(st, StatusCode::OK, "{e}");
    let cjob = e["cadastre_job_id"].as_str().unwrap().to_string();
    let wrong = square(x0, y0);
    let (st, c) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/area/cover"), Some(json!({"geometry": wrong}))).await;
    assert_eq!((st, c["changed"].as_bool()), (StatusCode::OK, Some(true)), "no area yet: made from the sketch: {c}");
    let (st, d1) = send(&app, "POST", &format!("/api/v1/jobs/{cjob}/parcels"), Some(json!({"geometry": wrong}))).await;
    assert_eq!(st, StatusCode::CREATED, "{d1}");
    let (st, r) = send(&app, "PUT", &format!("/api/v1/parcels/{}/attributes", d1["id"].as_str().unwrap()), Some(json!({"property_number": file}))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let (st, r) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/advance"), Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let (st, c) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/commit"), Some(typed(&wrong, "a"))).await;
    assert_eq!(st, StatusCode::OK, "{c}");
    let upin = c["parcel_numbers"][0].as_str().unwrap().to_string();

    // Correct: the file's own job reopens at its commit task with a copy under the same UPIN.
    let (st, r) = send(&app, "POST", "/api/v1/wf/correct", Some(json!({"upin": upin, "reason": "plotted 60 m east of its true place"}))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["job_instance_id"].as_i64(), Some(id), "{r}");
    let draft = r["parcel_id"].as_str().unwrap().to_string();
    let cjob: uuid::Uuid = cjob.parse().unwrap();
    // As on .11 (screenshots 1 and 4): the correction job has no area.
    sqlx::query("DELETE FROM cadastre.job_area WHERE wf_job_instance_id = $1").bind(id as i32).execute(&pool).await.unwrap();

    // The true place, 60 m east. With no area yet, the area is made to hold the sketch AND the
    // copied draft at the old place (Aumentum's PUT refused: "1 draft parcel(s) … outside").
    let moved = square(x0 + 60.0, y0);
    let (st, c) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/area/cover"), Some(json!({"geometry": moved}))).await;
    assert_eq!(st, StatusCode::OK, "{c}");
    assert_eq!((c["changed"].as_bool(), c["needs_confirm"].as_bool()), (Some(true), Some(false)), "{c}");
    let holds: bool = sqlx::query_scalar(
        "SELECT ST_CoveredBy(ST_SetSRID(ST_GeomFromGeoJSON($2), 32632), a.geom) AND ST_CoveredBy(p.geom, a.geom) \
         FROM cadastre.job_area a, cadastre.parcel p WHERE a.wf_job_instance_id = $1 AND p.id = $3::uuid")
        .bind(id as i32).bind(moved.to_string()).bind(&draft).fetch_one(&pool).await.unwrap();
    assert!(holds, "the area holds the sketch and the copied draft");
    // Asked again with the sketch inside: nothing changes.
    let (_, c) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/area/cover"), Some(json!({"geometry": moved}))).await;
    assert_eq!(c["changed"].as_bool(), Some(false), "{c}");

    // No second parcel beside the correction: it would get a new UPIN.
    let (st, e) = send(&app, "POST", &format!("/api/v1/jobs/{cjob}/parcels"), Some(json!({"geometry": moved}))).await;
    assert_eq!(st, StatusCode::CONFLICT, "{e}");
    assert!(e["message"].as_str().unwrap().contains(&format!("This job is correcting {upin}")), "{e}");

    // The sketch becomes the correction's shape; the commit keeps the UPIN and moves the plot.
    let (st, e) = send(&app, "PUT", &format!("/api/v1/jobs/{cjob}/parcels/{draft}"), Some(json!({"geometry": moved}))).await;
    assert_eq!(st, StatusCode::OK, "{e}");
    let (st, c) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/commit"), Some(typed(&moved, "b"))).await;
    assert_eq!(st, StatusCode::OK, "{c}");
    assert_eq!(c["parcel_numbers"], json!([upin]), "the same UPIN, no new one");
    let at: (f64, i64) = sqlx::query_as("SELECT ST_XMin(geom), (SELECT count(*) FROM cadastre.parcel WHERE parcel_number = $1 AND status = 'posted') FROM cadastre.parcel WHERE parcel_number = $1 AND status = 'posted'")
        .bind(&upin).fetch_one(&pool).await.unwrap();
    assert_eq!(at, (x0 + 60.0, 1), "one live shape, at the true place");

    // A hand-drawn (not box) area: a sketch past it is not taken in without the officer's word.
    sqlx::query("UPDATE cadastre.wf_job_instance SET status = 2, ended = NULL WHERE id = $1").bind(id as i32).execute(&pool).await.unwrap();
    let pentagon = json!({ "type": "Polygon", "coordinates": [[[x0, y0 - 10.0], [x0 + 100.0, y0 - 10.0], [x0 + 110.0, y0 + 15.0], [x0 + 50.0, y0 + 40.0], [x0 - 10.0, y0 + 15.0], [x0, y0 - 10.0]]] });
    let (st, e) = send(&app, "PUT", &format!("/api/v1/wf/jobs/{id}/area"), Some(json!({"geometry": pentagon}))).await;
    assert_eq!(st, StatusCode::OK, "{e}");
    let far = square(x0 + 150.0, y0);
    let (st, c) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/area/cover"), Some(json!({"geometry": far}))).await;
    assert_eq!(st, StatusCode::OK, "{c}");
    assert_eq!((c["changed"].as_bool(), c["needs_confirm"].as_bool()), (Some(false), Some(true)), "asked first: {c}");
    let same: bool = sqlx::query_scalar("SELECT ST_Equals(geom, ST_SetSRID(ST_GeomFromGeoJSON($2), 32632)) FROM cadastre.job_area WHERE wf_job_instance_id = $1")
        .bind(id as i32).bind(pentagon.to_string()).fetch_one(&pool).await.unwrap();
    assert!(same, "the hand-drawn area is untouched until the officer agrees");
    let (_, c) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/area/cover"), Some(json!({"geometry": far, "confirm": true}))).await;
    assert_eq!(c["changed"].as_bool(), Some(true), "{c}");
    // Now an editor-made box: the next sketch past it grows it at once.
    let farther = square(x0 + 300.0, y0);
    let (_, c) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/area/cover"), Some(json!({"geometry": farther}))).await;
    assert_eq!((c["changed"].as_bool(), c["needs_confirm"].as_bool()), (Some(true), Some(false)), "{c}");
    let (st, e) = send(&app, "POST", &format!("/api/v1/jobs/{cjob}/parcels"), Some(json!({"geometry": farther}))).await;
    assert_eq!(st, StatusCode::CREATED, "no correction open any more: a new parcel is taken: {e}");
}
