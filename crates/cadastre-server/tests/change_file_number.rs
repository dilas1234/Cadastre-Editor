//! Change File Number (PL684229 typed for PL68492, 23 Dec 2026): the job's name and linkage, its
//! editing job's title, and the committed and draft parcels' attributes move to the right number in
//! one go, with the reason in the audit; clashes, a Registry link to another file and a missing
//! reason are refused and change nothing.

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

async fn send(router: &Router, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder().method("POST").uri(uri).header(header::CONTENT_TYPE, "application/json").body(Body::from(body.to_string())).unwrap();
    let r = router.clone().oneshot(req).await.unwrap();
    let st = r.status();
    let bytes = to_bytes(r.into_body(), usize::MAX).await.unwrap();
    (st, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

async fn setup() -> Option<(PgPool, Router, u128)> {
    let Ok(url) = std::env::var("CADASTRE_TEST_DATABASE_URL") else {
        eprintln!("skipped: CADASTRE_TEST_DATABASE_URL not set");
        return None;
    };
    std::env::remove_var("CADASTRE_REGISTRY_URL");
    std::env::remove_var("CADASTRE_AUMENTUM_JOBSERVICE_URL");
    let pool = db::connect_and_migrate(&url).await.expect("migrate");
    let config = Config {
        database_url: url, bind_addr: "127.0.0.1:0".into(), auth_mode: AuthMode::Disabled,
        keycloak_issuer: None, keycloak_audience: None, keycloak_jwks_json: None, keycloak_jwks_path: None,
        catalog_folders: Vec::new(), catalog_databases: Vec::new(), registry_sql: None,
    };
    let app = routes::router(AppState { pool: pool.clone(), config, jwks: None::<Arc<_>> });
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() % 1_000_000_000;
    Some((pool, app, n))
}

/// A job `Job-<file>` with linkage and an editing job, one committed parcel and one draft under it.
/// Returns (job id, editing job id, upin, draft parcel id).
async fn file_job(pool: &PgPool, n: u128, file: &str, tag: i32) -> (i32, uuid::Uuid, String, uuid::Uuid) {
    let jt = 2_500_000 + (n % 400_000) as i32 * 2 + tag;
    sqlx::query("INSERT INTO cadastre.wf_job_type (id, name) VALUES ($1, 'Change file number (test)') ON CONFLICT DO NOTHING").bind(jt).execute(pool).await.unwrap();
    let job: i32 = sqlx::query_scalar("INSERT INTO cadastre.wf_job_instance (job_type_id, status, name, created) VALUES ($1, 2, $2, now()) RETURNING id")
        .bind(jt).bind(format!("Job-{file}")).fetch_one(pool).await.unwrap();
    let editing: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO cadastre.job (reference, job_type, title, created_by, updated_by, current_stage_id, status) \
         SELECT 'WF-' || $1::text, 'aumentum:test', $2, 'test', 'test', s.id, s.code FROM cadastre.workflow_stage s WHERE s.is_initial RETURNING id")
        .bind(job.to_string()).bind(format!("Job-{file}")).fetch_one(pool).await.unwrap();
    sqlx::query("UPDATE cadastre.wf_job_instance SET cadastre_job_id = $2 WHERE id = $1").bind(job).bind(editing).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO cadastre.wf_job_linkage (wf_job_instance_id, property_number, linkage_status) VALUES ($1, $2, 0)").bind(job).bind(file).execute(pool).await.unwrap();

    let upin = format!("PL{:012}", 900_000_000_000u64 + (n as u64 % 50_000_000) * 2 + tag as u64);
    let x = 330_000.0 + (n % 5_000) as f64 * 60.0 + tag as f64 * 30.0;
    sqlx::query("INSERT INTO cadastre.parcel (parcel_number, geom, status, job_id) VALUES ($1, ST_SetSRID(ST_MakeEnvelope($2, 9300000, $2 + 20, 9300020), 32632), 'posted', $3)")
        .bind(&upin).bind(x).bind(editing).execute(pool).await.unwrap();
    let oid = 850_000_000 + (n % 50_000_000) as i32 * 2 + tag;
    sqlx::query("INSERT INTO cadastre.parcel_attribute (object_id, upin, property_number, status, linkage_status, creation_date) VALUES ($1, $2, $3, '0', 0, now())")
        .bind(oid).bind(&upin).bind(file).execute(pool).await.unwrap();
    let draft: uuid::Uuid = sqlx::query_scalar("INSERT INTO cadastre.parcel (geom, status, job_id) VALUES (ST_SetSRID(ST_MakeEnvelope($1, 9300100, $1 + 10, 9300110), 32632), 'draft', $2) RETURNING id")
        .bind(x).bind(editing).fetch_one(pool).await.unwrap();
    sqlx::query("INSERT INTO cadastre.parcel_draft_attribute (parcel_id, property_number) VALUES ($1, $2)").bind(draft).bind(file).execute(pool).await.unwrap();
    (job, editing, upin, draft)
}

fn numbers(n: u128, k: u128) -> (String, String) {
    // The typed number has 8 digits (never a real file); the right one 7.
    (format!("PL{:08}", 10_000_000 + (n * 7 + k) % 89_999_999), format!("PL{:07}", 1_000_000 + (n * 3 + k) % 8_999_999))
}

#[tokio::test]
async fn a_mistyped_file_number_is_changed_everywhere_it_is_stored() {
    let Some((pool, app, n)) = setup().await else { return };
    let (from, to) = numbers(n, 1);
    let (job, editing, upin, draft) = file_job(&pool, n, &from, 0).await;

    // Preview: what would change, nothing changed yet.
    let (st, p) = send(&app, "/api/v1/file-number/preview", json!({ "from": from.to_lowercase(), "to": format!(" {to} ") })).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["refusals"], json!([]), "{p}");
    assert_eq!(p["allowed"], true);
    assert_eq!(p["jobs"][0]["id"], job);
    assert_eq!(p["jobs"][0]["new_name"], format!("Job-{to}"));
    assert_eq!(p["parcels"][0]["upin"], upin.as_str());
    assert_eq!(p["drafts"], 1);
    let still: String = sqlx::query_scalar("SELECT name FROM cadastre.wf_job_instance WHERE id = $1").bind(job).fetch_one(&pool).await.unwrap();
    assert_eq!(still, format!("Job-{from}"));

    // No reason: refused.
    let (st, _) = send(&app, "/api/v1/file-number/change", json!({ "from": from, "to": to })).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let (st, r) = send(&app, "/api/v1/file-number/change", json!({ "from": from, "to": to, "reason": "typed PL684229 for PL68492 at digitising" })).await;
    assert_eq!(st, StatusCode::OK, "{r}");

    let name: String = sqlx::query_scalar("SELECT name FROM cadastre.wf_job_instance WHERE id = $1").bind(job).fetch_one(&pool).await.unwrap();
    assert_eq!(name, format!("Job-{to}"));
    let title: String = sqlx::query_scalar("SELECT title FROM cadastre.job WHERE id = $1").bind(editing).fetch_one(&pool).await.unwrap();
    assert_eq!(title, format!("Job-{to}"));
    let link: String = sqlx::query_scalar("SELECT property_number FROM cadastre.wf_job_linkage WHERE wf_job_instance_id = $1").bind(job).fetch_one(&pool).await.unwrap();
    assert_eq!(link, to);
    let attr: String = sqlx::query_scalar("SELECT property_number FROM cadastre.parcel_attribute WHERE upin = $1").bind(&upin).fetch_one(&pool).await.unwrap();
    assert_eq!(attr, to);
    let d: String = sqlx::query_scalar("SELECT property_number FROM cadastre.parcel_draft_attribute WHERE parcel_id = $1").bind(draft).fetch_one(&pool).await.unwrap();
    assert_eq!(d, to);
    // UPIN and shape untouched.
    let posted: i64 = sqlx::query_scalar("SELECT count(*) FROM cadastre.parcel WHERE parcel_number = $1 AND status = 'posted'").bind(&upin).fetch_one(&pool).await.unwrap();
    assert_eq!(posted, 1);

    // The audit holds it, for the job and for the UPIN (the History window reads both).
    let audited: Vec<(String, String)> = sqlx::query_as("SELECT entity, payload->>'reason' FROM cadastre.audit_log WHERE action = 'file_number_changed' AND payload->>'from' = $1 ORDER BY entity")
        .bind(&from).fetch_all(&pool).await.unwrap();
    assert_eq!(audited.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), vec!["upin", "wf_job_instance"]);
    assert!(audited.iter().all(|a| a.1.contains("typed PL684229")));

    // Done once: the old number is no longer anywhere.
    let (st, again) = send(&app, "/api/v1/file-number/change", json!({ "from": from, "to": to, "reason": "again" })).await;
    assert_eq!(st, StatusCode::CONFLICT, "{again}");
}

#[tokio::test]
async fn a_new_number_already_used_by_another_job_is_refused_and_nothing_changes() {
    let Some((pool, app, n)) = setup().await else { return };
    let (from, to) = numbers(n, 2);
    let (job, _, upin, _) = file_job(&pool, n, &from, 0).await;
    let (other, _, _, _) = file_job(&pool, n, &to, 1).await;

    let (_, p) = send(&app, "/api/v1/file-number/preview", json!({ "from": from, "to": to })).await;
    let text = p["refusals"].to_string();
    assert!(text.contains(&format!("Job #{other}")), "{p}");
    assert!(text.contains("already on live parcel"), "{p}");

    let (st, r) = send(&app, "/api/v1/file-number/change", json!({ "from": from, "to": to, "reason": "test" })).await;
    assert_eq!(st, StatusCode::CONFLICT, "{r}");
    let name: String = sqlx::query_scalar("SELECT name FROM cadastre.wf_job_instance WHERE id = $1").bind(job).fetch_one(&pool).await.unwrap();
    assert_eq!(name, format!("Job-{from}"));
    let attr: String = sqlx::query_scalar("SELECT property_number FROM cadastre.parcel_attribute WHERE upin = $1").bind(&upin).fetch_one(&pool).await.unwrap();
    assert_eq!(attr, from);
}

#[tokio::test]
async fn a_parcel_linked_in_the_registry_to_another_file_is_refused() {
    let Some((pool, app, n)) = setup().await else { return };
    let (from, to) = numbers(n, 3);
    let (_, _, upin, _) = file_job(&pool, n, &from, 0).await;
    let su = format!("PLTTEST{n}");
    sqlx::query("UPDATE cadastre.parcel_attribute SET lrs_id = $2, linkage_status = 1 WHERE upin = $1").bind(&upin).bind(&su).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO cadastre.registry_property (su_id, upin, refnum) VALUES ($1, $2, 'PL11111')").bind(&su).bind(&upin).execute(&pool).await.unwrap();

    let (st, r) = send(&app, "/api/v1/file-number/change", json!({ "from": from, "to": to, "reason": "test" })).await;
    assert_eq!(st, StatusCode::CONFLICT, "{r}");
    assert!(r.to_string().contains("linked in the Registry to file PL11111"), "{r}");

    // Linked to the right file: the Registry agrees, so it goes through.
    sqlx::query("UPDATE cadastre.registry_property SET refnum = $2 WHERE su_id = $1").bind(&su).bind(&to).execute(&pool).await.unwrap();
    let (st, r) = send(&app, "/api/v1/file-number/change", json!({ "from": from, "to": to, "reason": "test" })).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert!(r["notes"].to_string().contains("the Registry agrees"), "{r}");
    sqlx::query("DELETE FROM cadastre.registry_property WHERE su_id = $1").bind(&su).execute(&pool).await.unwrap();
}

#[tokio::test]
async fn numbers_that_are_not_file_numbers_are_refused() {
    let Some((_, app, n)) = setup().await else { return };
    let (from, _) = numbers(n, 4);
    for bad in ["PL000000012345", "68492", "PLX68492"] {
        let (_, p) = send(&app, "/api/v1/file-number/preview", json!({ "from": from, "to": bad })).await;
        assert!(p["refusals"].to_string().contains("is not a file number"), "{bad}: {p}");
    }
    let (_, p) = send(&app, "/api/v1/file-number/preview", json!({ "from": from, "to": "PL68492" })).await;
    assert!(p["refusals"].to_string().contains("No job, parcel or draft"), "{p}");
}
