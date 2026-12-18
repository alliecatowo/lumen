//! Executable conformance matrix for Lumen (#213).
//!
//! Verifies documented representative features and failure diagnostics across
//! four domains using real CLI execution (`lumen check` and `lumen run`) on
//! deterministic local fixtures (no network or paid providers):
//!
//! 1. Types (primitives, collections, optionals, unions, results, records/`where`,
//!    enums/exhaustiveness, aliases/fn types, and negative type diagnostics)
//! 2. Effects (effect rows, `@strict`, grants, `@deterministic`, algebraic
//!    `effect`/`perform`/`handle`/`resume`, and runtime/compile diagnostics)
//! 3. Markdown source (`.lm.md`, `.lumen.md`, `.lm`, `.lumen`, multi-block,
//!    ignored non-lumen fences, 4-backtick fences, directives, line fidelity)
//! 4. Module handling (named/aliased/wildcard/transitive/dotted/directory
//!    imports, visibility enforcement, missing module/symbol, circular imports)

mod common;

use common::TempDir;
use std::path::Path;
use std::process::{Command, Output};

fn lumen_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lumen")
}

fn run_lumen(args: &[&str], cwd: &Path) -> Output {
    Command::new(lumen_bin())
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to execute lumen CLI binary")
}

fn check_file(file: &Path, cwd: &Path) -> (bool, String, String) {
    let out = run_lumen(&["check", file.to_str().expect("utf8 path")], cwd);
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

fn assert_check_and_run_contains(file: &Path, cwd: &Path, expected_fragments: &[&str]) {
    let (ok, stdout, stderr) = check_file(file, cwd);
    assert!(
        ok,
        "lumen check failed for {}:\nstdout:\n{stdout}\nstderr:\n{stderr}",
        file.display()
    );

    let (ok, stdout, stderr) = run_file(file, cwd, true);
    assert!(
        ok,
        "lumen run --no-jit failed for {}:\nstdout:\n{stdout}\nstderr:\n{stderr}",
        file.display()
    );
    for fragment in expected_fragments {
        assert!(
            stdout.contains(fragment),
            "expected stdout for {} to contain {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            file.display(),
            fragment
        );
    }
}

fn assert_check_and_run_both_modes_contains(file: &Path, cwd: &Path, expected_fragments: &[&str]) {
    assert_check_and_run_contains(file, cwd, expected_fragments);

    let (ok, stdout, stderr) = run_file(file, cwd, false);
    assert!(
        ok,
        "lumen run (JIT enabled) failed for {}:\nstdout:\n{stdout}\nstderr:\n{stderr}",
        file.display()
    );
    for fragment in expected_fragments {
        assert!(
            stdout.contains(fragment),
            "expected JIT-enabled stdout for {} to contain {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            file.display(),
            fragment
        );
    }
}

fn write_fixture(dir: &Path, rel_path: &str, content: &str) -> std::path::PathBuf {
    let path = dir.join(rel_path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create fixture parent dir");
    }
    std::fs::write(&path, content).expect("write fixture file");
    path
}

// ============================================================================
// 1. TYPES
// ============================================================================

#[test]
fn types_primitives_and_collections_execute_deterministically() {
    let tmp = TempDir::new("conf-types-prim");
    let file = write_fixture(
        tmp.path(),
        "prim.lm.md",
        r#"# Primitives and Collections

```lumen
cell main() -> String
  let i: Int = 7 // 2
  let f: Float = 1.5 + 2.0
  let b: Bool = true and not false
  let n: Null = null
  let xs: list[Int] = [10, 20, 30]
  let m: map[String, Int] = {"a": 1, "b": 2}
  let s: set[Int] = {1, 2, 2, 3}
  let t: tuple[Int, String, Bool] = (9, "ok", true)
  let raw: Bytes = bytes_from_ascii("Hi")
  let mv = m["b"]
  return "{i}|{f}|{b}|{n}|{length(xs)}|{mv}|{length(s)}|{t[0]}:{t[1]}|{type_of(raw)}:{length(raw)}"
end
```
"#,
    );

    assert_check_and_run_contains(&file, tmp.path(), &["3|3.5|true|null|3|2|3|9:ok|Bytes:2"]);
}

#[test]
fn types_optional_sugar_and_null_safety_execute() {
    let tmp = TempDir::new("conf-types-opt");
    let file = write_fixture(
        tmp.path(),
        "optional.lm.md",
        r#"# Optional Sugar and Null Safety

```lumen
record Box
  value: Int
end

cell find_box(present: Bool) -> Box?
  if present
    return Box(value: 7)
  end
  return null
end

cell main() -> String
  let some_box: Box? = find_box(true)
  let none_box: Box? = find_box(false)
  let a = some_box?.value ?? 0
  let b = none_box?.value ?? 99
  let c = some_box!.value
  return "{a},{b},{c}"
end
```
"#,
    );

    assert_check_and_run_contains(&file, tmp.path(), &["7,99,7"]);
}

#[test]
fn types_unions_and_is_type_test_execute() {
    let tmp = TempDir::new("conf-types-union");
    let file = write_fixture(
        tmp.path(),
        "union.lm.md",
        r#"# Union Types and Runtime Type Tests (SPEC.md §3.4)

```lumen
cell describe(v: Int | String) -> String
  if v is Int
    return "int"
  end
  if v is String
    return "str"
  end
  return "other"
end

cell main() -> String
  let a = describe(41)
  let b = describe("lumen")
  return "{a}|{b}"
end
```
"#,
    );

    assert_check_and_run_contains(&file, tmp.path(), &["int|str"]);
}

#[test]
fn types_result_ok_err_and_try_propagation_execute() {
    let tmp = TempDir::new("conf-types-result");
    let file = write_fixture(
        tmp.path(),
        "result.lm.md",
        r#"# Result and Error Propagation

```lumen
cell safe_div(a: Int, b: Int) -> result[Int, String]
  if b == 0
    return err("div-zero")
  end
  return ok(a // b)
end

cell div_then_add(a: Int, b: Int, c: Int) -> result[Int, String]
  let q = safe_div(a, b)?
  return ok(q + c)
end

cell render(r: result[Int, String]) -> String
  match r
    ok(v) -> return "ok:{v}"
    err(e) -> return "err:{e}"
  end
end

cell main() -> String
  return "{render(div_then_add(20, 4, 3))}|{render(div_then_add(20, 0, 3))}"
end
```
"#,
    );

    assert_check_and_run_contains(&file, tmp.path(), &["ok:8|err:div-zero"]);
}

#[test]
fn types_records_defaults_generics_and_where_constraints() {
    let tmp = TempDir::new("conf-types-records");

    let valid = write_fixture(
        tmp.path(),
        "records_ok.lm.md",
        r#"# Generic Records, Defaults, and Valid Constraints

```lumen
record Pair[A, B]
  first: A
  second: B
end

record Account
  owner: String where length(owner) > 0
  balance: Int where balance >= 0
  tier: String = "standard"
end

cell main() -> String
  let p: Pair[Int, String] = Pair(first: 7, second: "gold")
  let acct = Account(owner: "Ada", balance: 100)
  return "{p.first}:{p.second}:{acct.owner}:{acct.balance}:{acct.tier}"
end
```
"#,
    );
    assert_check_and_run_contains(&valid, tmp.path(), &["7:gold:Ada:100:standard"]);

    let violated = write_fixture(
        tmp.path(),
        "records_where_fail.lm.md",
        r#"# Violated Where Constraint

```lumen
record Account
  balance: Int where balance >= 0
end

cell main() -> Int
  let acct = Account(balance: -5)
  return acct.balance
end
```
"#,
    );
    let (check_ok, _, check_err) = check_file(&violated, tmp.path());
    assert!(
        check_ok,
        "runtime constraint fixture should compile: {check_err}"
    );
    let (run_ok, stdout, stderr) = run_file(&violated, tmp.path(), true);
    assert!(
        !run_ok,
        "violated where constraint must fail at runtime\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("Constraint failed for field 'balance'"),
        "expected constraint failure diagnostic, got:\n{combined}"
    );

    // Function-call `contains(email, "@")` and unary negation `-v` work in where constraints.
    let fn_constraint = write_fixture(
        tmp.path(),
        "records_where_contains_ok.lm.md",
        r#"```lumen
record Contact
  email: String where contains(email, "@")
  delta: Int where -delta < 100
end

cell main() -> String
  let c = Contact(email: "ada@example.com", delta: -10)
  return "{c.email}:{c.delta}"
end
```
"#,
    );
    assert_check_and_run_both_modes_contains(&fn_constraint, tmp.path(), &["ada@example.com:-10"]);

    let fn_constraint_violated = write_fixture(
        tmp.path(),
        "records_where_contains_fail.lm.md",
        r#"```lumen
record Contact
  email: String where contains(email, "@")
end

cell main() -> String
  let c = Contact(email: "missing-at-sign")
  return c.email
end
```
"#,
    );
    let (run_ok, stdout, stderr) = run_file(&fn_constraint_violated, tmp.path(), true);
    assert!(
        !run_ok,
        "violated contains() constraint must fail at runtime"
    );
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("Constraint failed for field 'email'"),
        "expected runtime constraint failure for email, got:\n{combined}"
    );

    // Method call in `where` (`email.contains("@")`) is rejected cleanly at compile time
    // instead of crashing the VM with `cannot call Null`.
    let method_constraint = write_fixture(
        tmp.path(),
        "records_where_method_err.lm.md",
        r#"```lumen
record User
  email: String where email.contains("@")
end

cell main() -> String
  let u = User(email: "a@b.com")
  return u.email
end
```
"#,
    );
    let (check_ok, stdout, stderr) = check_file(&method_constraint, tmp.path());
    assert!(
        !check_ok,
        "method call in where constraint must fail compile-time constraint validation"
    );
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("CONSTRAINT ERROR")
            && combined.contains("unsupported call target in constraint"),
        "expected ConstraintError for method call in where clause, got:\n{combined}"
    );
}

#[test]
fn types_enums_positional_payload_and_exhaustiveness_diagnostic() {
    let tmp = TempDir::new("conf-types-enums");

    let valid = write_fixture(
        tmp.path(),
        "enum_ok.lm.md",
        r#"# Enums and Match

```lumen
enum Shape
  Circle(Int)
  Square(Int)
  Point
end

cell area_tag(s: Shape) -> String
  match s
    Circle(r) -> return "circle:{r}"
    Square(side) -> return "square:{side * side}"
    Point -> return "point"
  end
end

cell main() -> String
  return "{area_tag(Circle(3))}|{area_tag(Square(4))}|{area_tag(Point)}"
end
```
"#,
    );
    assert_check_and_run_contains(&valid, tmp.path(), &["circle:3|square:16|point"]);

    let incomplete = write_fixture(
        tmp.path(),
        "enum_incomplete.lm.md",
        r#"# Non-Exhaustive Enum Match

```lumen
enum Color
  Red
  Green
  Blue
end

cell label(c: Color) -> String
  match c
    Red -> return "r"
    Green -> return "g"
  end
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&incomplete, tmp.path());
    assert!(
        !ok,
        "non-exhaustive enum match must fail check\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("incomplete match") && combined.contains("Blue"),
        "expected IncompleteMatch mentioning missing variant Blue, got:\n{combined}"
    );
}

#[test]
fn types_aliases_function_types_and_negative_type_diagnostics() {
    let tmp = TempDir::new("conf-types-fn");

    let valid = write_fixture(
        tmp.path(),
        "aliases_fn.lm.md",
        r#"# Type Aliases and Function Types

```lumen
type Score = Int
type Combiner = fn(Score, Score) -> Score

cell apply(f: Combiner, a: Score, b: Score) -> Score
  return f(a, b)
end

cell main() -> Score
  let add: Combiner = fn(x: Int, y: Int) -> Int => x + y
  return apply(add, 19, 23)
end
```
"#,
    );
    assert_check_and_run_contains(&valid, tmp.path(), &["42"]);

    let bad_assign = write_fixture(
        tmp.path(),
        "bad_type.lm.md",
        r#"# Type Mismatch

```lumen
cell main() -> Int
  let x: Int = "not-an-int"
  return x
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&bad_assign, tmp.path());
    assert!(!ok, "type mismatch must fail check");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("TYPE MISMATCH") || combined.contains("type mismatch"),
        "expected type mismatch diagnostic, got:\n{combined}"
    );

    let bad_record = write_fixture(
        tmp.path(),
        "bad_record.lm.md",
        r#"# Missing Record Field

```lumen
record User
  id: Int
  name: String
end

cell main() -> User
  return User(id: 1)
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&bad_record, tmp.path());
    assert!(!ok, "missing record field must fail check");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("name"),
        "expected diagnostic naming missing field 'name', got:\n{combined}"
    );
}

#[test]
fn types_union_typed_match_and_type_narrowing_execute() {
    // Promoted from L1 (docs/reference/types.md:85-91 & SPEC.md §7.1):
    // Typed match arms on unions (`n: Int`, `s: String`, `c: Color`, `p: Point`,
    // `xs: list[Int]`, `b: Bytes`, `n: Null`) and union-annotated `let` bindings
    // compile cleanly and execute accurately in both `--no-jit` and JIT modes.
    let tmp = TempDir::new("conf-types-union-match");
    let ok_file = write_fixture(
        tmp.path(),
        "union_typed_match.lm.md",
        r#"```lumen
record Point
  x: Int
end

enum Color
  Red
  Blue
end

type Num = Int | Float

cell describe(v: Int | String | Point | Color | list[Int] | Bytes | Null) -> String
  match v
    n: Null -> return "null"
    n: Int -> return "int:{n}"
    s: String -> return "str:{s}"
    p: Point -> return "pt:{p.x}"
    c: Color -> return "color:{c is Color}"
    xs: list[Int] -> return "list:{length(xs)}"
    b: Bytes -> return "bytes:{length(b)}"
  end
end

cell classify_num(x: Num | String) -> String
  match x
    n: Num -> return "num"
    s: String -> return "str:{s}"
  end
end

cell main() -> String
  let a: Int | String = 9
  let from_let = match a
    n: Int -> "i:{n}"
    s: String -> "s:{s}"
  end
  let parts = [
    describe(null),
    describe(42),
    describe("hi"),
    describe(Point(x: 7)),
    describe(Red),
    describe([1, 2, 3]),
    describe(b"4869"),
    classify_num(3),
    classify_num("ok"),
    from_let
  ]
  return join(parts, "|")
end
```
"#,
    );
    assert_check_and_run_both_modes_contains(
        &ok_file,
        tmp.path(),
        &["null|int:42|str:hi|pt:7|color:true|list:3|bytes:2|num|str:ok|i:9"],
    );

    // Impossible typed match arms must still be rejected at compile time.
    let bad_cases: &[(&str, &str)] = &[
        (
            "disjoint_union_arm.lm",
            "cell f(v: Int | String) -> Int\n  match v\n    b: Bool -> return 1\n    _ -> return 0\n  end\nend\n",
        ),
        (
            "int_vs_float_arm.lm",
            "cell f(v: Int) -> Int\n  match v\n    x: Float -> return 1\n    _ -> return 0\n  end\nend\n",
        ),
        (
            "list_any_vs_int_arm.lm",
            "cell f(v: list[Any]) -> Int\n  match v\n    n: Int -> return n\n    _ -> return 0\n  end\nend\n",
        ),
        (
            "match_expr_arm_scope_no_leak.lm",
            "cell f(v: Int | String) -> Int\n  let _x = match v\n    n: Int -> n\n    _ -> 0\n  end\n  return n\nend\n",
        ),
    ];
    for (name, src) in bad_cases {
        let f = write_fixture(tmp.path(), name, src);
        let (ok, stdout, stderr) = check_file(&f, tmp.path());
        assert!(
            !ok,
            "{name} must fail check\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
    }
}

#[test]
fn types_bytes_literals_indexing_equality_and_intrinsics_execute() {
    // Promoted from L4 (SPEC.md §2.4 & docs/reference/types.md:13):
    // `b"4869"` lowers to real `Constant::Bytes([0x48, 0x69])` -> `Value::Bytes`
    // with proper `type_of`, `length`, equality, indexing, truthiness, `is_empty`,
    // `slice`, `hash`, `bytes_to_ascii`, and `comptime` folding (JIT off & on).
    let tmp = TempDir::new("conf-types-bytes-lit");
    let ok_file = write_fixture(
        tmp.path(),
        "bytes_lit.lm.md",
        r#"```lumen
const MAGIC = b"4869"

cell main() -> String
  let raw: Bytes = b"4869"
  let empty = b""
  let ct = comptime
    b"4869"
  end
  let eq_same = raw == MAGIC and raw == ct
  let neq_diff = raw != b"486a"
  let h_diff = hash(b"4869") != hash(b"486a")
  let sub = bytes_slice(raw, 0, 1)
  return "{type_of(raw)}:{length(raw)}:{count(raw)}:{raw is Bytes}:{raw[0]}:{raw[-1]}:{eq_same}:{neq_diff}:{h_diff}:{is_empty(empty)}:{is_empty(raw)}:{bytes_to_ascii(raw)}:{length(sub)}"
end
```
"#,
    );
    assert_check_and_run_both_modes_contains(
        &ok_file,
        tmp.path(),
        &["Bytes:2:2:true:72:105:true:true:true:true:false:Hi:1"],
    );

    // Out-of-bounds indexing on Bytes fails cleanly at runtime (JIT off & on).
    let oob_file = write_fixture(
        tmp.path(),
        "bytes_oob.lm",
        "cell main() -> Int\n  let b = b\"4869\"\n  return b[5]\nend\n",
    );
    for no_jit in [true, false] {
        let (ok, stdout, stderr) = run_file(&oob_file, tmp.path(), no_jit);
        assert!(
            !ok,
            "OOB bytes index must fail at runtime (no_jit={no_jit})"
        );
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.contains("out of bounds"),
            "expected out of bounds error (no_jit={no_jit}), got:\n{combined}"
        );
    }
}

#[test]
fn types_named_enum_variant_payloads_and_qualified_patterns_execute() {
    // Promoted from L2 (docs/reference/types.md:148-151 & declarations.md:76-96):
    // Named-field enum variants construct, compare order-independently, destructure
    // (named, shorthand, open `..`, positional, qualified `Node.Cons`/`Node.Nil`),
    // support field dot access (`list.value`, `list.next`), and validate fields/types.
    let tmp = TempDir::new("conf-types-named-enum");
    let ok_file = write_fixture(
        tmp.path(),
        "named_enum_full.lm.md",
        r#"```lumen
enum MyRes
  MyOk(value: Int)
  MyErr(message: String)
end

enum Node
  Cons(value: Int, next: Node)
  Nil
end

cell sum_dot(list: Node) -> Int
  match list
    Cons -> return list.value + sum_dot(list.next)
    Nil -> return 0
  end
end

cell sum_named(list: Node) -> Int
  match list
    Node.Cons(value: v, next: rest) -> return v + sum_named(rest)
    Node.Nil -> return 0
  end
end

cell sum_positional(list: Node) -> Int
  match list
    Cons(v, rest) -> return v + sum_positional(rest)
    Nil -> return 0
  end
end

cell head_open(list: Node) -> Int
  match list
    Cons(value: v, ..) -> return v
    Nil -> return -1
  end
end

cell sum_pair_binding(list: Node) -> Int
  match list
    Cons(pair) ->
      let (v, rest) = pair
      return v + sum_pair_binding(rest)
    Nil -> return 0
  end
end

enum Either
  Left(Int)
  Right(String)
end

cell main() -> String
  let x = 42
  let r = MyOk(value: 42)
  let r_pos_var = MyOk(x)
  let e_pos_var = Left(x)
  let ev = match e_pos_var
    Left(n) -> n
    Right(_) -> -1
  end
  let rv = match r
    MyOk(value: v) -> v
    MyErr(_) -> -1
  end
  let rv_short = match r_pos_var
    MyOk(value:) -> value
    MyErr(_) -> -1
  end
  let rv_pos = match r
    MyOk(v) -> v
    MyErr(_) -> -1
  end
  let xs = Cons(value: 10, next: Cons(next: Nil, value: 20))
  let ys = Node.Cons(value: 10, next: Node.Cons(value: 20, next: Node.Nil))
  let zs = Cons(10, Cons(20, Nil))
  let eq_ok = xs == ys and xs == zs
  return "{rv}:{rv_short}:{rv_pos}:{ev}:{sum_dot(xs)}:{sum_named(xs)}:{sum_positional(xs)}:{sum_pair_binding(xs)}:{head_open(xs)}:{eq_ok}"
end
```
"#,
    );
    assert_check_and_run_both_modes_contains(
        &ok_file,
        tmp.path(),
        &["42:42:42:42:30:30:30:30:10:true"],
    );

    // Verify real `examples/linked_list.lm.md` and `examples/state_machine.lm.md` execute cleanly!
    let repo_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let linked_list_example = repo_root.join("examples/linked_list.lm.md");
    assert_check_and_run_both_modes_contains(
        &linked_list_example,
        &repo_root,
        &["Length: 3", "Sum: 60"],
    );
    let state_machine_example = repo_root.join("examples/state_machine.lm.md");
    assert_check_and_run_both_modes_contains(
        &state_machine_example,
        &repo_root,
        &["Final state: YELLOW", "After yellow light: Waiting"],
    );

    // Negative compile-time diagnostics: unknown field, missing field, wrong type,
    // unknown destructured field, and missing variant exhaustiveness.
    let bad_cases: &[(&str, &str, &str)] = &[
        (
            "bad_unknown_ctor_field.lm",
            "enum MyRes\n  MyOk(value: Int)\nend\ncell main() -> MyRes\n  return MyOk(nope: 1)\nend\n",
            "nope",
        ),
        (
            "bad_missing_ctor_field.lm",
            "enum Node\n  Cons(value: Int, next: Node)\n  Nil\nend\ncell main() -> Node\n  return Cons(value: 1)\nend\n",
            "next",
        ),
        (
            "bad_wrong_ctor_type.lm",
            "enum MyRes\n  MyOk(value: Int)\nend\ncell main() -> MyRes\n  return MyOk(value: \"oops\")\nend\n",
            "expected Int, got String",
        ),
        (
            "bad_unknown_pat_field.lm",
            "enum MyRes\n  MyOk(value: Int)\nend\ncell main() -> Int\n  let r = MyOk(value: 1)\n  match r\n    MyOk(nope: v) -> return v\n  end\nend\n",
            "nope",
        ),
        (
            "bad_nonexhaustive_named_enum.lm",
            "enum MyRes\n  MyOk(value: Int)\n  MyErr(message: String)\nend\ncell main() -> Int\n  let r = MyOk(value: 1)\n  match r\n    MyOk(value: v) -> return v\n  end\nend\n",
            "MyErr",
        ),
    ];
    for (name, src, expected) in bad_cases {
        let f = write_fixture(tmp.path(), name, src);
        let (ok, stdout, stderr) = check_file(&f, tmp.path());
        assert!(
            !ok,
            "{name} must fail check\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.contains(expected),
            "{name}: expected {expected:?}, got:\n{combined}"
        );
    }
}

// ============================================================================
// 2. EFFECTS
// ============================================================================

#[test]
fn effects_declared_emit_and_undeclared_partial_row_diagnostic() {
    let tmp = TempDir::new("conf-effects-rows");

    let valid = write_fixture(
        tmp.path(),
        "emit_ok.lm.md",
        r#"@strict true

```lumen
cell noisy() -> Int / {emit}
  emit "ping"
  return 7
end

cell main() -> Int / {emit}
  return noisy()
end
```
"#,
    );
    assert_check_and_run_contains(&valid, tmp.path(), &["ping", "7"]);

    let partial_row = write_fixture(
        tmp.path(),
        "emit_undeclared.lm.md",
        r#"@strict true

```lumen
cell noisy() -> Int / {emit}
  emit "ping"
  return 7
end

cell wrong_row() -> Int / {trace}
  return noisy()
end

cell main() -> Int / {trace}
  return wrong_row()
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&partial_row, tmp.path());
    assert!(!ok, "partial effect row missing 'emit' must fail check");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("UNDECLARED EFFECT") && combined.contains("emit"),
        "expected UNDECLARED EFFECT diagnostic for 'emit', got:\n{combined}"
    );
}

#[test]
fn effects_missing_grant_diagnostic_for_external_effect() {
    let tmp = TempDir::new("conf-effects-grant");
    let file = write_fixture(
        tmp.path(),
        "missing_grant.lm.md",
        r#"@strict true

```lumen
cell call_net() -> String / {http}
  return "stub"
end

cell main() -> String / {http}
  return call_net()
end
```
"#,
    );

    let (ok, stdout, stderr) = check_file(&file, tmp.path());
    assert!(!ok, "external effect without grant must fail check");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("no compatible grant is in scope"),
        "expected missing grant diagnostic, got:\n{combined}"
    );
}

#[test]
fn effects_deterministic_mode_allows_pure_and_rejects_uuid_and_timestamp() {
    let tmp = TempDir::new("conf-effects-det");

    let pure_det = write_fixture(
        tmp.path(),
        "det_ok.lm.md",
        r#"@deterministic true

```lumen
cell main() -> Int
  return 6 * 7
end
```
"#,
    );
    assert_check_and_run_contains(&pure_det, tmp.path(), &["42"]);

    let uuid_det = write_fixture(
        tmp.path(),
        "det_uuid.lm.md",
        r#"@deterministic true

```lumen
cell main() -> String
  return uuid()
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&uuid_det, tmp.path());
    assert!(!ok, "uuid() must be rejected under @deterministic true");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("nondeterministic") && combined.contains("random"),
        "expected nondeterministic random diagnostic, got:\n{combined}"
    );

    let time_det = write_fixture(
        tmp.path(),
        "det_time.lm.md",
        r#"@deterministic true

```lumen
cell main() -> Int
  return timestamp()
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&time_det, tmp.path());
    assert!(
        !ok,
        "timestamp() must be rejected under @deterministic true"
    );
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("nondeterministic") && combined.contains("time"),
        "expected nondeterministic time diagnostic, got:\n{combined}"
    );
}

#[test]
fn effects_algebraic_spec_cross_cell_with_arg_and_resume() {
    // Reproduces SPEC.md §9.2 lines 1188-1208 plus post-perform computation in callee.
    let tmp = TempDir::new("conf-effects-alg-spec");
    let file = write_fixture(
        tmp.path(),
        "spec_http.lm.md",
        r#"# SPEC.md §9.2 Algebraic Effects

```lumen
effect http
  cell get(url: String) -> String
end

cell fetch_data(url: String) -> String / {http}
  let response = perform http.get(url)
  return "[" + response + "]"
end

cell main() -> String
  let res = handle
    fetch_data("https://example.com")
  with
    http.get(url) =>
      resume("mock response for " + url)
  end
  return res
end
```
"#,
    );

    assert_check_and_run_contains(
        &file,
        tmp.path(),
        &["[mock response for https://example.com]"],
    );

    // Also verify default CLI mode (with tiered JIT enabled) matches interpreter output.
    let (ok, stdout, stderr) = run_file(&file, tmp.path(), false);
    assert!(
        ok && stdout.contains("[mock response for https://example.com]"),
        "default JIT-enabled run diverged:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

#[test]
fn effects_algebraic_multi_clause_abort_stateful_and_nested_handlers() {
    let tmp = TempDir::new("conf-effects-alg-multi");

    // 1. Multi-clause handle where first clause aborts without calling resume:
    //    must return the abort value and NOT fall through into the second clause.
    let abort_file = write_fixture(
        tmp.path(),
        "abort.lm.md",
        r#"```lumen
effect Fail
  cell abort(msg: String) -> String
  cell other() -> String
end

cell risky() -> String / {Fail}
  let x = perform Fail.abort("boom")
  return "unreachable:" + x
end

cell main() -> String
  let res = handle
    risky()
  with
    Fail.abort(msg) =>
      "caught:" + msg
    Fail.other() =>
      resume("other")
  end
  return res
end
```
"#,
    );
    assert_check_and_run_contains(&abort_file, tmp.path(), &["caught:boom"]);

    // 2. Sequential performs with mutable local state updated in handler across resumes.
    let stateful_file = write_fixture(
        tmp.path(),
        "stateful.lm.md",
        r#"```lumen
effect Counter
  cell inc(delta: Int) -> Int
end

cell step_twice() -> Int / {Counter}
  let a = perform Counter.inc(3)
  let b = perform Counter.inc(4)
  return a * 10 + b
end

cell main() -> String
  let mut total = 0
  let combined = handle
    step_twice()
  with
    Counter.inc(delta) =>
      total = total + delta
      resume(total)
  end
  return "{combined}:{total}"
end
```
"#,
    );
    assert_check_and_run_contains(&stateful_file, tmp.path(), &["37:7"]);

    // 3. Nested handlers: inner handler delegates to outer handler before resuming.
    let nested_file = write_fixture(
        tmp.path(),
        "nested.lm.md",
        r#"```lumen
effect Outer
  cell wrap(s: String) -> String
end

effect Inner
  cell ask(name: String) -> String
end

cell greet() -> String / {Inner}
  let who = perform Inner.ask("lumen")
  return "hi " + who
end

cell main() -> String
  let res = handle
    handle
      greet()
    with
      Inner.ask(name) =>
        let wrapped = perform Outer.wrap(name)
        resume(wrapped + "!")
    end
  with
    Outer.wrap(s) =>
      resume("<" + s + ">")
  end
  return res
end
```
"#,
    );
    assert_check_and_run_contains(&nested_file, tmp.path(), &["hi <lumen>!"]);

    // 4. Multi-argument perform + early return out of handle body (SPEC.md §9.2)
    let multi_arg_and_return = write_fixture(
        tmp.path(),
        "multi_arg_return.lm.md",
        r#"```lumen
effect Math
  cell combine(a: Int, b: Int) -> Int
end

cell calc(x: Int, y: Int) -> Int / {Math}
  let sum = perform Math.combine(x, y)
  return sum * 2
end

cell early_out() -> Int
  let _ = handle
    let v = calc(10, 11)
    return v
  with
    Math.combine(a, b) =>
      resume(a + b)
  end
  return 0
end

cell main() -> Int
  return early_out()
end
```
"#,
    );
    assert_check_and_run_contains(&multi_arg_and_return, tmp.path(), &["42"]);
}

#[test]
fn effects_algebraic_discharge_under_strict_and_arg_type_diagnostic() {
    let tmp = TempDir::new("conf-effects-alg-strict");

    // Handling `Ask` inside `wrapper` discharges `Ask` so `wrapper` only declares `{emit}`.
    let discharged = write_fixture(
        tmp.path(),
        "discharged.lm.md",
        r#"@strict true

```lumen
effect Ask
  cell number() -> Int
end

cell helper() -> Int / {Ask}
  let n = perform Ask.number()
  return n + 1
end

cell wrapper() -> Int / {emit}
  emit "wrapped"
  let v = handle
    helper()
  with
    Ask.number() =>
      resume(41)
  end
  return v
end

cell main() -> Int / {emit}
  return wrapper()
end
```
"#,
    );
    assert_check_and_run_contains(&discharged, tmp.path(), &["wrapped", "42"]);

    // Passing wrong argument type to `perform` produces compile-time type mismatch.
    let bad_arg = write_fixture(
        tmp.path(),
        "bad_perform_arg.lm.md",
        r#"```lumen
effect http
  cell get(url: String) -> String
end

cell main() -> String / {http}
  return perform http.get(123)
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&bad_arg, tmp.path());
    assert!(!ok, "mismatched perform arg type must fail check");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("TYPE MISMATCH") || combined.contains("type mismatch"),
        "expected type mismatch diagnostic for perform arg, got:\n{combined}"
    );
}

#[test]
fn effects_algebraic_unhandled_and_stray_resume_runtime_diagnostics() {
    let tmp = TempDir::new("conf-effects-alg-runtime-err");

    let unhandled = write_fixture(
        tmp.path(),
        "unhandled.lm.md",
        r#"```lumen
effect Ask
  cell val() -> Int
end

cell main() -> Int / {Ask}
  return perform Ask.val()
end
```
"#,
    );
    let (check_ok, _, check_err) = check_file(&unhandled, tmp.path());
    assert!(check_ok, "unhandled perform should compile: {check_err}");
    let (run_ok, stdout, stderr) = run_file(&unhandled, tmp.path(), true);
    assert!(!run_ok, "unhandled perform must fail at runtime");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("unhandled effect: Ask.val"),
        "expected unhandled effect diagnostic, got:\n{combined}"
    );

    // Calling resume outside an effect handler is rejected at compile time (exact scope).
    let stray_resume = write_fixture(
        tmp.path(),
        "stray_resume.lm.md",
        r#"```lumen
effect Fail
  cell stop() -> Int
end

cell main() -> Int
  let _ = handle
    perform Fail.stop()
  with
    Fail.stop() =>
      0
  end
  resume(99)
  return 1
end
```
"#,
    );
    let (check_ok, stdout, stderr) = check_file(&stray_resume, tmp.path());
    assert!(
        !check_ok,
        "stray resume after aborted handle must fail compile-time scope check"
    );
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("resume(...) outside of effect handler"),
        "expected compile-time out-of-scope resume diagnostic, got:\n{combined}"
    );
}

#[test]
fn effects_algebraic_two_op_partial_handler_with_and_without_outer() {
    let tmp = TempDir::new("conf-effects-two-op");

    // 1. Partial handler WITHOUT outer handler (direct perform escape) must fail @strict check.
    let partial_direct = write_fixture(
        tmp.path(),
        "partial_direct.lm.md",
        r#"@strict true

```lumen
effect IO
  cell read() -> String
  cell write(msg: String) -> Null
end

cell run_io() -> String / {emit}
  emit "go"
  return handle
    let v = perform IO.read()
    perform IO.write(v)
    v
  with
    IO.read() =>
      resume("hello")
  end
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&partial_direct, tmp.path());
    assert!(
        !ok,
        "partial handler missing IO.write must NOT hide escaping IO.write under @strict"
    );
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("UNDECLARED EFFECT") && combined.contains("IO.write"),
        "expected UNDECLARED EFFECT pointing to perform IO.write, got:\n{combined}"
    );

    // 2. Partial handler WITHOUT outer handler wrapping a helper cell `/ {IO}` must fail @strict.
    let partial_helper = write_fixture(
        tmp.path(),
        "partial_helper.lm.md",
        r#"@strict true

```lumen
effect IO
  cell read() -> String
  cell write(msg: String) -> Null
end

cell do_io() -> String / {IO}
  let v = perform IO.read()
  perform IO.write(v)
  return v
end

cell wrapper() -> String / {emit}
  emit "go"
  return handle
    do_io()
  with
    IO.read() =>
      resume("hello")
  end
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&partial_helper, tmp.path());
    assert!(
        !ok,
        "partial handler must conservatively retain IO for helper cell requiring / {{IO}}"
    );
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("UNDECLARED EFFECT") && combined.contains("io"),
        "expected UNDECLARED EFFECT for retained io, got:\n{combined}"
    );

    // 3. Partial handler WITHOUT outer handler declared `/ {IO}` propagates IO.write at runtime
    //    (both JIT off and JIT on).
    let partial_runtime_escape = write_fixture(
        tmp.path(),
        "partial_runtime_escape.lm.md",
        r#"```lumen
effect IO
  cell read() -> String
  cell write(msg: String) -> Null
end

cell main() -> String / {IO}
  return handle
    let v = perform IO.read()
    perform IO.write(v)
    v
  with
    IO.read() =>
      resume("hello")
  end
end
```
"#,
    );
    let (check_ok, _, check_err) = check_file(&partial_runtime_escape, tmp.path());
    assert!(
        check_ok,
        "declared / {{IO}} partial handler should compile: {check_err}"
    );
    for no_jit in [true, false] {
        let (run_ok, stdout, stderr) = run_file(&partial_runtime_escape, tmp.path(), no_jit);
        assert!(
            !run_ok,
            "escaping IO.write without outer handler must fail at runtime (no_jit={no_jit})"
        );
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.contains("unhandled effect: IO.write"),
            "expected unhandled effect: IO.write (no_jit={no_jit}), got:\n{combined}"
        );
    }

    // 4. Two-operation case WITH outer handler (direct perform AND helper cell `/ {IO}`):
    //    both operations are handled across inner+outer, discharging `IO` cleanly under @strict,
    //    and executing deterministically with JIT off and JIT on.
    let with_outer = write_fixture(
        tmp.path(),
        "two_op_with_outer.lm.md",
        r#"@strict true

```lumen
effect IO
  cell read() -> String
  cell write(msg: String) -> Null
end

cell read_and_echo() -> String / {IO}
  let v = perform IO.read()
  perform IO.write("echo:" + v)
  return v
end

cell main() -> String / {emit}
  emit "start"
  let mut written = ""
  let res = handle
    handle
      let a = read_and_echo()
      perform IO.write(written + "+" + a)
      a
    with
      IO.read() =>
        resume("hello")
    end
  with
    IO.write(msg) =>
      written = msg
      resume(null)
  end
  return "{res}|{written}"
end
```
"#,
    );
    assert_check_and_run_both_modes_contains(
        &with_outer,
        tmp.path(),
        &["start", "hello|echo:hello+hello"],
    );

    // 5. Exact scope: handler clause body performing an op is NOT handled by its own handle block,
    //    and a closure constructed inside handle is NOT discharged by that handle block.
    let handler_self_escape = write_fixture(
        tmp.path(),
        "handler_self_escape.lm.md",
        r#"@strict true

```lumen
effect IO
  cell read() -> String
  cell write(msg: String) -> Null
end

cell main() -> String / {emit}
  emit "go"
  return handle
    perform IO.read()
  with
    IO.read() =>
      perform IO.write("inside-handler")
      resume("ok")
    IO.write(msg) =>
      resume(null)
  end
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&handler_self_escape, tmp.path());
    assert!(
        !ok,
        "handler clause performing IO.write must not be discharged by sibling clause"
    );
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("UNDECLARED EFFECT") && combined.contains("IO.write"),
        "expected UNDECLARED EFFECT for handler-body IO.write, got:\n{combined}"
    );

    let closure_escape = write_fixture(
        tmp.path(),
        "closure_escape.lm.md",
        r#"@strict true

```lumen
effect Ask
  cell val() -> Int
end

cell main() -> Int / {emit}
  emit "go"
  let deferred = handle
    fn() => perform Ask.val()
  with
    Ask.val() =>
      resume(7)
  end
  return deferred()
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&closure_escape, tmp.path());
    assert!(
        !ok,
        "closure performing Ask.val inside handle must not be discharged by that handle"
    );
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("UNDECLARED EFFECT") && combined.contains("Ask.val"),
        "expected UNDECLARED EFFECT for escaping closure perform, got:\n{combined}"
    );
}

#[test]
fn effects_algebraic_arity_and_clause_signature_validation() {
    let tmp = TempDir::new("conf-effects-arity");

    let cases: &[(&str, &str, &str)] = &[
        (
            "perform_too_few.lm",
            r#"effect Math
  cell add(a: Int, b: Int) -> Int
end

cell main() -> Int
  return handle
    perform Math.add(1)
  with
    Math.add(a, b) => resume(a + b)
  end
end
"#,
            "arguments",
        ),
        (
            "perform_too_many.lm",
            r#"effect Math
  cell add(a: Int, b: Int) -> Int
end

cell main() -> Int
  return handle
    perform Math.add(1, 2, 3)
  with
    Math.add(a, b) => resume(a + b)
  end
end
"#,
            "arguments",
        ),
        (
            "clause_too_few.lm",
            r#"effect Math
  cell add(a: Int, b: Int) -> Int
end

cell main() -> Int
  return handle
    perform Math.add(1, 2)
  with
    Math.add(a) => resume(a)
  end
end
"#,
            "arguments",
        ),
        (
            "clause_too_many.lm",
            r#"effect Math
  cell add(a: Int, b: Int) -> Int
end

cell main() -> Int
  return handle
    perform Math.add(1, 2)
  with
    Math.add(a, b, c) => resume(a + b)
  end
end
"#,
            "arguments",
        ),
        (
            "clause_wrong_param_type.lm",
            r#"effect Math
  cell add(a: Int, b: Int) -> Int
end

cell main() -> Int
  return handle
    perform Math.add(1, 2)
  with
    Math.add(a: String, b: Int) => resume(b)
  end
end
"#,
            "TYPE MISMATCH",
        ),
        (
            "perform_unknown_op.lm",
            r#"effect IO
  cell read() -> String
end

cell main() -> String / {IO}
  return perform IO.bogus()
end
"#,
            "IO.bogus",
        ),
        (
            "clause_unknown_op.lm",
            r#"effect IO
  cell read() -> String
end

cell main() -> String
  return handle
    perform IO.read()
  with
    IO.read() => resume("ok")
    IO.bogus() => resume("bad")
  end
end
"#,
            "IO.bogus",
        ),
        (
            "clause_wrong_effect_case.lm",
            r#"effect IO
  cell read() -> String
end

cell main() -> String / {IO}
  return handle
    perform IO.read()
  with
    io.read() => resume("ok")
  end
end
"#,
            "effect 'IO'",
        ),
    ];

    for (filename, src, expected) in cases {
        let file = write_fixture(tmp.path(), filename, src);
        let (ok, stdout, stderr) = check_file(&file, tmp.path());
        assert!(
            !ok,
            "case {filename} must fail compile check\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.contains(expected),
            "case {filename}: expected diagnostic containing {expected:?}, got:\n{combined}"
        );
    }

    // Runtime VM arity guard on undeclared effect (JIT off and JIT on):
    // must reject missing/extra arguments instead of falling back to Null or reading adjacent slots.
    let runtime_arity_cases: &[(&str, &str, &str)] = &[
        (
            "vm_arity_missing.lm",
            r#"cell main() -> Int
  let sentinel = 999
  return handle
    perform Ghost.ping()
  with
    Ghost.ping(a) => resume(a + sentinel)
  end
end
"#,
            "handler expects 1 argument(s), perform supplied 0",
        ),
        (
            "vm_arity_extra.lm",
            r#"cell main() -> Int
  return handle
    perform Ghost.ping(1, 2)
  with
    Ghost.ping(a) => resume(a)
  end
end
"#,
            "handler expects 1 argument(s), perform supplied 2",
        ),
        (
            "vm_arity_zero_clause_extra.lm",
            r#"cell main() -> Int
  return handle
    perform Ghost.ping(1)
  with
    Ghost.ping() => resume(0)
  end
end
"#,
            "handler expects 0 argument(s), perform supplied 1",
        ),
    ];

    for (filename, src, expected) in runtime_arity_cases {
        let file = write_fixture(tmp.path(), filename, src);
        for no_jit in [true, false] {
            let (run_ok, stdout, stderr) = run_file(&file, tmp.path(), no_jit);
            assert!(
                !run_ok,
                "{filename} (no_jit={no_jit}) must fail with runtime arity error"
            );
            let combined = format!("{stdout}\n{stderr}");
            assert!(
                combined.contains("effect arity mismatch") && combined.contains(expected),
                "{filename} (no_jit={no_jit}): expected {expected:?}, got:\n{combined}"
            );
        }
    }
}

#[test]
fn effects_algebraic_abort_resume_types_scope_and_malformed_inputs() {
    let tmp = TempDir::new("conf-effects-abort-resume");

    // 1. Wrong-type abort rejected in check, run --no-jit, and run (JIT enabled).
    let wrong_abort = write_fixture(
        tmp.path(),
        "wrong_abort.lm",
        r#"effect Ask
  cell get() -> String
end

cell main() -> String
  let res = handle
    perform Ask.get()
  with
    Ask.get() => 42
  end
  return res
end
"#,
    );
    for no_jit in [true, false] {
        let (run_ok, stdout, stderr) = run_file(&wrong_abort, tmp.path(), no_jit);
        assert!(
            !run_ok,
            "wrong-type abort must fail (no_jit={no_jit})\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.contains("expected String, got Int"),
            "wrong-type abort (no_jit={no_jit}): expected 'expected String, got Int', got:\n{combined}"
        );
    }

    // 2. Wrong-type resume rejected in check, run --no-jit, and run (JIT enabled).
    let wrong_resume = write_fixture(
        tmp.path(),
        "wrong_resume.lm",
        r#"effect Ask
  cell get() -> String
end

cell main() -> String
  let res = handle
    perform Ask.get()
  with
    Ask.get() => resume(42)
  end
  return res
end
"#,
    );
    for no_jit in [true, false] {
        let (run_ok, stdout, stderr) = run_file(&wrong_resume, tmp.path(), no_jit);
        assert!(
            !run_ok,
            "wrong-type resume must fail (no_jit={no_jit})\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.contains("expected String, got Int"),
            "wrong-type resume (no_jit={no_jit}): expected 'expected String, got Int', got:\n{combined}"
        );
    }

    // 3. Additional abort/resume/scope compile-time rejections.
    let bad_cases: &[(&str, &str, &str)] = &[
        (
            "cond_wrong_abort.lm",
            r#"effect Ask
  cell get() -> String
end

cell main() -> String
  return handle
    perform Ask.get()
  with
    Ask.get() => if false then resume("ok") else 42
  end
end
"#,
            "expected String, got Int",
        ),
        (
            "empty_clause_abort_null.lm",
            r#"effect Ask
  cell get() -> String
end

cell main() -> String
  return handle
    perform Ask.get()
  with
    Ask.get() =>
  end
end
"#,
            "expected String, got Null",
        ),
        (
            "empty_handle_body_null.lm",
            r#"effect Ask
  cell get() -> Int
end

cell main() -> Int
  return handle
  with
    Ask.get() => resume(1)
  end
end
"#,
            "expected Int, got Null",
        ),
        (
            "resume_in_handle_body.lm",
            r#"effect Ask
  cell get() -> Int
end

cell main() -> Int
  return handle
    resume(1)
  with
    Ask.get() => resume(2)
  end
end
"#,
            "resume(...) outside of effect handler",
        ),
        (
            "resume_in_lambda_inside_handler.lm",
            r#"effect Ask
  cell get() -> Int
end

cell main() -> Int
  return handle
    perform Ask.get()
  with
    Ask.get() =>
      let f = fn() => resume(1)
      f()
  end
end
"#,
            "resume(...) outside of effect handler",
        ),
        (
            "handler_param_does_not_leak.lm",
            r#"effect Ask
  cell echo(msg: String) -> String
end

cell main() -> String
  let _ = handle
    perform Ask.echo("hi")
  with
    Ask.echo(msg) => resume(msg)
  end
  return msg
end
"#,
            "UNDEFINED VARIABLE",
        ),
        (
            "wrong_return_inside_handler.lm",
            r#"effect Ask
  cell get() -> String
end

cell main() -> String
  return handle
    perform Ask.get()
  with
    Ask.get() =>
      return 123
  end
end
"#,
            "expected String, got Int",
        ),
    ];

    for (filename, src, expected) in bad_cases {
        let file = write_fixture(tmp.path(), filename, src);
        let (ok, stdout, stderr) = check_file(&file, tmp.path());
        assert!(
            !ok,
            "{filename} must fail check\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.contains(expected),
            "{filename}: expected {expected:?}, got:\n{combined}"
        );
    }

    // 4. Exact lexical scope at runtime (JIT off and JIT on):
    //    `let x = 99` inside handle body must NOT shadow outer `x = 10` inside handler clause;
    //    method calls inside a handler clause (`buf.append(msg)`) must not confuse clause parsing.
    let exact_scope_ok = write_fixture(
        tmp.path(),
        "exact_scope_runtime.lm",
        r#"memory LogBuf
end

effect Ask
  cell val() -> Int
  cell note(msg: String) -> Null
end

cell main() -> String
  let x = 10
  let buf = LogBuf()
  let num = handle
    let x = 99
    perform Ask.note("recorded")
    perform Ask.val() + x
  with
    Ask.note(msg) =>
      buf.append(msg)
      resume(null)
    Ask.val() =>
      resume(x)
  end
  return "{num}:{length(buf.recent(10))}"
end
"#,
    );
    assert_check_and_run_both_modes_contains(&exact_scope_ok, tmp.path(), &["109:1"]);

    // 4b. Conditional resume vs abort (`if ... then resume(...) else ...`) returns
    //     both the resumed body value and the abort value cleanly (JIT off and JIT on).
    let cond_resume_abort = write_fixture(
        tmp.path(),
        "cond_resume_abort.lm",
        r#"effect Ask
  cell get() -> String
end

cell run_with(allow: Bool) -> String
  return handle
    "got:" + perform Ask.get()
  with
    Ask.get() => if allow then resume("ok") else "aborted"
  end
end

cell main() -> String
  return run_with(true) + "|" + run_with(false)
end
"#,
    );
    assert_check_and_run_both_modes_contains(&cond_resume_abort, tmp.path(), &["got:ok|aborted"]);

    // 5. Malformed effect inputs produce clean parse errors (no compiler panics).
    let malformed: &[(&str, &str)] = &[
        ("malformed_perform.lm", "cell main() -> Int\n  return perform E.\nend\n"),
        ("malformed_resume.lm", "cell main() -> Int\n  resume()\n  return 0\nend\n"),
        ("malformed_handle_no_with.lm", "cell main() -> Int\n  return handle\n    1\n  end\nend\n"),
        (
            "malformed_arrow_clause.lm",
            "effect E\n  cell op() -> Int\nend\ncell main() -> Int\n  return handle\n    perform E.op()\n  with\n    E.op() -> resume(1)\n  end\nend\n",
        ),
    ];
    for (filename, src) in malformed {
        let file = write_fixture(tmp.path(), filename, src);
        let (ok, stdout, stderr) = check_file(&file, tmp.path());
        assert!(!ok, "malformed {filename} must fail check");
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.contains("PARSE ERROR") && !combined.contains("Internal error"),
            "malformed {filename} should report clean PARSE ERROR without panic, got:\n{combined}"
        );
    }
}

#[test]
fn effects_algebraic_soundness_hardening_regressions() {
    let tmp = TempDir::new("conf-effects-hardening");

    // B1: Statement temp recycling inside handler clause must not clobber live body/outer temps.
    let live_temps = write_fixture(
        tmp.path(),
        "b1_live_temps.lm",
        r#"effect Ask
  cell get() -> Int
end

cell main() -> Int
  let inner = handle
    100 + perform Ask.get()
  with
    Ask.get() =>
      1 + 1
      let a = 10
      let b = 20
      let c = 30
      resume((a + b) + (c + 1))
  end
  let outer_add = 1000 + handle
    2 + 3
    perform Ask.get()
  with
    Ask.get() => resume(7)
  end
  return inner + outer_add
end
"#,
    );
    assert_check_and_run_both_modes_contains(&live_temps, tmp.path(), &["1168"]);

    // B2: `return helper()` in tail position inside `handle` must not corrupt EffectScope frame.
    let tail_call = write_fixture(
        tmp.path(),
        "b2_tail_call_in_handle.lm",
        r#"effect E
  cell ask() -> Int
end

cell helper() -> Int / {E}
  return perform E.ask()
end

cell run_in_handle() -> Int
  handle
    return helper()
  with
    E.ask() => resume(99)
  end
end

cell main() -> Int
  return run_in_handle()
end
"#,
    );
    assert_check_and_run_both_modes_contains(&tail_call, tmp.path(), &["99"]);

    // B3: `break` crossing a `handle` boundary must pop EffectScope (no leaked handler after loop).
    let break_unhandled = write_fixture(
        tmp.path(),
        "b3_break_cleans_handle.lm",
        r#"effect E
  cell ask() -> Int
end

cell main() -> Int
  for i in [1, 2, 3]
    handle
      if i == 1
        break
      end
      perform E.ask()
    with
      E.ask() => resume(10)
    end
  end
  return perform E.ask()
end
"#,
    );
    for no_jit in [true, false] {
        let (ok, stdout, stderr) = run_file(&break_unhandled, tmp.path(), no_jit);
        assert!(
            !ok,
            "leaked handler after break must not catch E.ask (no_jit={no_jit})"
        );
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.contains("unhandled effect: E.ask"),
            "expected unhandled effect: E.ask after break (no_jit={no_jit}), got:\n{combined}"
        );
    }

    // B3 (with outer handler): `break` exits inner handle cleanly and outer handler remains active.
    let break_outer_ok = write_fixture(
        tmp.path(),
        "b3_break_outer_ok.lm",
        r#"effect E
  cell ask() -> Int
end

cell main() -> Int
  return handle
    for i in [1, 2, 3]
      handle
        if i == 1
          break
        end
        perform E.ask()
      with
        E.ask() => resume(10)
      end
    end
    perform E.ask()
  with
    E.ask() => resume(77)
  end
end
"#,
    );
    assert_check_and_run_both_modes_contains(&break_outer_ok, tmp.path(), &["77"]);

    // B4: `handle` inside a closure capturing outer locals preserves handler metas and captures.
    let closure_handle = write_fixture(
        tmp.path(),
        "b4_closure_handle.lm",
        r#"effect Ask
  cell get() -> Int
end

cell main() -> Int
  let v = 42
  let f = fn() =>
    handle
      perform Ask.get()
    with
      Ask.get() => resume(v)
    end
  return f()
end
"#,
    );
    assert_check_and_run_both_modes_contains(&closure_handle, tmp.path(), &["42"]);

    // B5: Performing an effect across native higher-order builtin boundary (`map`) errors cleanly.
    let hof_boundary = write_fixture(
        tmp.path(),
        "b5_hof_boundary.lm",
        r#"effect Abort
  cell fail(v: Int) -> Int
end

cell main() -> list[Int]
  return handle
    map([1, 2, 3], fn(x: Int) => if x == 2 then perform Abort.fail(99) else x * 2)
  with
    Abort.fail(v) => [v]
  end
end
"#,
    );
    for no_jit in [true, false] {
        let (ok, stdout, stderr) = run_file(&hof_boundary, tmp.path(), no_jit);
        assert!(
            !ok,
            "HOF boundary perform must fail cleanly (no_jit={no_jit})"
        );
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.contains(
                "cannot perform effect 'Abort.fail' across native higher-order builtin boundary"
            ),
            "expected clean HOF boundary error (no_jit={no_jit}), got:\n{combined}"
        );
    }

    // M2 + M4 + M5 positive runtime regressions:
    // - M4: contextual keyword `State.set(v) => ...`
    // - M2: `match` arm ending in nested `if` inside handler clause
    // - M5: outer abort in loop truncating inner continuations cleanly
    let m2_m4_m5_ok = write_fixture(
        tmp.path(),
        "m2_m4_m5_ok.lm",
        r#"effect State
  cell get() -> Int
  cell set(v: Int) -> Null
end

effect Choose
  cell pick(n: Int) -> Int
end

effect A
  cell op() -> Int
end

effect B
  cell abort_it() -> Int
end

cell main() -> String
  let mut s = 0
  let state_val = handle
    perform State.set(42)
    perform State.get()
  with
    State.get() => resume(s)
    State.set(v) =>
      s = v
      resume(null)
  end

  let match_if_val = handle
    perform Choose.pick(1)
  with
    Choose.pick(n) =>
      match n
        1 ->
          if true
            42
          else
            99
          end
        _ -> 0
      end
  end

  let mut sum = 0
  for i in [1, 2, 3]
    let r = handle
      handle
        perform A.op()
      with
        A.op() => perform B.abort_it()
      end
    with
      B.abort_it() => i * 10
    end
    sum = sum + r
  end

  return "{state_val}:{match_if_val}:{sum}"
end
"#,
    );
    assert_check_and_run_both_modes_contains(&m2_m4_m5_ok, tmp.path(), &["42:42:60"]);

    // `when` expression runtime execution (both abort and resume arms inside `handle`,
    // guarding against off-by-one forward jump offsets in `Expr::WhenExpr`).
    let when_in_handle = write_fixture(
        tmp.path(),
        "when_in_handle_runtime.lm",
        r#"effect Ask
  cell get() -> Int
end

cell run_when(abort_now: Bool) -> Int
  return handle
    perform Ask.get() + 10
  with
    Ask.get() =>
      when
        abort_now -> 99
        _ -> resume(5)
      end
  end
end

cell main() -> String
  return "{run_when(true)}:{run_when(false)}"
end
"#,
    );
    assert_check_and_run_both_modes_contains(&when_in_handle, tmp.path(), &["99:15"]);

    // Static rejection regressions: QA#1, M1, M2 (`when`), M3 (`defer` & `StringInterp`), M6, M7.
    let static_rejections: &[(&str, &str, &str)] = &[
        (
            "qa1_annotated_lambda_resume.lm",
            r#"effect Ask
  cell get() -> String
end

cell main() -> String
  let f = handle
    let s = perform Ask.get()
    fn() -> String => "done:" + s
  with
    Ask.get() =>
      let g = fn() -> String => resume("x")
      g
  end
  return f()
end
"#,
            "resume(...) outside of effect handler",
        ),
        (
            "m1_nontail_resume_expr.lm",
            r#"effect Ask
  cell get() -> Int
end

cell main() -> Int
  return handle
    10 + perform Ask.get()
  with
    Ask.get() => 1 + resume(5)
  end
end
"#,
            "non-tail resume(...)",
        ),
        (
            "m1_nontail_resume_stmt.lm",
            r#"effect Ask
  cell get() -> String
end

cell main() -> String
  return handle
    perform Ask.get()
  with
    Ask.get() =>
      let _r = resume("ok")
      "dead"
  end
end
"#,
            "non-tail resume(...)",
        ),
        (
            "m2_when_wrong_abort.lm",
            r#"effect Ask
  cell get() -> Int
end

cell main() -> Int
  return handle
    perform Ask.get()
  with
    Ask.get() =>
      when
        true -> "WRONG"
        _ -> resume(5)
      end
  end
end
"#,
            "expected Int, got String",
        ),
        (
            "m3_defer_escapes_handle.lm",
            r#"@strict true

effect Log
  cell write(msg: String) -> Null
end

cell main() -> String / {emit}
  emit "start"
  return handle
    defer
      perform Log.write("escaped")
    end
    "ok"
  with
    Log.write(m) => resume(null)
  end
end
"#,
            "perform Log.write",
        ),
        (
            "m3_string_interp_escapes.lm",
            r#"@strict true

effect IO
  cell read() -> String
  cell write(msg: String) -> Null
end

cell main() -> String / {emit}
  emit "start"
  return handle
    let a = perform IO.read()
    "{a}:{perform IO.write(a)}"
  with
    IO.read() => resume("hi")
  end
end
"#,
            "perform IO.write",
        ),
        (
            "m6_duplicate_clause.lm",
            r#"effect Ask
  cell get() -> Int
end

cell main() -> Int
  return handle
    perform Ask.get()
  with
    Ask.get() => resume(1)
    Ask.get() => resume(2)
  end
end
"#,
            "duplicate handler clause for 'Ask.get'",
        ),
        (
            "m7_local_record_where_method.lm",
            r#"cell main() -> String
  record LocalUser
    email: String where email.contains("@")
  end
  let u = LocalUser(email: "a@b.com")
  return u.email
end
"#,
            "unsupported call target in constraint",
        ),
        (
            "m7_constraint_wrong_arity.lm",
            r#"record Bad
  name: String where contains(name)
end

cell main() -> Bad
  return Bad(name: "hi")
end
"#,
            "expects 2 argument(s), got 1",
        ),
        (
            "m7_constraint_removed_is_valid_email.lm",
            r#"record BadEmail
  email: String where is_valid_email(email)
end

cell main() -> BadEmail
  return BadEmail(email: "a@b.com")
end
"#,
            "unknown constraint function 'is_valid_email'",
        ),
    ];

    for (filename, src, expected) in static_rejections {
        let file = write_fixture(tmp.path(), filename, src);
        let (ok, stdout, stderr) = check_file(&file, tmp.path());
        assert!(
            !ok,
            "{filename} must fail check\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.contains(expected),
            "{filename}: expected {expected:?}, got:\n{combined}"
        );
    }
}

// ============================================================================
// 3. MARKDOWN SOURCE
// ============================================================================

#[test]
fn markdown_multi_block_lm_md_and_lumen_md_execute() {
    let tmp = TempDir::new("conf-md-multi");
    let src = r#"# Multi-Block Narrative

Documentation prose before the first block.

```json
{"ignored": true}
```

```lumen
record Greeting
  target: String
end
```

More prose between code blocks.

```lm
cell format_greeting(g: Greeting) -> String
  return "Hello, {g.target}!"
end
```

```lumen
cell main() -> String
  return format_greeting(Greeting(target: "Markdown"))
end
```
"#;

    let lm_md = write_fixture(tmp.path(), "doc.lm.md", src);
    let lumen_md = write_fixture(tmp.path(), "doc.lumen.md", src);

    assert_check_and_run_contains(&lm_md, tmp.path(), &["Hello, Markdown!"]);
    assert_check_and_run_contains(&lumen_md, tmp.path(), &["Hello, Markdown!"]);
}

#[test]
fn markdown_raw_lm_and_lumen_unfenced_and_docstring_execute() {
    let tmp = TempDir::new("conf-md-raw");
    let raw_src = r#"```
Doubles an integer value.
```
cell double(n: Int) -> Int
  return n * 2
end

cell main() -> Int
  return double(21)
end
"#;

    let lm = write_fixture(tmp.path(), "prog.lm", raw_src);
    let lumen = write_fixture(tmp.path(), "prog.lumen", raw_src);

    assert_check_and_run_contains(&lm, tmp.path(), &["42"]);
    assert_check_and_run_contains(&lumen, tmp.path(), &["42"]);
}

#[test]
fn markdown_nested_four_backtick_fence_executes() {
    let tmp = TempDir::new("conf-md-four-ticks");
    let file = write_fixture(
        tmp.path(),
        "nested.lm.md",
        r#"# Nested Fence Example

````lumen
cell main() -> String
  let snippet = "```lumen\n42\n```"
  return snippet
end
````
"#,
    );

    assert_check_and_run_contains(&file, tmp.path(), &["```lumen"]);
}

#[test]
fn markdown_directives_and_doc_mode_behavior() {
    let tmp = TempDir::new("conf-md-directives");

    // Directive inside fenced block is respected.
    let inside = write_fixture(
        tmp.path(),
        "det_inside.lm.md",
        r#"```lumen
@deterministic true

cell main() -> String
  return uuid()
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&inside, tmp.path());
    assert!(!ok, "@deterministic inside lumen fence must reject uuid()");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("nondeterministic"),
        "expected nondeterministic diagnostic, got:\n{combined}"
    );

    // @doc_mode true relaxes unresolved symbol errors.
    let doc_mode = write_fixture(
        tmp.path(),
        "doc_mode.lm.md",
        r#"@doc_mode true

```lumen
cell main() -> Int
  return undeclared_doc_placeholder
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&doc_mode, tmp.path());
    assert!(
        ok,
        "@doc_mode true should allow placeholder symbols:\n{stdout}\n{stderr}"
    );
}

#[test]
fn markdown_line_number_fidelity_unclosed_fence_and_prose_only() {
    let tmp = TempDir::new("conf-md-diags");

    // Line 1: heading
    // Line 2: blank
    // Line 3: ```lumen
    // Line 4: cell helper() -> Int
    // Line 5:   return 1
    // Line 6: end
    // Line 7: ```
    // Line 8: blank
    // Line 9: Prose paragraph
    // Line 10: blank
    // Line 11: ```lumen
    // Line 12: cell main() -> Int
    // Line 13:   let bad: Int = "oops"
    // Line 14:   return bad
    // Line 15: end
    // Line 16: ```
    let line_file = write_fixture(
        tmp.path(),
        "line_check.lm.md",
        "# Title\n\n```lumen\ncell helper() -> Int\n  return 1\nend\n```\n\nProse paragraph\n\n```lumen\ncell main() -> Int\n  let bad: Int = \"oops\"\n  return bad\nend\n```\n",
    );
    let (ok, stdout, stderr) = check_file(&line_file, tmp.path());
    assert!(!ok, "type mismatch on line 13 must fail check");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains(":13") || combined.contains("13 │"),
        "expected diagnostic pointing to original markdown line 13, got:\n{combined}"
    );

    let unclosed = write_fixture(
        tmp.path(),
        "unclosed.lm.md",
        "# Unclosed\n\n```lumen\ncell main() -> Int\n  return 1\nend\n",
    );
    let (ok, stdout, stderr) = check_file(&unclosed, tmp.path());
    assert!(!ok, "unclosed markdown fence must fail check");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("unterminated markdown block"),
        "expected unterminated markdown block diagnostic, got:\n{combined}"
    );

    let prose_only = write_fixture(
        tmp.path(),
        "prose.lm.md",
        "# Notes Only\n\nNo code blocks here.\n",
    );
    let (ok, stdout, stderr) = check_file(&prose_only, tmp.path());
    assert!(
        ok,
        "prose-only markdown should check cleanly as empty module:\n{stdout}\n{stderr}"
    );
    let (run_ok, stdout, stderr) = run_file(&prose_only, tmp.path(), true);
    assert!(!run_ok, "prose-only markdown has no main cell to run");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("undefined cell: main"),
        "expected undefined cell: main diagnostic, got:\n{combined}"
    );
}

#[test]
fn markdown_non_lumen_fence_isolation_ignores_directives_and_nested_blocks() {
    // Promoted from L7 (docs/reference/source-model.md:115-125):
    // Non-lumen fences (python, yaml, 4-backtick markdown, tilde fences) must
    // neither leak `@directive` lines nor extract nested ```lumen blocks.
    let tmp = TempDir::new("conf-md-fence-isolation");
    let isolated = write_fixture(
        tmp.path(),
        "non_lumen_isolated.lm.md",
        r#"# Fence Isolation

```python
@deterministic true
@strict true
def f():
    pass
```

````markdown
Example documentation fence:
```lumen
cell broken() -> Int
  return "this must never be compiled"
end
```
````

~~~yaml
@deterministic true
key: value
~~~

```lumen
cell main() -> String
  let id = uuid()
  return "ok:{length(id) > 0}"
end
```
"#,
    );
    assert_check_and_run_both_modes_contains(&isolated, tmp.path(), &["ok:true"]);

    // Verify original-line fidelity after a closed non-lumen fence.
    let line_check = write_fixture(
        tmp.path(),
        "after_non_lumen_line.lm.md",
        r#"# Line Check

```python
@deterministic true
x = 1
```

```lumen
cell main() -> Int
  return "wrong_line_10"
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&line_check, tmp.path());
    assert!(!ok, "type error after non-lumen fence must fail check");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains(":10") && combined.contains("expected Int, got String"),
        "expected line 10 type mismatch after non-lumen fence, got:\n{combined}"
    );
}

// ============================================================================
// 4. MODULE HANDLING
// ============================================================================

#[test]
fn modules_named_aliased_wildcard_and_simple_transitive_imports_execute() {
    let tmp = TempDir::new("conf-mod-imports");

    write_fixture(
        tmp.path(),
        "leaf.lm.md",
        r#"```lumen
pub cell wrap_label(s: String) -> String
  return "<" + s + ">"
end
```
"#,
    );

    write_fixture(
        tmp.path(),
        "mid.lm.md",
        r#"```lumen
import leaf: wrap_label

pub cell tag_value(name: String) -> String
  return wrap_label(name)
end
```
"#,
    );

    write_fixture(
        tmp.path(),
        "types_lib.lm.md",
        r#"```lumen
pub type Code = Int

pub enum Kind
  Alpha
  Beta
end

pub cell add(a: Int, b: Int) -> Code
  return a + b
end
```
"#,
    );

    write_fixture(
        tmp.path(),
        "wild.lm",
        r#"pub cell star_tag() -> String
  return "star"
end
"#,
    );

    let entry = write_fixture(
        tmp.path(),
        "main.lm.md",
        r#"```lumen
import mid: tag_value
import types_lib: add as plus, Code, Kind
import wild: *

cell kind_name(k: Kind) -> String
  match k
    Alpha -> return "alpha"
    Beta -> return "beta"
  end
end

cell main() -> String
  let tagged = tag_value("core")
  let sum: Code = plus(19, 23)
  return "{tagged}|{sum}|{kind_name(Alpha)}|{star_tag()}"
end
```
"#,
    );

    assert_check_and_run_contains(&entry, tmp.path(), &["<core>|42|alpha|star"]);
}

#[test]
fn modules_dotted_paths_directory_modules_and_extensions_execute() {
    let tmp = TempDir::new("conf-mod-paths");

    write_fixture(
        tmp.path(),
        "pkg/sub.lm.md",
        r#"```lumen
pub cell from_sub() -> String
  return "sub-md"
end
```
"#,
    );
    write_fixture(
        tmp.path(),
        "dirmod/mod.lumen.md",
        r#"```lumen
pub cell from_mod() -> String
  return "dir-mod"
end
```
"#,
    );
    write_fixture(
        tmp.path(),
        "dirmain/main.lumen",
        r#"pub cell from_main() -> String
  return "dir-main"
end
"#,
    );

    let entry = write_fixture(
        tmp.path(),
        "entry.lm",
        r#"import pkg.sub: from_sub
import dirmod: from_mod
import dirmain: from_main

cell main() -> String
  return "{from_sub()}|{from_mod()}|{from_main()}"
end
"#,
    );

    assert_check_and_run_contains(&entry, tmp.path(), &["sub-md|dir-mod|dir-main"]);
}

#[test]
fn modules_visibility_private_import_diagnostics() {
    let tmp = TempDir::new("conf-mod-vis");

    write_fixture(
        tmp.path(),
        "lib.lm.md",
        r#"```lumen
pub cell public_fn() -> Int
  return 1
end

cell secret_fn() -> Int
  return 2
end
```
"#,
    );

    let explicit_priv = write_fixture(
        tmp.path(),
        "explicit_priv.lm.md",
        r#"```lumen
import lib: secret_fn

cell main() -> Int
  return secret_fn()
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&explicit_priv, tmp.path());
    assert!(!ok, "explicit import of private symbol must fail check");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("private") && combined.contains("secret_fn"),
        "expected PrivateImport diagnostic for secret_fn, got:\n{combined}"
    );

    let wildcard_priv = write_fixture(
        tmp.path(),
        "wildcard_priv.lm.md",
        r#"```lumen
import lib: *

cell main() -> Int
  return secret_fn()
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&wildcard_priv, tmp.path());
    assert!(!ok, "using private symbol via wildcard import must fail");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("private") && combined.contains("secret_fn"),
        "expected PrivateImport diagnostic for wildcard private use, got:\n{combined}"
    );
}

#[test]
fn modules_missing_module_missing_symbol_and_circular_import_diagnostics() {
    let tmp = TempDir::new("conf-mod-errs");

    write_fixture(
        tmp.path(),
        "lib.lm.md",
        r#"```lumen
pub cell existing() -> Int
  return 1
end
```
"#,
    );

    let missing_mod = write_fixture(
        tmp.path(),
        "missing_mod.lm.md",
        r#"```lumen
import does_not_exist: *

cell main() -> Int
  return 0
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&missing_mod, tmp.path());
    assert!(!ok, "missing module import must fail check");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("does_not_exist") && combined.contains("not found"),
        "expected ModuleNotFound diagnostic, got:\n{combined}"
    );

    let missing_sym = write_fixture(
        tmp.path(),
        "missing_sym.lm.md",
        r#"```lumen
import lib: ghost_symbol

cell main() -> Int
  return 0
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&missing_sym, tmp.path());
    assert!(!ok, "missing symbol import must fail check");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("ghost_symbol") && combined.contains("not found"),
        "expected ImportedSymbolNotFound diagnostic, got:\n{combined}"
    );

    write_fixture(
        tmp.path(),
        "cycle_a.lm.md",
        r#"```lumen
import cycle_b: *

pub cell fa() -> Int
  return 1
end
```
"#,
    );
    write_fixture(
        tmp.path(),
        "cycle_b.lm.md",
        r#"```lumen
import cycle_a: *

pub cell fb() -> Int
  return 2
end
```
"#,
    );
    // L10: Deterministic 2-way cycle chain across repeated invocations.
    for _ in 0..3 {
        let (ok, stdout, stderr) = check_file(&tmp.path().join("cycle_a.lm.md"), tmp.path());
        assert!(!ok, "circular import must fail check");
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.contains("circular import")
                && combined.contains("cycle_a -> cycle_b -> cycle_a"),
            "expected deterministic 'cycle_a -> cycle_b -> cycle_a', got:\n{combined}"
        );
    }

    // L10: Deterministic 3-way cycle chain.
    write_fixture(
        tmp.path(),
        "c1.lm.md",
        "```lumen\nimport c2: f2\npub cell f1() -> Int\n  return f2()\nend\n```\n",
    );
    write_fixture(
        tmp.path(),
        "c2.lm.md",
        "```lumen\nimport c3: f3\npub cell f2() -> Int\n  return f3()\nend\n```\n",
    );
    write_fixture(
        tmp.path(),
        "c3.lm.md",
        "```lumen\nimport c1: f1\npub cell f3() -> Int\n  return f1()\nend\n```\n",
    );
    let (ok3, stdout3, stderr3) = check_file(&tmp.path().join("c1.lm.md"), tmp.path());
    assert!(!ok3, "3-way circular import must fail check");
    let combined3 = format!("{stdout3}\n{stderr3}");
    assert!(
        combined3.contains("circular import") && combined3.contains("c1 -> c2 -> c3 -> c1"),
        "expected deterministic 'c1 -> c2 -> c3 -> c1', got:\n{combined3}"
    );
}

#[test]
fn modules_transitive_record_exports_diamond_and_lir_merge_remapping() {
    // Promoted from L8 (SPEC.md §12) + LirModule::merge instruction remapping:
    // Transitive imports (`main` -> `mid` -> `leaf`), diamond imports, non-leak of
    // private transitive imports, `pub import` re-export, and cross-module string/lambda remapping.
    let tmp = TempDir::new("conf-mod-transitive-merge");
    write_fixture(
        tmp.path(),
        "leaf.lm.md",
        r#"```lumen
pub record Item
  label: String
end
```
"#,
    );
    write_fixture(
        tmp.path(),
        "mid.lm.md",
        r#"```lumen
import leaf: Item

pub enum Kind
  Alpha
  Beta
end

pub cell make_item(s: String) -> Item
  return Item(label: s)
end

pub cell is_alpha(k: Kind) -> Bool
  let check = fn(v: Kind) => match v
    Alpha -> true
    Beta -> false
  end
  return check(k)
end
```
"#,
    );
    write_fixture(
        tmp.path(),
        "side.lm.md",
        r#"```lumen
import leaf: Item

pub cell wrap_item(s: String) -> String
  return Item(label: s).label + "!"
end
```
"#,
    );
    write_fixture(
        tmp.path(),
        "reexport.lm.md",
        r#"```lumen
pub import leaf: Item
pub import leaf: Item as ReItem
```
"#,
    );
    // Main defines its own record + lambda before calling into `mid` and `side`
    // to exercise string_remap (NewRecord/IsVariant/GetField), colliding <lambda/0> remapping,
    // and direct + re-exported aliased record constructors (`Item as LocalItem`, `ReItem`).
    let entry = write_fixture(
        tmp.path(),
        "main.lm.md",
        r#"```lumen
import leaf: Item as LocalItem
import mid: make_item, Kind, is_alpha
import side: wrap_item
import reexport: Item, ReItem

record LocalDummy
  first_field: String
  second_field: Int
end

cell main() -> String
  let d = LocalDummy(first_field: "d", second_field: 7)
  let local_fn = fn(n: Int) => n + 1
  let k: Kind = Alpha
  let via_reexport = Item(label: "re")
  let via_alias = LocalItem(label: "al")
  let via_re_alias = ReItem(label: "ra")
  return "{d.first_field}:{local_fn(4)}:{make_item("x").label}:{is_alpha(k)}:{wrap_item("y")}:{via_reexport.label}:{via_alias.label}:{via_re_alias.label}"
end
```
"#,
    );
    assert_check_and_run_both_modes_contains(&entry, tmp.path(), &["d:5:x:true:y!:re:al:ra"]);

    // Non-`pub` import of `Item` inside `mid` must NOT leak to `main`.
    let leak_attempt = write_fixture(
        tmp.path(),
        "leak_check.lm.md",
        r#"```lumen
import mid: Item

cell main() -> Int
  return 0
end
```
"#,
    );
    let (ok, stdout, stderr) = check_file(&leak_attempt, tmp.path());
    assert!(
        !ok,
        "non-pub transitive import in mid must not leak to main"
    );
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("Item") && combined.contains("not found"),
        "expected ImportedSymbolNotFound for non-reexported Item, got:\n{combined}"
    );
}

#[test]
fn modules_pub_const_pub_effect_and_pub_trait_imports_execute() {
    // Promoted from L9 (SPEC.md §4.4, §12):
    // Named, aliased, wildcard, and private visibility enforcement for
    // `pub const`, `pub effect`, and `pub trait`.
    let tmp = TempDir::new("conf-mod-l9");
    write_fixture(
        tmp.path(),
        "defs.lm.md",
        r#"```lumen
const BASE: Int = 40
pub const ANSWER: Int = BASE + 2
const SECRET_CONST: Int = 99

pub effect Logger
  cell log(msg: String) -> String
end

effect SecretEff
  cell hidden() -> Int
end

pub cell emit_log(msg: String) -> String / {Logger}
  return perform Logger.log(msg)
end

pub trait BaseShow
  cell tag(self) -> String
end

pub trait Pretty: BaseShow
  cell render(self, prefix: String) -> String
end

pub record RemoteCard
  title: String
end

impl Pretty for RemoteCard
  cell tag(self) -> String
    return "remote"
  end

  cell render(self, prefix: String) -> String
    return prefix + ":" + self.title
  end
end

trait SecretTrait
  cell nope(self) -> Int
end
```
"#,
    );

    // 1. Named + aliased `pub const`, aliased `pub effect` matching cross-module perform,
    //    local `impl` of imported `pub trait`, and cross-module `impl` methods on imported
    //    `RemoteCard` (both direct and aliased `RemoteCard as RCard`) all work end-to-end.
    let ok_entry = write_fixture(
        tmp.path(),
        "main_ok.lm.md",
        r#"```lumen
import defs: ANSWER as A, Logger as MyLog, emit_log, Pretty, RemoteCard, RemoteCard as RCard

record Card
  title: String
end

impl Pretty for Card
  cell tag(self) -> String
    return "card"
  end

  cell render(self, prefix: String) -> String
    return prefix + ":" + self.title
  end
end

cell main() -> String
  let BASE = 999
  let logged = handle
    emit_log("hi")
  with
    MyLog.log(m) => resume("logged:" + m)
  end
  let c = Card(title: "ok")
  let rc = RemoteCard(title: "rem")
  let ac = RCard(title: "ali")
  return "{A}:{BASE}:{logged}:{Card.tag(c)}:{Card.render(c, "p")}:{RemoteCard.tag(rc)}:{RCard.render(ac, "q")}"
end
```
"#,
    );
    assert_check_and_run_both_modes_contains(
        &ok_entry,
        tmp.path(),
        &["42:999:logged:hi:card:p:ok:remote:q:ali"],
    );

    // 2. Wildcard import reaches `pub const`, `pub effect`, `pub trait`.
    let wild_ok = write_fixture(
        tmp.path(),
        "wild_ok.lm.md",
        r#"```lumen
import defs: *

cell main() -> String
  let logged = handle
    perform Logger.log("w")
  with
    Logger.log(m) => resume("[" + m + "]")
  end
  return "{ANSWER}:{logged}"
end
```
"#,
    );
    assert_check_and_run_both_modes_contains(&wild_ok, tmp.path(), &["42:[w]"]);

    // 3. Private visibility & imported-trait signature/missing-method diagnostics.
    let negative_cases: &[(&str, &str, &str)] = &[
        (
            "priv_const_named.lm.md",
            "```lumen\nimport defs: SECRET_CONST\ncell main() -> Int\n  return SECRET_CONST\nend\n```\n",
            "private",
        ),
        (
            "priv_const_wild.lm.md",
            "```lumen\nimport defs: *\ncell main() -> Int\n  return SECRET_CONST\nend\n```\n",
            "private",
        ),
        (
            "priv_eff_named.lm.md",
            "```lumen\nimport defs: SecretEff\ncell main() -> Int\n  return 0\nend\n```\n",
            "private",
        ),
        (
            "priv_eff_wild.lm.md",
            "```lumen\nimport defs: *\ncell main() -> Int\n  return handle\n    perform SecretEff.hidden()\n  with\n    SecretEff.hidden() => resume(1)\n  end\nend\n```\n",
            "private",
        ),
        (
            "priv_trait_named.lm.md",
            "```lumen\nimport defs: SecretTrait\ncell main() -> Int\n  return 0\nend\n```\n",
            "private",
        ),
        (
            "priv_trait_wild.lm.md",
            "```lumen\nimport defs: *\nrecord X\n  v: Int\nend\nimpl SecretTrait for X\n  cell nope(self) -> Int\n    return 1\n  end\nend\ncell main() -> Int\n  return 0\nend\n```\n",
            "private",
        ),
        (
            "imported_trait_missing_super_method.lm.md",
            "```lumen\nimport defs: Pretty\nrecord Bad\n  v: Int\nend\nimpl Pretty for Bad\n  cell render(self, prefix: String) -> String\n    return prefix\n  end\nend\ncell main() -> Int\n  return 0\nend\n```\n",
            "tag",
        ),
        (
            "imported_trait_sig_mismatch.lm.md",
            "```lumen\nimport defs: Pretty\nrecord BadSig\n  v: Int\nend\nimpl Pretty for BadSig\n  cell tag(self) -> String\n    return \"ok\"\n  end\n  cell render(self, prefix: Int) -> String\n    return \"bad\"\n  end\nend\ncell main() -> Int\n  return 0\nend\n```\n",
            "render",
        ),
    ];

    for (name, src, expected) in negative_cases {
        let file = write_fixture(tmp.path(), name, src);
        let (ok, stdout, stderr) = check_file(&file, tmp.path());
        assert!(
            !ok,
            "{name} must fail check\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        let combined = format!("{stdout}\n{stderr}");
        assert!(
            combined.to_lowercase().contains(&expected.to_lowercase()),
            "{name}: expected {expected:?}, got:\n{combined}"
        );
    }
}

// ============================================================================
// 5. KNOWN CONFORMANCE DRIFTS (CHARACTERIZATION REPROS FOR FOLLOW-ON SLICES)
// ============================================================================
// Each test below reproduces a confirmed spec/doc-vs-implementation gap on
// baseline `main` (tracked in #213 and `docs/research/CONFORMANCE_BASELINE.md`).
// When a follow-on PR fixes the corresponding slice, update the test to assert
// the conformant behavior and move it into the domain section above.

#[test]
fn known_drift_top_level_handler_unhandled_at_runtime() {
    // Documented in SPEC.md §4.10 & §9.2:1274-1283:
    // Top-level `handler` declarations compile but do not handle runtime `perform`.
    let tmp = TempDir::new("conf-drift-top-handler");
    let file = write_fixture(
        tmp.path(),
        "top_handler.lm.md",
        r#"```lumen
effect database
  cell query(sql: String) -> list[Int]
end

handler MockDb
  handle database.query(sql: String) -> list[Int]
    return [1, 2, 3]
  end
end

cell main() -> list[Int] / {database}
  return perform database.query("SELECT 1")
end
```
"#,
    );

    let (check_ok, _, check_err) = check_file(&file, tmp.path());
    assert!(check_ok, "top-level handler should compile: {check_err}");
    let (run_ok, stdout, stderr) = run_file(&file, tmp.path(), true);
    assert!(!run_ok, "expected known baseline unhandled effect error");
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("unhandled effect: database.query"),
        "unexpected diagnostic:\n{combined}"
    );
}
