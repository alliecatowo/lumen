//! Deterministic offline verification suite for `examples/`.
//!
//! Ensures every top-level `examples/*.lm.md` file is explicitly classified and
//! verified without touching external tools, network endpoints, or paid
//! providers:
//!
//! - All 22 runnable offline top-level examples + `examples/import_test/main.lm.md`
//!   must pass `lumen check`, `lumen run --no-jit`, and `lumen run` (default JIT)
//!   within a bounded timeout, with exact VM-vs-JIT output parity and meaningful
//!   expected output assertions.
//! - `examples/tests_demo.lm.md` (deliberately no-main) must pass `lumen check`
//!   and `lumen test`, and `examples/import_test/main.lm.md` must pass `lumen test`.
//! - All 8 tool/provider examples must pass `lumen check` (never executed).

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_INTERVAL: Duration = Duration::from_millis(25);
const MAX_CAPTURED_BYTES: usize = 1024 * 1024;

struct OfflineExampleCase {
    rel_path: &'static str,
    expected_fragments: &'static [&'static str],
}

/// All 22 runnable offline top-level `examples/*.lm.md` files and their
/// expected output fragments.
const OFFLINE_RUNNABLE_TOP_LEVEL: &[OfflineExampleCase] = &[
    OfflineExampleCase {
        rel_path: "calculator.lm.md",
        expected_fragments: &[
            "=== Calculator Demo ===",
            "15 + 7 = 22",
            "2^10 = 1024",
            "Result: 15",
            "Error: Division by zero",
            "Result: 256",
            "Error: Unknown operation",
        ],
    },
    OfflineExampleCase {
        rel_path: "data_pipeline.lm.md",
        expected_fragments: &[
            "Starting Data Pipeline...",
            "txs length: 3",
            "Total Volume (USD): 200.49",
            "Count: 2",
            "Average: 100.245",
        ],
    },
    OfflineExampleCase {
        rel_path: "expect_schema.lm.md",
        expected_fragments: &["User validated successfully", "Int validated successfully"],
    },
    OfflineExampleCase {
        rel_path: "fibonacci.lm.md",
        expected_fragments: &[
            "0, 1, 1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233, 377",
            "fib(20) = 6765",
        ],
    },
    OfflineExampleCase {
        rel_path: "hello.lm.md",
        expected_fragments: &[
            "Hello, world!",
            "Interpolation check: Hello, Lumen!",
            "Number check: 10",
        ],
    },
    OfflineExampleCase {
        rel_path: "intrinsics_test.lm.md",
        expected_fragments: &[
            "Trim: 'Hello World'",
            "Join: a-b-c",
            "Min(10, 5): 5",
            "ToInt '123': 123",
            "ToFloat '1.5': 1.5",
        ],
    },
    OfflineExampleCase {
        rel_path: "language_features.lm.md",
        expected_fragments: &[
            "=== Language Features Test ===",
            "45",
            "count = 5",
            "24",
            "120",
            "All tests passed!",
        ],
    },
    OfflineExampleCase {
        rel_path: "linked_list.lm.md",
        expected_fragments: &[
            "Building list: 1 -> 2 -> 3 -> Nil",
            "Length: 3",
            "Sum: 6",
            "Contains 2: true",
            "Contains 5: false",
            "Sum: 60",
            "Reversed: 3 -> [2, [1, []]]",
        ],
    },
    OfflineExampleCase {
        rel_path: "math_lib.lm.md",
        expected_fragments: &[
            "5! = 120",
            "10! = 3628800",
            "fib(15) = 610",
            "gcd(48, 18) = 6",
            "lcm(12, 18) = 36",
            "is_prime(97): true",
            "reverse_number(-678) = -876",
        ],
    },
    OfflineExampleCase {
        rel_path: "record_validation.lm.md",
        expected_fragments: &["0"],
    },
    OfflineExampleCase {
        rel_path: "role_interpolation.lm.md",
        expected_fragments: &[
            "assistant: I am Allie's assistant.",
            "system: Confirm Allie.",
        ],
    },
    OfflineExampleCase {
        rel_path: "role_repro.lm.md",
        expected_fragments: &["0"],
    },
    OfflineExampleCase {
        rel_path: "sorting.lm.md",
        expected_fragments: &[
            "=== Sorting Algorithms ===",
            "Min value: 11",
            "Max value: 90",
            "Selection sort result:\n11, 12, 22, 25, 34, 64, 90\nSorted: true",
            "Insertion sort result:\n11, 12, 22, 25, 34, 64, 90\nSorted: true",
            "After:  1, 2, 3",
        ],
    },
    OfflineExampleCase {
        rel_path: "state_machine.lm.md",
        expected_fragments: &[
            "=== Traffic Light State Machine ===",
            "Final state: YELLOW",
            "After red light: Stopped (count: 0)",
            "Continue on green: Moving (speed: 15)",
            "After yellow light: Waiting",
        ],
    },
    OfflineExampleCase {
        rel_path: "string_utils.lm.md",
        expected_fragments: &[
            "Capitalize: 'Hello world'",
            "Title case: 'Hello World'",
            "Word count: 5",
            "Truncated (10): 'This is...'",
            "Is palindrome: true",
            "Is palindrome: false",
        ],
    },
    OfflineExampleCase {
        rel_path: "syntax_sugar.lm.md",
        expected_fragments: &[
            "Pipe operator tests passed",
            "String interpolation tests passed",
            "Range expression tests passed",
            "All syntactic sugar tests passed!",
        ],
    },
    OfflineExampleCase {
        rel_path: "task_tracker.lm.md",
        expected_fragments: &[
            "=== Task Tracker Demo ===",
            "[1] Design database schema",
            "Priority: High | Status: Done",
            "[2] Write API documentation",
            "Priority: Medium | Status: In Progress",
            "[3] Update README",
            "Priority: Low | Status: Todo",
            "Todo: 1",
            "In Progress: 1",
            "Done: 1",
        ],
    },
    OfflineExampleCase {
        rel_path: "text_analyzer.lm.md",
        expected_fragments: &[
            "Total words: 9",
            "Character count: 43",
            "Average word length: ~4 chars",
            "' ' (space): 8",
            "'e': 3",
            "'t': 1",
            "'a': 1",
            "'o': 4",
            "Total words: 6",
            "Character count: 31",
            "Average word length: ~5 chars",
            "' ' (space): 5",
            "'a': 3",
            "'o': 1",
        ],
    },
    OfflineExampleCase {
        rel_path: "todo_manager.lm.md",
        expected_fragments: &[
            "Progress: 3/8 complete",
            "Critical: 2",
            "High:     3",
            "Medium:   2",
            "Low:      1",
            "Pending tasks (5):",
        ],
    },
    OfflineExampleCase {
        rel_path: "typecheck_pass.lm.md",
        expected_fragments: &[
            "It is open",
            "Checking res...",
            "OK: 100",
            "Done checking res",
        ],
    },
    OfflineExampleCase {
        rel_path: "wasm_hello.lm.md",
        expected_fragments: &["120"],
    },
    OfflineExampleCase {
        rel_path: "where_constraints.lm.md",
        expected_fragments: &["Account 1 created"],
    },
];

/// Multi-file offline import entrypoint outside the top-level listing.
const IMPORT_TEST_CASE: OfflineExampleCase = OfflineExampleCase {
    rel_path: "import_test/main.lm.md",
    expected_fragments: &["Hello, Alice!"],
};

/// Deliberately no-main top-level example verified via `lumen check` + `lumen test`.
const TEST_ONLY_TOP_LEVEL: &[&str] = &["tests_demo.lm.md"];

/// Tool/provider top-level examples verified via `lumen check` only (never executed).
const TOOL_CHECK_ONLY_TOP_LEVEL: &[&str] = &[
    "ai_chat.lm.md",
    "ai_native_features.lm.md",
    "code_reviewer.lm.md",
    "hello_ai.lm.md",
    "integration_test_crypto.lm.md",
    "integration_test_env.lm.md",
    "invoice_agent.lm.md",
    "mcp_demo.lm.md",
];

struct BoundedOutput {
    success: bool,
    status_code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn lumen_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lumen")
}

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

/// Drain a child stream completely so the child cannot deadlock on a full pipe,
/// while bounding in-memory retention to `MAX_CAPTURED_BYTES`.
fn spawn_stream_drainer<R: Read + Send + 'static>(mut reader: R) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut captured = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if captured.len() < MAX_CAPTURED_BYTES {
                        let remaining = MAX_CAPTURED_BYTES - captured.len();
                        let take = n.min(remaining);
                        captured.extend_from_slice(&buf[..take]);
                    }
                }
                Err(_) => break,
            }
        }
        captured
    })
}

fn run_lumen_bounded(args: &[&str], timeout: Duration) -> BoundedOutput {
    let mut child = Command::new(lumen_bin())
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn lumen CLI binary");

    let stdout_handle = spawn_stream_drainer(
        child
            .stdout
            .take()
            .expect("child stdout pipe should be available"),
    );
    let stderr_handle = spawn_stream_drainer(
        child
            .stderr
            .take()
            .expect("child stderr pipe should be available"),
    );

    let start = Instant::now();
    let status = loop {
        match child.try_wait().expect("failed to poll child process") {
            Some(status) => break status,
            None => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let stdout_bytes = stdout_handle.join().unwrap_or_default();
                    let stderr_bytes = stderr_handle.join().unwrap_or_default();
                    panic!(
                        "lumen {:?} timed out after {:?}\nstdout:\n{}\nstderr:\n{}",
                        args,
                        timeout,
                        String::from_utf8_lossy(&stdout_bytes),
                        String::from_utf8_lossy(&stderr_bytes)
                    );
                }
                thread::sleep(POLL_INTERVAL);
            }
        }
    };

    let stdout_bytes = stdout_handle.join().expect("stdout reader thread panicked");
    let stderr_bytes = stderr_handle.join().expect("stderr reader thread panicked");

    BoundedOutput {
        success: status.success(),
        status_code: status.code(),
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
    }
}

/// Remove ANSI CSI color escapes from CLI output for deterministic comparison.
fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            let _ = chars.next();
            for seq_ch in chars.by_ref() {
                if seq_ch.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Normalize `lumen run` output by stripping ANSI escapes.
fn normalize_run_stdout(raw: &str) -> String {
    strip_ansi(raw).lines().collect::<Vec<_>>().join("\n")
}

/// Stderr carries the status lines; drop only the timing / tiered-JIT footer
/// (`✓ Finished in ...`), which legitimately differs between VM and JIT.
fn normalize_run_stderr(raw: &str) -> String {
    strip_ansi(raw)
        .lines()
        .filter(|line| !line.trim_start().starts_with("✓ Finished in"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn verify_runnable_offline_case(dir: &Path, case: &OfflineExampleCase) {
    let path = dir.join(case.rel_path);
    assert!(
        path.is_file(),
        "expected offline example file to exist: {}",
        path.display()
    );
    let path_str = path.to_str().expect("example path must be valid UTF-8");

    let check = run_lumen_bounded(&["check", path_str], COMMAND_TIMEOUT);
    assert!(
        check.success,
        "lumen check failed for {} (code {:?}):\nstdout:\n{}\nstderr:\n{}",
        case.rel_path, check.status_code, check.stdout, check.stderr
    );

    let vm_run = run_lumen_bounded(&["run", "--no-jit", path_str], COMMAND_TIMEOUT);
    assert!(
        vm_run.success,
        "lumen run --no-jit failed for {} (code {:?}):\nstdout:\n{}\nstderr:\n{}",
        case.rel_path, vm_run.status_code, vm_run.stdout, vm_run.stderr
    );

    let jit_run = run_lumen_bounded(&["run", path_str], COMMAND_TIMEOUT);
    assert!(
        jit_run.success,
        "lumen run (JIT) failed for {} (code {:?}):\nstdout:\n{}\nstderr:\n{}",
        case.rel_path, jit_run.status_code, jit_run.stdout, jit_run.stderr
    );

    let vm_norm = normalize_run_stdout(&vm_run.stdout);
    let jit_norm = normalize_run_stdout(&jit_run.stdout);
    assert_eq!(
        vm_norm, jit_norm,
        "VM (--no-jit) and default JIT stdout diverged for {}",
        case.rel_path
    );
    assert_eq!(
        normalize_run_stderr(&vm_run.stderr),
        normalize_run_stderr(&jit_run.stderr),
        "VM (--no-jit) and default JIT stderr diverged for {}",
        case.rel_path
    );

    for fragment in case.expected_fragments {
        assert!(
            vm_norm.contains(fragment),
            "expected output for {} to contain {:?}\nactual normalized stdout:\n{}",
            case.rel_path,
            fragment,
            vm_norm
        );
    }
}

#[test]
fn top_level_examples_are_exhaustively_classified() {
    let dir = examples_dir();
    let mut discovered = BTreeSet::new();
    for entry in std::fs::read_dir(&dir).expect("failed to read examples directory") {
        let path = entry.expect("failed to read directory entry").path();
        if path.is_file() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.ends_with(".lm.md") {
                    discovered.insert(name.to_string());
                }
            }
        }
    }

    let mut classified = BTreeSet::new();
    for case in OFFLINE_RUNNABLE_TOP_LEVEL {
        assert!(
            classified.insert(case.rel_path.to_string()),
            "duplicate entry in OFFLINE_RUNNABLE_TOP_LEVEL: {}",
            case.rel_path
        );
    }
    for name in TEST_ONLY_TOP_LEVEL {
        assert!(
            classified.insert((*name).to_string()),
            "duplicate or overlapping entry in TEST_ONLY_TOP_LEVEL: {name}"
        );
    }
    for name in TOOL_CHECK_ONLY_TOP_LEVEL {
        assert!(
            classified.insert((*name).to_string()),
            "duplicate or overlapping entry in TOOL_CHECK_ONLY_TOP_LEVEL: {name}"
        );
    }

    let unclassified: Vec<_> = discovered.difference(&classified).collect();
    let missing_on_disk: Vec<_> = classified.difference(&discovered).collect();
    assert!(
        unclassified.is_empty() && missing_on_disk.is_empty(),
        "top-level examples/*.lm.md classification mismatch:\n  unclassified on disk: {unclassified:?}\n  listed but missing on disk: {missing_on_disk:?}"
    );
    assert_eq!(OFFLINE_RUNNABLE_TOP_LEVEL.len(), 22);
    assert_eq!(TEST_ONLY_TOP_LEVEL.len(), 1);
    assert_eq!(TOOL_CHECK_ONLY_TOP_LEVEL.len(), 8);
}

#[test]
fn offline_examples_check_and_run_with_vm_jit_parity() {
    let dir = examples_dir();
    for case in OFFLINE_RUNNABLE_TOP_LEVEL {
        verify_runnable_offline_case(&dir, case);
    }
    verify_runnable_offline_case(&dir, &IMPORT_TEST_CASE);
}

#[test]
fn offline_examples_test_runner_flows() {
    let dir = examples_dir();

    // Deliberately no-main test demo
    let tests_demo = dir.join("tests_demo.lm.md");
    let tests_demo_str = tests_demo.to_str().expect("utf8 path");

    let check = run_lumen_bounded(&["check", tests_demo_str], COMMAND_TIMEOUT);
    assert!(
        check.success,
        "lumen check failed for tests_demo.lm.md:\nstdout:\n{}\nstderr:\n{}",
        check.stdout, check.stderr
    );

    let test_out = run_lumen_bounded(&["test", tests_demo_str], COMMAND_TIMEOUT);
    assert!(
        test_out.success,
        "lumen test failed for tests_demo.lm.md:\nstdout:\n{}\nstderr:\n{}",
        test_out.stdout, test_out.stderr
    );
    let clean_demo = strip_ansi(&test_out.stdout);
    for expected in [
        "test_arithmetic",
        "test_string_length",
        "test_list_operations",
        "test_comparison",
        "4 passed",
        "0 failed",
    ] {
        assert!(
            clean_demo.contains(expected),
            "expected lumen test output for tests_demo.lm.md to contain {:?}\nstdout:\n{}",
            expected,
            clean_demo
        );
    }

    // Multi-file import_test/main.lm.md also defines a test_* cell
    let import_main = dir.join(IMPORT_TEST_CASE.rel_path);
    let import_main_str = import_main.to_str().expect("utf8 path");
    let import_test = run_lumen_bounded(&["test", import_main_str], COMMAND_TIMEOUT);
    assert!(
        import_test.success,
        "lumen test failed for import_test/main.lm.md:\nstdout:\n{}\nstderr:\n{}",
        import_test.stdout, import_test.stderr
    );
    let clean_import = strip_ansi(&import_test.stdout);
    for expected in ["test_user_creation", "1 passed", "0 failed"] {
        assert!(
            clean_import.contains(expected),
            "expected lumen test output for import_test/main.lm.md to contain {:?}\nstdout:\n{}",
            expected,
            clean_import
        );
    }
}

#[test]
fn tool_examples_pass_check_without_execution() {
    let dir = examples_dir();
    for rel in TOOL_CHECK_ONLY_TOP_LEVEL {
        let path = dir.join(rel);
        assert!(
            path.is_file(),
            "expected tool example to exist: {}",
            path.display()
        );
        let path_str = path.to_str().expect("utf8 path");
        let check = run_lumen_bounded(&["check", path_str], COMMAND_TIMEOUT);
        assert!(
            check.success,
            "lumen check failed for tool example {rel} (code {:?}):\nstdout:\n{}\nstderr:\n{}",
            check.status_code, check.stdout, check.stderr
        );
    }
}
