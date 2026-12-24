//! The editor's script is one file of top-level functions. A second function of the same name
//! silently replaces the first everywhere, with no error until that code runs.

use std::collections::HashSet;

#[test]
fn app_js_declares_each_top_level_function_once() {
    let js = include_str!("../web/app.js");
    let mut seen = HashSet::new();
    for line in js.lines() {
        let Some(rest) = line.strip_prefix("async function ").or_else(|| line.strip_prefix("function ")) else { continue };
        let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$').collect();
        assert!(seen.insert(name.clone()), "app.js declares function {name} twice");
    }
    assert!(seen.len() > 100, "the check found only {} functions", seen.len());
}

/// Geo3D's page loads its scripts from these paths; each must be embedded.
#[test]
fn geo3d_page_assets_exist() {
    let html = include_str!("../web/geo3d/geo3d.html");
    for path in ["/editor/geo3d/geo3d.css", "/editor/geo3d/formats.js", "/editor/geo3d/geo3d.js", "/editor/vendor/maplibre-gl.js", "/editor/vendor/proj4.js"] {
        assert!(html.contains(path), "geo3d.html no longer loads {path}");
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("web").join(path.trim_start_matches("/editor/"));
        assert!(file.is_file(), "{path} is missing from web/");
    }
}

/// The Geo3D file readers' JavaScript tests (tests/js), when Node is installed.
#[test]
fn geo3d_format_readers_pass_their_js_tests() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/js");
    let out = match std::process::Command::new("node").arg("--test").arg(&dir).output() {
        Ok(o) => o,
        Err(_) => {
            eprintln!("node not installed: skipping the Geo3D JS tests");
            return;
        }
    };
    assert!(out.status.success(), "Geo3D JS tests failed:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
