//! Lexical block-scoping conformance and VM/JIT parity integration tests.
//!
//! Exercises `lumen check`, `lumen run --no-jit` (VM), and default `lumen run`
//! (tiered JIT) on deterministic local fixtures to verify that lexical
//! block-scoped bindings in `if`/`else`/`else if`, `while`, `for`, `loop`,
//! closures, comprehensions, `defer`, `match`, `when`, block expressions, and
//! `try ... else` preserve outer bindings, isolate inner shadows, and enforce
//! compile-time scope and mutability diagnostics identically across modes.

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

    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll lumen CLI status") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("lumen {args:?} timed out after 30s");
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

/// Extract deterministic program output (printed lines + return value) from
/// `lumen run` stdout, stripping ANSI escapes, CRLF, and CLI timing/JIT status lines.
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

    let (jit_ok, jit_stdout, jit_stderr) = run_file(file, cwd, false);
    assert!(
        jit_ok,
        "lumen run (JIT) failed for {}:\nstdout:\n{jit_stdout}\nstderr:\n{jit_stderr}",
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

fn assert_check_fails(file: &Path, cwd: &Path, expected_fragments: &[&str]) {
    let (ok, stdout, stderr) = check_file(file, cwd);
    assert!(
        !ok,
        "expected lumen check to fail for {}:\nstdout:\n{stdout}\nstderr:\n{stderr}",
        file.display()
    );
    let combined = strip_ansi(&format!("{stdout}\n{stderr}")).replace("\r\n", "\n");
    for fragment in expected_fragments {
        assert!(
            combined.contains(fragment),
            "expected diagnostic for {} to contain {:?}, got:\n{combined}",
            file.display(),
            fragment
        );
    }
}

#[test]
fn if_else_and_elif_shadowing_preserves_outer_bindings() {
    let tmp = TempDir::new("block-scope-if-else");
    let file = write_fixture(
        tmp.path(),
        "if_else_elif.lm",
        r#"cell untaken_if() -> Int
  let x = 10
  if false
    let x = 99
  end
  return x
end

cell taken_if() -> Int
  let x = 10
  if true
    let x = 99
  end
  return x
end

cell if_else_both_shadow(cond: Bool) -> Int
  let x = 10
  let mut seen = 0
  if cond
    let x = 99
    seen = x
  else
    let x = 77
    seen = x
  end
  return seen * 100 + x
end

cell else_reads_outer_after_then_shadow(cond: Bool) -> Int
  let x = 10
  let mut out = 0
  if cond
    let x = 99
    out = x
  else
    out = x
  end
  return out * 100 + x
end

cell elif_chain(branch: Int) -> Int
  let x = 10
  let mut out = 0
  if branch == 1
    let x = 1
    out = x
  else if branch == 2
    out = x + 5
    let x = 2
  else
    let x = 3
    out = x
  end
  return out * 100 + x
end

cell elif_fallthrough(branch: Int) -> Int
  let x = 10
  if branch == 1
    let x = 1
  else if branch == 2
    let x = 2
  else
    let x = 3
  end
  return x
end

cell cross_type_shadow() -> Int
  let x = 1
  if true
    let x = "s"
    print(x)
  end
  return x + 1
end

cell self_ref_shadow() -> Int
  let x = 10
  if true
    let x = x + 5
    print(x)
  end
  return x
end

cell main() -> String
  let a = untaken_if()
  let b = taken_if()
  let c1 = if_else_both_shadow(true)
  let c2 = if_else_both_shadow(false)
  let d1 = else_reads_outer_after_then_shadow(true)
  let d2 = else_reads_outer_after_then_shadow(false)
  let e1 = elif_chain(1)
  let e2 = elif_chain(2)
  let e3 = elif_chain(3)
  let f1 = elif_fallthrough(1)
  let f2 = elif_fallthrough(2)
  let f3 = elif_fallthrough(3)
  let g = cross_type_shadow()
  let h = self_ref_shadow()
  return "{a}|{b}|{c1}|{c2}|{d1}|{d2}|{e1}|{e2}|{e3}|{f1}|{f2}|{f3}|{g}|{h}"
end
"#,
    );

    assert_check_and_run_parity(
        &file,
        tmp.path(),
        "s\n15\n\n10|10|9910|7710|9910|1010|110|1510|310|10|10|10|2|10",
    );
}

#[test]
fn while_for_and_loop_shadowing_with_break_continue_and_outer_mut() {
    let tmp = TempDir::new("block-scope-loops");
    let file = write_fixture(
        tmp.path(),
        "loops_and_mut.lm",
        r#"cell while_zero_iter() -> Int
  let x = 10
  while false
    let x = 99
  end
  return x
end

cell while_multi_iter() -> Int
  let x = 10
  let mut sum = 0
  let mut i = 0
  while i < 3
    sum = sum + x
    let x = 99
    i = i + 1
  end
  return sum + x
end

cell for_var_shadow_nonempty() -> Int
  let x = 10
  let mut s = 0
  for x in [1, 2, 3]
    s = s + x
  end
  return s * 100 + x
end

cell for_var_shadow_empty() -> Int
  let x = 10
  let mut cnt = 0
  for x in []
    cnt = cnt + 1
  end
  return cnt * 100 + x
end

cell for_self_iter_shadow() -> Int
  let x = [1, 2, 3]
  let mut s = 0
  for x in x
    s = s + x
  end
  return len(x) * 10 + s
end

cell for_body_shadow_nonempty() -> Int
  let x = 10
  let mut sum = 0
  for _i in [1, 2, 3]
    sum = sum + x
    let x = 99
  end
  return sum + x
end

cell for_body_shadow_empty() -> Int
  let x = 10
  let mut sum = 0
  for _i in []
    sum = sum + x
    let x = 99
  end
  return sum + x
end

cell loop_break_continue_shadow() -> Int
  let x = 10
  let mut sum = 0
  let mut i = 0
  loop
    if i >= 3
      break
    end
    i = i + 1
    if i == 2
      let x = 77
      continue
    end
    sum = sum + x
    let x = 99
  end
  return sum + x
end

cell nested_if_while_if_mut_and_shadow() -> Int
  let x = 1000
  let mut total = 0
  if true
    let x = 50
    let mut i = 0
    while i < 5
      if i == 2
        let x = 77
        let total = 999
        let _ignored = x + total
      end
      if i == 0
        let _seen = x
      end
      total = total + 1
      i = i + 1
    end
  end
  return x + total
end

cell outer_mut_preserved() -> Int
  let mut x = 10
  if true
    x = 25
  end
  return x
end

cell inner_mut_shadow_isolated() -> Int
  let mut x = 10
  if true
    let mut x = 99
    x = 100
  end
  return x
end

cell same_block_shadowing() -> Int
  let x = 10
  let x = 20
  return x
end

cell main() -> String
  let a = while_zero_iter()
  let b = while_multi_iter()
  let c = for_var_shadow_nonempty()
  let d = for_var_shadow_empty()
  let e = for_self_iter_shadow()
  let f = for_body_shadow_nonempty()
  let g = for_body_shadow_empty()
  let h = loop_break_continue_shadow()
  let j = nested_if_while_if_mut_and_shadow()
  let k = outer_mut_preserved()
  let m = inner_mut_shadow_isolated()
  let n = same_block_shadowing()
  return "{a}|{b}|{c}|{d}|{e}|{f}|{g}|{h}|{j}|{k}|{m}|{n}"
end
"#,
    );

    assert_check_and_run_parity(&file, tmp.path(), "10|40|610|10|36|40|10|30|1005|25|10|20");
}

#[test]
fn closures_comprehensions_block_expr_defer_and_try_else_scoping() {
    let tmp = TempDir::new("block-scope-advanced");
    let file = write_fixture(
        tmp.path(),
        "closures_comp_defer_match.lm",
        r#"enum Boxed
  Wrap(Int)
  Empty
end

cell closure_captures_outer_before_shadow() -> Int
  let x = 10
  let f = fn() -> Int => x
  if true
    let x = 99
    let _inner = x
  end
  return f() * 100 + x
end

cell closure_captures_inner_shadow() -> Int
  let x = 10
  let mut f = fn() -> Int => 0
  if true
    let x = 99
    f = fn() -> Int => x
  end
  return f() * 100 + x
end

cell comprehension_scoping() -> String
  let x = 100
  let doubled = [x * 2 for x in [1, 2, 3]]
  let empty = [x for x in []]
  let total = doubled[0] + doubled[1] + doubled[2]
  return "{total}:{len(empty)}:{x}"
end

cell comprehension_preserves_outer_mut() -> Int
  let mut x = 100
  let _ys = [x for x in [1, 2]]
  x = x + 5
  return x
end

cell defer_inside_if_scoping() -> Int
  let x = 10
  defer
    print("outer_defer:{x}")
  end
  if false
    let x = 888
    defer
      print("never:{x}")
    end
  end
  if true
    let x = 99
    let bonus = 7
    defer
      let total = x + bonus
      let x = 555
      print("inner_defer:{total}:{x}")
    end
  end
  return x
end

cell match_stmt_and_expr_scoping(tag: Int, b: Boxed) -> String
  let x = 10
  let mut stmt_out = 0
  match tag
    1 ->
      let x = 101
      stmt_out = x
    2 ->
      stmt_out = x + 5
      let x = 202
    _ ->
      let x = 303
      stmt_out = x
  end
  let expr_out = match tag
    1 ->
      let x = 404
      x + 1
    2 ->
      let y = x + 7
      let x = 505
      y
    _ ->
      let x = 606
      x
  end
  let pat_out = match b
    Wrap(x) -> x + 1
    Empty -> x
  end
  return "{stmt_out}:{expr_out}:{pat_out}:{x}"
end

cell when_and_block_expr_scoping() -> String
  let x = 10
  let w = when
    false -> async
      let x = 500
      x + 1
    end
    true -> async
      let x = 60
      x + 2
    end
    _ -> async
      let x = 700
      x + 3
    end
  end
  let blk = async
    let x = 77
    x + 3
  end
  let loop_val = loop
    let x = 42
    break x + 1
  end
  return "{w}:{blk}:{loop_val}:{x}"
end

cell may_fail(should_fail: Bool) -> result[Int, String]
  if should_fail
    return err("oops")
  end
  return ok(42)
end

cell try_else_scoping() -> String
  let x = 10
  let on_err = try may_fail(true) else |x| len(x) + 100
  let on_ok = try may_fail(false) else |x| len(x) + 200
  return "{on_err}:{on_ok}:{x}"
end

cell main() -> String
  let c1 = closure_captures_outer_before_shadow()
  let c2 = closure_captures_inner_shadow()
  let comp1 = comprehension_scoping()
  let comp2 = comprehension_preserves_outer_mut()
  let d = defer_inside_if_scoping()
  let m1 = match_stmt_and_expr_scoping(1, Wrap(5))
  let m2 = match_stmt_and_expr_scoping(2, Empty)
  let m3 = match_stmt_and_expr_scoping(3, Wrap(9))
  let wb = when_and_block_expr_scoping()
  let te = try_else_scoping()
  return "{c1}|{c2}|{comp1}|{comp2}|{d}|{m1}|{m2}|{m3}|{wb}|{te}"
end
"#,
    );

    assert_check_and_run_parity(
        &file,
        tmp.path(),
        "inner_defer:106:555\nouter_defer:10\n\n1010|9910|12:0:100|105|10|101:405:6:10|15:17:10:10|303:606:10:10|62:80:43:10|104:42:10",
    );
}

#[test]
fn block_scoping_compile_time_diagnostics_and_jit_parity() {
    let tmp = TempDir::new("block-scope-diag-jit");

    let escape_cases: &[(&str, &str)] = &[
        (
            "if_escape.lm",
            r"cell main() -> Int
  if true
    let only_inner = 1
  end
  return only_inner
end
",
        ),
        (
            "while_escape.lm",
            r"cell main() -> Int
  while false
    let only_inner = 1
  end
  return only_inner
end
",
        ),
        (
            "for_escape.lm",
            r"cell main() -> Int
  for _i in [1, 2]
    let only_inner = 1
  end
  return only_inner
end
",
        ),
        (
            "loop_escape.lm",
            r"cell main() -> Int
  loop
    let only_inner = 1
    break
  end
  return only_inner
end
",
        ),
        (
            "defer_escape.lm",
            r"cell main() -> Int
  defer
    let only_inner = 1
  end
  return only_inner
end
",
        ),
    ];

    for (name, src) in escape_cases {
        let file = write_fixture(tmp.path(), name, src);
        assert_check_fails(&file, tmp.path(), &["UNDEFINED VARIABLE", "only_inner"]);
    }

    let immut_cases: &[(&str, &str)] = &[
        (
            "immut_outer_if.lm",
            r"cell main() -> Int
  let x = 10
  if true
    x = 20
  end
  return x
end
",
        ),
        (
            "immut_outer_while.lm",
            r"cell main() -> Int
  let x = 10
  while false
    x = 20
  end
  return x
end
",
        ),
        (
            "immut_inner_shadow_of_mut.lm",
            r"cell main() -> Int
  let mut x = 10
  if true
    let x = 99
    x = 100
  end
  return x
end
",
        ),
    ];

    for (name, src) in immut_cases {
        let file = write_fixture(tmp.path(), name, src);
        assert_check_fails(&file, tmp.path(), &["IMMUTABLE ASSIGN", "immutable"]);
    }

    // Hot scalar Int helper (> 20 calls) exercising if/else/while/untaken-if
    // shadowing to confirm VM (--no-jit) and default tiered JIT match identically.
    let hot_jit = write_fixture(
        tmp.path(),
        "hot_jit_shadow.lm",
        r"cell hot_shadow_step(n: Int) -> Int
  let x = n + 10
  let mut acc = 0
  if n % 2 == 0
    let x = 99
    acc = acc + x
  else
    acc = acc + x
  end
  let mut i = 0
  while i < 3
    acc = acc + x
    let x = 77
    i = i + 1
  end
  if false
    let x = 555
    acc = acc + x
  end
  return acc + x
end

cell main() -> Int
  let mut total = 0
  let mut k = 0
  while k < 30
    total = total + hot_shadow_step(k)
    k = k + 1
  end
  return total
end
",
    );

    assert_check_and_run_parity(&hot_jit, tmp.path(), "4800");
}

#[test]
fn defer_preserves_return_temps_and_handle_clause_params() {
    let tmp = TempDir::new("block-scope-defer-temps");
    let file = write_fixture(
        tmp.path(),
        "defer_return_and_handle.lm",
        r#"effect Eff
  cell op(v: Int) -> Int
end

cell defer_with_handle_early_return() -> Int
  defer
    print("step1")
    print("{1}{2}{3}{4}{5}{6}")
  end
  return handle
    perform Eff.op(42)
  with
    Eff.op(p) =>
      return p
  end
end

cell defer_with_computed_return() -> Int
  let x = 41
  defer
    print("calc_step1")
    print("{1}{2}{3}{4}{5}{6}")
  end
  return x + 1
end

cell defer_in_handle_clause_captures_param() -> Int
  let v = handle
    perform Eff.op(42)
  with
    Eff.op(p) =>
      defer
        print("deferred:{p}")
      end
      resume(p + 1)
  end
  print("after_handle:{1}{2}{3}{4}{5}{6}")
  let noise = (10 + 20) + (30 + 40) + (50 + 60)
  print("noise:{noise}")
  return v + 100
end

cell main() -> String
  let a = defer_with_handle_early_return()
  let b = defer_with_computed_return()
  let c = defer_in_handle_clause_captures_param()
  return "{a}|{b}|{c}"
end
"#,
    );

    assert_check_and_run_parity(
        &file,
        tmp.path(),
        "step1\n123456\ncalc_step1\n123456\nafter_handle:123456\nnoise:210\ndeferred:42\n\n42|42|143",
    );
}
