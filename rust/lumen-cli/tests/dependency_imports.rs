//! End-to-end: code imports from a path dependency and from a registry package
//! installed from a local `file://` registry, under `wares check` / `build` and
//! `lumen check` / `run`.

mod common;

use common::{write_package, FileRegistry, TempDir};
use std::path::Path;
use std::process::{Command, Output};

fn module(cells: &str) -> String {
    format!("```lumen\n{cells}\n```\n")
}

fn write(path: &Path, cells: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, module(cells)).unwrap();
}

fn run(bin: &str, dir: &Path, registry: &FileRegistry, args: &[&str]) -> Output {
    Command::new(bin)
        .args(args)
        .current_dir(dir)
        .env("LUMEN_REGISTRY", registry.url())
        .env_remove("LUMEN_REGISTRY_DIR")
        .env_remove("WARES_REGISTRY")
        .output()
        .expect("failed to run")
}

fn ok(out: Output) -> String {
    let text = format!(
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    text
}

const WARES: &str = env!("CARGO_BIN_EXE_wares");
const LUMEN: &str = env!("CARGO_BIN_EXE_lumen");

#[test]
fn imports_from_path_and_installed_registry_dependencies() {
    let registry = FileRegistry::new();
    registry.publish("@t/num-leaf", "1.0.0", &[]);
    let tmp = TempDir::new("imports");
    let app = tmp.path().join("app");
    let util = tmp.path().join("util");
    write_package(&app, "@t/app", "0.1.0", &[]);

    // A path dependency with a submodule, a private `helpers` of its own, and
    // its own path dependency that the app does not declare.
    write_package(
        &util,
        "@t/util",
        "0.1.0",
        &[("@t/base", "{ path = \"../base\" }")],
    );
    write(
        &util.join("src/main.lm.md"),
        "import helpers: one\nimport base: ten\n\npub cell eleven() -> Int\n  return ten() + one()\nend",
    );
    write(
        &util.join("src/helpers.lm.md"),
        "pub cell one() -> Int\n  return 1\nend",
    );
    write(
        &util.join("src/math.lm.md"),
        "pub cell double(n: Int) -> Int\n  return n * 2\nend",
    );
    let base = tmp.path().join("base");
    write_package(&base, "@t/base", "0.1.0", &[]);
    write(
        &base.join("src/main.lm.md"),
        "pub cell ten() -> Int\n  return 10\nend",
    );

    // `wares add` takes registry names; with no constraint it picks the newest.
    ok(run(
        WARES,
        &app,
        &registry,
        &["add", "@t/util", "--path", "../util"],
    ));
    ok(run(WARES, &app, &registry, &["add", "@t/num-leaf"]));
    let manifest = std::fs::read_to_string(app.join("lumen.toml")).unwrap();
    assert!(manifest.contains("^1.0.0"), "{manifest}");

    // Give the published package something distinctive to import.
    let leaf = tmp.path().join("leaf");
    write_package(&leaf, "@t/num-leaf", "1.1.0", &[]);
    write(
        &leaf.join("src/main.lm.md"),
        "pub cell hundred() -> Int\n  return 100\nend",
    );
    registry.publish_dir(&leaf, "@t/num-leaf", "1.1.0");

    write(
        &app.join("src/main.lm.md"),
        "import util: eleven\nimport util.math: double\nimport num_leaf: hundred\n\ncell main() -> Int\n  return double(eleven()) + hundred()\nend",
    );

    let before = run(LUMEN, &app, &registry, &["check", "src/main.lm.md"]);
    assert!(!before.status.success());
    let stderr = String::from_utf8_lossy(&before.stderr);
    assert!(stderr.contains("run `wares install`"), "{stderr}");

    ok(run(WARES, &app, &registry, &["check"]));
    ok(run(WARES, &app, &registry, &["build"]));
    ok(run(WARES, &app, &registry, &["install"]));
    ok(run(LUMEN, &app, &registry, &["check", "src/main.lm.md"]));
    let out = ok(run(LUMEN, &app, &registry, &["run", "src/main.lm.md"]));
    assert!(out.contains("122"), "{out}");

    // Also from inside `src/`.
    ok(run(
        LUMEN,
        &app.join("src"),
        &registry,
        &["check", "main.lm.md"],
    ));

    // A dependency of a dependency is not importable without declaring it.
    write(
        &app.join("src/main.lm.md"),
        "import base: ten\n\ncell main() -> Int\n  return ten()\nend",
    );
    let out = run(LUMEN, &app, &registry, &["check", "src/main.lm.md"]);
    assert!(!out.status.success());
}
