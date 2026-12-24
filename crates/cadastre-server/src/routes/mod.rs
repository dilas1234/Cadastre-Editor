//! HTTP routing.

pub mod audit;
pub mod beacons;
pub mod catalog;
pub mod charting;
pub mod charting_checks;
pub mod completed;
pub mod correction;
pub mod editor;
pub mod login;
pub mod fci;
pub mod fabric;
pub mod file_number;
pub mod gisviewer;
pub mod gisviewer_passthrough;
pub mod health;
pub mod import;
pub mod jobs;
pub mod mcservice;
pub mod me;
pub mod mutations;
pub mod parcels;
pub mod precheck;
pub mod promote;
pub mod titledeed;
pub mod registry;
#[cfg(feature = "registry-admin")]
pub mod regadmin;
pub mod reports;
pub mod sendback;
pub mod sessions;
pub mod survey;
pub mod survey_tools;
pub mod tolerances;
pub mod verification;
pub mod viewer;
pub mod wf;
pub mod wfadmin;
pub mod wfbeacons;
pub mod workflow;

use axum::routing::{delete, get, post, put};
use axum::Router;
use tower_http::trace::TraceLayer;

use crate::state::AppState;

/// The application behind the sign-in gate (`CADASTRE_AUTH=local`; passes everything otherwise).
pub fn gated(app: Router, state: AppState) -> Router {
    app.layer(axum::middleware::from_fn_with_state(state, crate::auth::gate))
}

/// Build the application router with all routes and middleware.
pub fn router(state: AppState) -> Router {
    let router = Router::new()
        .route("/", get(login::root))
        .route("/login", get(login::page))
        .route("/api/v1/auth/login", post(login::login))
        .route("/api/v1/auth/logout", post(login::logout))
        .route("/api/v1/auth/change-password", post(login::change_password))
        .route("/api/v1/admin/credentials", get(login::credentials))
        .route("/api/v1/admin/users/{sid}/password", post(login::set_temporary_password))
        .route("/health", get(health::health))
        .route("/ready", get(health::ready))
        // Browser viewer + editor (Phase 7/4, FR-VIEW/FR-SUR)
        .route("/viewer", get(viewer::viewer))
        // One address per unit (views): the same editor, the view chosen by the address.
        .route("/editor", get(|axum::extract::RawQuery(q): axum::extract::RawQuery| async move {
            axum::response::Redirect::temporary(&format!("/digitising{}", q.map(|q| format!("?{q}")).unwrap_or_default()))
        }))
        .route("/sys-editor", get(editor::index))
        .route("/user-management", get(|| async { editor::serve("users/users.html") }))
        // Geo3D: the GIS workspace (layers, files added in the browser, basemaps; 3D next).
        .route("/geo3d", get(|| async { editor::serve("geo3d/geo3d.html") }))
        .route("/digitising", get(editor::index))
        .route("/title-deed", get(editor::index))
        .route("/reporting", get(editor::index))
        .route("/verification", get(editor::index))
        .route("/editor/{*path}", get(editor::asset))
        .route("/api/v1/me", get(me::me))
        .route("/api/v1/auth/config", get(me::auth_config))
        // Aumentum workflow engine (Phase 2)
        .route("/api/v1/wf/definitions", get(wf::definitions))
        .route("/api/v1/wf/principals", get(wf::principals).post(wf::add_principal))
        .route("/api/v1/wf/jobs", get(wf::list_jobs).post(wf::create_job))
        .route("/api/v1/wf/jobs/{id}", get(wf::get_job))
        .route("/api/v1/wf/jobs/{id}/advance", post(wf::advance))
        .route("/api/v1/wf/jobs/{id}/assign", post(wf::assign))
        .route("/api/v1/wf/jobs/{id}/hold", post(wf::hold))
        .route("/api/v1/wf/jobs/{id}/return-targets", get(sendback::return_targets))
        .route("/api/v1/wf/jobs/{id}/send-back", post(sendback::send_back))
        .route("/api/v1/wf/returns", get(sendback::list))
        .route("/api/v1/wf/returns/{rid}/withdraw", post(sendback::withdraw))
        .route("/api/v1/wf/jobs/{id}/editing", get(wf::get_editing).post(wf::start_editing))
        .route("/api/v1/wf/jobs/{id}/editing/corners", get(wfbeacons::corners))
        .route("/api/v1/wf/jobs/{id}/precheck", post(precheck::precheck))
        .route("/api/v1/verification/check", post(verification::check))
        .route("/api/v1/verification/adjoining", post(verification::adjoining))
        .route("/api/v1/wf/completed", get(completed::list))
        .route("/api/v1/wf/jobs/{id}/correct", post(completed::correct))
        .route("/api/v1/wf/jobs/{id}/registry/withdraw-plan", post(registry::withdraw_plan))
        .route("/api/v1/wf/jobs/{id}/registry-confirmation", get(precheck::last_confirmation).post(precheck::confirm))
        .route("/api/v1/beacons/identify", post(wfbeacons::identify))
        .route("/api/v1/wf/jobs/{id}/editing/beacon-check", post(wfbeacons::check))
        .route("/api/v1/parcels/beacon-number", post(wfbeacons::change_number))
        .route("/api/v1/file-number/allowed", get(file_number::may_change))
        .route("/api/v1/file-number/preview", post(file_number::preview))
        .route("/api/v1/file-number/change", post(file_number::change))
        .route("/api/v1/wf/jobs/{id}/area", put(wf::put_area).delete(wf::delete_area))
        .route("/api/v1/wf/jobs/{id}/area/cover", post(wf::cover_area))
        .route("/api/v1/wf/jobs/{id}/area/{action}", post(wf::area_action))
        .route("/api/v1/wf/jobs/{id}/discard", post(wf::discard))
        .route("/api/v1/wf/jobs/{id}/commit", post(wf::commit))
        .route("/api/v1/wf/jobs/{id}/next-upin", get(wf::next_upin))
        .route("/api/v1/wf/jobs/{id}/titledeed", get(titledeed::get_plan).put(titledeed::put_plan))
        .route("/api/v1/wf/jobs/{id}/titledeed.svg", get(titledeed::svg))
        .route("/api/v1/wf/jobs/{id}/titledeed/preview", post(titledeed::preview))
        .route("/api/v1/wf/jobs/{id}/titledeed.pdf", post(titledeed::attach_pdf))
        .route("/api/v1/wf/jobs/{id}/finish", post(wf::finish))
        .route("/api/v1/wf/jobs/{id}/linkage", get(wf::get_linkage).put(wf::put_linkage))
        .route("/api/v1/wf/jobs/{id}/end", post(wf::end_job))
        .route("/api/v1/wf/jobs/{id}/files", get(wfadmin::list_files)
            .post(wfadmin::upload_file).layer(axum::extract::DefaultBodyLimit::max(50 * 1024 * 1024)))
        .route("/api/v1/wf/files/{file_id}", get(wfadmin::get_file))
        .route("/api/v1/wf/productivity", get(wfadmin::productivity))
        .route("/api/v1/wf/notifications", get(wfadmin::notifications))
        .route("/api/v1/admin/security", get(wfadmin::security))
        .route("/api/v1/admin/change", post(wfadmin::change))
        .route("/api/v1/admin/settings", get(wfadmin::settings).put(wfadmin::put_setting))
        .route("/api/v1/catalog", get(catalog::folders))
        .route("/api/v1/catalog/items", get(catalog::items))
        .route("/api/v1/catalog/databases", get(catalog::databases))
        .route("/api/v1/catalog/database/items", get(catalog::database_items))
        .route("/api/v1/catalog/raster/info", get(catalog::raster_info))
        .route("/api/v1/catalog/raster/overview", get(catalog::raster_overview))
        .route("/api/v1/catalog/shapefile", get(catalog::shapefile))
        .route("/api/v1/parcels.geojson", get(viewer::parcels_geojson))
        .route("/api/v1/beacons.geojson", get(viewer::beacons_geojson))
        .route("/api/v1/beacons.compact", get(viewer::beacons_compact))
        .route(
            "/api/v1/tolerances",
            get(tolerances::get_tolerances).put(tolerances::put_tolerances),
        )
        .route(
            "/api/v1/beacons",
            get(beacons::list_beacons).post(beacons::create_beacon),
        )
        .route("/api/v1/beacons/search", get(beacons::search_beacons))
        .route("/api/v1/beacons/{id}", get(beacons::get_beacon))
        .route("/api/v1/parcels", get(parcels::list_parcels))
        .route("/api/v1/parcels/search", get(parcels::search_parcels))
        .route("/api/v1/parcels/metadata", get(parcels::parcel_metadata))
        .route("/api/v1/parcels/overlaps", post(parcels::sketch_overlaps))
        .route("/api/v1/parcels/duplicates", get(parcels::duplicate_parcels))
        .route("/api/v1/parcels/points", get(parcels::parcel_points))
        .route("/api/v1/parcels/lineage", get(mutations::lineage))
        .route("/api/v1/wf/jobs/{id}/mutations", get(mutations::list).post(mutations::create))
        .route("/api/v1/wf/jobs/{id}/mutations/{group}", delete(mutations::cancel))
        .route("/api/v1/wf/jobs/{id}/mutations/{group}/keep-upin", put(mutations::keep_upin))
        .route("/api/v1/registry/links", get(registry::links))
        .route("/api/v1/registry/status", get(registry::status))
        .route("/api/v1/aumentum/status", get(registry::aumentum_status))
        .route("/api/v1/registry/sync", post(registry::sync_now))
        // The Registry's job service, at Aumentum's path (Registry setting mcServiceAddress).
        .route(mcservice::PATH, get(mcservice::get).post(mcservice::post))
        // The Registry's map (Registry settings GISServer / LWAMapURL) and its link service.
        .route(gisviewer::PAGE, get(gisviewer::page).post(gisviewer::page))
        .route("/GISViewer/data/parcels", get(gisviewer::data))
        .route(gisviewer::SERVICE, get(gisviewer::service_get).post(gisviewer::service))
        // Registry Web Access map tab: Aumentum's Silverlight viewer, passed through to Aumentum.
        .route("/GISViewer/{*rest}", axum::routing::any(gisviewer_passthrough::forward))
        .route("/api/v1/registry/reconcile", post(registry::reconcile_now))
        .route("/api/v1/registry/upin-watch", post(registry::upin_watch_now))
        .route("/api/v1/registry/find", get(registry::find))
        .route("/api/v1/registry/lookups", get(registry::lookups))
        .route("/api/v1/registry/link-problems", get(registry::link_problems))
        .route("/api/v1/registry/title-deed-queue", get(registry::title_deed_queue))
        .route("/api/v1/registry/history", get(registry::file_history))
        .route("/api/v1/wf/jobs/{id}/registry/link", post(registry::link_job))
        .route("/api/v1/registry/parcels/{upin}/work", get(registry::parcel_work))
        .route("/api/v1/wf/correct-aumentum", post(completed::correct_aumentum))
        .route("/api/v1/wf/correct", post(correction::correct))
        .route("/api/v1/registry/start-digitising", post(registry::start_digitising))
        .route("/api/v1/registry/transactions/{number}", get(registry::transaction))
        .route("/api/v1/registry/link", post(registry::link))
        .route("/api/v1/registry/unlink", post(registry::unlink))
        .route("/api/v1/registry/parcels/{upin}/events", get(registry::parcel_events))
        .route("/api/v1/wf/jobs/{id}/registry/send-plan", post(registry::send_plan))
        .route("/api/v1/wf/jobs/{id}/registry/sent", get(registry::sent_plans))
        .route("/api/v1/wf/jobs/{id}/registry/complete", post(registry::complete_plan_job))
        .route("/api/v1/wf/jobs/{id}/registry/plan-correction", get(registry::plan_correction))
        .route("/api/v1/registry/correct-plan", post(registry::correct_plan))
        .route(
            "/api/v1/parcels/{id}/attributes",
            get(parcels::get_parcel_attributes).put(parcels::put_parcel_attributes),
        )
        // Live survey check (FR-COG-02/03)
        .route("/api/v1/survey/check", post(survey::check_survey))
        // The 35 computation tools (COGO, curves, area, transformations, geodetic)
        .route("/api/v1/survey/tools", get(survey_tools::list_tools))
        .route(
            "/api/v1/survey/tools/{id}",
            get(survey_tools::get_tool).post(survey_tools::execute_tool),
        )
        // Fabric topology validation + least-squares adjustment (FR-ADJ-01..04)
        .route("/api/v1/fabric/validate", post(fabric::validate))
        .route("/api/v1/fabric/adjust", post(fabric::adjust))
        // Workflow configuration (FR-WF-01, FR-ADM-02)
        .route("/api/v1/workflow", get(workflow::get_workflow))
        .route("/api/v1/workflow/stages", post(workflow::create_stage))
        .route(
            "/api/v1/workflow/transitions",
            post(workflow::create_transition),
        )
        // Jobs (FR-JOB-*, FR-WF-02/03)
        .route("/api/v1/jobs", get(jobs::list_jobs).post(jobs::create_job))
        .route("/api/v1/jobs/{id}", get(jobs::get_job))
        .route("/api/v1/jobs/{id}/transition", post(jobs::transition_job))
        .route("/api/v1/jobs/{id}/events", get(jobs::list_job_events))
        .route("/api/v1/jobs/{id}/post", post(jobs::post_job))
        .route("/api/v1/jobs/{id}/parcels", post(parcels::create_job_parcel))
        .route("/api/v1/jobs/{id}/parcels/{parcel_id}", put(parcels::update_job_parcel).delete(parcels::delete_job_parcel))
        .route("/api/v1/jobs/{id}/parcels/{parcel_id}/separate", post(parcels::separate_job_parcel))
        .route("/api/v1/jobs/{id}/parcels/{pid}/cut", post(parcels::cut_job_parcel))
        .route("/api/v1/jobs/{id}/report.pdf", get(reports::job_report))
        .route("/api/v1/jobs/{id}/siteplan.pdf", get(reports::site_plan))
        // Audit log (NFR-07/11)
        .route("/api/v1/audit", get(audit::list_audit))
        .route("/api/v1/audit/verify", get(audit::verify_audit))
        // Import promotion (Phase 8)
        .route("/api/v1/import/promote/{run_id}", post(promote::promote_run))
        // Survey/CAD/attribute/world-file import (preview then apply to a job)
        .route("/api/v1/import/preview", post(import::preview))
        .route("/api/v1/import/attributes", post(import::attributes))
        .route("/api/v1/import/cad", post(import::cad).layer(axum::extract::DefaultBodyLimit::max(cadastre_import::conversion::MAX_IMPORT_BYTES)))
        .route("/api/v1/import/picture", post(import::picture).layer(axum::extract::DefaultBodyLimit::max(import::MAX_PICTURE_BYTES)))
        .route("/api/v1/export/drawing", post(import::export_drawing).layer(axum::extract::DefaultBodyLimit::max(cadastre_import::conversion::MAX_IMPORT_BYTES)))
        .route("/api/v1/jobs/{id}/import", post(import::import_into_job))
        .route("/api/v1/jobs/{id}/import/feature-class", post(fci::import_feature_class))
        // Edit sessions and locks
        .route("/api/v1/sessions", post(sessions::open_session))
        .route(
            "/api/v1/sessions/{id}/heartbeat",
            post(sessions::heartbeat_session),
        )
        .route(
            "/api/v1/sessions/{id}/release",
            post(sessions::release_session),
        )
        .route(
            "/api/v1/sessions/{id}/locks",
            get(sessions::list_locks).post(sessions::acquire_lock),
        )
        .route(
            "/api/v1/sessions/{id}/locks/{lock_id}",
            delete(sessions::release_lock),
        );

    let router = router.merge(charting::routes());
    // Registry (LRS43) user administration — only compiled with the `registry-admin` feature
    // (on by default). A build without it says so instead of a bare 404.
    #[cfg(feature = "registry-admin")]
    let router = router.merge(regadmin::routes());
    #[cfg(not(feature = "registry-admin"))]
    let router = router
        .route("/api/v1/admin/registry/{*rest}", axum::routing::any(registry_admin_missing))
        .route("/api/v1/admin/registry", axum::routing::any(registry_admin_missing));

    router
        // gzip for clients that ask (the map's GeoJSON and beacon lists shrink several-fold).
        .layer(tower_http::compression::CompressionLayer::new())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Users & Units on a build without `registry-admin` (only the Windows 2012 R2 kit): a clear 501
/// in place of the 404s that left the dashboard broken with no reason given.
#[cfg(not(feature = "registry-admin"))]
async fn registry_admin_missing() -> (axum::http::StatusCode, axum::Json<serde_json::Value>) {
    (axum::http::StatusCode::NOT_IMPLEMENTED, axum::Json(serde_json::json!({
        "error": "Not Implemented", "status": 501,
        "message": "Users & Units is not in this build: the server was built without the registry-admin feature. Rebuild with the default features (plain `cargo build --release -p cadastre-server`).",
    })))
}
