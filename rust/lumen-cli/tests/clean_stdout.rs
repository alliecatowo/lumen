//! Status lines must go to stderr so that stdout carries only program data.

mod common;

use common::TempDir;
use std::path::Path;
use std::process::{Command, Output};

fn lumen(args: &[&str], cwd: &Path) -> Output {
    let out = Command::new(env!("CARGO_BIN_EXE_lumen"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to run lumen");
    assert!(
        out.status.success(),
        "lumen {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

const PROGRAM: &str = r#"cell main() -> String
  print("{\"ok\":true}")
  return "done"
end
"#;

#[test]
fn run_stdout_is_exactly_the_program_output() {
    let dir = TempDir::new("clean_stdout_run");
    std::fs::write(dir.path().join("p.lm"), PROGRAM).unwrap();

    for args in [&["run", "p.lm"][..], &["run", "--no-jit", "p.lm"]] {
        let out = lumen(args, dir.path());
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "{\"ok\":true}\ndone\n",
            "args: {args:?}"
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        for status in ["Compiling", "Running", "Finished in"] {
            assert!(stderr.contains(status), "missing {status}: {stderr}");
        }
    }
}

#[test]
fn traced_run_and_trace_show_keep_status_off_stdout() {
    let dir = TempDir::new("clean_stdout_trace");
    std::fs::write(dir.path().join("p.lm"), PROGRAM).unwrap();

    let out = lumen(&["run", "--trace-dir", "traces", "p.lm"], dir.path());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "{\"ok\":true}\ndone\n"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    let run_id = stderr
        .lines()
        .find(|line| line.contains("trace:"))
        .and_then(|line| line.split_whitespace().last())
        .expect("trace run id on stderr");

    let shown = lumen(
        &[
            "trace",
            "show",
            run_id,
            "--trace-dir",
            // `run --trace-dir X` writes under X/trace.
            "traces/trace",
            "--verify-chain",
        ],
        dir.path(),
    );
    let stdout = String::from_utf8_lossy(&shown.stdout);
    let events = serde_json::Deserializer::from_str(&stdout)
        .into_iter::<serde_json::Value>()
        .collect::<Result<Vec<_>, _>>()
        .expect("stdout is a pure JSON event stream");
    assert!(!events.is_empty());
}
