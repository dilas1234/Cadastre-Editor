//! Pull back (PL36233, 10 Dec 2026): the Registry holds a file's archived UPIN while the same plot
//! is live here under another UPIN. Correct brings the archived UPIN back, the system check lets
//! the live duplicate through (it is retired, not overlapped), and the commit archives the
//! duplicate with its reason and moves the Registry link fields to the UPIN the Registry holds.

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
async fn the_registrys_archived_upin_is_pulled_back_and_its_live_duplicate_retired() {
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

    // A job type like Deed Plan Creationv2's tail: Search → Commit Parcel → Generate Title Deed Plan.
    let b = 1_900_000 + (n as i32 % 90_000) * 10;
    let (search, commit_t, plan) = (b, b + 1, b + 2);
    for (tid, name) in [(search, "Search Cadastre for Parcels"), (commit_t, "Commit Parcel"), (plan, "Generate Title Deed Plan")] {
        sqlx::query("INSERT INTO cadastre.wf_task (id, name) VALUES ($1, $2)").bind(tid).bind(name).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO cadastre.wf_step (id, name, commands) VALUES ($1, 'Commit Parcel', ARRAY[$2])")
        .bind(b).bind(cadastre_server::routes::wf::COMMIT_TOOL).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO cadastre.wf_task_step (task_id, step_id) VALUES ($1, $2)").bind(commit_t).bind(b).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO cadastre.wf_job_type (id, name, start_task_id, end_task_id) VALUES ($1, 'Pull back (test)', $2, $3)")
        .bind(b).bind(search).bind(plan).execute(&pool).await.unwrap();
    for (f, t) in [(search, commit_t), (commit_t, plan)] {
        sqlx::query("INSERT INTO cadastre.wf_task_flow (job_type_id, task_id, next_task_id) VALUES ($1, $2, $3)").bind(b).bind(f).bind(t).execute(&pool).await.unwrap();
    }

    let (x0, y0) = (320_000.0 + (n % 2_500) as f64 * 200.0, 9_250_000.0);
    let mut oid = 800_000_000 + (n as i32 % 1_000_000) * 10;
    let parcel = |upin: String, file: String, x: f64, status: &'static str, lrs: Option<String>, oid: i32| {
        let pool = pool.clone();
        async move {
            sqlx::query("INSERT INTO cadastre.parcel (parcel_number, geom, status) VALUES ($1, ST_SetSRID(ST_MakeEnvelope($2, $3, $2 + 20, $3 + 20), 32632), $4)")
                .bind(&upin).bind(x).bind(y0).bind(status).execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO cadastre.parcel_attribute (object_id, upin, property_number, status, lrs_id, linkage_status, linkage_date, creation_date) \
                         VALUES ($1, $2, $3, '0', $4, CASE WHEN $4 IS NULL THEN 0 ELSE 1 END, CASE WHEN $4 IS NULL THEN NULL ELSE '20171114' END, now())")
                .bind(oid).bind(&upin).bind(&file).bind(lrs).execute(&pool).await.unwrap();
        }
    };
    let why = |upin: String| {
        let app = app.clone();
        async move {
            let (_, d) = send(&app, "GET", &format!("/api/v1/parcels/points?upin={upin}"), None).await;
            (d["can_correct"].as_bool().unwrap_or(false), d["why_not"].as_str().unwrap_or("").to_string())
        }
    };

    // 1. Not held by the Registry: the archived UPIN stays retired (as before).
    let (old, live, file) = (format!("PLTPA{n:06}"), format!("PLTPB{n:06}"), format!("PLPB{n}"));
    oid += 1; parcel(old.clone(), file.clone(), x0, "archived", None, oid).await;
    oid += 1; parcel(live.clone(), file.clone(), x0 + 0.5, "posted", Some(format!("SUPB{n}")), oid).await;
    let (ok, w) = why(old.clone()).await;
    assert!(!ok && w.contains(&live), "no Registry hold: refused, the live one named: {w}");

    // 2. The Registry holds the archived one (PL36233): it can be pulled back.
    let su = format!("SUPA{n}");
    sqlx::query("INSERT INTO cadastre.registry_property (su_id, upin, refnum) VALUES ($1, $2, $3)").bind(&su).bind(&old).bind(&file).execute(&pool).await.unwrap();
    assert_eq!(why(old.clone()).await, (true, String::new()), "the Registry's archived UPIN can come back");

    // The file's job, as WF-16571: the live duplicate already opened for a correction (untouched).
    let (st, d) = send(&app, "POST", "/api/v1/wf/jobs", Some(json!({"job_type_id": b, "name": format!("Job-{file}")}))).await;
    assert!(st.is_success(), "{d}");
    let id = d["job"]["id"].as_i64().unwrap();
    let (st, r) = send(&app, "POST", "/api/v1/wf/correct", Some(json!({"upin": live, "reason": "corner fix"}))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["job_instance_id"].as_i64(), Some(id));

    // Pull back: the untouched copy of the duplicate goes, the archived UPIN comes back as a draft.
    let (st, r) = send(&app, "POST", "/api/v1/wf/correct", Some(json!({"upin": old, "reason": "the Registry holds this UPIN"}))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!((r["job_instance_id"].as_i64(), r["reinstated"].as_bool()), (Some(id), Some(true)), "{r}");
    assert_eq!(r["retires"], json!([live]), "{r}");
    let drafts: Vec<String> = sqlx::query_scalar("SELECT p.parcel_number FROM cadastre.parcel p JOIN cadastre.wf_job_instance w ON w.cadastre_job_id = p.job_id \
                                                  WHERE w.id = $1 AND p.status = 'draft' ORDER BY 1")
        .bind(id as i32).fetch_all(&pool).await.unwrap();
    assert_eq!(drafts, vec![old.clone()], "only the pulled-back draft is left");

    // The system check: the live duplicate is no overlap, no taken plot, no title; it is named.
    let (st, c) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/precheck"), Some(json!({"vertices": []}))).await;
    assert_eq!(st, StatusCode::OK, "{c}");
    assert_eq!(c["ok"].as_bool(), Some(true), "{c}");
    let items = c["items"].as_array().unwrap();
    let pb = items.iter().find(|i| i["check"] == "pull_back").expect("a pull-back item");
    assert_eq!(pb["result"], "warn");
    assert!(pb["detail"].as_str().unwrap().contains(&live), "{pb}");

    // Commit: the archived UPIN is live again, the duplicate archived, the link fields moved.
    let corners: Vec<Value> = [[x0, y0], [x0 + 20.0, y0], [x0 + 20.0, y0 + 20.0], [x0, y0 + 20.0]].iter().enumerate()
        .map(|(i, p)| json!({"easting": p[0], "northing": p[1], "number": format!("TP{n}{i}")})).collect();
    let beacons = json!({ "beacons": corners });
    let (st, c) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/commit"), Some(beacons)).await;
    assert_eq!(st, StatusCode::OK, "{c}");
    assert_eq!(c["parcel_numbers"], json!([old]), "{c}");
    assert!(c["retired"].as_array().unwrap().iter().any(|u| u == &json!(live)), "{c}");
    let st_of = |u: String| {
        let pool = pool.clone();
        async move { sqlx::query_scalar::<_, String>("SELECT string_agg(status, ',' ORDER BY status) FROM cadastre.parcel WHERE parcel_number = $1").bind(u).fetch_one(&pool).await.unwrap() }
    };
    assert_eq!(st_of(old.clone()).await, "archived,posted", "the old archived shape stays as history, the pulled-back one is live");
    assert_eq!(st_of(live.clone()).await, "archived", "the duplicate is retired");
    let kept: (Option<String>, Option<i16>, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT lrs_id, linkage_status, linkage_date, archive_reason FROM cadastre.parcel_attribute WHERE upin = $1").bind(&old).fetch_one(&pool).await.unwrap();
    assert_eq!(kept, (Some(su.clone()), Some(1), Some("20171114".into()), None), "the kept UPIN carries the Registry link");
    let dup: (Option<i16>, Option<String>) = sqlx::query_as("SELECT linkage_status, archive_reason FROM cadastre.parcel_attribute WHERE upin = $1")
        .bind(&live).fetch_one(&pool).await.unwrap();
    assert_eq!(dup.0, Some(0), "the duplicate is unlinked");
    assert!(dup.1.unwrap_or_default().contains(&format!("Duplicate of {old}")));
    let lineage: i64 = sqlx::query_scalar("SELECT count(*) FROM cadastre.parcel_lineage WHERE upin = $1 AND status = 0 AND wf_job_instance_id = $2")
        .bind(&live).bind(id as i32).fetch_one(&pool).await.unwrap();
    assert_eq!(lineage, 1, "the retirement is in the lineage");
}
