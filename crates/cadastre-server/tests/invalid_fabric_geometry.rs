//! 10 Dec 2026: a committed parcel whose stored shape crosses itself made every system check near
//! it fail with "database error" (GEOS TopologyException in ST_Intersection). The check now repairs
//! an invalid stored shape for the test and reports the overlap.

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

#[tokio::test]
async fn a_self_crossing_parcel_does_not_break_the_system_check() {
    let Ok(url) = std::env::var("CADASTRE_TEST_DATABASE_URL") else {
        eprintln!("skipped: CADASTRE_TEST_DATABASE_URL not set");
        return;
    };
    std::env::remove_var("CADASTRE_REGISTRY_URL");
    std::env::remove_var("CADASTRE_AUMENTUM_JOBSERVICE_URL");
    let pool = db::connect_and_migrate(&url).await.expect("migrate");
    let config = Config {
        database_url: url.clone(), bind_addr: "127.0.0.1:0".into(), auth_mode: AuthMode::Disabled,
        keycloak_issuer: None, keycloak_audience: None, keycloak_jwks_json: None, keycloak_jwks_path: None,
        catalog_folders: Vec::new(), catalog_databases: Vec::new(), registry_sql: None,
    };
    let app = routes::router(AppState { pool: pool.clone(), config, jwks: None::<Arc<_>> });
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() % 1_000_000;
    let (x, y) = (330_000.0 + (n % 2_500) as f64 * 200.0, 9_150_000.0);
    let upin = format!("PLTBT{n:06}");
    // A bow-tie: the ring crosses itself at the middle.
    sqlx::query(&format!("INSERT INTO cadastre.parcel (parcel_number, geom, status) VALUES ($1, ST_SetSRID(ST_GeomFromText( \
        'POLYGON(({x} {y}, {} {}, {} {y}, {x} {}, {x} {y}))'), 32632), 'posted')", x + 20.0, y + 20.0, x + 20.0, y + 20.0))
        .bind(&upin).execute(&pool).await.unwrap();

    // A sketch over its right half (check-only mode, as the verification unit and the panel use it).
    let sketch = json!({"vertices": [[x + 5.0, y - 5.0], [x + 30.0, y - 5.0], [x + 30.0, y + 30.0], [x + 5.0, y + 30.0]]});
    let (st, r) = send(&app, "POST", "/api/v1/verification/check", Some(sketch)).await;
    assert_eq!(st, StatusCode::OK, "no database error: {r}");
    let overlap = r["items"].as_array().unwrap().iter().find(|i| i["check"] == "fabric_overlap").unwrap();
    assert_eq!(overlap["result"], "fail", "{overlap}");
    assert!(overlap["detail"].as_str().unwrap().contains(&upin), "the invalid parcel is still found: {overlap}");
    assert!(r["items"].as_array().unwrap().iter().all(|i| i["check"] != "shape"), "a valid sketch passes the shape check: {r}");

    // A sketch that crosses itself is refused (it used to pass and be committed as it was).
    let (bx, by) = (x + 100.0, y);
    let bow = json!({"vertices": [[bx, by], [bx + 20.0, by + 20.0], [bx + 20.0, by], [bx, by + 20.0]]});
    let (st, r) = send(&app, "POST", "/api/v1/verification/check", Some(bow)).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["ok"], false, "{r}");
    let shape = r["items"].as_array().unwrap().iter().find(|i| i["check"] == "shape").expect("a shape item");
    assert_eq!(shape["result"], "fail");
    let d = shape["detail"].as_str().unwrap();
    assert!(d.contains("crosses itself") && d.contains(&format!("E {:.3}", bx + 10.0)), "where it crosses: {d}");
}
