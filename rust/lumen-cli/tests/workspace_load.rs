//! Offline temp-dir coverage for `Workspace::load`.

use std::path::{Path, PathBuf};

use lumen_cli::config::DependencySpec;
use lumen_cli::workspace::Workspace;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("lumen-ws-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, dir: &str, manifest: &str) {
        let dir = self.0.join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lumen.toml"), manifest).unwrap();
    }

    fn package(&self, dir: &str) {
        let name = dir.replace('/', "-");
        self.write(dir, &format!("[package]\nname = \"{name}\"\n"));
    }

    fn load(&self, workspace: &str) -> Workspace {
        self.write("", &format!("[workspace]\n{workspace}\n"));
        Workspace::load(&self.0.join("lumen.toml")).unwrap()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn paths(ws: &Workspace) -> Vec<&Path> {
    let mut paths: Vec<&Path> = ws.members.iter().map(|m| m.path.as_path()).collect();
    paths.sort();
    paths
}

fn expect(ws: &Workspace, expected: &[&str]) {
    assert_eq!(
        paths(ws),
        expected.iter().map(Path::new).collect::<Vec<_>>()
    );
}

#[test]
fn direct_members_are_loaded_once_and_missing_manifests_skipped() {
    let tmp = TempDir::new("direct");
    tmp.package("core");
    tmp.package("tools/cli");
    std::fs::create_dir_all(tmp.0.join("empty")).unwrap();
    let ws = tmp.load(r#"members = ["core", "./core", "tools/cli", "empty", "absent"]"#);
    expect(&ws, &["core", "tools/cli"]);
}

#[test]
fn wildcards_match_one_path_segment_each() {
    let tmp = TempDir::new("glob");
    for dir in [
        "crates/lumen-a",
        "crates/other",
        "apps/web/core",
        "apps/web/hardcore",
        "apps/.cache/core",
    ] {
        tmp.package(dir);
    }
    let ws = tmp.load(r#"members = ["crates/lumen-*", "apps/*/core"]"#);
    expect(&ws, &["apps/web/core", "crates/lumen-a"]);
}

#[test]
fn recursive_glob_finds_nested_members_but_not_hidden_or_root() {
    let tmp = TempDir::new("recursive");
    tmp.package("pkgs/a");
    tmp.package("pkgs/group/b");
    tmp.package(".lumen/cache/dep");
    let ws = tmp.load(r#"members = ["**"]"#);
    expect(&ws, &["pkgs/a", "pkgs/group/b"]);
}

#[test]
fn exclusions_match_whole_segments_and_cover_descendants() {
    let tmp = TempDir::new("exclude");
    for dir in [
        "crates/core",
        "crates/core-utils",
        "crates/core/nested",
        "crates/test-one",
        "fixtures/x/deep",
        "vendor/lib",
    ] {
        tmp.package(dir);
    }
    let ws = tmp.load(
        r#"members = ["**"]
exclude = ["crates/core", "./vendor/", "crates/test-*", "fixtures/*"]"#,
    );
    expect(&ws, &["crates/core-utils"]);
}

#[test]
fn member_paths_resolve_from_the_member_and_inherited_ones_from_the_root() {
    let tmp = TempDir::new("deps");
    tmp.package("crates/shared");
    tmp.package("crates/util");
    tmp.write(
        "crates/app",
        r#"[package]
name = "app"

[dependencies]
util = { path = "../util" }
shared = { workspace = true }
"#,
    );
    let ws = tmp.load(
        r#"members = ["crates/*"]

[workspace.package]
version = "1.2.3"

[workspace.dependencies]
shared = { path = "crates/shared" }"#,
    );

    let app = ws.member_by_name("app").unwrap();
    assert_eq!(
        app.package.as_ref().unwrap().name,
        app.config.package.as_ref().unwrap().name
    );
    assert_eq!(
        app.config.package.as_ref().unwrap().version.as_deref(),
        Some("1.2.3")
    );
    assert!(matches!(
        &app.config.dependencies["util"],
        DependencySpec::Path { path } if path == "../util"
    ));

    let order: Vec<_> = ws
        .build_order()
        .unwrap()
        .iter()
        .map(|m| m.package.as_ref().unwrap().name.clone())
        .collect();
    assert_eq!(order.last().map(String::as_str), Some("app"), "{order:?}");
}

#[test]
fn invalid_glob_is_an_error() {
    let tmp = TempDir::new("badglob");
    tmp.write("", "[workspace]\nmembers = [\"crates/[\"]\n");
    assert!(Workspace::load(&tmp.0.join("lumen.toml")).is_err());
}
