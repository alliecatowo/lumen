//! End-to-end CLI regression tests for multi-file showcase and import examples.
//!
//! Verifies:
//! 1. `examples/showcase/{main,minimal,utils}.lm.md` type-check cleanly and
//!    produce identical normalized stdout under VM (`--no-jit`) and default JIT
//!    execution.
//! 2. `examples/import_test/main.lm.md` checks, runs with VM/JIT parity, and
//!    passes `lumen test`, while negative import fixtures and private `type`
//!    alias imports are rejected by `lumen check`.

mod common;

use common::TempDir;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const CLI_TIMEOUT: Duration = Duration::from_secs(15);

fn lumen_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lumen")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("lumen-cli manifest dir should have rust/ parent")
        .parent()
        .expect("rust/ dir should have repository root parent")
        .to_path_buf()
}

struct CliOutput {
    success: bool,
    exit_code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run_lumen(args: &[&str], cwd: &Path) -> CliOutput {
    let mut child = Command::new(lumen_bin())
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("failed to spawn lumen CLI with args {args:?}: {e}"));

    let mut child_stdout = child.stdout.take().expect("piped stdout");
    let mut child_stderr = child.stderr.take().expect("piped stderr");

    let stdout_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = child_stdout.read_to_end(&mut buf);
        buf
    });
    let stderr_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = child_stderr.read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + CLI_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let stdout =
                        String::from_utf8_lossy(&stdout_handle.join().unwrap_or_default())
                            .into_owned();
                    let stderr =
                        String::from_utf8_lossy(&stderr_handle.join().unwrap_or_default())
                            .into_owned();
                    panic!(
                        "lumen CLI timed out after {}s for args {args:?} in {}:\nstdout:\n{stdout}\nstderr:\n{stderr}",
                        CLI_TIMEOUT.as_secs(),
                        cwd.display()
                    );
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_handle.join();
                let _ = stderr_handle.join();
                panic!("failed while waiting for lumen CLI with args {args:?}: {e}");
            }
        }
    };

    let stdout_bytes = stdout_handle
        .join()
        .expect("stdout reader thread should not panic");
    let stderr_bytes = stderr_handle
        .join()
        .expect("stderr reader thread should not panic");

    CliOutput {
        success: status.success(),
        exit_code: status.code(),
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
    }
}

fn strip_ansi_csi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn normalize_run_stdout(raw_stdout: &str) -> String {
    let stripped = strip_ansi_csi(raw_stdout);
    let kept: Vec<&str> = stripped
        .lines()
        .filter(|line| !line.trim_start().starts_with("✓ Finished in "))
        .collect();
    kept.join("\n")
}

fn assert_check_and_run_vm_jit_parity(file: &Path, cwd: &Path, expected_fragments: &[&str]) {
    let file_arg = file.to_str().expect("fixture path should be valid UTF-8");

    let check = run_lumen(&["check", file_arg], cwd);
    assert!(
        check.success,
        "lumen check failed for {} (exit={:?}):\nstdout:\n{}\nstderr:\n{}",
        file.display(),
        check.exit_code,
        check.stdout,
        check.stderr
    );

    let vm_run = run_lumen(&["run", "--no-jit", file_arg], cwd);
    assert!(
        vm_run.success,
        "lumen run --no-jit failed for {} (exit={:?}):\nstdout:\n{}\nstderr:\n{}",
        file.display(),
        vm_run.exit_code,
        vm_run.stdout,
        vm_run.stderr
    );

    let jit_run = run_lumen(&["run", file_arg], cwd);
    assert!(
        jit_run.success,
        "lumen run (JIT) failed for {} (exit={:?}):\nstdout:\n{}\nstderr:\n{}",
        file.display(),
        jit_run.exit_code,
        jit_run.stdout,
        jit_run.stderr
    );

    let vm_norm = normalize_run_stdout(&vm_run.stdout);
    let jit_norm = normalize_run_stdout(&jit_run.stdout);
    assert_eq!(
        vm_norm,
        jit_norm,
        "VM and JIT normalized stdout diverged for {}:\n--- VM ---\n{vm_norm}\n--- JIT ---\n{jit_norm}",
        file.display()
    );

    for fragment in expected_fragments {
        assert!(
            vm_norm.contains(fragment),
            "expected normalized stdout for {} to contain {fragment:?}\nnormalized stdout:\n{vm_norm}",
            file.display()
        );
    }
}

#[test]
fn showcase_multi_file_examples_check_and_run_vm_jit_parity() {
    let root = repo_root();

    assert_check_and_run_vm_jit_parity(
        &root.join("examples/showcase/main.lm.md"),
        &root,
        &[
            "Showcase Sprint | done 2/4",
            "completed points: 8",
            "focus: Wire import statements",
            "[x] Define module layout (3 pts)",
            "[x] Wire import statements (5 pts)",
            "[ ] Add runtime smoke checks (3 pts)",
            "[ ] Refresh showcase README (2 pts)",
        ],
    );

    assert_check_and_run_vm_jit_parity(
        &root.join("examples/showcase/minimal.lm.md"),
        &root,
        &["M-1: Minimal import demo"],
    );

    assert_check_and_run_vm_jit_parity(
        &root.join("examples/showcase/utils.lm.md"),
        &root,
        &["[ ] utility smoke test"],
    );
}

#[test]
fn import_test_example_and_private_type_alias_enforcement() {
    let root = repo_root();
    let import_main = root.join("examples/import_test/main.lm.md");

    assert_check_and_run_vm_jit_parity(&import_main, &root, &["Hello, Alice!"]);

    let test_out = run_lumen(
        &[
            "test",
            import_main
                .to_str()
                .expect("import_test main path should be valid UTF-8"),
        ],
        &root,
    );
    assert!(
        test_out.success,
        "lumen test failed for {} (exit={:?}):\nstdout:\n{}\nstderr:\n{}",
        import_main.display(),
        test_out.exit_code,
        test_out.stdout,
        test_out.stderr
    );
    let stripped_test_stdout = strip_ansi_csi(&test_out.stdout);
    assert!(
        stripped_test_stdout.contains("1 passed"),
        "expected `lumen test` stdout for {} to contain \"1 passed\":\n{stripped_test_stdout}",
        import_main.display()
    );

    for rel_fixture in [
        "examples/import_test/missing_import.lm.md",
        "examples/import_test/circular_a.lm.md",
    ] {
        let fixture = root.join(rel_fixture);
        let check = run_lumen(
            &[
                "check",
                fixture
                    .to_str()
                    .expect("negative fixture path should be valid UTF-8"),
            ],
            &root,
        );
        assert!(
            !check.success,
            "expected lumen check to fail for negative fixture {} (exit={:?}):\nstdout:\n{}\nstderr:\n{}",
            fixture.display(),
            check.exit_code,
            check.stdout,
            check.stderr
        );
    }

    // Verify private `type` alias visibility enforcement stays intact globally.
    let tmp = TempDir::new("showcase-private-type-alias");
    let priv_mod = tmp.path().join("priv_mod.lm.md");
    std::fs::write(
        &priv_mod,
        r#"# Private Type Alias Module

```lumen
type SecretId = String
pub type PublicId = String
```
"#,
    )
    .expect("write priv_mod.lm.md");

    let consumer = tmp.path().join("consumer.lm.md");
    std::fs::write(
        &consumer,
        r#"# Private Type Alias Consumer

```lumen
import priv_mod: SecretId

cell main() -> SecretId
  return "blocked"
end
```
"#,
    )
    .expect("write consumer.lm.md");

    let priv_check = run_lumen(
        &[
            "check",
            consumer
                .to_str()
                .expect("consumer path should be valid UTF-8"),
        ],
        tmp.path(),
    );
    assert!(
        !priv_check.success,
        "expected lumen check to reject importing private type alias SecretId (exit={:?}):\nstdout:\n{}\nstderr:\n{}",
        priv_check.exit_code,
        priv_check.stdout,
        priv_check.stderr
    );
    let combined = strip_ansi_csi(&format!("{}\n{}", priv_check.stdout, priv_check.stderr));
    assert!(
        combined.contains("is private in module"),
        "expected diagnostic containing \"is private in module\", got:\n{combined}"
    );
}
