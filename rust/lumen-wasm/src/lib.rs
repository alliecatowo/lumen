//! WebAssembly bindings for the Lumen compiler and VM.
//!
//! This crate provides a WASM-compatible interface for compiling and executing
//! Lumen programs in browser and WASI environments.

pub mod wasi;

use lumen_runtime::vm::vm::VM;
use wasm_bindgen::prelude::*;

/// Result of a compilation or execution operation.
///
/// JSON format:
/// - Success: `{"ok": "result_value"}`
/// - Error: `{"error": "error_message"}`
#[wasm_bindgen]
pub struct LumenResult {
    json: String,
    ok: bool,
}

#[wasm_bindgen]
impl LumenResult {
    /// Returns true if the operation succeeded.
    pub fn is_ok(&self) -> bool {
        self.ok
    }

    /// Returns true if the operation failed.
    pub fn is_err(&self) -> bool {
        !self.ok
    }

    /// Returns the result as a JSON string.
    pub fn to_json(&self) -> String {
        self.json.clone()
    }
}

impl LumenResult {
    fn ok(value: String) -> Self {
        let json = serde_json::json!({ "ok": value }).to_string();
        Self { json, ok: true }
    }

    fn err(error: String) -> Self {
        let json = serde_json::json!({ "error": error }).to_string();
        Self { json, ok: false }
    }
}

/// Largest source text the entry points accept. The compiler and VM run
/// synchronously on the caller's thread, so unbounded input would hang a page.
pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;

fn too_large(source: &str) -> Option<LumenResult> {
    (source.len() > MAX_SOURCE_BYTES).then(|| {
        LumenResult::err(format!(
            "source is too large ({} bytes; the limit is {})",
            source.len(),
            MAX_SOURCE_BYTES
        ))
    })
}

/// Run `f`, turning a panic into an error result. This only helps on targets built
/// with `panic = "unwind"` (native, tests); wasm release builds abort instead.
fn contained(f: impl FnOnce() -> LumenResult) -> LumenResult {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|_| LumenResult::err("internal error: the compiler panicked".to_string()))
}

/// Type-check a Lumen source file.
///
/// Returns a LumenResult:
/// - On success: `{"ok": "Type-checked successfully"}`
/// - On error: `{"error": "error message with diagnostics"}`
#[wasm_bindgen]
pub fn check(source: &str) -> LumenResult {
    if let Some(e) = too_large(source) {
        return e;
    }
    contained(|| check_inner(source))
}

fn check_inner(source: &str) -> LumenResult {
    match lumen_compiler::compile(source) {
        Ok(_) => LumenResult::ok("Type-checked successfully".to_string()),
        Err(err) => {
            let formatted = lumen_compiler::format_error(&err, source, "input.lm");
            LumenResult::err(formatted)
        }
    }
}

/// Compile Lumen source to LIR JSON.
///
/// Returns a LumenResult:
/// - On success: `{"ok": "<LIR JSON>"}`
/// - On error: `{"error": "error message with diagnostics"}`
#[wasm_bindgen]
pub fn compile(source: &str) -> LumenResult {
    if let Some(e) = too_large(source) {
        return e;
    }
    contained(|| compile_inner(source))
}

fn compile_inner(source: &str) -> LumenResult {
    match lumen_compiler::compile(source) {
        Ok(module) => match serde_json::to_string_pretty(&module) {
            Ok(json) => LumenResult::ok(json),
            Err(e) => LumenResult::err(format!("Failed to serialize LIR: {}", e)),
        },
        Err(err) => {
            let formatted = lumen_compiler::format_error(&err, source, "input.lm");
            LumenResult::err(formatted)
        }
    }
}

/// Maximum VM instructions a single `run` may execute.
const RUN_INSTRUCTION_BUDGET: u64 = 50_000_000;

/// Compile and execute Lumen source.
///
/// Returns a LumenResult:
/// - On success: `{"ok": "<output>"}`
/// - On error: `{"error": "error message"}`
///
/// The `cell_name` parameter specifies which cell to execute (default: "main").
#[wasm_bindgen]
pub fn run(source: &str, cell_name: Option<String>) -> LumenResult {
    if let Some(e) = too_large(source) {
        return e;
    }
    contained(|| run_inner(source, cell_name.as_deref().unwrap_or("main")))
}

fn run_inner(source: &str, cell: &str) -> LumenResult {
    // Compile the source
    let module = match lumen_compiler::compile(source) {
        Ok(m) => m,
        Err(err) => {
            let formatted = lumen_compiler::format_error(&err, source, "input.lm");
            return LumenResult::err(formatted);
        }
    };

    // Create VM instance and load module
    let mut vm = VM::new();
    // Untrusted source runs here (playground): bound the work so an infinite loop
    // returns an error instead of freezing the page.
    vm.set_instruction_limit(RUN_INSTRUCTION_BUDGET);
    vm.load(module);

    // Execute the specified cell
    match vm.execute(cell, vec![]) {
        Ok(result) => {
            // Format the result value as a string
            let output = format!("{}", result);
            LumenResult::ok(output)
        }
        Err(e) => LumenResult::err(format!("Runtime error: {:?}", e)),
    }
}

/// Get the version of the Lumen compiler.
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_check_valid() {
        let source = "```lumen\ncell main() -> Int\n    42\nend\n```";
        let result = check(source);
        assert!(result.is_ok());
    }

    #[test]
    fn test_check_invalid() {
        // Undefined variable
        let source = "```lumen\ncell main() -> Int\n    undefined_var\nend\n```";
        let result = check(source);
        assert!(result.is_err());
    }

    #[test]
    fn test_compile_valid() {
        let source = "```lumen\ncell main() -> Int\n    42\nend\n```";
        let result = compile(source);
        assert!(result.is_ok());
    }

    #[test]
    fn test_run_simple() {
        let source = "```lumen\ncell main() -> Int\n    42\nend\n```";
        let result = run(source, None);
        if result.is_err() {
            eprintln!("Run error: {}", result.to_json());
        }
        assert!(result.is_ok());
    }

    #[test]
    fn test_run_arithmetic() {
        let source = "```lumen\ncell main() -> Int\n    2 + 3\nend\n```";
        let result = run(source, Some("main".to_string()));
        if result.is_err() {
            eprintln!("Run error: {}", result.to_json());
        }
        assert!(result.is_ok());
    }

    #[test]
    fn runaway_program_hits_the_instruction_budget() {
        let source = "```lumen\ncell main() -> Int\n  let mut i = 0\n  while true\n    i = i + 1\n  end\n  return i\nend\n```";
        let result = run(source, None);
        assert!(
            result.is_err(),
            "infinite loop must stop: {}",
            result.to_json()
        );
    }

    #[test]
    fn oversized_source_is_rejected_before_compiling() {
        let big = "x".repeat(MAX_SOURCE_BYTES + 1);
        for r in [check(&big), compile(&big), run(&big, None)] {
            assert!(r.is_err());
            assert!(r.to_json().contains("too large"));
        }
    }

    #[test]
    fn ok_flag_does_not_depend_on_message_text() {
        // An error message that itself mentions "ok" must not look like success.
        let r = LumenResult::err("\"ok\" is not defined".to_string());
        assert!(r.is_err());
        assert!(!r.is_ok());
        assert!(LumenResult::ok("fine".to_string()).is_ok());
    }

    #[test]
    fn test_version() {
        let v = version();
        assert!(!v.is_empty());
        assert!(v.contains('.'));
    }

    #[test]
    fn wasm_parity_algebraic_effects_two_op_with_and_without_outer() {
        let with_outer = r#"@strict true

```lumen
effect IO
  cell read() -> String
  cell write(msg: String) -> Null
end

cell main() -> String / {emit}
  emit "go"
  let mut log = ""
  let v = handle
    handle
      let s = perform IO.read()
      perform IO.write("out:" + s)
      s
    with
      IO.read() => resume("hello")
    end
  with
    IO.write(msg) =>
      log = msg
      resume(null)
  end
  return v + "|" + log
end
```
"#;
        let chk = check(with_outer);
        assert!(chk.is_ok(), "check failed: {}", chk.to_json());
        let res = run(with_outer, None);
        assert!(res.is_ok(), "run failed: {}", res.to_json());
        assert!(
            res.to_json().contains("hello|out:hello"),
            "unexpected run output: {}",
            res.to_json()
        );

        let partial_strict_err = r#"@strict true

```lumen
effect IO
  cell read() -> String
  cell write(msg: String) -> Null
end

cell main() -> String / {emit}
  emit "go"
  return handle
    let s = perform IO.read()
    perform IO.write(s)
    s
  with
    IO.read() => resume("hello")
  end
end
```
"#;
        let chk = check(partial_strict_err);
        assert!(chk.is_err(), "partial handler must fail check");
        assert!(
            chk.to_json().contains("IO.write"),
            "expected IO.write in diagnostic: {}",
            chk.to_json()
        );

        let partial_runtime_err = r#"```lumen
effect IO
  cell read() -> String
  cell write(msg: String) -> Null
end

cell main() -> String / {IO}
  return handle
    let s = perform IO.read()
    perform IO.write(s)
    s
  with
    IO.read() => resume("hello")
  end
end
```
"#;
        let res = run(partial_runtime_err, None);
        assert!(res.is_err(), "escaping IO.write must fail at runtime");
        assert!(
            res.to_json().contains("unhandled effect: IO.write"),
            "unexpected runtime error: {}",
            res.to_json()
        );
    }

    #[test]
    fn wasm_parity_wrong_abort_resume_arity_signature_and_where_constraint() {
        let compile_fail_cases: &[(&str, &str, &str)] = &[
            (
                "wrong_abort",
                "effect Ask\n  cell get() -> String\nend\ncell main() -> String\n  return handle\n    perform Ask.get()\n  with\n    Ask.get() => 42\n  end\nend\n",
                "expected String, got Int",
            ),
            (
                "wrong_resume",
                "effect Ask\n  cell get() -> String\nend\ncell main() -> String\n  return handle\n    perform Ask.get()\n  with\n    Ask.get() => resume(42)\n  end\nend\n",
                "expected String, got Int",
            ),
            (
                "perform_arity",
                "effect Math\n  cell add(a: Int, b: Int) -> Int\nend\ncell main() -> Int\n  return handle\n    perform Math.add(1)\n  with\n    Math.add(a, b) => resume(a + b)\n  end\nend\n",
                "arguments",
            ),
            (
                "clause_signature",
                "effect Math\n  cell add(a: Int, b: Int) -> Int\nend\ncell main() -> Int\n  return handle\n    perform Math.add(1, 2)\n  with\n    Math.add(a: String, b: Int) => resume(b)\n  end\nend\n",
                "expected Int, got String",
            ),
            (
                "stray_resume",
                "cell main() -> Int\n  resume(99)\n  return 0\nend\n",
                "outside of effect handler",
            ),
            (
                "where_method_constraint",
                "record User\n  email: String where email.contains(\"@\")\nend\ncell main() -> String\n  return User(email: \"a@b.com\").email\nend\n",
                "unsupported call target in constraint",
            ),
            (
                "annotated_lambda_resume",
                "effect Ask\n  cell get() -> String\nend\ncell main() -> String\n  let f = handle\n    let s = perform Ask.get()\n    fn() -> String => s\n  with\n    Ask.get() =>\n      let g = fn() -> String => resume(\"x\")\n      g\n  end\n  return f()\nend\n",
                "outside of effect handler",
            ),
            (
                "nontail_resume",
                "effect Ask\n  cell get() -> Int\nend\ncell main() -> Int\n  return handle\n    perform Ask.get()\n  with\n    Ask.get() => 1 + resume(5)\n  end\nend\n",
                "non-tail resume(...)",
            ),
            (
                "duplicate_clause",
                "effect Ask\n  cell get() -> Int\nend\ncell main() -> Int\n  return handle\n    perform Ask.get()\n  with\n    Ask.get() => resume(1)\n    Ask.get() => resume(2)\n  end\nend\n",
                "duplicate handler clause",
            ),
            (
                "wrong_casing",
                "effect IO\n  cell read() -> String\nend\ncell main() -> String\n  return handle\n    perform IO.read()\n  with\n    io.read() => resume(\"x\")\n  end\nend\n",
                "expected effect 'IO', got effect 'io'",
            ),
            (
                "unknown_op",
                "effect IO\n  cell read() -> String\nend\ncell main() -> String\n  return handle\n    perform IO.nope()\n  with\n    IO.read() => resume(\"x\")\n  end\nend\n",
                "IO.nope",
            ),
            (
                "perform_too_many_args",
                "effect Math\n  cell add(a: Int, b: Int) -> Int\nend\ncell main() -> Int\n  return handle\n    perform Math.add(1, 2, 3)\n  with\n    Math.add(a, b) => resume(a + b)\n  end\nend\n",
                "arguments",
            ),
            (
                "clause_too_few_params",
                "effect Math\n  cell add(a: Int, b: Int) -> Int\nend\ncell main() -> Int\n  return handle\n    perform Math.add(1, 2)\n  with\n    Math.add(a) => resume(a)\n  end\nend\n",
                "arguments",
            ),
            (
                "local_record_where_arity",
                "cell main() -> String\n  record Bad\n    name: String where contains(name)\n  end\n  return Bad(name: \"hi\").name\nend\n",
                "expects 2 argument(s), got 1",
            ),
            (
                "malformed_effect_syntax",
                "cell main() -> Int\n  return perform E.\nend\n",
                "expecting",
            ),
        ];

        for (label, src, expected) in compile_fail_cases {
            let chk = check(src);
            assert!(chk.is_err(), "{label}: check should fail");
            assert!(
                chk.to_json().contains(expected),
                "{label}: expected {expected:?} in check error, got: {}",
                chk.to_json()
            );
            let res = run(src, None);
            assert!(res.is_err(), "{label}: run should fail");
            assert!(
                res.to_json().contains(expected),
                "{label}: expected {expected:?} in run error, got: {}",
                res.to_json()
            );
        }

        // Runtime VM arity guard (too few and too many) + HOF boundary + positive hardening parity.
        let runtime_arity_few = r#"cell main() -> Int
  return handle
    perform Ghost.ping()
  with
    Ghost.ping(a) => resume(a)
  end
end
"#;
        let res = run(runtime_arity_few, None);
        assert!(res.is_err(), "undeclared effect too-few arity must fail");
        assert!(
            res.to_json().contains("effect arity mismatch"),
            "unexpected error: {}",
            res.to_json()
        );

        let runtime_arity_many = r#"cell main() -> Int
  return handle
    perform Ghost.ping(1, 2)
  with
    Ghost.ping(a) => resume(a)
  end
end
"#;
        let res_many = run(runtime_arity_many, None);
        assert!(res_many.is_err(), "undeclared effect too-many arity must fail");
        assert!(
            res_many.to_json().contains("effect arity mismatch"),
            "unexpected error: {}",
            res_many.to_json()
        );

        let hof_boundary = r#"effect Abort
  cell fail(v: Int) -> Int
end
cell main() -> list[Int]
  return handle
    map([1, 2, 3], fn(x: Int) => if x == 2 then perform Abort.fail(99) else x * 2)
  with
    Abort.fail(v) => [v]
  end
end
"#;
        let res_hof = run(hof_boundary, None);
        assert!(res_hof.is_err(), "HOF boundary perform must fail cleanly");
        assert!(
            res_hof
                .to_json()
                .contains("cannot perform effect 'Abort.fail' across native higher-order builtin boundary"),
            "unexpected error: {}",
            res_hof.to_json()
        );

        // Positive runtime parity: B1 live temps, B2 tail call, B4 closure handle, M4 State.set, L3 contains().
        let hardening_ok = r#"effect State
  cell get() -> Int
  cell set(v: Int) -> Null
end
record User
  email: String where contains(email, "@")
end
cell read_state() -> Int / {State}
  return perform State.get()
end
cell main() -> String
  let mut s = 0
  let v = handle
    perform State.set(42)
    100 + read_state()
  with
    State.get() =>
      1 + 1
      resume(s)
    State.set(x) =>
      s = x
      resume(null)
  end
  let u = User(email: "a@b.com")
  let f = fn() =>
    handle
      perform State.get()
    with
      State.get() => resume(v)
    end
  return "{f()}:{u.email}"
end
"#;
        let res_ok = run(hardening_ok, None);
        assert!(res_ok.is_ok(), "hardening parity should pass: {}", res_ok.to_json());
        assert!(
            res_ok.to_json().contains("142:a@b.com"),
            "unexpected output: {}",
            res_ok.to_json()
        );

        let where_violated = r#"record User
  email: String where contains(email, "@")
end
cell main() -> String
  return User(email: "invalid").email
end
"#;
        let res_viol = run(where_violated, None);
        assert!(res_viol.is_err(), "violated contains() must halt at runtime");
        assert!(
            res_viol.to_json().contains("Constraint failed for field 'email'"),
            "unexpected error: {}",
            res_viol.to_json()
        );
    }

    #[test]
    fn wasm_parity_markdown_non_lumen_fence_isolation() {
        let isolated = r#"# Doc

```python
@deterministic true
def f():
    pass
```

````markdown
```lumen
cell broken() -> Int
  return "ignored"
end
```
````

~~~yaml
@strict true
~~~

```lumen
cell main() -> String
  let id = uuid()
  return "ok:{length(id) > 0}"
end
```
"#;
        let chk = check(isolated);
        assert!(
            chk.is_ok(),
            "non-lumen fences must not leak directives or nested blocks: {}",
            chk.to_json()
        );
        let res = run(isolated, None);
        assert!(res.is_ok(), "isolated markdown doc must run: {}", res.to_json());
        assert!(
            res.to_json().contains("ok:true"),
            "unexpected output: {}",
            res.to_json()
        );

        let pub_decls = r#"pub const ANSWER: Int = 42
pub effect Logger
  cell log(msg: String) -> String
end
pub trait Showable
  cell show(self) -> String
end
cell main() -> String
  let logged = handle
    perform Logger.log("ok")
  with
    Logger.log(m) => resume(m)
  end
  return "{ANSWER}:{logged}"
end
"#;
        let pub_res = run(pub_decls, None);
        assert!(
            pub_res.is_ok() && pub_res.to_json().contains("42:ok"),
            "pub const/effect/trait must run cleanly in WASM: {}",
            pub_res.to_json()
        );
    }

    #[test]
    fn wasm_parity_union_typed_match_and_bytes_literals() {
        let valid = r#"enum Color
  Red
  Blue
end
cell describe(v: Int | String | Color | Bytes | Null) -> String
  match v
    n: Null -> return "null"
    n: Int -> return "i:{n}"
    s: String -> return "s:{s}"
    c: Color -> return "c:{c is Color}"
    b: Bytes -> return "b:{length(b)}:{b[0]}:{b == b"4869"}"
  end
end
cell main() -> String
  return describe(null) + "|" + describe(7) + "|" + describe("x") + "|" + describe(Red) + "|" + describe(b"4869")
end
"#;
        let res = run(valid, None);
        assert!(res.is_ok(), "L1+L4 valid program must run in WASM: {}", res.to_json());
        assert!(
            res.to_json().contains("null|i:7|s:x|c:true|b:2:72:true"),
            "unexpected WASM output: {}",
            res.to_json()
        );

        let disjoint = "cell f(v: Int | String) -> Int\n  match v\n    b: Bool -> return 1\n    _ -> return 0\n  end\nend\n";
        let chk = check(disjoint);
        assert!(chk.is_err(), "impossible union match arm must fail check in WASM");
        assert!(
            chk.to_json().contains("Bool"),
            "unexpected WASM diagnostic: {}",
            chk.to_json()
        );
    }

    #[test]
    fn wasm_parity_named_enum_variant_payloads() {
        let valid = r#"enum Node
  Cons(value: Int, next: Node)
  Nil
end
enum Either
  Left(Int)
  Right(String)
end
effect Ask
  cell get() -> Int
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
cell sum_pair(list: Node) -> Int
  match list
    Cons(pair) ->
      let (v, rest) = pair
      return v + sum_pair(rest)
    Nil -> return 0
  end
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
  let n = 10
  let xs = Cons(n, Cons(32, Nil))
  let e = Left(n)
  let ev = match e
    Left(v) -> v
    Right(_) -> 0
  end
  return "{sum_dot(xs)}:{sum_named(xs)}:{sum_pair(xs)}:{ev}:{run_when(true)}:{run_when(false)}"
end
"#;
        let res = run(valid, None);
        assert!(res.is_ok(), "L2+when must run in WASM: {}", res.to_json());
        assert!(
            res.to_json().contains("42:42:42:10:99:15"),
            "unexpected WASM output: {}",
            res.to_json()
        );

        let bad_type = "enum MyRes\n  MyOk(value: Int)\nend\ncell main() -> MyRes\n  return MyOk(value: \"bad\")\nend\n";
        let chk_type = check(bad_type);
        assert!(chk_type.is_err(), "wrong field type must fail check in WASM");
        assert!(
            chk_type.to_json().contains("expected Int, got String"),
            "unexpected WASM diagnostic: {}",
            chk_type.to_json()
        );

        let bad_field = "enum MyRes\n  MyOk(value: Int)\nend\ncell main() -> MyRes\n  return MyOk(nope: 1)\nend\n";
        let chk_field = check(bad_field);
        assert!(chk_field.is_err(), "unknown enum field must fail check in WASM");
        assert!(
            chk_field.to_json().contains("nope"),
            "unexpected WASM diagnostic: {}",
            chk_field.to_json()
        );
    }
}
