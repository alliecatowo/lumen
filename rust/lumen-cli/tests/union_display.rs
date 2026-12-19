//! End-to-end resolved union/enum display conformance and VM/JIT parity tests.
//!
//! Verifies that `lumen run --no-jit` (VM) and default `lumen run` (tiered JIT)
//! format enum/union variants with resolved tag names (never `<union:N>`) across
//! `print`, `to_string`, string interpolation, `format`, `emit`, direct `main()`
//! return, multi-module imports, and runtime error diagnostics, while preserving
//! zero formatting drift on all control types.

mod common;

use common::TempDir;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn lumen_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lumen")
}

fn run_lumen(args: &[&str], cwd: &Path) -> Output {
    let mut child = Command::new(lumen_bin())
        .args(args)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn lumen CLI binary");

    let mut stdout_pipe = child.stdout.take().expect("capture lumen stdout");
    let mut stderr_pipe = child.stderr.take().expect("capture lumen stderr");

    let stdout_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        buf
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll lumen CLI status") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("lumen {args:?} timed out after 15s");
        }
        std::thread::sleep(Duration::from_millis(10));
    };

    let stdout = stdout_thread.join().expect("join stdout reader");
    let stderr = stderr_thread.join().expect("join stderr reader");
    Output {
        status,
        stdout,
        stderr,
    }
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            if matches!(chars.peek(), Some('[')) {
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

/// Extract deterministic program output (printed/emitted lines + return value)
/// from `lumen run` stdout, stripping ANSI escapes, CRLF, and CLI status lines.
fn program_output(stdout: &str) -> String {
    let clean = strip_ansi(stdout).replace("\r\n", "\n");
    let lines: Vec<&str> = clean
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            !trimmed.starts_with("Compiling ")
                && !trimmed.starts_with("Running ")
                && !trimmed.contains("Finished in ")
        })
        .collect();
    lines.join("\n").trim().to_string()
}

fn check_file(file: &Path, cwd: &Path) -> (bool, String, String) {
    let path_str = file.to_str().expect("utf8 path");
    let out = run_lumen(&["check", path_str], cwd);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn run_file(file: &Path, cwd: &Path, no_jit: bool) -> (bool, String, String) {
    let path_str = file.to_str().expect("utf8 path");
    let out = if no_jit {
        run_lumen(&["run", "--no-jit", path_str], cwd)
    } else {
        run_lumen(&["run", path_str], cwd)
    };
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn write_fixture(dir: &Path, rel_path: &str, content: &str) -> PathBuf {
    let path = dir.join(rel_path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create fixture parent dir");
    }
    std::fs::write(&path, content).expect("write fixture file");
    path
}

fn assert_check_and_run_parity(file: &Path, cwd: &Path, expected_output: &str) {
    let (check_ok, check_stdout, check_stderr) = check_file(file, cwd);
    assert!(
        check_ok,
        "lumen check failed for {}:\nstdout:\n{check_stdout}\nstderr:\n{check_stderr}",
        file.display()
    );

    let (vm_ok, vm_stdout, vm_stderr) = run_file(file, cwd, true);
    assert!(
        vm_ok,
        "lumen run --no-jit failed for {}:\nstdout:\n{vm_stdout}\nstderr:\n{vm_stderr}",
        file.display()
    );
    assert!(
        !vm_stdout.contains("<union:") && !vm_stderr.contains("<union:"),
        "unresolved <union: tag leaked in VM output for {}:\nstdout:\n{vm_stdout}\nstderr:\n{vm_stderr}",
        file.display()
    );

    let (jit_ok, jit_stdout, jit_stderr) = run_file(file, cwd, false);
    assert!(
        jit_ok,
        "lumen run (JIT) failed for {}:\nstdout:\n{jit_stdout}\nstderr:\n{jit_stderr}",
        file.display()
    );
    assert!(
        !jit_stdout.contains("<union:") && !jit_stderr.contains("<union:"),
        "unresolved <union: tag leaked in JIT output for {}:\nstdout:\n{jit_stdout}\nstderr:\n{jit_stderr}",
        file.display()
    );

    let vm_out = program_output(&vm_stdout);
    let jit_out = program_output(&jit_stdout);
    assert_eq!(
        vm_out,
        jit_out,
        "VM (--no-jit) and JIT stdout diverged for {}:\nVM:\n{vm_out}\nJIT:\n{jit_out}",
        file.display()
    );
    assert_eq!(
        vm_out,
        expected_output,
        "unexpected program output for {}:\nactual:\n{vm_out}\nexpected:\n{expected_output}",
        file.display()
    );
}

#[test]
fn union_display_all_channels_and_vm_jit_parity() {
    let tmp = TempDir::new("union-display-channels");
    let file = write_fixture(
        tmp.path(),
        "channels.lm.md",
        r#"```lumen
record Pt
  x: Int
  y: Int
end

enum Shape
  Circle(radius: Float)
  Msg(code: Int, text: String)
  Point
  Wrap(Pt)
  On(Int)
end

enum Node
  Cons(value: Int, next: Node)
  Nil
end

cell main() -> Shape / {emit}
  let c = Circle(radius: 5.0)
  let m = Msg(code: 200, text: "hi")
  let p: Shape = Point
  let w = Wrap(Pt(x: 1, y: 2))
  let o = On(7)
  let xs = Cons(value: 1, next: Cons(value: 2, next: Nil))
  let list_v: list[Shape] = [c, p]
  let tuple_v = (c, w)

  print(c)
  print(m)
  print(p)
  print(w)
  print(o)
  print(xs)
  print(list_v)
  print(tuple_v)

  print(to_string(c))
  print(to_string(m))
  print(to_string(p))
  print(to_string(w))
  print(to_string(o))
  print(to_string(xs))

  print("interp:{c}|{m}|{p}|{w}|{o}|{xs}")
  print(format("fmt:{}|{}|{}|{}|{}|{}", c, m, p, w, o, xs))
  print(format("nest:{}|{}", list_v, tuple_v))

  emit c
  emit m
  emit p

  return c
end
```
"#,
    );

    let expected = [
        "Circle(radius: 5.0)",
        "Msg(code: 200, text: \"hi\")",
        "Point",
        "Wrap(Pt(x: 1, y: 2))",
        "On(7)",
        "Cons(next: Cons(next: Nil, value: 2), value: 1)",
        "[Circle(radius: 5.0), Point]",
        "(Circle(radius: 5.0), Wrap(Pt(x: 1, y: 2)))",
        "Circle(radius: 5.0)",
        "Msg(code: 200, text: \"hi\")",
        "Point",
        "Wrap(Pt(x: 1, y: 2))",
        "On(7)",
        "Cons(next: Cons(next: Nil, value: 2), value: 1)",
        "interp:Circle(radius: 5.0)|Msg(code: 200, text: \"hi\")|Point|Wrap(Pt(x: 1, y: 2))|On(7)|Cons(next: Cons(next: Nil, value: 2), value: 1)",
        "fmt:Circle(radius: 5.0)|Msg(code: 200, text: \"hi\")|Point|Wrap(Pt(x: 1, y: 2))|On(7)|Cons(next: Cons(next: Nil, value: 2), value: 1)",
        "nest:[Circle(radius: 5.0), Point]|(Circle(radius: 5.0), Wrap(Pt(x: 1, y: 2)))",
        "Circle(radius: 5.0)",
        "Msg(code: 200, text: \"hi\")",
        "Point",
        "",
        "Circle(radius: 5.0)",
    ]
    .join("\n");

    assert_check_and_run_parity(&file, tmp.path(), &expected);
}

#[test]
fn control_types_and_zero_formatting_drift_vm_jit_parity() {
    let tmp = TempDir::new("union-display-controls");
    let file = write_fixture(
        tmp.path(),
        "controls.lm.md",
        r#"```lumen
record Pt
  x: Int
  y: Int
end

record Label
  name: String
  id: Int
end

cell make_ok() -> result[String, String]
  return ok("hello")
end

cell make_err() -> result[String, String]
  return err("boom")
end

cell pick_untagged(use_str: Bool) -> Int | String
  if use_str
    return "hi"
  end
  return 99
end

cell main() -> String
  let n: Null = null
  let bt: Bool = true
  let bf: Bool = false
  let i: Int = 42
  let f: Float = 5.0
  let s: String = "hello"
  let xs: list[String] = ["a", "b"]
  let m: map[String, String] = {"a": "one", "b": "two"}
  let pt = Pt(x: 1, y: 2)
  let lbl = Label(name: "ok", id: 7)
  let r_ok = make_ok()
  let r_err = make_err()
  let u_str: Int | String = pick_untagged(true)
  let u_int: Int | String = pick_untagged(false)

  print(n)
  print(bt)
  print(bf)
  print(i)
  print(f)
  print(s)
  print(xs)
  print(m)
  print(pt)
  print(lbl)
  print(r_ok)
  print(r_err)
  print(u_str)
  print(u_int)

  return "{s}|{u_str}|{r_ok}|{r_err}"
end
```
"#,
    );

    let expected = [
        "null",
        "true",
        "false",
        "42",
        "5.0",
        "hello",
        "[\"a\", \"b\"]",
        "{\"a\": \"one\", \"b\": \"two\"}",
        "Pt(x: 1, y: 2)",
        "Label(id: 7, name: \"ok\")",
        "ok(\"hello\")",
        "err(\"boom\")",
        "hi",
        "99",
        "",
        "hello|hi|ok(\"hello\")|err(\"boom\")",
    ]
    .join("\n");

    assert_check_and_run_parity(&file, tmp.path(), &expected);
}

#[test]
fn multi_module_imported_enum_display_vm_jit_parity() {
    let tmp = TempDir::new("union-display-multimod");

    write_fixture(
        tmp.path(),
        "shapes.lm.md",
        r#"```lumen
pub record Pt
  x: Int
  y: Int
end

pub enum Shape
  Circle(radius: Float)
  Msg(code: Int, text: String)
  Point
end

pub enum Holder
  Wrap(Pt)
end

pub cell make_circle(r: Float) -> Shape
  return Shape.Circle(radius: r)
end
```
"#,
    );

    let entry = write_fixture(
        tmp.path(),
        "main.lm.md",
        r#"```lumen
import shapes: Shape, Pt, Holder, make_circle

record LocalBias
  alpha: String
  beta: Int
end

cell main() -> Holder
  let _bias = LocalBias(alpha: "shift", beta: 1)
  let c = make_circle(5.0)
  let m = Shape.Msg(code: 201, text: "created")
  let p: Shape = Shape.Point
  let h = Holder.Wrap(Pt(x: 3, y: 4))

  print(c)
  print(m)
  print(p)
  print(h)
  print("mod:{c}|{m}|{p}|{h}")

  return h
end
```
"#,
    );

    let expected = [
        "Circle(radius: 5.0)",
        "Msg(code: 201, text: \"created\")",
        "Point",
        "Wrap(Pt(x: 3, y: 4))",
        "mod:Circle(radius: 5.0)|Msg(code: 201, text: \"created\")|Point|Wrap(Pt(x: 3, y: 4))",
        "",
        "Wrap(Pt(x: 3, y: 4))",
    ]
    .join("\n");

    assert_check_and_run_parity(&entry, tmp.path(), &expected);
}

#[test]
fn error_path_diagnostics_resolve_union_variants_and_reject_invalid_code() {
    let tmp = TempDir::new("union-display-errors");

    // 1. Runtime error diagnostics (assert_eq) must resolve union variant names
    //    and never leak `<union:` in either VM or JIT mode.
    let assert_cases = [
        (
            "assert_circle_point.lm.md",
            r#"```lumen
enum Shape
  Circle(radius: Float)
  Point
end

cell main() -> Null
  assert_eq(Circle(radius: 1.0), Point)
  return null
end
```
"#,
            "assert_eq failed: Circle(radius: 1.0) != Point",
        ),
        (
            "assert_msg_point.lm.md",
            r#"```lumen
enum Shape
  Msg(code: Int, text: String)
  Point
end

cell main() -> Null
  assert_eq(Msg(code: 404, text: "missing"), Point)
  return null
end
```
"#,
            "assert_eq failed: Msg(code: 404, text: \"missing\") != Point",
        ),
    ];

    for (name, src, expected_diag) in assert_cases {
        let file = write_fixture(tmp.path(), name, src);
        let (check_ok, check_stdout, check_stderr) = check_file(&file, tmp.path());
        assert!(
            check_ok,
            "lumen check should succeed for {name}:\nstdout:\n{check_stdout}\nstderr:\n{check_stderr}"
        );

        for no_jit in [true, false] {
            let mode = if no_jit { "VM (--no-jit)" } else { "JIT" };
            let (ok, stdout, stderr) = run_file(&file, tmp.path(), no_jit);
            assert!(
                !ok,
                "expected non-zero exit in {mode} for {name}\nstdout:\n{stdout}\nstderr:\n{stderr}"
            );
            let combined = strip_ansi(&format!("{stdout}\n{stderr}")).replace("\r\n", "\n");
            assert!(
                combined.contains(expected_diag),
                "expected {mode} diagnostic for {name} to contain {expected_diag:?}, got:\n{combined}"
            );
            assert!(
                !combined.contains("<union:"),
                "unresolved <union: tag leaked in {mode} diagnostic for {name}:\n{combined}"
            );
        }
    }

    // 2. Compile-time private import rejection.
    write_fixture(
        tmp.path(),
        "secret_shapes.lm.md",
        r#"```lumen
enum HiddenShape
  Dot
end
```
"#,
    );
    let private_import = write_fixture(
        tmp.path(),
        "bad_private_import.lm.md",
        r#"```lumen
import secret_shapes: HiddenShape

cell main() -> HiddenShape
  return HiddenShape.Dot
end
```
"#,
    );
    let (priv_ok, priv_stdout, priv_stderr) = check_file(&private_import, tmp.path());
    assert!(
        !priv_ok,
        "importing private enum must fail check\nstdout:\n{priv_stdout}\nstderr:\n{priv_stderr}"
    );

    // 3. Compile-time variant field type mismatch rejection.
    let bad_field_type = write_fixture(
        tmp.path(),
        "bad_variant_field.lm.md",
        r#"```lumen
enum Shape
  Circle(radius: Float)
end

cell main() -> Shape
  return Circle(radius: "not-a-float")
end
```
"#,
    );
    let (type_ok, type_stdout, type_stderr) = check_file(&bad_field_type, tmp.path());
    assert!(
        !type_ok,
        "wrong named-variant field type must fail check\nstdout:\n{type_stdout}\nstderr:\n{type_stderr}"
    );
    let type_combined = strip_ansi(&format!("{type_stdout}\n{type_stderr}")).replace("\r\n", "\n");
    assert!(
        type_combined.contains("Float") && type_combined.contains("String"),
        "expected type mismatch diagnostic mentioning Float and String, got:\n{type_combined}"
    );
}

#[test]
fn same_tag_positional_record_preserves_outer_tag() {
    // `SameWrap.Pt(Pt(x: 1, y: 2))` is a positional enum variant (`OpCode::NewUnion`,
    // `is_named_fields = false`) wrapping a record whose `type_name` equals the tag `"Pt"`.
    // It must format as `Pt(Pt(x: 1, y: 2))` across every display channel in both VM and JIT.
    let tmp = TempDir::new("union-display-same-tag");
    let file = write_fixture(
        tmp.path(),
        "same_tag.lm.md",
        r#"```lumen
record Pt
  x: Int
  y: Int
end

enum SameWrap
  Pt(Pt)
end

cell main() -> SameWrap / {emit}
  let wrapped = SameWrap.Pt(Pt(x: 1, y: 2))
  print(wrapped)
  print(to_string(wrapped))
  print("val:{wrapped}")
  print(format("fmt:{}", wrapped))
  emit wrapped
  return wrapped
end
```
"#,
    );

    let expected = [
        "Pt(Pt(x: 1, y: 2))",
        "Pt(Pt(x: 1, y: 2))",
        "val:Pt(Pt(x: 1, y: 2))",
        "fmt:Pt(Pt(x: 1, y: 2))",
        "Pt(Pt(x: 1, y: 2))",
        "",
        "Pt(Pt(x: 1, y: 2))",
    ]
    .join("\n");

    assert_check_and_run_parity(&file, tmp.path(), &expected);
}

#[test]
fn same_program_coexisting_named_and_positional_same_tag_variants() {
    // In the same program, `NamedShape.Pt(x: 1, y: 2)` (`OpCode::NewNamedUnion`) must format
    // as `Pt(x: 1, y: 2)` while `PosWrap.Pt(Pt(x: 1, y: 2))` (`OpCode::NewUnion`) must format
    // as `Pt(Pt(x: 1, y: 2))` across every output channel in both VM and JIT.
    let tmp = TempDir::new("union-display-coexist-pt");
    let file = write_fixture(
        tmp.path(),
        "coexist_pt.lm.md",
        r#"```lumen
record Pt
  x: Int
  y: Int
end

enum NamedShape
  Pt(x: Int, y: Int)
end

enum PosWrap
  Pt(Pt)
end

cell main() -> (NamedShape, PosWrap) / {emit}
  let named = NamedShape.Pt(x: 1, y: 2)
  let pos = PosWrap.Pt(Pt(x: 1, y: 2))
  print(named)
  print(pos)
  print(to_string(named))
  print(to_string(pos))
  print("interp:{named}|{pos}")
  print(format("fmt:{}|{}", named, pos))
  emit named
  emit pos
  return (named, pos)
end
```
"#,
    );

    let expected = [
        "Pt(x: 1, y: 2)",
        "Pt(Pt(x: 1, y: 2))",
        "Pt(x: 1, y: 2)",
        "Pt(Pt(x: 1, y: 2))",
        "interp:Pt(x: 1, y: 2)|Pt(Pt(x: 1, y: 2))",
        "fmt:Pt(x: 1, y: 2)|Pt(Pt(x: 1, y: 2))",
        "Pt(x: 1, y: 2)",
        "Pt(Pt(x: 1, y: 2))",
        "",
        "(Pt(x: 1, y: 2), Pt(Pt(x: 1, y: 2)))",
    ]
    .join("\n");

    assert_check_and_run_parity(&file, tmp.path(), &expected);
}
