//! Send-back between units, S1 (docs/send-back-between-units.md).
//!
//! A unit that finds an earlier unit's work wrong sends the job back to that unit's task, with a
//! reason and a note. The task goes to the person who last did it (if they may still do it), else
//! to the task's default assignee. The receiving unit works the job forward along the normal
//! workflow, so the steps in between run again, and the send-back is **fixed** when the job is
//! back at the task that sent it (or completes). A completed job (the title deed plan is made on
//! one) is reopened. One send-back is open per job; the sender may withdraw it until the receiver
//! has done anything on the job; the [`wfengine::SEND_BACK_LIMIT`]th send-back to the same task for
//! the same reason puts the job on hold for a supervisor instead (resumed with Hold → resume).
//!
//! Holds for the Registry desk (reasons marked `is_hold`) are S3: refused here with that reason.

use axum::extract::{Path, Query, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;
use utoipa::{IntoParams, ToSchema};

use crate::audit;
use crate::auth::AuthUser;
use crate::error::{ApiResult, AppError};
use crate::routes::wf::{self, resolve_actor, WfJobDetailDto};
use crate::state::AppState;
use crate::wfengine::{self, ReturnError};

#[derive(Debug, Serialize, ToSchema)]
pub struct ReturnTargetDto {
    pub task_id: i32,
    pub task_name: String,
    /// The unit that does the task (`wf_task_unit`), if known.
    pub unit: Option<String>,
    /// Who the task would go to: the person who last did it, else the task's default assignee.
    pub assignee_sid: Option<i32>,
    pub assignee_name: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReturnReasonDto {
    pub code: String,
    pub label: String,
    pub default_unit: Option<String>,
    /// A problem only the Registry can fix: a hold (not yet available, S3).
    pub is_hold: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReturnDto {
    pub id: i64,
    pub job_instance_id: i32,
    pub job_name: Option<String>,
    pub from_task_id: i32,
    pub from_task_name: Option<String>,
    pub from_unit: Option<String>,
    pub from_label: String,
    pub to_task_id: Option<i32>,
    pub to_task_name: Option<String>,
    pub to_unit: Option<String>,
    pub to_sid: Option<i32>,
    pub to_name: Option<String>,
    pub reason: String,
    pub reason_label: String,
    pub note: String,
    pub upins: Vec<String>,
    /// open | fixed | withdrawn | escalated | resumed
    pub status: String,
    pub created_at: String,
    pub resolved_at: Option<String>,
    pub resolved_by: Option<String>,
    pub resolution: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReturnTargetsDto {
    pub job_instance_id: i32,
    pub current_task_id: Option<i32>,
    pub current_unit: Option<String>,
    pub targets: Vec<ReturnTargetDto>,
    pub reasons: Vec<ReturnReasonDto>,
    /// For each system-check item, the reason it suggests (pre-select it when that check failed).
    pub check_reasons: serde_json::Value,
    /// The job's open send-back, if any (a second one is refused).
    pub open_return: Option<ReturnDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendBackRequest {
    /// The task to send the job back to; omit to use the reason's unit (the job's first task of it).
    pub to_task_id: Option<i32>,
    /// A `wf_return_reason` code.
    pub reason: String,
    /// What is wrong (required).
    pub note: String,
    /// The parcels the problem is about.
    #[serde(default)]
    pub upins: Vec<String>,
    /// Where on the map: [easting, northing], UTM 32N.
    pub spot: Option<[f64; 2]>,
}

#[derive(Serialize, ToSchema)]
pub struct SendBackDto {
    pub send_back: ReturnDto,
    /// `true`: the limit was reached; the job is on hold for a supervisor and was not sent.
    pub escalated: bool,
    pub job: WfJobDetailDto,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct WithdrawRequest {
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ReturnsQuery {
    /// open | fixed | withdrawn | escalated | resumed; omit for all.
    pub status: Option<String>,
    /// Returns sent to this unit.
    pub to_unit: Option<String>,
    /// Returns sent by this unit.
    pub from_unit: Option<String>,
    pub job_instance_id: Option<i32>,
    pub limit: Option<i64>,
}

const RETURN_SELECT: &str = "SELECT r.id, r.job_instance_id, j.name AS job_name, r.from_task_id, ft.name AS from_task_name, fu.unit AS from_unit, r.from_label, \
       r.to_task_id, tt.name AS to_task_name, tu.unit AS to_unit, r.to_sid, COALESCE(p.name, p.code) AS to_name, r.reason, rr.label AS reason_label, \
       r.note, r.upins, r.status, r.created_at, r.resolved_at, r.resolved_by, r.resolution \
     FROM cadastre.wf_return r \
     JOIN cadastre.wf_job_instance j ON j.id = r.job_instance_id \
     JOIN cadastre.wf_return_reason rr ON rr.code = r.reason \
     LEFT JOIN cadastre.wf_task ft ON ft.id = r.from_task_id LEFT JOIN cadastre.wf_task_unit fu ON fu.task_id = r.from_task_id \
     LEFT JOIN cadastre.wf_task tt ON tt.id = r.to_task_id LEFT JOIN cadastre.wf_task_unit tu ON tu.task_id = r.to_task_id \
     LEFT JOIN cadastre.principal p ON p.sid = r.to_sid";

fn return_dto(r: &sqlx::postgres::PgRow) -> ReturnDto {
    let ts = |k: &str| r.get::<Option<chrono::DateTime<chrono::Utc>>, _>(k).map(|t| t.to_rfc3339());
    ReturnDto {
        id: r.get("id"),
        job_instance_id: r.get("job_instance_id"),
        job_name: r.get("job_name"),
        from_task_id: r.get("from_task_id"),
        from_task_name: r.get("from_task_name"),
        from_unit: r.get("from_unit"),
        from_label: r.get("from_label"),
        to_task_id: r.get("to_task_id"),
        to_task_name: r.get("to_task_name"),
        to_unit: r.get("to_unit"),
        to_sid: r.get("to_sid"),
        to_name: r.get("to_name"),
        reason: r.get("reason"),
        reason_label: r.get("reason_label"),
        note: r.get("note"),
        upins: r.get("upins"),
        status: r.get("status"),
        created_at: r.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
        resolved_at: ts("resolved_at"),
        resolved_by: r.get("resolved_by"),
        resolution: r.get("resolution"),
    }
}

async fn load_return<'e, E: sqlx::PgExecutor<'e>>(ex: E, rid: i64) -> ApiResult<ReturnDto> {
    let row = sqlx::query(&format!("{RETURN_SELECT} WHERE r.id = $1")).bind(rid).fetch_one(ex).await?;
    Ok(return_dto(&row))
}

/// The tasks this job has been through, oldest first.
async fn history(conn: &mut sqlx::PgConnection, id: i32) -> ApiResult<Vec<i32>> {
    Ok(sqlx::query_scalar("SELECT task_id FROM cadastre.wf_task_instance WHERE job_instance_id = $1 ORDER BY COALESCE(assigned, started, ended), id")
        .bind(id).fetch_all(conn).await?)
}

/// The job type's extra routes from `current`.
async fn routes_from(conn: &mut sqlx::PgConnection, job_type_id: i32, current: i32) -> ApiResult<Vec<i32>> {
    Ok(sqlx::query_scalar("SELECT to_task_id FROM cadastre.wf_return_route WHERE job_type_id = $1 AND from_task_id = $2 ORDER BY to_task_id")
        .bind(job_type_id).bind(current).fetch_all(conn).await?)
}

/// Who a send-back to `task` goes to: the person who last did it on this job, if not locked and
/// still allowed to do it (directly or through a group); else the task's default assignee.
async fn receiver(conn: &mut sqlx::PgConnection, id: i32, task: i32) -> ApiResult<Option<i32>> {
    let last: Option<i32> = sqlx::query_scalar(
        "WITH RECURSIVE last AS (SELECT ti.sid FROM cadastre.wf_task_instance ti JOIN cadastre.principal p ON p.sid = ti.sid \
                                 WHERE ti.job_instance_id = $1 AND ti.task_id = $2 AND ti.sid IS NOT NULL AND NOT p.is_locked \
                                 ORDER BY ti.ended DESC NULLS LAST, ti.id DESC LIMIT 1), \
              up (sid) AS (SELECT sid FROM last UNION SELECT m.group_sid FROM cadastre.principal_member m JOIN up ON m.member_sid = up.sid) \
         SELECT sid FROM last \
         WHERE NOT EXISTS (SELECT 1 FROM cadastre.wf_task_permission WHERE task_id = $2) \
            OR EXISTS (SELECT 1 FROM cadastre.wf_task_permission tp JOIN up ON up.sid = tp.sid WHERE tp.task_id = $2)")
        .bind(id).bind(task).fetch_optional(&mut *conn).await?;
    match last {
        Some(s) => Ok(Some(s)),
        None => wf::default_assignee(conn, task).await,
    }
}

/// The reason's default task on this job: the job's first task of the reason's unit.
async fn reason_default(conn: &mut sqlx::PgConnection, unit: Option<&str>, history: &[i32]) -> ApiResult<Option<i32>> {
    let Some(unit) = unit else { return Ok(None) };
    let of_unit: Vec<i32> = sqlx::query_scalar("SELECT task_id FROM cadastre.wf_task_unit WHERE lower(unit) = lower($1)")
        .bind(unit).fetch_all(conn).await?;
    Ok(history.iter().copied().find(|t| of_unit.contains(t)))
}

fn return_error(e: ReturnError) -> AppError {
    match e {
        ReturnError::NoTargets => AppError::Conflict("this job cannot be sent back from here: it has been through no earlier task that leads back to this one".into()),
        ReturnError::NotATarget { requested, allowed } => AppError::Conflict(format!("the job cannot be sent back to task {requested}; it can go back to: {allowed:?}")),
        ReturnError::ChooseTarget { allowed } => AppError::Conflict(format!("choose the task to send the job back to: {allowed:?}")),
    }
}

/// Where this job can be sent back to, the reasons, and its open send-back.
#[utoipa::path(get, path = "/api/v1/wf/jobs/{id}/return-targets", tag = "wf", params(("id" = i32, Path, description = "Job instance id")),
    responses((status = 200, body = ReturnTargetsDto), (status = 404)))]
pub async fn return_targets(State(state): State<AppState>, Path(id): Path<i32>) -> ApiResult<Json<ReturnTargetsDto>> {
    let mut conn = state.pool.acquire().await?;
    let row: Option<(i32, Option<i32>)> = sqlx::query_as("SELECT job_type_id, current_task_id FROM cadastre.wf_job_instance WHERE id = $1")
        .bind(id).fetch_optional(&mut *conn).await?;
    let (job_type_id, current) = row.ok_or_else(|| AppError::NotFound(format!("job instance {id}")))?;
    let mut targets = Vec::new();
    if let Some(cur) = current {
        let (edges, _) = wf::graph(&state.pool, job_type_id).await?;
        let hist = history(&mut conn, id).await?;
        let routes = routes_from(&mut conn, job_type_id, cur).await?;
        for t in wfengine::return_targets(&edges, &hist, &routes, cur) {
            let info: (String, Option<String>) = sqlx::query_as("SELECT t.name, u.unit FROM cadastre.wf_task t LEFT JOIN cadastre.wf_task_unit u ON u.task_id = t.id WHERE t.id = $1")
                .bind(t).fetch_one(&mut *conn).await?;
            let to = receiver(&mut conn, id, t).await?;
            let name: Option<String> = match to {
                Some(s) => sqlx::query_scalar("SELECT COALESCE(name, code) FROM cadastre.principal WHERE sid = $1").bind(s).fetch_optional(&mut *conn).await?,
                None => None,
            };
            targets.push(ReturnTargetDto { task_id: t, task_name: info.0, unit: info.1, assignee_sid: to, assignee_name: name });
        }
    }
    let current_unit: Option<String> = match current {
        Some(c) => sqlx::query_scalar("SELECT unit FROM cadastre.wf_task_unit WHERE task_id = $1").bind(c).fetch_optional(&mut *conn).await?,
        None => None,
    };
    let reasons = sqlx::query_as::<_, (String, String, Option<String>, bool)>(
        "SELECT code, label, default_unit, is_hold FROM cadastre.wf_return_reason WHERE active ORDER BY sort_order, code")
        .fetch_all(&mut *conn).await?
        .into_iter().map(|(code, label, default_unit, is_hold)| ReturnReasonDto { code, label, default_unit, is_hold }).collect();
    let open: Option<i64> = sqlx::query_scalar("SELECT id FROM cadastre.wf_return WHERE job_instance_id = $1 AND status = 'open'").bind(id).fetch_optional(&mut *conn).await?;
    let open_return = match open { Some(r) => Some(load_return(&mut *conn, r).await?), None => None };
    let checks = ["fabric_overlap", "aumentum", "drop_point", "title", "near_miss", "near_corners"];
    let check_reasons = json!(checks.iter().filter_map(|c| wfengine::reason_for_check(c).map(|r| (c.to_string(), json!(r)))).collect::<serde_json::Map<_, _>>());
    Ok(Json(ReturnTargetsDto { job_instance_id: id, current_task_id: current, current_unit, targets, reasons, check_reasons, open_return }))
}

/// Send the job back to an earlier task of another unit, with a reason.
#[utoipa::path(post, path = "/api/v1/wf/jobs/{id}/send-back", tag = "wf", request_body = SendBackRequest, params(("id" = i32, Path, description = "Job instance id")),
    responses((status = 200, body = SendBackDto), (status = 400, description = "No note, unknown reason"), (status = 403, description = "Not permitted"),
              (status = 409, description = "Not a target, a send-back is already open, or a Registry hold (not yet available)")))]
pub async fn send_back(State(state): State<AppState>, user: AuthUser, Path(id): Path<i32>, Json(req): Json<SendBackRequest>) -> ApiResult<Json<SendBackDto>> {
    let actor = resolve_actor(&state, &user).await?;
    let note = req.note.trim().to_string();
    if note.is_empty() {
        return Err(AppError::BadRequest("say what is wrong (the note is required)".into()));
    }
    let reason: Option<(String, Option<String>, bool, bool)> = sqlx::query_as("SELECT label, default_unit, is_hold, active FROM cadastre.wf_return_reason WHERE code = $1")
        .bind(req.reason.trim()).fetch_optional(&state.pool).await?;
    let (reason_label, reason_unit, is_hold, active) = reason.ok_or_else(|| AppError::BadRequest(format!("unknown reason {:?}", req.reason)))?;
    if !active {
        return Err(AppError::BadRequest(format!("the reason {:?} is no longer used", req.reason)));
    }
    if is_hold {
        return Err(AppError::Conflict(format!(
            "\"{reason_label}\" can only be fixed in the Registry: holds for the Registry desk are not available yet. Put the job on hold with this reason in the comment")));
    }
    let upins: Vec<String> = req.upins.iter().map(|u| u.trim().to_uppercase()).filter(|u| !u.is_empty()).collect();
    if let Some([e, n]) = req.spot {
        if !e.is_finite() || !n.is_finite() {
            return Err(AppError::BadRequest("spot must be [easting, northing] in metres".into()));
        }
    }

    let mut tx = state.pool.begin().await?;
    let row = sqlx::query("SELECT job_type_id, current_task_id, status FROM cadastre.wf_job_instance WHERE id = $1 FOR UPDATE")
        .bind(id).fetch_optional(&mut *tx).await?
        .ok_or_else(|| AppError::NotFound(format!("job instance {id}")))?;
    let (job_type_id, current, status): (i32, Option<i32>, i16) = (row.get(0), row.get(1), row.get(2));
    let current = current.ok_or_else(|| AppError::Conflict("the job has no current task".into()))?;
    if !matches!(status, 1..=3) {
        return Err(AppError::Conflict("only a job in progress or completed can be sent back (resume a job on hold first)".into()));
    }
    if !wfengine::may_act(&wf::task_permitted(&mut tx, current).await?, &actor.sids, actor.admin) {
        return Err(AppError::Forbidden(format!("{} may not act on this task", actor.label)));
    }
    let open: Option<(i64, Option<String>)> = sqlx::query_as(
        "SELECT r.id, u.unit FROM cadastre.wf_return r LEFT JOIN cadastre.wf_task_unit u ON u.task_id = r.to_task_id WHERE r.job_instance_id = $1 AND r.status = 'open'")
        .bind(id).fetch_optional(&mut *tx).await?;
    if let Some((rid, unit)) = open {
        return Err(AppError::Conflict(format!("the job is already sent back (send-back {rid}, with {}): wait for it to come back", unit.unwrap_or_else(|| "another unit".into()))));
    }
    let (edges, _) = wf::graph(&state.pool, job_type_id).await?;
    let hist = history(&mut tx, id).await?;
    let routes = routes_from(&mut tx, job_type_id, current).await?;
    let targets = wfengine::return_targets(&edges, &hist, &routes, current);
    let default = reason_default(&mut tx, reason_unit.as_deref(), &hist).await?;
    let target = wfengine::resolve_return(&targets, req.to_task_id, default).map_err(return_error)?;
    let to_sid = receiver(&mut tx, id, target).await?;
    let (target_name, target_unit): (String, Option<String>) = sqlx::query_as(
        "SELECT t.name, u.unit FROM cadastre.wf_task t LEFT JOIN cadastre.wf_task_unit u ON u.task_id = t.id WHERE t.id = $1")
        .bind(target).fetch_one(&mut *tx).await?;

    // Ping-pong: earlier send-backs to the same task for the same reason since a supervisor last
    // resumed the job.
    let earlier: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM cadastre.wf_return r WHERE r.job_instance_id = $1 AND r.to_task_id = $2 AND r.reason = $3 AND r.status IN ('open', 'fixed') \
           AND r.created_at > COALESCE((SELECT max(x.resolved_at) FROM cadastre.wf_return x WHERE x.job_instance_id = $1 AND x.status = 'resumed'), '-infinity')")
        .bind(id).bind(target).bind(req.reason.trim()).fetch_one(&mut *tx).await?;
    let escalated = wfengine::escalates(earlier as usize);

    let spot_wkt = req.spot.map(|[e, n]| format!("POINT({e} {n})"));
    let rid: i64 = sqlx::query_scalar(
        "INSERT INTO cadastre.wf_return (job_instance_id, from_task_id, from_sid, from_label, to_task_id, to_sid, reason, note, upins, spot, was_status, status) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, ST_GeomFromText($10, 32632), $11, $12) RETURNING id")
        .bind(id).bind(current).bind(actor.sid).bind(&actor.label).bind(target).bind(to_sid).bind(req.reason.trim()).bind(&note)
        .bind(&upins).bind(spot_wkt).bind(status).bind(if escalated { "escalated" } else { "open" })
        .fetch_one(&mut *tx).await?;

    if escalated {
        // Not sent again: on hold for a supervisor, who resumes it (Hold → resume) and decides.
        sqlx::query("UPDATE cadastre.wf_job_instance SET status = 8, ended = NULL, updated = now()::timestamp WHERE id = $1").bind(id).execute(&mut *tx).await?;
        audit::append(&mut tx, &actor.label, "wf_send_back_escalated", "wf_job_instance", Some(&id.to_string()), json!({
            "return_id": rid, "from_task": current, "to_task": target, "reason": req.reason.trim(), "note": note, "earlier": earlier, "was_status": status,
        })).await?;
    } else {
        let unit = target_unit.as_deref().unwrap_or("its unit");
        let comment = format!("Sent back to {target_name} ({unit}): {reason_label}. {note}");
        sqlx::query("UPDATE cadastre.wf_task_instance SET ended = now()::timestamp, started = COALESCE(started, now()::timestamp), comment = $3 \
                     WHERE job_instance_id = $1 AND task_id = $2 AND ended IS NULL")
            .bind(id).bind(current).bind(&comment).execute(&mut *tx).await?;
        sqlx::query("UPDATE cadastre.wf_job_instance SET current_task_id = $2, assigned_sid = $3, status = 2, ended = NULL, updated = now()::timestamp WHERE id = $1")
            .bind(id).bind(target).bind(to_sid).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO cadastre.wf_task_instance (job_instance_id, job_type_id, task_id, sid, assigned, comment, return_id) \
                     VALUES ($1, $2, $3, $4, now()::timestamp, $5, $6)")
            .bind(id).bind(job_type_id).bind(target).bind(to_sid).bind(format!("Returned by {}: {reason_label}. {note}", actor.label)).bind(rid)
            .execute(&mut *tx).await?;
        wf::notify_assignment(&mut tx, id, target, to_sid).await?;
        audit::append(&mut tx, &actor.label, "wf_sent_back", "wf_job_instance", Some(&id.to_string()), json!({
            "return_id": rid, "from_task": current, "to_task": target, "to_unit": target_unit, "assigned_sid": to_sid,
            "reason": req.reason.trim(), "note": note, "upins": upins, "reopened": status == 3,
        })).await?;
    }
    tx.commit().await?;
    Ok(Json(SendBackDto { send_back: load_return(&state.pool, rid).await?, escalated, job: wf::load_detail(&state, id).await? }))
}

/// Withdraw an open send-back (its sender, or an administrator), while the receiver has done
/// nothing on the job yet. The job goes back to the sender's task as it was.
#[utoipa::path(post, path = "/api/v1/wf/returns/{rid}/withdraw", tag = "wf", request_body = WithdrawRequest, params(("rid" = i64, Path, description = "Send-back id")),
    responses((status = 200, body = SendBackDto), (status = 403, description = "Not the sender"), (status = 409, description = "Not open, or the receiver has started")))]
pub async fn withdraw(State(state): State<AppState>, user: AuthUser, Path(rid): Path<i64>, Json(req): Json<WithdrawRequest>) -> ApiResult<Json<SendBackDto>> {
    let actor = resolve_actor(&state, &user).await?;
    let mut tx = state.pool.begin().await?;
    let r = sqlx::query("SELECT job_instance_id, from_task_id, from_sid, from_label, to_task_id, status, was_status, created_at FROM cadastre.wf_return WHERE id = $1 FOR UPDATE")
        .bind(rid).fetch_optional(&mut *tx).await?
        .ok_or_else(|| AppError::NotFound(format!("send-back {rid}")))?;
    let id: i32 = r.get("job_instance_id");
    let from_task: i32 = r.get("from_task_id");
    let from_sid: Option<i32> = r.get("from_sid");
    let from_label: String = r.get("from_label");
    let to_task: Option<i32> = r.get("to_task_id");
    let status: String = r.get("status");
    let was_status: i16 = r.get("was_status");
    let created: chrono::DateTime<chrono::Utc> = r.get("created_at");
    if status != "open" {
        return Err(AppError::Conflict(format!("send-back {rid} is {status}, not open")));
    }
    let sender = from_sid.is_some_and(|s| actor.sids.contains(&s)) || actor.label.eq_ignore_ascii_case(&from_label);
    if !sender && !actor.admin {
        return Err(AppError::Forbidden(format!("only {from_label} (who sent it) or an administrator may withdraw send-back {rid}")));
    }
    let job = sqlx::query("SELECT job_type_id, current_task_id, cadastre_job_id FROM cadastre.wf_job_instance WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await?;
    let (job_type_id, current, cjob): (i32, Option<i32>, Option<uuid::Uuid>) = (job.get(0), job.get(1), job.get(2));
    // Started = the job moved on, someone else acted on it, or its parcels changed since.
    let others: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM cadastre.audit_log WHERE entity = 'wf_job_instance' AND entity_id = $1 AND created_at > $2 AND action <> 'wf_sent_back'")
        .bind(id.to_string()).bind(created).fetch_one(&mut *tx).await?;
    let edited: i64 = sqlx::query_scalar("SELECT count(*) FROM cadastre.parcel WHERE job_id = $1 AND updated_at > $2")
        .bind(cjob).bind(created).fetch_one(&mut *tx).await?;
    if current != to_task || others > 0 || edited > 0 {
        return Err(AppError::Conflict(format!("send-back {rid} cannot be withdrawn: the receiving unit has started on the job. Ask them to send it on")));
    }
    let why = req.note.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
    sqlx::query("UPDATE cadastre.wf_task_instance SET ended = now()::timestamp, comment = coalesce(comment, '') || ' [send-back withdrawn]' WHERE job_instance_id = $1 AND return_id = $2 AND ended IS NULL")
        .bind(id).bind(rid).execute(&mut *tx).await?;
    let back_to = if from_sid.is_some() { from_sid } else { wf::default_assignee(&mut tx, from_task).await? };
    if was_status == 3 {
        sqlx::query("UPDATE cadastre.wf_job_instance SET current_task_id = $2, status = 3, ended = now()::timestamp, updated = now()::timestamp WHERE id = $1")
            .bind(id).bind(from_task).execute(&mut *tx).await?;
    } else {
        sqlx::query("UPDATE cadastre.wf_job_instance SET current_task_id = $2, assigned_sid = $3, status = $4, updated = now()::timestamp WHERE id = $1")
            .bind(id).bind(from_task).bind(back_to).bind(was_status).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO cadastre.wf_task_instance (job_instance_id, job_type_id, task_id, sid, assigned) VALUES ($1, $2, $3, $4, now()::timestamp)")
            .bind(id).bind(job_type_id).bind(from_task).bind(back_to).execute(&mut *tx).await?;
    }
    sqlx::query("UPDATE cadastre.wf_return SET status = 'withdrawn', resolved_at = now(), resolved_by = $2, resolution = $3 WHERE id = $1")
        .bind(rid).bind(&actor.label).bind(&why).execute(&mut *tx).await?;
    audit::append(&mut tx, &actor.label, "wf_return_withdrawn", "wf_job_instance", Some(&id.to_string()), json!({ "return_id": rid, "note": why })).await?;
    tx.commit().await?;
    Ok(Json(SendBackDto { send_back: load_return(&state.pool, rid).await?, escalated: false, job: wf::load_detail(&state, id).await? }))
}

/// Send-backs: the units' queues ("returned to us", "sent back by us"), newest first.
#[utoipa::path(get, path = "/api/v1/wf/returns", tag = "wf", params(ReturnsQuery), responses((status = 200, body = [ReturnDto])))]
pub async fn list(State(state): State<AppState>, Query(q): Query<ReturnsQuery>) -> ApiResult<Json<Vec<ReturnDto>>> {
    let rows = sqlx::query(&format!(
        "{RETURN_SELECT} WHERE ($1::text IS NULL OR r.status = $1) AND ($2::text IS NULL OR lower(tu.unit) = lower($2)) \
           AND ($3::text IS NULL OR lower(fu.unit) = lower($3)) AND ($4::int IS NULL OR r.job_instance_id = $4) \
         ORDER BY r.created_at DESC, r.id DESC LIMIT $5"))
        .bind(q.status.as_deref()).bind(q.to_unit.as_deref()).bind(q.from_unit.as_deref()).bind(q.job_instance_id)
        .bind(q.limit.unwrap_or(200).clamp(1, 1000))
        .fetch_all(&state.pool).await?;
    Ok(Json(rows.iter().map(return_dto).collect()))
}

/// The job reached `task`: its open send-back from that task is fixed. Called wherever the
/// workflow opens a task.
pub(crate) async fn arrived(conn: &mut sqlx::PgConnection, id: i32, task: i32, actor: &str) -> ApiResult<()> {
    let note: Option<String> = sqlx::query_scalar(
        "SELECT comment FROM cadastre.wf_task_instance WHERE job_instance_id = $1 AND ended IS NOT NULL AND NULLIF(trim(comment), '') IS NOT NULL ORDER BY ended DESC, id DESC LIMIT 1")
        .bind(id).fetch_optional(&mut *conn).await?.flatten();
    fix(conn, id, Some(task), actor, note).await
}

/// The job completed: its open send-back is fixed (it may have ended without passing the sender's
/// task again).
pub(crate) async fn completed(conn: &mut sqlx::PgConnection, id: i32, actor: &str) -> ApiResult<()> {
    fix(conn, id, None, actor, None).await
}

async fn fix(conn: &mut sqlx::PgConnection, id: i32, task: Option<i32>, actor: &str, note: Option<String>) -> ApiResult<()> {
    let rid: Option<i64> = sqlx::query_scalar(
        "UPDATE cadastre.wf_return SET status = 'fixed', resolved_at = now(), resolved_by = $3, resolution = $4 \
         WHERE job_instance_id = $1 AND status = 'open' AND ($2::int IS NULL OR from_task_id = $2) RETURNING id")
        .bind(id).bind(task).bind(actor).bind(&note).fetch_optional(&mut *conn).await?;
    if let Some(rid) = rid {
        audit::append(&mut *conn, actor, "wf_return_fixed", "wf_job_instance", Some(&id.to_string()), json!({ "return_id": rid, "note": note })).await?;
    }
    Ok(())
}

/// A supervisor resumed the job (Hold → resume): its escalated send-back is settled, and the count
/// towards the limit starts again.
/// Returns the status the job had before it was escalated, if it was.
pub(crate) async fn resumed(conn: &mut sqlx::PgConnection, id: i32, actor: &str, note: Option<&str>) -> ApiResult<Option<i16>> {
    let was: Vec<i16> = sqlx::query_scalar("UPDATE cadastre.wf_return SET status = 'resumed', resolved_at = now(), resolved_by = $2, resolution = $3 \
                                            WHERE job_instance_id = $1 AND status = 'escalated' RETURNING was_status")
        .bind(id).bind(actor).bind(note).fetch_all(&mut *conn).await?;
    Ok(was.into_iter().next())
}
