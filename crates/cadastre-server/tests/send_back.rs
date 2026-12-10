//! Send-back between units, S1: the title deed plan unit sends a completed job back to the
//! digitiser who plotted it; it comes back along the workflow and the send-back is fixed. Also:
//! one open send-back per job, withdraw, the escalation on the third, and the refusals.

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
async fn a_completed_job_goes_back_to_the_digitiser_and_returns_to_the_plan_unit() {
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

    // Deed Plan Creationv2's graph: Search → Plot | Plan; Plot → Review → Commit | Plot; Commit → Plan.
    let b = 2_100_000 + (n as i32 % 90_000) * 10;
    let (search, plot, review, commit_t, plan) = (b, b + 1, b + 2, b + 3, b + 4);
    for (tid, name, unit) in [(search, "Search Cadastre for Parcels", "Title Deed Plan"), (plot, "Plot Parcel", "Digitising"),
                              (review, "Review Plotted Parcel", "Digitising"), (commit_t, "Commit Parcel", "Digitising"),
                              (plan, "Generate Title Deed Plan", "Title Deed Plan")] {
        sqlx::query("INSERT INTO cadastre.wf_task (id, name) VALUES ($1, $2)").bind(tid).bind(name).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO cadastre.wf_task_unit (task_id, unit) VALUES ($1, $2)").bind(tid).bind(unit).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO cadastre.wf_job_type (id, name, start_task_id, end_task_id) VALUES ($1, 'Send-back (test)', $2, $3)")
        .bind(b).bind(search).bind(plan).execute(&pool).await.unwrap();
    for (f, t) in [(search, plot), (search, plan), (plot, review), (review, commit_t), (review, plot), (commit_t, plan)] {
        sqlx::query("INSERT INTO cadastre.wf_task_flow (job_type_id, task_id, next_task_id) VALUES ($1, $2, $3)").bind(b).bind(f).bind(t).execute(&pool).await.unwrap();
    }
    // The digitiser who plots it.
    let digitiser = 900_000_000 + (n as i32 % 1_000_000);
    sqlx::query("INSERT INTO cadastre.principal (sid, code, name, is_user) VALUES ($1, $2, 'Test Digitiser', true)")
        .bind(digitiser).bind(format!("digi{n}")).execute(&pool).await.unwrap();

    let advance = |id: i64, body: Value| {
        let app = app.clone();
        async move {
            let (st, d) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/advance"), Some(body)).await;
            assert_eq!(st, StatusCode::OK, "{d}");
            d
        }
    };
    let job_state = |id: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_as::<_, (i16, Option<i32>, Option<i32>)>("SELECT status, current_task_id, assigned_sid FROM cadastre.wf_job_instance WHERE id = $1")
                .bind(id as i32).fetch_one(&pool).await.unwrap()
        }
    };

    // The job goes the whole way and is completed at the plan.
    let (st, d) = send(&app, "POST", "/api/v1/wf/jobs", Some(json!({"job_type_id": b, "name": format!("Job-PLSB{n}")}))).await;
    assert!(st.is_success(), "{d}");
    let id = d["job"]["id"].as_i64().unwrap();
    advance(id, json!({"to_task_id": plot, "assign_sid": digitiser})).await;
    advance(id, json!({})).await;
    advance(id, json!({"to_task_id": commit_t})).await;
    advance(id, json!({})).await;
    advance(id, json!({})).await;
    assert_eq!(job_state(id).await.0, 3, "completed at the plan");

    // Targets: the tasks it went through, oldest first; Plot goes to the digitiser who did it.
    let (st, t) = send(&app, "GET", &format!("/api/v1/wf/jobs/{id}/return-targets"), None).await;
    assert_eq!(st, StatusCode::OK, "{t}");
    let ids: Vec<i64> = t["targets"].as_array().unwrap().iter().map(|x| x["task_id"].as_i64().unwrap()).collect();
    assert_eq!(ids, vec![search as i64, plot as i64, review as i64, commit_t as i64], "{t}");
    assert_eq!(t["targets"][1]["assignee_sid"].as_i64(), Some(digitiser as i64), "{t}");
    assert_eq!(t["targets"][1]["unit"], "Digitising");
    assert_eq!(t["check_reasons"]["title"], "registry_link");

    // Refusals: no note, unknown reason, a Registry hold (S3).
    let sb = |body: Value| {
        let app = app.clone();
        async move { send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/send-back"), Some(body)).await }
    };
    assert_eq!(sb(json!({"reason": "shape_wrong", "note": "  "})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(sb(json!({"reason": "nonsense", "note": "x"})).await.0, StatusCode::BAD_REQUEST);
    let (st, e) = sb(json!({"reason": "registry_link", "note": "Registry holds the archived UPIN"})).await;
    assert_eq!(st, StatusCode::CONFLICT, "{e}");
    assert!(e["message"].as_str().unwrap().contains("Registry"), "{e}");

    // 1. Sent back for a wrong shape: to the reason's unit (Digitising: its first task, Plot), to
    //    the digitiser; the completed job is reopened.
    let (st, r) = sb(json!({"reason": "shape_wrong", "note": "north-east corner 4 m off the beacon", "upins": ["pl000000005846"], "spot": [482479.5, 1092640.4]})).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["escalated"], false);
    assert_eq!((r["send_back"]["to_task_id"].as_i64(), r["send_back"]["to_sid"].as_i64()), (Some(plot as i64), Some(digitiser as i64)), "{r}");
    assert_eq!(r["send_back"]["upins"], json!(["PL000000005846"]));
    assert_eq!(job_state(id).await, (2, Some(plot), Some(digitiser)), "reopened at Plot, with the digitiser");
    let first = r["send_back"]["id"].as_i64().unwrap();

    // One open send-back per job.
    let (st, e) = sb(json!({"reason": "attributes_missing", "note": "plot number"})).await;
    assert_eq!(st, StatusCode::CONFLICT, "{e}");

    // Withdrawn before the digitiser did anything: the job is completed at the plan again.
    let (st, w) = send(&app, "POST", &format!("/api/v1/wf/returns/{first}/withdraw"), Some(json!({"note": "my mistake"}))).await;
    assert_eq!(st, StatusCode::OK, "{w}");
    assert_eq!(w["send_back"]["status"], "withdrawn");
    assert_eq!(job_state(id).await.0, 3);
    assert_eq!(job_state(id).await.1, Some(plan));

    // 2. Sent back again, explicitly to Plot; fixed when the job is back at the plan.
    let (st, r) = sb(json!({"to_task_id": plot, "reason": "shape_wrong", "note": "corner off"})).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let second = r["send_back"]["id"].as_i64().unwrap();
    // Once the digitiser has acted, the sender can no longer withdraw it.
    advance(id, json!({"comment": "corner snapped to PH9813"})).await;
    let (st, _) = send(&app, "POST", &format!("/api/v1/wf/returns/{second}/withdraw"), Some(json!({}))).await;
    assert_eq!(st, StatusCode::CONFLICT);
    advance(id, json!({"to_task_id": commit_t})).await;
    advance(id, json!({"comment": "re-committed"})).await;
    let (_, list) = send(&app, "GET", &format!("/api/v1/wf/returns?job_instance_id={id}"), None).await;
    let fixed = list.as_array().unwrap().iter().find(|x| x["id"].as_i64() == Some(second)).unwrap();
    assert_eq!(fixed["status"], "fixed", "{fixed}");
    assert_eq!(fixed["resolution"], "re-committed");
    assert_eq!(job_state(id).await.1, Some(plan), "back with the plan unit");

    // 3. The same reason again: sent (2nd counted); 4. the next escalates instead.
    let (st, r) = sb(json!({"reason": "shape_wrong", "note": "still off"})).await;
    assert_eq!((st, r["escalated"].as_bool()), (StatusCode::OK, Some(false)), "{r}");
    advance(id, json!({})).await;
    advance(id, json!({"to_task_id": commit_t})).await;
    advance(id, json!({})).await;
    let (st, r) = sb(json!({"reason": "shape_wrong", "note": "off again"})).await;
    assert_eq!((st, r["escalated"].as_bool()), (StatusCode::OK, Some(true)), "{r}");
    assert_eq!(r["send_back"]["status"], "escalated");
    assert_eq!(job_state(id).await.0, 8, "on hold for a supervisor");
    assert_eq!(job_state(id).await.1, Some(plan), "not sent");
    // The supervisor resumes it: the count starts again.
    let (st, d) = send(&app, "POST", &format!("/api/v1/wf/jobs/{id}/hold"), Some(json!({"hold": false, "comment": "spoke to both units"}))).await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(job_state(id).await.0, 2);
    let (st, r) = sb(json!({"reason": "shape_wrong", "note": "agreed fix"})).await;
    assert_eq!((st, r["escalated"].as_bool()), (StatusCode::OK, Some(false)), "{r}");

    let audit: Vec<String> = sqlx::query_scalar("SELECT action FROM cadastre.audit_log WHERE entity = 'wf_job_instance' AND entity_id = $1 ORDER BY id")
        .bind(id.to_string()).fetch_all(&pool).await.unwrap();
    for a in ["wf_sent_back", "wf_return_withdrawn", "wf_return_fixed", "wf_send_back_escalated"] {
        assert!(audit.iter().any(|x| x == a), "{a} in the audit log: {audit:?}");
    }
}
