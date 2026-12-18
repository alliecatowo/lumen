mod common;

use common::TempDir;
use std::{fs, process::Command};

#[test]
fn diagnostics_follow_nested_markdown_imports_in_text_and_json() {
    let dir = TempDir::new("import-location");
    for (name, body) in [
        ("main", "import middle: *"),
        ("middle", "import leaf: *"),
        ("leaf", "import broken: name,"),
    ] {
        fs::write(
            dir.path().join(format!("{name}.lm.md")),
            format!("# {name}\n\n```lumen\n{body}\n```\n"),
        )
        .unwrap();
    }
    let check = |format: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_lumen"))
            .args(["check", "main.lm.md", "--output-format", format])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        output
    };
    let text = String::from_utf8(check("text").stderr).unwrap();
    assert!(
        text.contains("leaf.lm.md:4:") && text.contains("import broken: name,"),
        "{text}"
    );
    let result: serde_json::Value = serde_json::from_slice(&check("json").stdout).unwrap();
    let diagnostic = &result["results"][0]["diagnostics"][0];
    assert_eq!(diagnostic["file"], "leaf.lm.md");
    assert_eq!(diagnostic["line"], 4);
    let xml = String::from_utf8(check("junit").stdout).unwrap();
    assert!(xml.contains("leaf.lm.md:4:"), "{xml}");
    fs::write(dir.path().join("leaf.lm.md"), "# Empty module\n").unwrap();
    fs::write(
        dir.path().join("main.lm.md"),
        "```lumen\nimport leaf: *\nimport missing: *\n```\n",
    )
    .unwrap();
    let missing = String::from_utf8(check("text").stderr).unwrap();
    assert!(
        missing.contains("main.lm.md:3") && missing.contains("missing"),
        "{missing}"
    );
    fs::write(
        dir.path().join("main.lm.md"),
        "```lumen\nimport bad: name,\n```\n",
    )
    .unwrap();
    let local = String::from_utf8(check("text").stderr).unwrap();
    assert!(local.contains("main.lm.md:2:"), "{local}");
}
