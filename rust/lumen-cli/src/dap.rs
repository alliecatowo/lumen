//! Debug Adapter Protocol server (`lumen dap`).
//!
//! One adapter process debugs one program. The program runs on the adapter's
//! main thread with a [VM debug hook](VM::set_debug_hook); while it is stopped
//! the hook serves requests directly against the live VM. A second thread reads
//! stdin so that `pause`, `setBreakpoints` and `disconnect` work while running.
//!
//! Breakpoints and steps work on statements. The program is compiled as a
//! debug build and always interpreted (no JIT).

use crate::module_resolver::{compile_source_file_debug, DebugBuild};
use lumen_compiler::compiler::debug_info::{CellDebug, StmtMark};
use lumen_runtime::tools::ProviderRegistry;
use lumen_runtime::vm::values::Value;
use lumen_runtime::vm::vm::{DebugFrame, VM};
use serde_json::{json, Value as Json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

const THREAD_ID: i64 = 1;
/// Instructions between checks for requests while the program runs.
const POLL_INTERVAL: u32 = 1024;
const MAX_DISPLAY: usize = 200;
const MAX_MESSAGE: usize = 16 * 1024 * 1024;

/// Serve one debug session on stdin/stdout.
pub fn run_stdio(providers: impl Fn() -> ProviderRegistry) {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        while let Some(message) = read_message(&mut input) {
            if tx.send(message).is_err() {
                break;
            }
        }
    });
    let out = Rc::new(RefCell::new(Outbox { seq: 0 }));
    let session = Session {
        rx,
        out,
        program: None,
        breakpoints: HashMap::new(),
        stop_on_entry: false,
        no_debug: false,
        step: None,
        pause_requested: false,
        entered: false,
        history: Vec::new(),
        refs: Vec::new(),
        ticks: 0,
    };
    serve(session, providers);
}

fn read_message(input: &mut impl BufRead) -> Option<Json> {
    loop {
        let mut length = None;
        loop {
            let mut line = String::new();
            if input.read_line(&mut line).ok()? == 0 {
                return None;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse::<usize>().ok();
                }
            }
        }
        let length = length.filter(|&n| n <= MAX_MESSAGE)?;
        let mut body = vec![0; length];
        input.read_exact(&mut body).ok()?;
        if let Ok(message) = serde_json::from_slice(&body) {
            return Some(message);
        }
    }
}

/// Writes protocol messages. Separate from [`Session`] because program output
/// arrives while the session is not borrowed by the hook.
struct Outbox {
    seq: i64,
}

impl Outbox {
    fn send(&mut self, mut message: Json) {
        self.seq += 1;
        message["seq"] = json!(self.seq);
        let body = message.to_string();
        let mut out = std::io::stdout().lock();
        let written = write!(out, "Content-Length: {}\r\n\r\n{body}", body.len());
        if written.and_then(|()| out.flush()).is_err() {
            std::process::exit(0); // the client is gone
        }
    }

    fn event(&mut self, event: &str, body: Json) {
        self.send(json!({"type": "event", "event": event, "body": body}));
    }

    fn output(&mut self, category: &str, text: &str) {
        self.event("output", json!({"category": category, "output": text}));
    }

    fn respond(&mut self, request: &Json, result: Result<Json, String>) {
        let mut response = json!({
            "type": "response",
            "request_seq": request["seq"],
            "command": request["command"],
            "success": result.is_ok(),
        });
        match result {
            Ok(body) => response["body"] = body,
            Err(message) => {
                response["message"] = json!(message);
                response["body"] = json!({"error": {"id": 1, "format": message}});
            }
        }
        self.send(response);
    }
}

struct Program {
    cells: HashMap<String, CellDebug>,
    /// Source file of each cell, by cell name.
    sources: HashMap<String, PathBuf>,
}

impl Program {
    fn mark_at(&self, cell: &str, pc: usize) -> Option<&StmtMark> {
        let stmts = &self.cells.get(cell)?.stmts;
        let index = stmts.binary_search_by_key(&pc, |m| m.pc).ok()?;
        Some(&stmts[index])
    }

    /// The statement containing `pc`.
    fn statement(&self, cell: &str, pc: usize) -> Option<&StmtMark> {
        let stmts = &self.cells.get(cell)?.stmts;
        stmts[..stmts.partition_point(|m| m.pc <= pc)].last()
    }

    /// The first line at or after `line` in `file` where execution can stop.
    fn breakpoint_line(&self, file: &Path, line: usize) -> Option<usize> {
        self.cells
            .values()
            .filter(|c| self.sources.get(&c.name).is_some_and(|p| p == file))
            .flat_map(|c| c.stmts.iter().map(|m| m.line))
            .filter(|&l| l >= line)
            .min()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum StepKind {
    In,
    Over,
    Out,
}

struct Step {
    kind: StepKind,
    depth: usize,
    line: usize,
    pc: usize,
}

/// The last statement started at one call depth.
struct Visit {
    cell: String,
    line: usize,
    pc: usize,
}

enum VariableRef {
    Locals(usize),
    Value(Value),
}

enum Flow {
    Stay,
    Resume,
}

struct Session {
    rx: Receiver<Json>,
    out: Rc<RefCell<Outbox>>,
    program: Option<Program>,
    /// Requested breakpoint lines per source file.
    breakpoints: HashMap<PathBuf, BTreeSet<usize>>,
    stop_on_entry: bool,
    no_debug: bool,
    step: Option<Step>,
    pause_requested: bool,
    entered: bool,
    history: Vec<Option<Visit>>,
    /// `variablesReference` n is `refs[n - 1]`; cleared on resume.
    refs: Vec<VariableRef>,
    ticks: u32,
}

struct Launch {
    vm: VM,
    cell: String,
}

fn serve(mut session: Session, providers: impl Fn() -> ProviderRegistry) {
    let mut launch = None;
    loop {
        let Ok(request) = session.rx.recv() else {
            return;
        };
        match request["command"].as_str().unwrap_or_default() {
            "initialize" => session.out.borrow_mut().respond(
                &request,
                Ok(json!({
                    "supportsConfigurationDoneRequest": true,
                    "supportsEvaluateForHovers": true,
                    "supportsTerminateRequest": true,
                })),
            ),
            "launch" if launch.is_none() => match session.launch(&request["arguments"], &providers)
            {
                Ok(launched) => {
                    launch = Some(launched);
                    let mut out = session.out.borrow_mut();
                    out.respond(&request, Ok(json!({})));
                    out.event("initialized", json!({}));
                }
                Err(message) => {
                    let mut out = session.out.borrow_mut();
                    out.output("stderr", &format!("{message}\n"));
                    out.respond(&request, Err(message));
                    out.event("terminated", json!({}));
                }
            },
            "configurationDone" => match launch.take() {
                Some(launched) => {
                    session.out.borrow_mut().respond(&request, Ok(json!({})));
                    session = run(session, launched);
                }
                None => session
                    .out
                    .borrow_mut()
                    .respond(&request, Err("nothing was launched".into())),
            },
            _ => session.handle_idle(&request),
        }
    }
}

/// Run the launched program to completion, then hand the session back.
fn run(session: Session, launch: Launch) -> Session {
    let Launch { mut vm, cell } = launch;
    let out = Rc::clone(&session.out);
    let session = Rc::new(RefCell::new(session));
    let hooked = Rc::clone(&session);
    vm.set_debug_hook(Box::new(move |vm| hooked.borrow_mut().on_instruction(vm)));
    let sink = Rc::clone(&out);
    vm.set_output_sink(Box::new(move |error, text| {
        let category = if error { "stderr" } else { "stdout" };
        sink.borrow_mut().output(category, text);
    }));

    let exit_code = match vm.execute(&cell, vec![]) {
        Ok(result) => {
            if !matches!(result, Value::Null) {
                let text = result.display_pretty_resolved(&vm.strings);
                out.borrow_mut().output("console", &format!("{text}\n"));
            }
            0
        }
        Err(error) => {
            let message = error.to_string();
            out.borrow_mut()
                .output("stderr", &format!("Error: {message}\n"));
            let mut session = session.borrow_mut();
            if !session.no_debug && !vm.debug_frames().is_empty() {
                // Stop where it failed so the state can be inspected.
                session.stopped(&vm, "exception", Some(&message));
            }
            1
        }
    };
    drop(vm); // releases the hook's handle on the session
    out.borrow_mut()
        .event("exited", json!({"exitCode": exit_code}));
    out.borrow_mut().event("terminated", json!({}));
    Rc::into_inner(session)
        .expect("the VM held the only other handle")
        .into_inner()
}

impl Session {
    fn launch(
        &mut self,
        args: &Json,
        providers: &impl Fn() -> ProviderRegistry,
    ) -> Result<Launch, String> {
        let program = args["program"]
            .as_str()
            .ok_or("launch needs a `program` path")?;
        if let Some(cwd) = args["cwd"].as_str() {
            std::env::set_current_dir(cwd).map_err(|e| format!("cannot use cwd {cwd}: {e}"))?;
        }
        let path =
            std::fs::canonicalize(program).map_err(|e| format!("cannot open {program}: {e}"))?;
        let source =
            std::fs::read_to_string(&path).map_err(|e| format!("cannot read {program}: {e}"))?;
        let DebugBuild {
            module,
            debug,
            import_paths,
        } = compile_source_file_debug(&path, &source, false)
            .map_err(|f| strip_ansi(&f.render()))?;

        let cell = args["cell"].as_str().unwrap_or("main").to_string();
        if !module.cells.iter().any(|c| c.name == cell) {
            return Err(format!("no cell named `{cell}` in {program}"));
        }

        let mut sources = HashMap::new();
        for info in &debug.cells {
            let file = match &info.module {
                None => Some(path.clone()),
                Some(name) => import_paths
                    .get(name)
                    .and_then(|p| std::fs::canonicalize(p).ok()),
            };
            if let Some(file) = file {
                sources.insert(info.name.clone(), file);
            }
        }
        let cells = debug
            .cells
            .into_iter()
            .map(|c| (c.name.clone(), c))
            .collect();
        self.program = Some(Program { cells, sources });
        self.stop_on_entry = args["stopOnEntry"].as_bool().unwrap_or(false);
        self.no_debug = args["noDebug"].as_bool().unwrap_or(false);

        let mut vm = VM::new();
        vm.set_provider_registry(providers());
        vm.stdin_enabled = false; // stdin carries the protocol
        vm.load(module);
        Ok(Launch { vm, cell })
    }

    /// Requests that do not depend on a stopped program.
    fn handle_idle(&mut self, request: &Json) {
        let result = match request["command"].as_str().unwrap_or_default() {
            "setBreakpoints" => self.set_breakpoints(&request["arguments"]),
            "setExceptionBreakpoints" => Ok(json!({})),
            "threads" => Ok(json!({"threads": [{"id": THREAD_ID, "name": "main"}]})),
            "disconnect" | "terminate" => {
                let mut out = self.out.borrow_mut();
                out.respond(request, Ok(json!({})));
                if request["command"] == "terminate" {
                    out.event("terminated", json!({}));
                }
                std::process::exit(0);
            }
            command => Err(format!("`{command}` is not available now")),
        };
        self.out.borrow_mut().respond(request, result);
    }

    fn set_breakpoints(&mut self, args: &Json) -> Result<Json, String> {
        let path = args["source"]["path"]
            .as_str()
            .ok_or("setBreakpoints needs a source path")?;
        let file = std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
        let mut lines = BTreeSet::new();
        let resolved: Vec<Json> = args["breakpoints"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|requested| {
                let line = requested["line"].as_u64().unwrap_or(0) as usize;
                lines.insert(line);
                match self
                    .program
                    .as_ref()
                    .and_then(|p| p.breakpoint_line(&file, line))
                {
                    Some(actual) => json!({"verified": true, "line": actual}),
                    None => json!({
                        "verified": false,
                        "line": line,
                        "message": "no executable statement here in the launched program",
                    }),
                }
            })
            .collect();
        self.breakpoints.insert(file, lines);
        Ok(json!({"breakpoints": resolved}))
    }

    fn has_breakpoint(&self, cell: &str, line: usize) -> bool {
        let Some(program) = &self.program else {
            return false;
        };
        let Some(file) = program.sources.get(cell) else {
            return false;
        };
        self.breakpoints.get(file).is_some_and(|lines| {
            lines
                .iter()
                .any(|&l| l <= line && program.breakpoint_line(file, l) == Some(line))
        })
    }

    fn on_instruction(&mut self, vm: &VM) {
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks.is_multiple_of(POLL_INTERVAL) {
            self.poll();
        }
        if self.no_debug {
            return;
        }
        let depth = vm.debug_depth();
        let Some((cell, pc)) = vm.debug_location() else {
            return;
        };

        // Returning from the stepped frame completes any step, mid-statement.
        let returned = self.step.as_ref().is_some_and(|s| depth < s.depth);
        let mut reason = returned.then_some("step");
        if self.pause_requested {
            reason = Some("pause");
        }

        let mark = self.program.as_ref().and_then(|p| p.mark_at(cell, pc));
        if let Some(line) = mark.map(|m| m.line) {
            // A statement start is new unless it is a later statement on the
            // line this frame is already executing.
            self.history.resize_with(depth + 1, || None);
            let fresh = self.history[depth]
                .as_ref()
                .is_none_or(|v| v.cell != cell || v.line != line || pc <= v.pc);
            self.history[depth] = Some(Visit {
                cell: cell.to_string(),
                line,
                pc,
            });

            if let Some(step) = &self.step {
                let moved = line != step.line || pc <= step.pc;
                let done = match step.kind {
                    StepKind::In => depth > step.depth || (depth == step.depth && moved),
                    StepKind::Over => depth == step.depth && moved,
                    StepKind::Out => false,
                };
                if done {
                    reason = Some("step");
                }
            }
            if !self.entered && self.stop_on_entry {
                reason = Some("entry");
            }
            self.entered = true;
            if fresh && self.has_breakpoint(cell, line) {
                reason = Some("breakpoint");
            }
        }

        if let Some(reason) = reason {
            self.stopped(vm, reason, None);
        }
    }

    /// Handle requests that arrive while the program is running.
    fn poll(&mut self) {
        loop {
            let request = match self.rx.try_recv() {
                Ok(request) => request,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => std::process::exit(0),
            };
            if request["command"] == "pause" {
                self.pause_requested = true;
                self.out.borrow_mut().respond(&request, Ok(json!({})));
            } else {
                self.handle_idle(&request);
            }
        }
    }

    /// Report a stop and serve requests until the client resumes.
    fn stopped(&mut self, vm: &VM, reason: &str, text: Option<&str>) {
        self.step = None;
        self.pause_requested = false;
        let mut body = json!({"reason": reason, "threadId": THREAD_ID, "allThreadsStopped": true});
        if let Some(text) = text {
            body["text"] = json!(text);
            body["description"] = json!("Runtime error");
        }
        self.out.borrow_mut().event("stopped", body);
        loop {
            let Ok(request) = self.rx.recv() else {
                std::process::exit(0);
            };
            if matches!(self.handle_stopped(vm, &request), Flow::Resume) {
                break;
            }
        }
        self.refs.clear();
    }

    fn handle_stopped(&mut self, vm: &VM, request: &Json) -> Flow {
        let args = &request["arguments"];
        let command = request["command"].as_str().unwrap_or_default();
        let result = match command {
            "stackTrace" => Ok(self.stack_trace(vm, args)),
            "scopes" => self.scopes(vm, args),
            "variables" => self.variables(vm, args),
            "evaluate" => self.evaluate(vm, args),
            "continue" | "next" | "stepIn" | "stepOut" => {
                let kind = match command {
                    "next" => Some(StepKind::Over),
                    "stepIn" => Some(StepKind::In),
                    "stepOut" => Some(StepKind::Out),
                    _ => None,
                };
                self.step = kind.and_then(|kind| self.step_from(vm, kind));
                let body = if command == "continue" {
                    json!({"allThreadsContinued": true})
                } else {
                    json!({})
                };
                self.out.borrow_mut().respond(request, Ok(body));
                return Flow::Resume;
            }
            _ => {
                self.handle_idle(request);
                return Flow::Stay;
            }
        };
        self.out.borrow_mut().respond(request, result);
        Flow::Stay
    }

    fn step_from(&self, vm: &VM, kind: StepKind) -> Option<Step> {
        let (cell, pc) = vm.debug_location()?;
        let line = self
            .program
            .as_ref()
            .and_then(|p| p.statement(cell, pc))
            .map_or(0, |m| m.line);
        Some(Step {
            kind,
            depth: vm.debug_depth(),
            line,
            pc,
        })
    }

    fn statement_of(&self, frame: &DebugFrame<'_>) -> Option<&StmtMark> {
        self.program.as_ref()?.statement(frame.cell_name, frame.pc)
    }

    /// Frame ids are 1-based positions from the outermost frame.
    fn stack_trace(&self, vm: &VM, args: &Json) -> Json {
        let frames = vm.debug_frames();
        let start = args["startFrame"].as_u64().unwrap_or(0) as usize;
        let levels = match args["levels"].as_u64() {
            Some(0) | None => usize::MAX,
            Some(n) => n as usize,
        };
        let stack: Vec<Json> = frames
            .iter()
            .enumerate()
            .rev()
            .skip(start)
            .take(levels)
            .map(|(index, frame)| {
                let line = self.statement_of(frame).map(|m| m.line);
                let file = self
                    .program
                    .as_ref()
                    .and_then(|p| p.sources.get(frame.cell_name));
                let mut entry = json!({
                    "id": index + 1,
                    "name": frame.cell_name,
                    "line": line.unwrap_or(0),
                    "column": if line.is_some() { 1 } else { 0 },
                });
                match file {
                    Some(file) if line.is_some() => {
                        entry["source"] = json!({
                            "name": file.file_name().map(|n| n.to_string_lossy()),
                            "path": file,
                        });
                    }
                    _ => entry["presentationHint"] = json!("subtle"),
                }
                entry
            })
            .collect();
        json!({"stackFrames": stack, "totalFrames": frames.len()})
    }

    fn frame_index(vm: &VM, args: &Json) -> Result<usize, String> {
        let count = vm.debug_frames().len();
        match args["frameId"].as_u64() {
            Some(id) if id >= 1 && id as usize <= count => Ok(id as usize - 1),
            None if count > 0 => Ok(count - 1),
            _ => Err("no such stack frame".into()),
        }
    }

    fn new_ref(&mut self, target: VariableRef) -> usize {
        self.refs.push(target);
        self.refs.len()
    }

    fn scopes(&mut self, vm: &VM, args: &Json) -> Result<Json, String> {
        let frame = Self::frame_index(vm, args)?;
        let reference = self.new_ref(VariableRef::Locals(frame));
        Ok(json!({"scopes": [{
            "name": "Locals",
            "presentationHint": "locals",
            "variablesReference": reference,
            "expensive": false,
        }]}))
    }

    fn locals(&self, vm: &VM, index: usize) -> Vec<(String, Value)> {
        let frames = vm.debug_frames();
        let Some(frame) = frames.get(index) else {
            return Vec::new();
        };
        self.statement_of(frame)
            .into_iter()
            .flat_map(|mark| &mark.vars)
            .filter_map(|(name, reg)| Some((name.clone(), vm.debug_register(frame, *reg)?.clone())))
            .collect()
    }

    fn variables(&mut self, vm: &VM, args: &Json) -> Result<Json, String> {
        let reference = args["variablesReference"].as_u64().unwrap_or(0) as usize;
        let entries = match reference.checked_sub(1).and_then(|i| self.refs.get(i)) {
            Some(VariableRef::Locals(frame)) => self.locals(vm, *frame),
            Some(VariableRef::Value(value)) => children(vm, value),
            None => return Err("unknown variablesReference".into()),
        };
        let variables: Vec<Json> = entries
            .into_iter()
            .map(|(name, value)| {
                let (text, ty, reference) = self.describe(vm, value);
                json!({"name": name, "value": text, "type": ty, "variablesReference": reference})
            })
            .collect();
        Ok(json!({"variables": variables}))
    }

    /// Display text, type name and `variablesReference` (0 for leaves).
    fn describe(&mut self, vm: &VM, value: Value) -> (String, String, usize) {
        let mut text = value.display_pretty_resolved(&vm.strings);
        if matches!(value, Value::String(_)) {
            text = format!("{text:?}");
        }
        if let Some((end, _)) = text.char_indices().nth(MAX_DISPLAY) {
            text.truncate(end);
            text.push('…');
        }
        let ty = match &value {
            Value::Record(record) => record.type_name.clone(),
            other => other.type_name().to_string(),
        };
        let reference = if children(vm, &value).is_empty() {
            0
        } else {
            self.new_ref(VariableRef::Value(value))
        };
        (text, ty, reference)
    }

    /// Resolves variable paths such as `a.b[0]["key"]`; nothing is executed.
    fn evaluate(&mut self, vm: &VM, args: &Json) -> Result<Json, String> {
        const UNSUPPORTED: &str = "only variables, fields and indexes can be evaluated";
        let expression = args["expression"].as_str().unwrap_or_default().trim();
        let frame = Self::frame_index(vm, args)?;
        let ident = |c: char| c.is_alphanumeric() || c == '_';
        let split = |s: &str| s.find(|c| !ident(c)).unwrap_or(s.len());

        let (name, mut rest) = expression.split_at(split(expression));
        let locals: BTreeMap<String, Value> = self.locals(vm, frame).into_iter().collect();
        let mut value = locals
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no variable `{name}` in this frame"))?;
        while !rest.is_empty() {
            let key;
            if let Some(tail) = rest.strip_prefix('.') {
                let end = split(tail);
                key = tail[..end].to_string();
                rest = &tail[end..];
            } else if let Some((inner, tail)) =
                rest.strip_prefix('[').and_then(|r| r.split_once(']'))
            {
                let inner = inner.trim();
                key = match inner.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                    Some(text) => text.to_string(),
                    None if inner.parse::<usize>().is_ok() => format!("[{inner}]"),
                    None => return Err(UNSUPPORTED.into()),
                };
                rest = tail;
            } else {
                return Err(UNSUPPORTED.into());
            }
            value = children(vm, &value)
                .into_iter()
                .find_map(|(name, child)| (name == key).then_some(child))
                .ok_or_else(|| format!("`{expression}` has no member `{key}`"))?;
        }
        let (text, ty, reference) = self.describe(vm, value);
        Ok(json!({"result": text, "type": ty, "variablesReference": reference}))
    }
}

/// The expandable parts of a value.
fn children(vm: &VM, value: &Value) -> Vec<(String, Value)> {
    fn indexed<'a>(items: impl Iterator<Item = &'a Value>) -> Vec<(String, Value)> {
        items
            .enumerate()
            .map(|(i, v)| (format!("[{i}]"), v.clone()))
            .collect()
    }
    let named = |map: &BTreeMap<String, Value>| {
        map.iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<Vec<_>>()
    };
    match value {
        Value::List(items) | Value::Tuple(items) => indexed(items.iter()),
        Value::Set(items) => indexed(items.iter()),
        Value::Map(map) => named(map),
        Value::Record(record) => named(&record.fields),
        Value::Union(union) => match union.payload.as_ref() {
            Value::Null => Vec::new(),
            Value::Record(record) if union.is_named_fields => named(&record.fields),
            payload => {
                let tag = vm.strings.resolve(union.tag).unwrap_or("payload");
                vec![(tag.to_string(), payload.clone())]
            }
        },
        Value::Closure(closure) => indexed(closure.captures.iter()),
        _ => Vec::new(),
    }
}

/// Editors show messages verbatim, so drop terminal colour sequences.
fn strip_ansi(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            chars.by_ref().find(char::is_ascii_alphabetic);
        } else {
            plain.push(c);
        }
    }
    plain
}
