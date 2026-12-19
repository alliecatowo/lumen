//! Protocol-level tests: drive `lumen dap` over stdio like an editor does.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

struct Client {
    child: Child,
    stdin: ChildStdin,
    messages: Receiver<Value>,
    seq: i64,
    /// Events received while waiting for something else.
    events: Vec<Value>,
    dir: PathBuf,
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Client {
    fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "lumen-dap-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let dir = dir.canonicalize().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_lumen"))
            .arg("dap")
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let (tx, messages) = channel();
        std::thread::spawn(move || loop {
            // Every byte on stdout must be protocol framing.
            let mut header = String::new();
            if stdout.read_line(&mut header).unwrap_or(0) == 0 {
                return;
            }
            let length: usize = header
                .trim()
                .strip_prefix("Content-Length: ")
                .unwrap_or_else(|| panic!("stray output on stdout: {header:?}"))
                .parse()
                .unwrap();
            stdout.read_line(&mut String::new()).unwrap();
            let mut body = vec![0; length];
            stdout.read_exact(&mut body).unwrap();
            if tx.send(serde_json::from_slice(&body).unwrap()).is_err() {
                return;
            }
        });
        Client {
            child,
            stdin,
            messages,
            seq: 0,
            events: Vec::new(),
            dir,
        }
    }

    fn path(&self, name: &str) -> String {
        self.dir.join(name).display().to_string()
    }

    fn recv(&mut self) -> Value {
        self.messages
            .recv_timeout(Duration::from_secs(60))
            .expect("no message from the adapter")
    }

    fn send(&mut self, command: &str, arguments: Value) -> i64 {
        self.seq += 1;
        let body =
            json!({"seq": self.seq, "type": "request", "command": command, "arguments": arguments})
                .to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.stdin.flush().unwrap();
        self.seq
    }

    fn response(&mut self, command: &str, arguments: Value) -> Value {
        let seq = self.send(command, arguments);
        loop {
            let message = self.recv();
            if message["type"] == "response" && message["request_seq"] == seq {
                return message;
            }
            self.events.push(message);
        }
    }

    /// A successful request's body.
    fn request(&mut self, command: &str, arguments: Value) -> Value {
        let response = self.response(command, arguments);
        assert_eq!(response["success"], true, "{response}");
        response["body"].clone()
    }

    fn event(&mut self, name: &str) -> Value {
        loop {
            if let Some(i) = self.events.iter().position(|e| e["event"] == name) {
                return self.events.remove(i)["body"].clone();
            }
            let message = self.recv();
            self.events.push(message);
        }
    }

    fn output(&mut self, category: &str) -> String {
        self.events
            .iter()
            .filter(|e| e["event"] == "output" && e["body"]["category"] == category)
            .map(|e| e["body"]["output"].as_str().unwrap())
            .collect()
    }

    fn launch(&mut self, name: &str, extra: Value) {
        let caps = self.request("initialize", json!({"adapterID": "lumen"}));
        assert_eq!(caps["supportsConfigurationDoneRequest"], true);
        let mut arguments = json!({"program": self.path(name)});
        for (k, v) in extra.as_object().unwrap() {
            arguments[k] = v.clone();
        }
        self.request("launch", arguments);
        self.event("initialized");
    }

    fn breakpoints(&mut self, name: &str, lines: &[u64]) -> Vec<Value> {
        let breakpoints: Vec<Value> = lines.iter().map(|l| json!({"line": l})).collect();
        let body = self.request(
            "setBreakpoints",
            json!({"source": {"path": self.path(name)}, "breakpoints": breakpoints}),
        );
        body["breakpoints"].as_array().unwrap().clone()
    }

    fn stopped(&mut self, reason: &str) -> Vec<(String, u64)> {
        let body = self.event("stopped");
        assert_eq!(body["reason"], reason, "{body} {:?}", self.events);
        self.stack()
    }

    /// `(cell, line)` pairs, innermost first.
    fn stack(&mut self) -> Vec<(String, u64)> {
        self.request("stackTrace", json!({"threadId": 1}))["stackFrames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                (
                    f["name"].as_str().unwrap().to_string(),
                    f["line"].as_u64().unwrap(),
                )
            })
            .collect()
    }

    fn step(&mut self, command: &str) -> Vec<(String, u64)> {
        self.request(command, json!({"threadId": 1}));
        self.stopped("step")
    }

    fn frame_id(&mut self, from_top: usize) -> Value {
        self.request("stackTrace", json!({"threadId": 1}))["stackFrames"][from_top]["id"].clone()
    }

    fn children(&mut self, reference: &Value) -> Vec<(String, String, Value)> {
        self.request("variables", json!({"variablesReference": reference}))["variables"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                (
                    v["name"].as_str().unwrap().to_string(),
                    v["value"].as_str().unwrap().to_string(),
                    v["variablesReference"].clone(),
                )
            })
            .collect()
    }

    fn locals(&mut self, from_top: usize) -> Vec<(String, String, Value)> {
        let frame = self.frame_id(from_top);
        let scopes = self.request("scopes", json!({"frameId": frame}));
        let reference = scopes["scopes"][0]["variablesReference"].clone();
        self.children(&reference)
    }

    fn finish(&mut self) -> u64 {
        let code = self.event("exited")["exitCode"].as_u64().unwrap();
        self.event("terminated");
        self.request("disconnect", json!({}));
        assert!(self.child.wait().unwrap().success());
        code
    }
}

fn names(vars: &[(String, String, Value)]) -> Vec<(&str, &str)> {
    vars.iter()
        .map(|(n, v, _)| (n.as_str(), v.as_str()))
        .collect()
}

fn at(cell: &str, line: u64) -> (String, u64) {
    (cell.to_string(), line)
}

// Line numbers matter below.
const PROGRAM: &str = r#"cell add(a: Int, b: Int) -> Int
  let sum = a + b
  return sum
end

cell main() -> Int
  let mut total = 0
  for i in [10, 20]
    total = add(total, i)
  end
  print("total {total}")
  return total
end
"#;

#[test]
fn breakpoints_stack_variables_and_continue() {
    let mut client = Client::new(&[("p.lm", PROGRAM)]);
    client.launch("p.lm", json!({}));
    let set = client.breakpoints("p.lm", &[3, 5, 99]);
    assert_eq!(set[0]["verified"], true);
    assert_eq!(set[0]["line"], 3);
    // A blank line moves to the next statement; past the end is unverified.
    assert_eq!(set[1]["line"], 7);
    assert_eq!(set[2]["verified"], false);
    client.breakpoints("p.lm", &[3]);
    client.request("configurationDone", json!({}));

    assert_eq!(client.stopped("breakpoint"), [at("add", 3), at("main", 9)]);
    assert_eq!(
        names(&client.locals(0)),
        [("a", "0"), ("b", "10"), ("sum", "10")]
    );
    assert_eq!(names(&client.locals(1)), [("total", "0"), ("i", "10")]);

    client.request("continue", json!({"threadId": 1}));
    assert_eq!(client.stopped("breakpoint"), [at("add", 3), at("main", 9)]);
    assert_eq!(
        names(&client.locals(0)),
        [("a", "10"), ("b", "20"), ("sum", "30")]
    );

    // Clearing breakpoints while stopped takes effect.
    client.breakpoints("p.lm", &[]);
    client.request("continue", json!({"threadId": 1}));
    assert_eq!(client.event("exited")["exitCode"], 0);
    client.event("terminated");
    assert_eq!(client.output("stdout"), "total 30\n");
    assert_eq!(client.output("console"), "30\n");
}

#[test]
fn stepping_over_into_and_out() {
    let mut client = Client::new(&[("p.lm", PROGRAM)]);
    client.launch("p.lm", json!({"stopOnEntry": true}));
    client.request("configurationDone", json!({}));

    assert_eq!(client.stopped("entry"), [at("main", 7)]);
    assert!(client.locals(0).is_empty());
    assert_eq!(client.step("next"), [at("main", 8)]);
    assert_eq!(client.step("next"), [at("main", 9)]);
    // Over the call: the callee is not entered.
    assert_eq!(client.step("next"), [at("main", 9)]);
    assert_eq!(names(&client.locals(0)), [("total", "10"), ("i", "20")]);
    assert_eq!(client.step("stepIn"), [at("add", 2), at("main", 9)]);
    assert_eq!(client.step("next"), [at("add", 3), at("main", 9)]);
    // Out returns to the caller, still on the calling line.
    assert_eq!(client.step("stepOut"), [at("main", 9)]);
    assert_eq!(client.step("next"), [at("main", 11)]);
    assert_eq!(client.step("next"), [at("main", 12)]);
    client.request("next", json!({"threadId": 1}));
    assert_eq!(client.finish(), 0);
}

#[test]
fn breakpoint_in_recursion_shows_every_frame() {
    let program = r#"cell fact(n: Int) -> Int
  if n <= 1
    return 1
  end
  let rest = fact(n - 1)
  return n * rest
end

cell main() -> Int
  return fact(3)
end
"#;
    let mut client = Client::new(&[("r.lm", program)]);
    client.launch("r.lm", json!({}));
    client.breakpoints("r.lm", &[3]);
    client.request("configurationDone", json!({}));
    let stack = client.stopped("breakpoint");
    assert_eq!(stack[..3], [at("fact", 3), at("fact", 5), at("fact", 5)]);
    assert_eq!(names(&client.locals(0)), [("n", "1")]);
    assert_eq!(names(&client.locals(2)), [("n", "3")]);
}

#[test]
fn structured_values_expand_and_evaluate() {
    let program = r#"record Point
  x: Int
  y: Int
end

cell main() -> Int
  let p = Point(x: 1, y: 2)
  let xs = [p, p]
  let name = "lumen"
  return 0
end
"#;
    let mut client = Client::new(&[("s.lm", program)]);
    client.launch("s.lm", json!({}));
    client.breakpoints("s.lm", &[10]);
    client.request("configurationDone", json!({}));
    client.stopped("breakpoint");

    let locals = client.locals(0);
    assert_eq!(locals.len(), 3);
    assert_eq!(locals[2].1, "\"lumen\"");
    let items = client.children(&locals[1].2);
    assert_eq!(items[1].0, "[1]");
    let fields = client.children(&items[1].2);
    assert_eq!(names(&fields), [("x", "1"), ("y", "2")]);

    let frame = client.frame_id(0);
    let result = client.request(
        "evaluate",
        json!({"expression": "xs[0].y", "frameId": frame}),
    );
    assert_eq!(result["result"], "2");
    for expression in ["p.x + 1", "missing", "p.z"] {
        let response = client.response(
            "evaluate",
            json!({"expression": expression, "frameId": frame}),
        );
        assert_eq!(response["success"], false, "{expression}");
    }
}

#[test]
fn closures_called_by_builtins_are_debuggable() {
    let program = r#"cell double(x: Int) -> Int
  return x * 2
end

cell main() -> Int
  let factor = 3
  let ys = map([1, 2], fn(x: Int) -> Int
    let z = x * factor
    return double(z)
  end)
  return len(ys)
end
"#;
    let mut client = Client::new(&[("c.lm", program)]);
    client.launch("c.lm", json!({}));
    client.breakpoints("c.lm", &[9]);
    client.request("configurationDone", json!({}));
    let stack = client.stopped("breakpoint");
    assert_eq!(stack[0].1, 9);
    assert_eq!(stack[1], at("main", 7));
    let locals = client.locals(0);
    assert!(names(&locals).contains(&("factor", "3")), "{locals:?}");
    assert!(names(&locals).contains(&("z", "3")), "{locals:?}");
    client.request("continue", json!({"threadId": 1}));
    client.stopped("breakpoint");
    assert!(names(&client.locals(0)).contains(&("z", "6")));
}

#[test]
fn breakpoints_work_in_literate_and_imported_files() {
    let lib = r#"# Library

```lumen
pub cell triple(x: Int) -> Int
  return x * 3
end
```
"#;
    let main = r#"import lib: triple

cell main() -> Int
  let result = triple(2)
  return result
end
"#;
    let mut client = Client::new(&[("lib.lm.md", lib), ("app.lm", main)]);
    client.launch("app.lm", json!({}));
    assert_eq!(client.breakpoints("lib.lm.md", &[5])[0]["verified"], true);
    client.request("configurationDone", json!({}));
    assert_eq!(
        client.stopped("breakpoint"),
        [at("triple", 5), at("main", 4)]
    );
    let frames = client.request("stackTrace", json!({"threadId": 1}));
    assert_eq!(
        frames["stackFrames"][0]["source"]["path"],
        client.path("lib.lm.md")
    );
}

#[test]
fn runtime_error_stops_with_state_then_exits() {
    let program = r#"cell main() -> Int
  let zero = 0
  return 1 / zero
end
"#;
    let mut client = Client::new(&[("e.lm", program)]);
    client.launch("e.lm", json!({}));
    client.request("configurationDone", json!({}));
    assert_eq!(client.stopped("exception"), [at("main", 3)]);
    assert!(names(&client.locals(0)).contains(&("zero", "0")));
    client.request("continue", json!({"threadId": 1}));
    assert_eq!(client.finish(), 1);
}

#[test]
fn pause_interrupts_a_running_loop_and_disconnect_ends_it() {
    let program = r#"cell main() -> Int
  let mut n = 0
  while true
    n = n + 1
  end
  return n
end
"#;
    let mut client = Client::new(&[("l.lm", program)]);
    client.launch("l.lm", json!({}));
    client.request("configurationDone", json!({}));
    client.request("pause", json!({"threadId": 1}));
    let stack = client.stopped("pause");
    assert!((3..=4).contains(&stack[0].1), "{stack:?}");
    client.request("continue", json!({"threadId": 1}));
    // A breakpoint added while running is hit.
    client.breakpoints("l.lm", &[4]);
    assert_eq!(client.stopped("breakpoint"), [at("main", 4)]);
    client.breakpoints("l.lm", &[]);
    client.request("continue", json!({"threadId": 1}));
    client.request("disconnect", json!({}));
    assert!(client.child.wait().unwrap().success());
}

#[test]
fn launch_failures_are_reported() {
    let mut client = Client::new(&[("bad.lm", "cell main() -> Int\n  return nope\nend\n")]);
    client.request("initialize", json!({}));
    let response = client.response("launch", json!({"program": client.path("bad.lm")}));
    assert_eq!(response["success"], false);
    let message = response["message"].as_str().unwrap();
    assert!(message.contains("nope"));
    assert!(!message.contains('\u{1b}'), "{message:?}");
    client.event("terminated");
}
