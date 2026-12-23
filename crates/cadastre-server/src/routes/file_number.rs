//! Change a file number typed wrong at digitising (PL684229 for PL68492, 23 Dec 2026).
//!
//! The file number lives in four places here: the job's name (`Job-PL…`, mirrored in its editing
//! job's title), the job's linkage, the committed parcels' attribute records, and the attribute
//! records of drafts still open. Change File Number renames it in all four, in one transaction, and
//! records every change with the old and new values and the reason. Nothing else moves: no shape,
//! no UPIN, no Registry link, and nothing is written to the Registry.
//!
//! Supervisors only: administrators (the `admin` role, Aumentum's Admins group or `ds_gral_admin`)
//! or holders of the `cadastre_change_file_number` role.
//!
//! Refused when:
//! * the new number is not a file number (`PL` and 3–7 digits) or is the old one;
//! * nothing here carries the old number;
//! * the new number is already a job's or a live parcel's here (a clash, not a typo);
//! * a parcel is linked in the Registry to a file other than the new number (the Registry is right
//!   there: fix it in the Registry first).

use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::audit;
use crate::auth::AuthUser;
use crate::error::{ApiResult, AppError};
use crate::state::AppState;

/// The role that lets a supervisor who is not an administrator change file numbers.
pub const ROLE: &str = "cadastre_change_file_number";

/// A file number as compared: upper case, no spaces.
const NORM: &str = "upper(regexp_replace(coalesce({}, ''), '\\s', '', 'g'))";
fn norm(col: &str) -> String {
    NORM.replace("{}", col)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FileNumberRequest {
    /// The number as it was typed (wrong), e.g. PL684229.
    pub from: String,
    /// The right number, e.g. PL68492.
    pub to: String,
    /// Why (required to change; not needed to preview).
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FileNumberJob {
    pub id: i32,
    pub name: Option<String>,
    /// The name it gets (`Job-<to>`), when its name carries the old number.
    pub new_name: Option<String>,
    pub status: String,
    /// Its linkage holds the old number.
    pub linkage: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FileNumberParcel {
    pub upin: Option<String>,
    /// current | archived
    pub state: String,
    /// Linked in the Registry, and to which file (when the Registry's copy knows it).
    pub linked: bool,
    pub registry_file: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FileNumberPlan {
    pub from: String,
    pub to: String,
    /// Whether the caller may make the change.
    pub allowed: bool,
    pub jobs: Vec<FileNumberJob>,
    pub parcels: Vec<FileNumberParcel>,
    /// Draft parcels (not committed yet) whose attributes carry the old number.
    pub drafts: usize,
    /// Why it cannot be done; empty when it can.
    pub refusals: Vec<String>,
    /// Worth knowing, not stopping.
    pub notes: Vec<String>,
}

/// A file number as stored: upper case, no spaces.
pub fn clean(s: &str) -> String {
    s.split_whitespace().collect::<String>().to_uppercase()
}

/// `PL` followed by 3 to 7 digits: a Registry file number (a UPIN is `PL` + 12 digits).
pub fn is_file_number(s: &str) -> bool {
    s.strip_prefix("PL").is_some_and(|d| (3..=7).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit()))
}

async fn allowed(state: &AppState, user: &AuthUser) -> ApiResult<(bool, String)> {
    let actor = crate::routes::wf::resolve_actor(state, user).await?;
    let ok = actor.admin
        || (!actor.sids.is_empty()
            && sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM cadastre.principal_role WHERE sid = ANY($1) AND role = $2 AND allow)")
                .bind(&actor.sids)
                .bind(ROLE)
                .fetch_one(&state.pool)
                .await?);
    Ok((ok, actor.label))
}

struct Found {
    plan: FileNumberPlan,
    job_ids: Vec<i32>,
    attr_ids: Vec<i32>,
    draft_ids: Vec<Uuid>,
}

async fn plan(conn: &mut sqlx::PgConnection, from: &str, to: &str, allowed: bool) -> ApiResult<Found> {
    let mut refusals = Vec::new();
    let mut notes = Vec::new();
    if from.is_empty() || to.is_empty() {
        return Err(AppError::BadRequest("give the number as typed and the right number".into()));
    }
    if !is_file_number(to) {
        refusals.push(format!("{to} is not a file number: PL and 3 to 7 digits, e.g. PL68492."));
    }
    if from == to {
        refusals.push("The two numbers are the same.".into());
    }

    let job_name = |n: &str| format!("JOB-{n}");
    let jobs = sqlx::query(&format!(
        "SELECT w.id, w.name, s.label AS status, {lk} = $1 AS linkage, {nm} = $2 AS by_name \
         FROM cadastre.wf_job_instance w JOIN cadastre.wf_job_status s ON s.code = w.status \
         LEFT JOIN cadastre.wf_job_linkage l ON l.wf_job_instance_id = w.id \
         WHERE {lk} = $1 OR {nm} = $2 ORDER BY w.id",
        lk = norm("l.property_number"), nm = norm("w.name")))
    .bind(from).bind(job_name(from))
    .fetch_all(&mut *conn).await?;
    let jobs: Vec<FileNumberJob> = jobs.iter().map(|r| FileNumberJob {
        id: r.get("id"),
        name: r.get("name"),
        new_name: r.get::<bool, _>("by_name").then(|| format!("Job-{to}")),
        status: r.get("status"),
        linkage: r.get::<Option<bool>, _>("linkage").unwrap_or(false),
    }).collect();

    let attrs = sqlx::query(&format!(
        "SELECT a.object_id, a.upin, (a.status = '0' OR a.status IS NULL) AS current, \
                (a.linkage_status = 1 OR a.lrs_id IS NOT NULL) AS linked, \
                (SELECT r.refnum FROM cadastre.registry_property r WHERE r.upin = a.upin OR r.su_id = a.lrs_id ORDER BY (r.upin = a.upin) DESC LIMIT 1) AS registry_file \
         FROM cadastre.parcel_attribute a WHERE {pn} = $1 ORDER BY a.upin, a.object_id",
        pn = norm("a.property_number")))
    .bind(from)
    .fetch_all(&mut *conn).await?;
    let mut parcels = Vec::new();
    let mut attr_ids = Vec::new();
    for r in &attrs {
        attr_ids.push(r.get::<i32, _>("object_id"));
        let (upin, current, linked): (Option<String>, bool, bool) = (r.get("upin"), r.get::<Option<bool>, _>("current").unwrap_or(false), r.get::<Option<bool>, _>("linked").unwrap_or(false));
        let registry_file: Option<String> = r.get::<Option<String>, _>("registry_file").map(|f| clean(&f)).filter(|f| !f.is_empty());
        let u = upin.clone().unwrap_or_else(|| "a parcel with no UPIN".into());
        if current && linked {
            match &registry_file {
                Some(f) if f != to => refusals.push(format!("{u} is linked in the Registry to file {f}, not {to}: the Registry holds the link, so fix it there first.")),
                Some(_) => notes.push(format!("{u} is linked in the Registry to {to} already: the Registry agrees.")),
                None => notes.push(format!("{u} is marked linked, but the Registry's copy here does not show its file: check the Registry file {to} after the change.")),
            }
        }
        parcels.push(FileNumberParcel { upin, state: if current { "current" } else { "archived" }.into(), linked, registry_file });
    }

    let draft_ids: Vec<Uuid> = sqlx::query_scalar(&format!(
        "SELECT da.parcel_id FROM cadastre.parcel_draft_attribute da JOIN cadastre.parcel p ON p.id = da.parcel_id \
         WHERE {pn} = $1 AND p.status = 'draft'", pn = norm("da.property_number")))
    .bind(from)
    .fetch_all(&mut *conn).await?;

    if jobs.is_empty() && parcels.is_empty() && draft_ids.is_empty() {
        refusals.push(format!("No job, parcel or draft in this Cadastre carries {from}."));
    }

    if from != to {
        let clash_jobs: Vec<(i32, Option<String>)> = sqlx::query_as(&format!(
            "SELECT w.id, w.name FROM cadastre.wf_job_instance w LEFT JOIN cadastre.wf_job_linkage l ON l.wf_job_instance_id = w.id \
             WHERE {lk} = $1 OR {nm} = $2 ORDER BY w.id", lk = norm("l.property_number"), nm = norm("w.name")))
        .bind(to).bind(job_name(to))
        .fetch_all(&mut *conn).await?;
        for (id, name) in clash_jobs {
            refusals.push(format!("Job #{id} ({}) already carries {to}: two jobs would have one file number. Decide which job is the file's first.", name.unwrap_or_default()));
        }
        let clash_upins: Vec<Option<String>> = sqlx::query_scalar(&format!(
            "SELECT a.upin FROM cadastre.parcel_attribute a WHERE {pn} = $1 AND (a.status = '0' OR a.status IS NULL) ORDER BY 1",
            pn = norm("a.property_number")))
        .bind(to)
        .fetch_all(&mut *conn).await?;
        if !clash_upins.is_empty() {
            let list: Vec<String> = clash_upins.into_iter().map(|u| u.unwrap_or_else(|| "?".into())).collect();
            refusals.push(format!("{to} is already on live parcel {}: the file may be digitised twice. Check it before renaming.", list.join(", ")));
        }
    }

    if !allowed {
        refusals.push("Only a supervisor can change a file number (administrators, or the Change File Number role).".into());
    }
    let job_ids = jobs.iter().map(|j| j.id).collect();
    Ok(Found {
        plan: FileNumberPlan { from: from.into(), to: to.into(), allowed, jobs, parcels, drafts: draft_ids.len(), refusals, notes },
        job_ids,
        attr_ids,
        draft_ids,
    })
}

/// Whether the caller may change file numbers (the editor shows the action only then).
#[utoipa::path(get, path = "/api/v1/file-number/allowed", tag = "parcels", responses((status = 200)))]
pub async fn may_change(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<serde_json::Value>> {
    let (ok, _) = allowed(&state, &user).await?;
    Ok(Json(json!({ "allowed": ok })))
}

/// What Change File Number would do, and whether it can (nothing is changed).
#[utoipa::path(post, path = "/api/v1/file-number/preview", tag = "parcels", request_body = FileNumberRequest,
    responses((status = 200, body = FileNumberPlan), (status = 400, description = "A number is missing")))]
pub async fn preview(State(state): State<AppState>, user: AuthUser, Json(req): Json<FileNumberRequest>) -> ApiResult<Json<FileNumberPlan>> {
    let (ok, _) = allowed(&state, &user).await?;
    let mut conn = state.pool.acquire().await?;
    Ok(Json(plan(&mut conn, &clean(&req.from), &clean(&req.to), ok).await?.plan))
}

/// Change a file number typed wrong: the job's name and linkage, and the committed and draft
/// parcels' attributes, in one transaction. Supervisors only; a reason is required.
#[utoipa::path(post, path = "/api/v1/file-number/change", tag = "parcels", request_body = FileNumberRequest,
    responses((status = 200, body = FileNumberPlan), (status = 400, description = "A number or the reason is missing"),
        (status = 403, description = "Not a supervisor"), (status = 409, description = "Refused: see the message")))]
pub async fn change(State(state): State<AppState>, user: AuthUser, Json(req): Json<FileNumberRequest>) -> ApiResult<Json<FileNumberPlan>> {
    let (ok, actor) = allowed(&state, &user).await?;
    if !ok {
        return Err(AppError::Forbidden(format!("{actor} may not change file numbers: supervisors only (administrators, or the {ROLE} role)")));
    }
    let reason = req.reason.as_deref().map(str::trim).unwrap_or("").to_string();
    if reason.is_empty() {
        return Err(AppError::BadRequest("give the reason for the change".into()));
    }
    let (from, to) = (clean(&req.from), clean(&req.to));
    let mut tx = state.pool.begin().await?;
    // One change at a time for a number: two supervisors cannot rename the same file at once.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('file-number:' || $1))").bind(&from).execute(&mut *tx).await?;
    let found = plan(&mut tx, &from, &to, true).await?;
    if !found.plan.refusals.is_empty() {
        return Err(AppError::Conflict(found.plan.refusals.join(" ")));
    }

    let new_name = format!("Job-{to}");
    let by_name: Vec<i32> = found.plan.jobs.iter().filter(|j| j.new_name.is_some()).map(|j| j.id).collect();
    sqlx::query("UPDATE cadastre.wf_job_instance SET name = $2, updated = now()::timestamp WHERE id = ANY($1)")
        .bind(&by_name).bind(&new_name).execute(&mut *tx).await?;
    sqlx::query(&format!(
        "UPDATE cadastre.job j SET title = $2, updated_at = now() FROM cadastre.wf_job_instance w \
         WHERE w.cadastre_job_id = j.id AND w.id = ANY($1) AND {t} = $3", t = norm("j.title")))
        .bind(&found.job_ids).bind(&new_name).bind(format!("JOB-{from}")).execute(&mut *tx).await?;
    sqlx::query(&format!("UPDATE cadastre.wf_job_linkage SET property_number = $2, updated_at = now() WHERE wf_job_instance_id = ANY($1) AND {} = $3", norm("property_number")))
        .bind(&found.job_ids).bind(&to).bind(&from).execute(&mut *tx).await?;
    sqlx::query("UPDATE cadastre.parcel_attribute SET property_number = $2, last_edit_date = now()::timestamp, updated_at = now() WHERE object_id = ANY($1)")
        .bind(&found.attr_ids).bind(&to).execute(&mut *tx).await?;
    sqlx::query("UPDATE cadastre.parcel_draft_attribute SET property_number = $2, updated_at = now() WHERE parcel_id = ANY($1)")
        .bind(&found.draft_ids).bind(&to).execute(&mut *tx).await?;

    let p = &found.plan;
    let upins: Vec<String> = p.parcels.iter().filter_map(|x| x.upin.clone()).collect();
    let detail = json!({
        "from": from, "to": to, "reason": reason,
        "jobs": p.jobs.iter().map(|j| json!({ "id": j.id, "name": j.name, "new_name": j.new_name, "linkage": j.linkage })).collect::<Vec<_>>(),
        "upins": upins, "attribute_object_ids": found.attr_ids, "drafts": found.draft_ids,
    });
    for j in &p.jobs {
        audit::append(&mut tx, &actor, "file_number_changed", "wf_job_instance", Some(&j.id.to_string()), detail.clone()).await?;
    }
    let mut seen = std::collections::BTreeSet::new();
    for u in upins.iter().filter(|u| seen.insert(u.as_str())) {
        audit::append(&mut tx, &actor, "file_number_changed", "upin", Some(u), detail.clone()).await?;
    }
    if p.jobs.is_empty() && seen.is_empty() {
        audit::append(&mut tx, &actor, "file_number_changed", "file", Some(&to), detail.clone()).await?;
    }
    tx.commit().await?;
    Ok(Json(found.plan))
}
