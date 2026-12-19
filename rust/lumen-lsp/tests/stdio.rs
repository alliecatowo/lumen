//! Drives the real `lumen-lsp` binary over stdio: non-ASCII documents must not
//! crash the server, and every request must get exactly one reply.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const DOC: &str = "cell greet(name: String) -> String\n  let s = \"héllo 😀 wörld\" + name\n  return s\nend\n\ncell main() -> String\n  let msg = \"é\" + greet(\"ü\")\n  return msg\nend\n";
const URI: &str = "file:///unicode.lm";

struct Client {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    next_id: i64,
}

impl Client {
    fn start() -> Self {
        Self::start_in(Value::Null)
    }

    fn start_in(root_uri: Value) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_lumen-lsp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn lumen-lsp");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut len = 0usize;
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) == 0 {
                        return;
                    }
                    let header = header.trim();
                    if header.is_empty() {
                        break;
                    }
                    if let Some(v) = header.strip_prefix("Content-Length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0u8; len];
                if reader.read_exact(&mut body).is_err() {
                    return;
                }
                if tx.send(serde_json::from_slice(&body).unwrap()).is_err() {
                    return;
                }
            }
        });
        let mut c = Client {
            child,
            stdin,
            rx,
            next_id: 1,
        };
        let init = c.request(
            "initialize",
            json!({ "processId": null, "rootUri": root_uri, "capabilities": {} }),
        );
        assert!(init["result"]["capabilities"].is_object(), "{init}");
        c.notify("initialized", json!({}));
        c
    }

    fn send(&mut self, msg: Value) {
        let body = msg.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        self.stdin.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Send a request and return its response, skipping notifications.
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let msg = self
                .rx
                .recv_timeout(Duration::from_secs(20))
                .unwrap_or_else(|_| {
                    panic!(
                        "no reply to {method}; server alive: {:?}",
                        self.child.try_wait()
                    )
                });
            if msg.get("id") == Some(&json!(id)) {
                return msg;
            }
        }
    }

    fn at(&mut self, method: &str, line: u32, character: u32) -> Value {
        self.request(
            method,
            json!({ "textDocument": { "uri": URI }, "position": { "line": line, "character": character } }),
        )
    }

    fn assert_alive(&mut self) {
        assert!(self.child.try_wait().unwrap().is_none(), "lumen-lsp exited");
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// UTF-16 column of the first `needle` on `line` of DOC, plus `plus`.
fn col(line: usize, needle: &str, plus: u32) -> u32 {
    let l = DOC.lines().nth(line).unwrap();
    let byte = l.find(needle).unwrap();
    l[..byte].encode_utf16().count() as u32 + plus
}

fn open(c: &mut Client) {
    c.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": URI, "languageId": "lumen", "version": 1, "text": DOC } }),
    );
    // Wait for the open to be processed (diagnostics are published for every open).
    loop {
        let msg =
            c.rx.recv_timeout(Duration::from_secs(20))
                .expect("diagnostics after didOpen");
        if msg["method"] == "textDocument/publishDiagnostics" {
            break;
        }
    }
}

#[test]
fn non_ascii_lines_do_not_crash_hover_definition_signature_help_or_rename() {
    let mut c = Client::start();
    open(&mut c);

    // `greet` on line 6 sits after an `é`, so its byte offset differs from its UTF-16 column.
    let greet = col(6, "greet", 2);

    let hover = c.at("textDocument/hover", 6, greet);
    assert!(hover["error"].is_null(), "{hover}");
    assert!(
        hover["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("greet"),
        "{hover}"
    );

    let def = c.at("textDocument/definition", 6, greet);
    assert!(def["error"].is_null(), "{def}");
    assert_eq!(def["result"]["range"]["start"]["line"], 0, "{def}");

    let sig = c.request(
        "textDocument/signatureHelp",
        json!({ "textDocument": { "uri": URI }, "position": { "line": 6, "character": col(6, "\")", 0) } }),
    );
    assert!(sig["error"].is_null(), "{sig}");
    assert!(
        sig["result"]["signatures"][0]["label"]
            .as_str()
            .unwrap_or("")
            .contains("greet"),
        "{sig}"
    );

    let prep = c.at("textDocument/prepareRename", 6, greet);
    assert!(prep["error"].is_null(), "{prep}");
    assert_eq!(
        prep["result"]["start"]["character"],
        col(6, "greet", 0),
        "{prep}"
    );
    assert_eq!(
        prep["result"]["end"]["character"],
        col(6, "greet", 5),
        "{prep}"
    );

    // Every column of every line, including mid-surrogate and past-the-end positions.
    for method in [
        "textDocument/hover",
        "textDocument/definition",
        "textDocument/prepareRename",
        "textDocument/implementation",
    ] {
        for line in 0..12 {
            for character in 0..45 {
                let r = c.at(method, line, character);
                assert!(r["error"].is_null(), "{method} {line}:{character}: {r}");
            }
        }
    }
    for line in 0..9 {
        for character in 0..45 {
            let r = c.request(
                "textDocument/signatureHelp",
                json!({ "textDocument": { "uri": URI }, "position": { "line": line, "character": character } }),
            );
            assert!(
                r["error"].is_null(),
                "signatureHelp {line}:{character}: {r}"
            );
        }
    }

    c.assert_alive();
    // And it still answers afterwards.
    assert!(c.at("textDocument/hover", 6, greet)["result"].is_object());
}

#[test]
fn every_request_gets_a_reply() {
    let mut c = Client::start();
    open(&mut c);

    let unknown = c.request("textDocument/noSuchMethod", json!({}));
    assert_eq!(unknown["error"]["code"], -32601, "{unknown}");

    let bad = c.request("textDocument/hover", json!({ "nonsense": true }));
    assert_eq!(bad["error"]["code"], -32602, "{bad}");

    c.assert_alive();
    assert!(c.at("textDocument/hover", 0, 6)["error"].is_null());
}

#[test]
fn edits_beyond_the_line_end_are_applied_and_close_clears_the_document() {
    let mut c = Client::start();
    open(&mut c);

    // Replace from column 1 to a column far past the end of line 0.
    c.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": URI, "version": 2 },
            "contentChanges": [{
                "range": { "start": { "line": 0, "character": 5 }, "end": { "line": 0, "character": 500 } },
                "text": "welcome(name: String) -> String"
            }]
        }),
    );
    // Wait for the re-published diagnostics, then hover the renamed cell.
    loop {
        let msg =
            c.rx.recv_timeout(Duration::from_secs(20))
                .expect("diagnostics after didChange");
        if msg["method"] == "textDocument/publishDiagnostics" {
            break;
        }
    }
    let hover = c.at("textDocument/hover", 0, 7);
    assert!(
        hover["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("welcome"),
        "{hover}"
    );

    // Closing publishes empty diagnostics and forgets the text.
    c.notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": URI } }),
    );
    loop {
        let msg =
            c.rx.recv_timeout(Duration::from_secs(20))
                .expect("diagnostics after didClose");
        if msg["method"] == "textDocument/publishDiagnostics" {
            assert_eq!(msg["params"]["diagnostics"], json!([]), "{msg}");
            break;
        }
    }
    let after = c.at("textDocument/hover", 0, 7);
    assert!(after["result"].is_null(), "{after}");
    c.assert_alive();
}

const MD_URI: &str = "file:///unicode.lm.md";
const MD_DOC: &str = "# Café ☕ — notes\n\nSome prose with 😀 emoji before the code.\n\n```lumen\ncell greet(name: String) -> String\n  let s = \"héllo 😀 wörld\" + name\n  return s\nend\n\ncell main() -> String\n  let msg = \"é\" + greet(\"ü\")\n  return msg\nend\n```\n\nTrailing prose ñ.\n";

#[test]
fn every_feature_survives_non_ascii_markdown_and_code_documents() {
    let mut c = Client::start();
    for (uri, text) in [(URI, DOC), (MD_URI, MD_DOC)] {
        c.notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": uri, "languageId": "lumen", "version": 1, "text": text } }),
        );
        loop {
            let msg =
                c.rx.recv_timeout(Duration::from_secs(20))
                    .expect("diagnostics");
            if msg["method"] == "textDocument/publishDiagnostics" && msg["params"]["uri"] == uri {
                break;
            }
        }
        let doc = json!({ "uri": uri });
        for (method, params) in [
            (
                "textDocument/documentSymbol",
                json!({ "textDocument": doc }),
            ),
            (
                "textDocument/semanticTokens/full",
                json!({ "textDocument": doc }),
            ),
            ("textDocument/foldingRange", json!({ "textDocument": doc })),
            (
                "textDocument/formatting",
                json!({ "textDocument": doc, "options": { "tabSize": 2, "insertSpaces": true } }),
            ),
            (
                "textDocument/inlayHint",
                json!({ "textDocument": doc, "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 30, "character": 0 } } }),
            ),
            (
                "textDocument/codeAction",
                json!({ "textDocument": doc, "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 30, "character": 0 } }, "context": { "diagnostics": [] } }),
            ),
        ] {
            let r = c.request(method, params);
            assert!(r["error"].is_null(), "{method} on {uri}: {r}");
        }
        for line in 0..16u32 {
            for character in 0..30u32 {
                let p = json!({ "textDocument": doc, "position": { "line": line, "character": character } });
                for method in [
                    "textDocument/completion",
                    "textDocument/hover",
                    "textDocument/definition",
                    "textDocument/implementation",
                ] {
                    let r = c.request(method, p.clone());
                    assert!(
                        r["error"].is_null(),
                        "{method} {uri} {line}:{character}: {r}"
                    );
                }
            }
        }
        c.assert_alive();
    }
}

#[test]
fn lsp_diagnostics_parity_for_algebraic_effects_and_where_constraints() {
    let mut c = Client::start();

    let open_and_wait_diags = |c: &mut Client, uri: &str, text: &str| -> Vec<Value> {
        c.notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": uri, "languageId": "lumen", "version": 1, "text": text } }),
        );
        loop {
            let msg =
                c.rx.recv_timeout(Duration::from_secs(20))
                    .expect("publishDiagnostics");
            if msg["method"] == "textDocument/publishDiagnostics" && msg["params"]["uri"] == uri {
                return msg["params"]["diagnostics"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
            }
        }
    };

    // 1. Valid two-operation nested algebraic effects -> zero diagnostics.
    let valid_two_op = r#"@strict true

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
      perform IO.write(s)
      s
    with
      IO.read() => resume("hello")
    end
  with
    IO.write(msg) =>
      log = msg
      resume(null)
  end
  return v + ":" + log
end
"#;
    let diags = open_and_wait_diags(&mut c, "file:///effects_valid_two_op.lm", valid_two_op);
    assert!(
        diags.is_empty(),
        "valid two-op nested handler should produce 0 diagnostics, got: {diags:?}"
    );

    // 2. Failing effect & constraint cases must produce non-empty diagnostics matching CLI/WASM.
    let error_cases: &[(&str, &str, &str)] = &[
        (
            "file:///effects_partial.lm",
            "@strict true\neffect IO\n  cell read() -> String\n  cell write(msg: String) -> Null\nend\ncell main() -> String / {emit}\n  emit \"go\"\n  return handle\n    let s = perform IO.read()\n    perform IO.write(s)\n    s\n  with\n    IO.read() => resume(\"hello\")\n  end\nend\n",
            "io",
        ),
        (
            "file:///effects_wrong_abort.lm",
            "effect Ask\n  cell get() -> String\nend\ncell main() -> String\n  return handle\n    perform Ask.get()\n  with\n    Ask.get() => 42\n  end\nend\n",
            "expected String, got Int",
        ),
        (
            "file:///effects_wrong_resume.lm",
            "effect Ask\n  cell get() -> String\nend\ncell main() -> String\n  return handle\n    perform Ask.get()\n  with\n    Ask.get() => resume(42)\n  end\nend\n",
            "expected String, got Int",
        ),
        (
            "file:///effects_arity.lm",
            "effect Math\n  cell add(a: Int, b: Int) -> Int\nend\ncell main() -> Int\n  return handle\n    perform Math.add(1)\n  with\n    Math.add(a, b) => resume(a + b)\n  end\nend\n",
            "arguments",
        ),
        (
            "file:///effects_clause_sig.lm",
            "effect Math\n  cell add(a: Int, b: Int) -> Int\nend\ncell main() -> Int\n  return handle\n    perform Math.add(1, 2)\n  with\n    Math.add(a: String, b: Int) => resume(b)\n  end\nend\n",
            "expected Int, got String",
        ),
        (
            "file:///effects_stray_resume.lm",
            "cell main() -> Int\n  resume(99)\n  return 0\nend\n",
            "outside of effect handler",
        ),
        (
            "file:///where_method_err.lm",
            "record User\n  email: String where email.contains(\"@\")\nend\ncell main() -> String\n  return User(email: \"a@b.com\").email\nend\n",
            "unsupported call target in constraint",
        ),
        (
            "file:///effects_annotated_lambda_resume.lm",
            "effect Ask\n  cell get() -> String\nend\ncell main() -> String\n  let f = handle\n    let s = perform Ask.get()\n    fn() -> String => s\n  with\n    Ask.get() =>\n      let g = fn() -> String => resume(\"x\")\n      g\n  end\n  return f()\nend\n",
            "outside of effect handler",
        ),
        (
            "file:///effects_nontail_resume.lm",
            "effect Ask\n  cell get() -> Int\nend\ncell main() -> Int\n  return handle\n    perform Ask.get()\n  with\n    Ask.get() => 1 + resume(5)\n  end\nend\n",
            "non-tail resume(...)",
        ),
        (
            "file:///effects_duplicate_clause.lm",
            "effect Ask\n  cell get() -> Int\nend\ncell main() -> Int\n  return handle\n    perform Ask.get()\n  with\n    Ask.get() => resume(1)\n    Ask.get() => resume(2)\n  end\nend\n",
            "duplicate handler clause",
        ),
        (
            "file:///effects_when_wrong_abort.lm",
            "effect Ask\n  cell get() -> Int\nend\ncell main() -> Int\n  return handle\n    perform Ask.get()\n  with\n    Ask.get() =>\n      when\n        true -> \"WRONG\"\n        _ -> resume(5)\n      end\n  end\nend\n",
            "expected Int, got String",
        ),
        (
            "file:///effects_defer_escape.lm",
            "@strict true\neffect Log\n  cell write(msg: String) -> Null\nend\ncell main() -> String / {emit}\n  emit \"go\"\n  return handle\n    defer\n      perform Log.write(\"escaped\")\n    end\n    \"ok\"\n  with\n    Log.write(m) => resume(null)\n  end\nend\n",
            "perform Log.write",
        ),
        (
            "file:///where_local_record_arity.lm",
            "cell main() -> String\n  record Bad\n    name: String where contains(name)\n  end\n  return Bad(name: \"hi\").name\nend\n",
            "expects 2 argument(s), got 1",
        ),
    ];

    for (uri, src, expected_substr) in error_cases {
        let diags = open_and_wait_diags(&mut c, uri, src);
        let joined: String = diags
            .iter()
            .filter_map(|d| d["message"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !diags.is_empty() && joined.contains(expected_substr),
            "LSP diagnostics for {uri} should contain {expected_substr:?}, got: {diags:?}"
        );
    }

    // 3. Markdown non-lumen fence isolation parity (L7): directives & nested lumen fences
    //    inside ```python / ````markdown / ~~~yaml must produce 0 diagnostics.
    let md_isolated = r#"# Doc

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
  return uuid()
end
```
"#;
    let md_diags = open_and_wait_diags(&mut c, "file:///md_fence_isolation.lm.md", md_isolated);
    assert!(
        md_diags.is_empty(),
        "non-lumen fences must not leak directives or nested blocks into LSP, got: {md_diags:?}"
    );

    // 4. `pub const`, `pub effect`, and `pub trait` visibility syntax parity in LSP.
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
    let pub_diags = open_and_wait_diags(&mut c, "file:///pub_const_effect_trait.lm", pub_decls);
    assert!(
        pub_diags.is_empty(),
        "pub const / pub effect / pub trait should produce 0 LSP diagnostics, got: {pub_diags:?}"
    );

    // 5. Union typed match (L1) & Bytes literals (L4) parity in LSP.
    let union_bytes_ok = r#"enum Color
  Red
  Blue
end

cell describe(v: Int | String | Color | Bytes | Null) -> String
  match v
    n: Null -> return "null"
    n: Int -> return "i:{n}"
    s: String -> return "s:{s}"
    c: Color -> return "c:{c is Color}"
    b: Bytes -> return "b:{b[0]}"
  end
end

cell main() -> String
  let raw: Bytes = b"4869"
  return describe(raw)
end
"#;
    let ub_diags = open_and_wait_diags(&mut c, "file:///union_bytes_ok.lm", union_bytes_ok);
    assert!(
        ub_diags.is_empty(),
        "valid union typed match + bytes literal should produce 0 LSP diagnostics, got: {ub_diags:?}"
    );

    let disjoint_arm = "cell f(v: Int | String) -> Int\n  match v\n    b: Bool -> return 1\n    _ -> return 0\n  end\nend\n";
    let disjoint_diags = open_and_wait_diags(&mut c, "file:///union_disjoint_err.lm", disjoint_arm);
    let disjoint_joined: String = disjoint_diags
        .iter()
        .filter_map(|d| d["message"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !disjoint_diags.is_empty() && disjoint_joined.contains("Bool"),
        "impossible union typed match arm must produce LSP diagnostic, got: {disjoint_diags:?}"
    );

    // 6. Named-field enum variant payloads (L2) parity in LSP.
    let named_enum_ok = r#"enum Node
  Cons(value: Int, next: Node)
  Nil
end

cell sum(list: Node) -> Int
  match list
    Node.Cons(value: v, next: rest) -> return v + sum(rest)
    Node.Nil -> return 0
  end
end

cell main() -> Int
  let xs = Cons(value: 10, next: Cons(next: Nil, value: 32))
  return sum(xs)
end
"#;
    let ne_diags = open_and_wait_diags(&mut c, "file:///named_enum_ok.lm", named_enum_ok);
    assert!(
        ne_diags.is_empty(),
        "valid named-field enum should produce 0 LSP diagnostics, got: {ne_diags:?}"
    );

    let named_enum_bad = "enum MyRes\n  MyOk(value: Int)\nend\ncell main() -> MyRes\n  return MyOk(value: \"bad\")\nend\n";
    let ne_bad_diags = open_and_wait_diags(&mut c, "file:///named_enum_bad.lm", named_enum_bad);
    let ne_bad_joined: String = ne_bad_diags
        .iter()
        .filter_map(|d| d["message"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !ne_bad_diags.is_empty() && ne_bad_joined.contains("expected Int, got String"),
        "named-field enum type mismatch must produce LSP diagnostic, got: {ne_bad_diags:?}"
    );

    c.assert_alive();
}

#[test]
fn lsp_diagnostics_parity_for_lexical_block_scoping() {
    let mut c = Client::start();

    let open_and_wait_diags = |c: &mut Client, uri: &str, text: &str| -> Vec<Value> {
        c.notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": uri, "languageId": "lumen", "version": 1, "text": text } }),
        );
        loop {
            let msg =
                c.rx.recv_timeout(Duration::from_secs(20))
                    .expect("publishDiagnostics");
            if msg["method"] == "textDocument/publishDiagnostics" && msg["params"]["uri"] == uri {
                return msg["params"]["diagnostics"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
            }
        }
    };

    // 1. Valid shadowed program across if/else/while/for/loop/comprehension/outer let mut -> 0 diagnostics.
    let valid_block_scoping = r#"cell main() -> String
  let x = 10
  if false
    let x = "untaken"
    print(x)
  else if true
    let x = "taken"
    print(x)
  else
    let x = 3
    print(x)
  end

  let mut wsum = 0
  let mut i = 0
  while i < 3
    wsum = wsum + x
    let x = 99
    i = i + 1
  end

  let xs = [1, 2, 3]
  let mut fsum = 0
  for xs in xs
    fsum = fsum + xs
  end

  let mut lsum = 0
  let mut k = 0
  loop
    if k >= 3
      break
    end
    k = k + 1
    if k == 2
      let x = 77
      continue
    end
    lsum = lsum + x
    let x = 99
  end

  let mut m = 10
  if true
    m = 25
  end
  if true
    let mut m = 99
    m = 100
  end

  let mut cx = 100
  let doubled = [cx * 2 for cx in [1, 2, 3]]
  cx = cx + 5

  return "{x}|{wsum}|{len(xs)}:{fsum}|{lsum}|{m}|{len(doubled)}:{cx}"
end
"#;
    let valid_diags =
        open_and_wait_diags(&mut c, "file:///block_scope_valid.lm", valid_block_scoping);
    assert!(
        valid_diags.is_empty(),
        "valid lexical block-scoping program should produce 0 LSP diagnostics, got: {valid_diags:?}"
    );

    // 2. Inner-variable escape after `if` -> diagnostic with E041 and `undefined variable`.
    let if_escape = r"cell main() -> Int
  if true
    let only_inner = 1
  end
  return only_inner
end
";
    let escape_diags = open_and_wait_diags(&mut c, "file:///block_scope_if_escape.lm", if_escape);
    assert!(
        escape_diags.iter().any(|d| {
            d["code"].as_str() == Some("E041")
                && d["message"]
                    .as_str()
                    .unwrap_or("")
                    .contains("undefined variable")
                && d["message"].as_str().unwrap_or("").contains("only_inner")
        }),
        "inner-variable escape after if must emit E041 undefined variable diagnostic, got: {escape_diags:?}"
    );

    // 3. Immutable outer assignment inside `if` -> diagnostic with E049 and `immutable`.
    let immut_outer = r"cell main() -> Int
  let x = 10
  if true
    x = 20
  end
  return x
end
";
    let immut_outer_diags =
        open_and_wait_diags(&mut c, "file:///block_scope_immut_outer.lm", immut_outer);
    assert!(
        immut_outer_diags.iter().any(|d| {
            d["code"].as_str() == Some("E049")
                && d["message"].as_str().unwrap_or("").contains("immutable")
        }),
        "immutable outer assignment inside if must emit E049 immutable diagnostic, got: {immut_outer_diags:?}"
    );

    // 4. Immutable inner shadow of outer `let mut` -> diagnostic with E049 and `immutable`.
    let immut_inner = r"cell main() -> Int
  let mut x = 10
  if true
    let x = 99
    x = 100
  end
  return x
end
";
    let immut_inner_diags =
        open_and_wait_diags(&mut c, "file:///block_scope_immut_inner.lm", immut_inner);
    assert!(
        immut_inner_diags.iter().any(|d| {
            d["code"].as_str() == Some("E049")
                && d["message"].as_str().unwrap_or("").contains("immutable")
        }),
        "immutable inner shadow assignment must emit E049 immutable diagnostic, got: {immut_inner_diags:?}"
    );

    c.assert_alive();
}

#[test]
fn references_and_workspace_symbols_span_the_workspace() {
    let root = std::env::temp_dir().join(format!("lumen-lsp-refs-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let math = "cell double(n: Int) -> Int\n  return n * 2\nend\n";
    let user = "import math: double\n\ncell main() -> Int\n  return double(2)\nend\n";
    let unrelated = "cell double() -> Int\n  return 2\nend\n";
    for (name, text) in [
        ("math.lm", math),
        ("user.lm", user),
        ("other.lm", unrelated),
    ] {
        std::fs::write(root.join(name), text).unwrap();
    }
    let root_uri = format!("file://{}", root.to_str().unwrap());
    let uri = |name: &str| format!("{root_uri}/{name}");

    let mut c = Client::start_in(json!(root_uri));
    // Only the importing file is open; the definition is read from disk.
    c.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": uri("user.lm"), "languageId": "lumen", "version": 1, "text": user } }),
    );
    let reply = c.request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": uri("user.lm") },
            "position": { "line": 3, "character": 10 },
            "context": { "includeDeclaration": true },
        }),
    );
    let mut found: Vec<(String, u64, u64)> = reply["result"]
        .as_array()
        .unwrap_or_else(|| panic!("{reply}"))
        .iter()
        .map(|l| {
            (
                l["uri"]
                    .as_str()
                    .unwrap()
                    .rsplit('/')
                    .next()
                    .unwrap()
                    .into(),
                l["range"]["start"]["line"].as_u64().unwrap(),
                l["range"]["start"]["character"].as_u64().unwrap(),
            )
        })
        .collect();
    found.sort();
    let expected: Vec<(String, u64, u64)> = vec![
        ("math.lm".into(), 0, 5),
        ("user.lm".into(), 0, 13),
        ("user.lm".into(), 3, 9),
    ];
    assert_eq!(found, expected);

    let reply = c.request("workspace/symbol", json!({ "query": "dbl" }));
    let symbols = reply["result"]
        .as_array()
        .unwrap_or_else(|| panic!("{reply}"));
    assert_eq!(symbols.len(), 2, "{reply}");
    assert!(symbols.iter().all(|s| s["name"] == "double"), "{reply}");

    let _ = std::fs::remove_dir_all(&root);
}
