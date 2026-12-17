//! WebAssembly bindings for the Lumen compiler and VM.
//!
//! This crate provides a WASM-compatible interface for compiling, inspecting,
//! and executing Lumen programs in browser and WASI environments.

pub mod wasi;

use lumen_compiler::compiler::lexer::Lexer;
use lumen_compiler::compiler::lir::LirModule;
use lumen_compiler::compiler::tokens::TokenKind;
use lumen_compiler::markdown::extract::extract_blocks;
use lumen_runtime::vm::strings::StringTable;
use lumen_runtime::vm::values::{StringRef, Value};
use lumen_runtime::vm::vm::VM;
use serde::Serialize;
use wasm_bindgen::prelude::*;

/// Result of a compilation, inspection, or execution operation.
///
/// JSON format:
/// - Success: `{"ok": "result_value"}` (plus optional structured fields for `run`/`run_snippet`)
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

    fn ok_run(
        combined: String,
        stdout: Vec<String>,
        value: String,
        is_null: bool,
        entry: &str,
    ) -> Self {
        let json = serde_json::json!({
            "ok": combined,
            "stdout": stdout,
            "value": value,
            "is_null": is_null,
            "entry": entry,
        })
        .to_string();
        Self { json, ok: true }
    }

    fn err(error: String) -> Self {
        let json = serde_json::json!({ "error": error }).to_string();
        Self { json, ok: false }
    }
}

/// Summary of a user-defined cell discovered during inspection.
#[derive(Debug, Clone, Serialize)]
struct InspectCell {
    name: String,
    params: Vec<String>,
    returns: Option<String>,
    zero_arg: bool,
}

/// Structured classification of a Lumen source snippet or program.
#[derive(Debug, Clone, Serialize)]
struct InspectInfo {
    kind: &'static str,
    mode: &'static str,
    compiles: bool,
    has_explicit_main: bool,
    has_top_level_script: bool,
    default_entry: Option<String>,
    entry_cells: Vec<String>,
    cells: Vec<InspectCell>,
    types: Vec<String>,
    tools: Vec<String>,
    imports: Vec<String>,
    reason: Option<String>,
}

/// Largest source text the entry points accept. The compiler and VM run
/// synchronously on the caller's thread, so unbounded input would hang a page.
pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;

/// Maximum VM instructions a single `run` or `run_snippet` may execute.
const RUN_INSTRUCTION_BUDGET: u64 = 50_000_000;

/// Synthetic cell name used by the browser snippet harness for top-level expressions/statements.
const SNIPPET_ENTRY_CELL: &str = "__snippet_main";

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

/// Strip ANSI escape sequences from compiler diagnostics so browser UI renders clean text.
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

/// Format a compiler error without ANSI codes.
fn format_compile_error(err: &lumen_compiler::CompileError, source: &str) -> String {
    strip_ansi(&lumen_compiler::format_error(err, source, "input.lm"))
}

/// Format a VM `Value` for display, resolving interned strings and union variant tags via `strings`.
fn format_value_resolved(value: &Value, strings: &StringTable, quoted: bool) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Int(n) => n.to_string(),
        Value::BigInt(n) => n.to_string(),
        Value::Float(f) => {
            if f.abs() < 1e15 && f.fract() == 0.0 && f.is_finite() {
                format!("{:.1}", f)
            } else {
                f.to_string()
            }
        }
        Value::String(StringRef::Owned(s)) => {
            if quoted {
                format!("\"{}\"", s)
            } else {
                s.clone()
            }
        }
        Value::String(StringRef::Interned(id)) => {
            let resolved = strings.resolve(*id).unwrap_or("");
            if quoted {
                format!("\"{}\"", resolved)
            } else {
                resolved.to_string()
            }
        }
        Value::Bytes(b) => format!("<bytes:{}>", b.len()),
        Value::List(l) => {
            let items: Vec<String> = l
                .iter()
                .map(|v| format_value_resolved(v, strings, true))
                .collect();
            format!("[{}]", items.join(", "))
        }
        Value::Tuple(t) => {
            let items: Vec<String> = t
                .iter()
                .map(|v| format_value_resolved(v, strings, true))
                .collect();
            format!("({})", items.join(", "))
        }
        Value::Set(s) => {
            let items: Vec<String> = s
                .iter()
                .map(|v| format_value_resolved(v, strings, true))
                .collect();
            format!("set[{}]", items.join(", "))
        }
        Value::Map(m) => {
            let entries: Vec<String> = m
                .iter()
                .map(|(k, v)| format!("\"{}\": {}", k, format_value_resolved(v, strings, true)))
                .collect();
            format!("{{{}}}", entries.join(", "))
        }
        Value::Record(r) => {
            if r.fields.is_empty() {
                format!("{}()", r.type_name)
            } else {
                let fields: Vec<String> = r
                    .fields
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k, format_value_resolved(v, strings, true)))
                    .collect();
                format!("{}({})", r.type_name, fields.join(", "))
            }
        }
        Value::Union(u) => {
            let resolved_tag = strings.resolve(u.tag);
            let tag = resolved_tag.unwrap_or("<unknown>");
            match u.payload.as_ref() {
                Value::Null => tag.to_string(),
                // Named-field enum variants lower to `Value::Union` wrapping a synthetic
                // `Value::Record` whose `type_name` equals the variant tag; format the inner
                // record directly to avoid double-wrapping (e.g., `Circle(Circle(radius: 5.0))`).
                // Matches `Value::as_string_resolved`: a positional enum variant whose tag matches
                // a wrapped record's `type_name` shares this runtime representation until
                // variant-kind metadata is tracked in LIR/VM.
                Value::Record(r) if resolved_tag == Some(r.type_name.as_str()) => {
                    format_value_resolved(&u.payload, strings, true)
                }
                payload => format!(
                    "{}({})",
                    tag,
                    format_value_resolved(payload, strings, true)
                ),
            }
        }
        _ => value.display_pretty(),
    }
}

/// Wrap raw Lumen code in a safe markdown fence, hoisting any leading `@directive` lines.
fn wrap_with_directives(directives: &[String], code: &str) -> String {
    let max_ticks = code
        .lines()
        .map(|l| l.trim().chars().take_while(|&c| c == '`').count())
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(max_ticks.max(2) + 1);
    let mut out = String::new();
    for d in directives {
        out.push_str(d);
        out.push('\n');
    }
    if !directives.is_empty() {
        out.push('\n');
    }
    out.push_str(&fence);
    out.push_str("lumen\n");
    out.push_str(code);
    if !code.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&fence);
    out
}

/// Extract directives and concatenated code from either markdown or raw Lumen source.
fn extract_directives_and_code(source: &str) -> (Vec<String>, String, bool) {
    let extracted = extract_blocks(source);
    if extracted.has_fenced_blocks {
        let directives = extracted
            .directives
            .iter()
            .map(|d| match &d.value {
                Some(v) => format!("@{} {}", d.name, v),
                None => format!("@{}", d.name),
            })
            .collect();
        let code = extracted
            .code_blocks
            .iter()
            .map(|b| b.code.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        (directives, code, true)
    } else {
        let normalized = source.replace("\r\n", "\n");
        let mut directives = Vec::new();
        let mut body = Vec::new();
        let mut seen_code = false;
        for line in normalized.lines() {
            let trimmed = line.trim();
            if !seen_code && trimmed.starts_with('@') {
                directives.push(trimmed.to_string());
            } else {
                if !trimmed.is_empty() && !trimmed.starts_with('#') {
                    seen_code = true;
                }
                body.push(line);
            }
        }
        (directives, body.join("\n"), false)
    }
}

/// Normalize input into source accepted by `lumen_compiler::compile`.
fn to_compiler_source(source: &str) -> String {
    let extracted = extract_blocks(source);
    if extracted.has_fenced_blocks {
        source.to_string()
    } else {
        let (directives, code, _) = extract_directives_and_code(source);
        wrap_with_directives(&directives, &code)
    }
}

#[derive(Default)]
struct TokenScan {
    empty_or_comments: bool,
    has_explicit_main: bool,
    has_top_level_decl: bool,
    tools: Vec<String>,
    imports: Vec<String>,
}

fn scan_tokens(code: &str) -> TokenScan {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum BlockKind {
        Container,
        Other,
    }

    let mut lexer = Lexer::new(code, 1, 0);
    let Ok(tokens) = lexer.tokenize() else {
        return TokenScan {
            empty_or_comments: code
                .lines()
                .all(|l| l.trim().is_empty() || l.trim().starts_with('#')),
            ..Default::default()
        };
    };

    let filtered: Vec<&TokenKind> = tokens
        .iter()
        .map(|t| &t.kind)
        .filter(|k| !matches!(k, TokenKind::Indent | TokenKind::Dedent | TokenKind::Eof))
        .collect();

    if filtered.iter().all(|k| matches!(k, TokenKind::Newline)) {
        return TokenScan {
            empty_or_comments: true,
            ..Default::default()
        };
    }

    let mut scan = TokenScan::default();
    let mut block_stack: Vec<BlockKind> = Vec::new();
    let mut at_stmt_start = true;
    let mut i = 0;

    while i < filtered.len() {
        let tok = filtered[i];
        if matches!(tok, TokenKind::Newline) {
            at_stmt_start = true;
            i += 1;
            continue;
        }

        let is_stmt_start = at_stmt_start;
        at_stmt_start = false;

        match tok {
            TokenKind::End => {
                block_stack.pop();
                at_stmt_start = true;
            }
            TokenKind::Cell => {
                scan.has_top_level_decl = true;
                let in_container = block_stack.contains(&BlockKind::Container);
                if !in_container {
                    if let Some(TokenKind::Ident(name)) = filtered.get(i + 1) {
                        if name == "main" {
                            scan.has_explicit_main = true;
                        }
                    }
                }
                if is_stmt_start
                    || matches!(
                        filtered.get(i.saturating_sub(1)),
                        Some(TokenKind::Pub | TokenKind::Async)
                    )
                {
                    block_stack.push(BlockKind::Other);
                }
            }
            TokenKind::Trait | TokenKind::Impl => {
                scan.has_top_level_decl = true;
                if is_stmt_start {
                    block_stack.push(BlockKind::Container);
                }
            }
            TokenKind::Record | TokenKind::Enum => {
                scan.has_top_level_decl = true;
                if is_stmt_start
                    || matches!(filtered.get(i.saturating_sub(1)), Some(TokenKind::Pub))
                {
                    block_stack.push(BlockKind::Other);
                }
            }
            TokenKind::Type
            | TokenKind::Const
            | TokenKind::Macro
            | TokenKind::Extern
            | TokenKind::Grant => {
                if is_stmt_start
                    || matches!(filtered.get(i.saturating_sub(1)), Some(TokenKind::Pub))
                {
                    scan.has_top_level_decl = true;
                }
            }
            TokenKind::If
            | TokenKind::For
            | TokenKind::While
            | TokenKind::Loop
            | TokenKind::Match
            | TokenKind::With
            | TokenKind::Defer => {
                if is_stmt_start {
                    block_stack.push(BlockKind::Other);
                }
            }
            TokenKind::Use if is_stmt_start => {
                if matches!(filtered.get(i + 1), Some(TokenKind::Tool)) {
                    scan.has_top_level_decl = true;
                    // Scan until Newline for `as <Alias>`.
                    let mut j = i + 2;
                    let mut alias: Option<String> = None;
                    while j < filtered.len() && !matches!(filtered[j], TokenKind::Newline) {
                        if matches!(filtered[j], TokenKind::As) {
                            if let Some(TokenKind::Ident(a)) = filtered.get(j + 1) {
                                alias = Some(a.clone());
                            }
                            break;
                        }
                        j += 1;
                    }
                    if let Some(tool_name) = alias {
                        if !scan.tools.contains(&tool_name) {
                            scan.tools.push(tool_name);
                        }
                    }
                }
            }
            TokenKind::Import if is_stmt_start => {
                scan.has_top_level_decl = true;
                let mut j = i + 1;
                let mut path_parts = Vec::new();
                let mut saw_colon = false;
                while j < filtered.len() && !matches!(filtered[j], TokenKind::Newline) {
                    match filtered[j] {
                        TokenKind::Colon => {
                            saw_colon = true;
                            break;
                        }
                        TokenKind::Ident(p) => path_parts.push(p.clone()),
                        TokenKind::Dot => {}
                        _ => break,
                    }
                    j += 1;
                }
                if saw_colon && !path_parts.is_empty() {
                    let mod_name = path_parts.join(".");
                    if !scan.imports.contains(&mod_name) {
                        scan.imports.push(mod_name);
                    }
                }
            }
            TokenKind::From if is_stmt_start => {
                scan.has_top_level_decl = true;
            }
            TokenKind::Ident(name)
                if is_stmt_start
                    && matches!(
                        name.as_str(),
                        "agent"
                            | "effect"
                            | "handler"
                            | "pipeline"
                            | "orchestration"
                            | "machine"
                            | "memory"
                            | "bind"
                    ) =>
            {
                scan.has_top_level_decl = true;
                if matches!(
                    name.as_str(),
                    "agent"
                        | "effect"
                        | "handler"
                        | "pipeline"
                        | "orchestration"
                        | "machine"
                        | "memory"
                ) {
                    block_stack.push(BlockKind::Container);
                }
            }
            _ => {}
        }
        i += 1;
    }
    scan
}

fn collect_user_cells(module: &LirModule) -> Vec<InspectCell> {
    let process_and_agent_names: Vec<&str> = module
        .agents
        .iter()
        .map(|a| a.name.as_str())
        .chain(module.addons.iter().filter_map(|a| {
            if matches!(
                a.kind.as_str(),
                "memory" | "machine" | "pipeline" | "orchestration"
            ) {
                a.name.as_deref()
            } else {
                None
            }
        }))
        .collect();

    module
        .cells
        .iter()
        .filter(|c| {
            !c.name.starts_with('<')
                && !c.name.contains('.')
                && c.name != "__script_main"
                && !process_and_agent_names.contains(&c.name.as_str())
        })
        .map(|c| InspectCell {
            name: c.name.clone(),
            params: c
                .params
                .iter()
                .map(|p| format!("{}: {}", p.name, p.ty))
                .collect(),
            returns: c.returns.clone(),
            zero_arg: c.params.is_empty(),
        })
        .collect()
}

fn collect_user_types(module: &LirModule) -> Vec<String> {
    let agent_and_process_names: Vec<&str> = module
        .agents
        .iter()
        .map(|a| a.name.as_str())
        .chain(module.addons.iter().filter_map(|a| {
            if matches!(
                a.kind.as_str(),
                "memory" | "machine" | "pipeline" | "orchestration"
            ) {
                a.name.as_deref()
            } else {
                None
            }
        }))
        .collect();

    module
        .types
        .iter()
        .filter(|t| !agent_and_process_names.contains(&t.name.as_str()))
        .map(|t| t.name.clone())
        .collect()
}

fn format_cell_sig(c: &InspectCell) -> String {
    let base = format!("{}({})", c.name, c.params.join(", "));
    match &c.returns {
        Some(ret) => format!("{} -> {}", base, ret),
        None => base,
    }
}

fn build_missing_entry_diagnostic(module: &LirModule, requested: &str, scan: &TokenScan) -> String {
    if !module.tools.is_empty() || !scan.tools.is_empty() {
        let names: Vec<String> = if !module.tools.is_empty() {
            module.tools.iter().map(|t| t.alias.clone()).collect()
        } else {
            scan.tools.clone()
        };
        return format!(
            "No cell '{}' found, and this snippet uses external tool(s) ({}) which require the CLI runtime (`lumen run`) with configured providers.",
            requested,
            names.join(", ")
        );
    }

    let user_cells = collect_user_cells(module);
    let zero_arg: Vec<String> = user_cells
        .iter()
        .filter(|c| c.zero_arg)
        .map(|c| c.name.clone())
        .collect();
    if !zero_arg.is_empty() {
        return format!(
            "No cell '{}' found. Available zero-argument cell(s): {}. Specify an explicit cell name or add a cell main().",
            requested,
            zero_arg.join(", ")
        );
    }

    if !user_cells.is_empty() {
        let sigs: Vec<String> = user_cells.iter().map(format_cell_sig).collect();
        return format!(
            "No cell '{}' found. Defined cell(s) require arguments: {}. Add a cell main() to call them.",
            requested,
            sigs.join(", ")
        );
    }

    let types = collect_user_types(module);
    if !types.is_empty() {
        return format!(
            "No cell '{}' found. This snippet only defines declarations ({}) and has no executable entry cell.",
            requested,
            types.join(", ")
        );
    }

    format!(
        "No cell '{}' found in this snippet. Add a cell {}() to execute it.",
        requested, requested
    )
}

fn line_looks_like_assignment(trimmed: &str) -> bool {
    // Strip trailing `# ...` comment before checking for assignment operators outside strings.
    let mut in_single = false;
    let mut in_double = false;
    let mut prev_escape = false;
    let mut code_part = trimmed;
    for (idx, ch) in trimmed.char_indices() {
        if prev_escape {
            prev_escape = false;
            continue;
        }
        if ch == '\\' && (in_single || in_double) {
            prev_escape = true;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
        } else if ch == '\'' && !in_double {
            in_single = !in_single;
        } else if ch == '#' && !in_single && !in_double {
            code_part = trimmed[..idx].trim_end();
            break;
        }
    }

    let bytes = code_part.as_bytes();
    in_single = false;
    in_double = false;
    prev_escape = false;
    let mut paren_depth: i32 = 0;
    let mut bracket_depth: i32 = 0;
    let mut brace_depth: i32 = 0;

    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if prev_escape {
            prev_escape = false;
            i += 1;
            continue;
        }
        if b == b'\\' && (in_single || in_double) {
            prev_escape = true;
            i += 1;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            i += 1;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
            i += 1;
            continue;
        }
        if in_single || in_double {
            i += 1;
            continue;
        }
        match b {
            b'(' => paren_depth += 1,
            b')' => paren_depth -= 1,
            b'[' => bracket_depth += 1,
            b']' => bracket_depth -= 1,
            b'{' => brace_depth += 1,
            b'}' => brace_depth -= 1,
            b'=' if paren_depth == 0 && bracket_depth == 0 && brace_depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { 0 };
                let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
                if next == b'=' || next == b'>' || prev == b'!' || prev == b'<' || prev == b'>' {
                    i += 2;
                    continue;
                }
                return true;
            }
            _ => {}
        }
        i += 1;
    }
    false
}

fn line_starts_with_stmt_keyword(trimmed: &str) -> bool {
    let first = trimmed
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()
        .unwrap_or("");
    matches!(
        first,
        "let"
            | "if"
            | "else"
            | "elif"
            | "for"
            | "while"
            | "loop"
            | "match"
            | "return"
            | "halt"
            | "break"
            | "continue"
            | "emit"
            | "end"
            | "defer"
            | "with"
    )
}

fn dedent_lines(raw_lines: &[&str]) -> Vec<String> {
    let min_indent = raw_lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start_matches([' ', '\t']).len())
        .min()
        .unwrap_or(0);

    raw_lines
        .iter()
        .map(|l| {
            if l.trim().is_empty() {
                String::new()
            } else {
                l.get(min_indent..).unwrap_or(l).to_string()
            }
        })
        .collect()
}

fn indent_lines(lines: &[String]) -> String {
    lines
        .iter()
        .map(|l| {
            if l.trim().is_empty() {
                String::new()
            } else {
                format!("  {}", l)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Find the earliest line index where the trailing delimited expression ending at `last_code_idx`
/// starts (e.g., `map(\n  [1, 2, 3],\n  fn(x) => x * 2\n)`).
fn find_trailing_expr_start(lines: &[String], last_code_idx: usize) -> usize {
    let mut balance: i32 = 0;
    for idx in (0..=last_code_idx).rev() {
        let line = &lines[idx];
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut in_single = false;
        let mut in_double = false;
        let mut prev_escape = false;
        let mut code_slice = line.as_str();
        for (byte_idx, ch) in line.char_indices() {
            if prev_escape {
                prev_escape = false;
                continue;
            }
            if ch == '\\' && (in_single || in_double) {
                prev_escape = true;
                continue;
            }
            if ch == '"' && !in_single {
                in_double = !in_double;
            } else if ch == '\'' && !in_double {
                in_single = !in_single;
            } else if ch == '#' && !in_single && !in_double {
                code_slice = &line[..byte_idx];
                break;
            }
        }
        // Scan backwards over the code portion to match closing delimiters with earlier openers.
        for ch in code_slice.chars().rev() {
            match ch {
                ')' | ']' | '}' => balance += 1,
                '(' | '[' | '{' => balance -= 1,
                _ => {}
            }
        }
        if balance <= 0 {
            return idx;
        }
    }
    last_code_idx
}

/// Try wrapping a statement/expression-only snippet into `cell __snippet_main()`.
/// Only used when the snippet has no explicit `cell main` and no top-level declarations.
fn try_build_snippet_harness(directives: &[String], code: &str) -> Option<(String, LirModule)> {
    let raw_lines: Vec<&str> = code.lines().collect();
    let dedented = dedent_lines(&raw_lines);
    let last_code_idx = dedented.iter().rposition(|l| {
        let t = l.trim();
        !t.is_empty() && !t.starts_with('#')
    })?;

    let expr_start_idx = find_trailing_expr_start(&dedented, last_code_idx);
    let start_trimmed = dedented[expr_start_idx].trim();
    let can_try_return =
        !line_starts_with_stmt_keyword(start_trimmed) && !line_looks_like_assignment(start_trimmed);

    if can_try_return {
        let mut return_lines = Vec::with_capacity(dedented.len());
        for (idx, line) in dedented.iter().enumerate() {
            if idx == expr_start_idx {
                return_lines.push(format!("  return {}", line.trim_start()));
            } else if line.trim().is_empty() {
                return_lines.push(String::new());
            } else {
                return_lines.push(format!("  {}", line));
            }
        }
        let body = format!(
            "cell {}()\n{}\nend",
            SNIPPET_ENTRY_CELL,
            return_lines.join("\n")
        );
        let candidate = wrap_with_directives(directives, &body);
        if let Ok(module) = lumen_compiler::compile(&candidate) {
            return Some((candidate, module));
        }
    }

    let body = format!(
        "cell {}()\n{}\nend",
        SNIPPET_ENTRY_CELL,
        indent_lines(&dedented)
    );
    let candidate = wrap_with_directives(directives, &body);
    lumen_compiler::compile(&candidate)
        .ok()
        .map(|m| (candidate, m))
}

fn build_fragment_reason(cells: &[InspectCell], types: &[String]) -> String {
    if !cells.is_empty() && !types.is_empty() {
        let sigs: Vec<String> = cells.iter().map(format_cell_sig).collect();
        return format!(
            "Defines types ({}) and parameterized cell(s) ({}) without a zero-argument entry cell. Add a cell main() in the Playground to exercise them.",
            types.join(", "),
            sigs.join(", ")
        );
    }
    if !cells.is_empty() {
        let sigs: Vec<String> = cells.iter().map(format_cell_sig).collect();
        return format!(
            "Library cell(s) {} require arguments. Add a cell main() in the Playground to call them.",
            sigs.join(", ")
        );
    }
    if !types.is_empty() {
        return format!(
            "Defines type declaration(s) ({}) without an executable entry cell. Add a cell main() in the Playground to construct and run them.",
            types.join(", ")
        );
    }
    "No executable entry cell found. Add a cell main() in the Playground to run this code."
        .to_string()
}

fn analyze_source(source: &str) -> (InspectInfo, Option<String>) {
    let (directives, code, _) = extract_directives_and_code(source);
    let scan = scan_tokens(&code);

    if scan.empty_or_comments {
        return (
            InspectInfo {
                kind: "non_runnable",
                mode: "none",
                compiles: false,
                has_explicit_main: false,
                has_top_level_script: false,
                default_entry: None,
                entry_cells: Vec::new(),
                cells: Vec::new(),
                types: Vec::new(),
                tools: Vec::new(),
                imports: Vec::new(),
                reason: Some("Comments or empty snippet — nothing to run.".to_string()),
            },
            None,
        );
    }

    let normalized = to_compiler_source(source);
    match lumen_compiler::compile(&normalized) {
        Ok(module) => {
            let tools: Vec<String> = if !module.tools.is_empty() {
                module.tools.iter().map(|t| t.alias.clone()).collect()
            } else {
                scan.tools.clone()
            };
            let imports: Vec<String> = {
                let mut imps: Vec<String> = module
                    .addons
                    .iter()
                    .filter(|a| a.kind == "import")
                    .filter_map(|a| a.name.clone())
                    .collect();
                for imp in &scan.imports {
                    if !imps.contains(imp) {
                        imps.push(imp.clone());
                    }
                }
                imps
            };

            let cells = collect_user_cells(&module);
            let types = collect_user_types(&module);

            if !tools.is_empty() {
                return (
                    InspectInfo {
                        kind: "requires_tools",
                        mode: "none",
                        compiles: true,
                        has_explicit_main: scan.has_explicit_main,
                        has_top_level_script: false,
                        default_entry: None,
                        entry_cells: Vec::new(),
                        cells,
                        types,
                        reason: Some(format!(
                            "Uses external tool(s) ({}) which require the CLI runtime (`lumen run`) with configured providers.",
                            tools.join(", ")
                        )),
                        tools,
                        imports,
                    },
                    None,
                );
            }

            if !imports.is_empty() {
                return (
                    InspectInfo {
                        kind: "requires_imports",
                        mode: "none",
                        compiles: true,
                        has_explicit_main: scan.has_explicit_main,
                        has_top_level_script: false,
                        default_entry: None,
                        entry_cells: Vec::new(),
                        cells,
                        types,
                        reason: Some(format!(
                            "Imports module(s) ({}) from local files; multi-file imports require `lumen run` locally.",
                            imports.join(", ")
                        )),
                        tools,
                        imports,
                    },
                    None,
                );
            }

            // Explicit `cell main` always wins and runs directly without wrapping.
            if scan.has_explicit_main && module.cells.iter().any(|c| c.name == "main") {
                let mut entry_cells = vec!["main".to_string()];
                for c in &cells {
                    if c.zero_arg && c.name != "main" {
                        entry_cells.push(c.name.clone());
                    }
                }
                return (
                    InspectInfo {
                        kind: "runnable",
                        mode: "explicit_main",
                        compiles: true,
                        has_explicit_main: true,
                        has_top_level_script: module
                            .cells
                            .iter()
                            .any(|c| c.name == "__script_main"),
                        default_entry: Some("main".to_string()),
                        entry_cells,
                        cells,
                        types,
                        tools,
                        imports,
                        reason: None,
                    },
                    Some(normalized),
                );
            }

            let has_synthesized_script = module.cells.iter().any(|c| c.name == "main");

            // Pure top-level expression/statement snippets (no top-level declarations):
            // prefer the snippet harness so bare expressions return their evaluated result.
            if !scan.has_top_level_decl {
                if let Some((harness_src, _harness_mod)) =
                    try_build_snippet_harness(&directives, &code)
                {
                    return (
                        InspectInfo {
                            kind: "runnable",
                            mode: "snippet_harness",
                            compiles: true,
                            has_explicit_main: false,
                            has_top_level_script: true,
                            default_entry: Some(SNIPPET_ENTRY_CELL.to_string()),
                            entry_cells: vec![SNIPPET_ENTRY_CELL.to_string()],
                            cells: Vec::new(),
                            types,
                            tools,
                            imports,
                            reason: None,
                        },
                        Some(harness_src),
                    );
                }
            }

            if has_synthesized_script {
                let mut entry_cells = vec!["main".to_string()];
                for c in &cells {
                    if c.zero_arg && c.name != "main" {
                        entry_cells.push(c.name.clone());
                    }
                }
                return (
                    InspectInfo {
                        kind: "runnable",
                        mode: "snippet_harness",
                        compiles: true,
                        has_explicit_main: false,
                        has_top_level_script: true,
                        default_entry: Some("main".to_string()),
                        entry_cells,
                        cells: cells.into_iter().filter(|c| c.name != "main").collect(),
                        types,
                        tools,
                        imports,
                        reason: None,
                    },
                    Some(normalized),
                );
            }

            let zero_arg_cells: Vec<String> = cells
                .iter()
                .filter(|c| c.zero_arg)
                .map(|c| c.name.clone())
                .collect();

            if !zero_arg_cells.is_empty() {
                return (
                    InspectInfo {
                        kind: "runnable",
                        mode: "entry_cell",
                        compiles: true,
                        has_explicit_main: false,
                        has_top_level_script: false,
                        default_entry: Some(zero_arg_cells[0].clone()),
                        entry_cells: zero_arg_cells,
                        cells,
                        types,
                        tools,
                        imports,
                        reason: None,
                    },
                    Some(normalized),
                );
            }

            let reason = build_fragment_reason(&cells, &types);
            (
                InspectInfo {
                    kind: "fragment",
                    mode: "none",
                    compiles: true,
                    has_explicit_main: false,
                    has_top_level_script: false,
                    default_entry: None,
                    entry_cells: Vec::new(),
                    cells,
                    types,
                    tools,
                    imports,
                    reason: Some(reason),
                },
                None,
            )
        }
        Err(err) => {
            if !scan.tools.is_empty() {
                return (
                    InspectInfo {
                        kind: "requires_tools",
                        mode: "none",
                        compiles: false,
                        has_explicit_main: scan.has_explicit_main,
                        has_top_level_script: false,
                        default_entry: None,
                        entry_cells: Vec::new(),
                        cells: Vec::new(),
                        types: Vec::new(),
                        reason: Some(format!(
                            "Uses external tool(s) ({}) which require the CLI runtime (`lumen run`) with configured providers.",
                            scan.tools.join(", ")
                        )),
                        tools: scan.tools,
                        imports: scan.imports,
                    },
                    None,
                );
            }

            if !scan.imports.is_empty() {
                return (
                    InspectInfo {
                        kind: "requires_imports",
                        mode: "none",
                        compiles: false,
                        has_explicit_main: scan.has_explicit_main,
                        has_top_level_script: false,
                        default_entry: None,
                        entry_cells: Vec::new(),
                        cells: Vec::new(),
                        types: Vec::new(),
                        reason: Some(format!(
                            "Imports module(s) ({}) from local files; multi-file imports require `lumen run` locally.",
                            scan.imports.join(", ")
                        )),
                        tools: scan.tools,
                        imports: scan.imports,
                    },
                    None,
                );
            }

            if !scan.has_explicit_main && !scan.has_top_level_decl {
                if let Some((harness_src, harness_mod)) =
                    try_build_snippet_harness(&directives, &code)
                {
                    let types = collect_user_types(&harness_mod);
                    return (
                        InspectInfo {
                            kind: "runnable",
                            mode: "snippet_harness",
                            compiles: true,
                            has_explicit_main: false,
                            has_top_level_script: true,
                            default_entry: Some(SNIPPET_ENTRY_CELL.to_string()),
                            entry_cells: vec![SNIPPET_ENTRY_CELL.to_string()],
                            cells: Vec::new(),
                            types,
                            tools: Vec::new(),
                            imports: Vec::new(),
                            reason: None,
                        },
                        Some(harness_src),
                    );
                }
            }

            let formatted = format_compile_error(&err, &normalized);
            (
                InspectInfo {
                    kind: "non_runnable",
                    mode: "none",
                    compiles: false,
                    has_explicit_main: scan.has_explicit_main,
                    has_top_level_script: false,
                    default_entry: None,
                    entry_cells: Vec::new(),
                    cells: Vec::new(),
                    types: Vec::new(),
                    tools: Vec::new(),
                    imports: Vec::new(),
                    reason: Some(formatted),
                },
                None,
            )
        }
    }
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
        Err(err) => LumenResult::err(format_compile_error(&err, source)),
    }
}

/// Inspect a Lumen snippet or program and return structured entry-point and
/// runnability metadata as JSON inside `LumenResult::ok`.
///
/// Does not mutate language entry-point semantics; used by the docs/playground UI
/// to distinguish explicit `main`, zero-argument entry cells, top-level snippets,
/// library fragments, tool/import-dependent examples, and incomplete snippets.
#[wasm_bindgen]
pub fn inspect(source: &str) -> LumenResult {
    if let Some(e) = too_large(source) {
        return e;
    }
    contained(|| {
        let (info, _) = analyze_source(source);
        match serde_json::to_string(&info) {
            Ok(json) => LumenResult::ok(json),
            Err(e) => LumenResult::err(format!("Failed to serialize inspection result: {}", e)),
        }
    })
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
        Err(err) => LumenResult::err(format_compile_error(&err, source)),
    }
}

/// Compile and execute Lumen source using explicit entry-point semantics.
///
/// Returns a LumenResult:
/// - On success: `{"ok": "<output>", "stdout": [...], "value": "...", "is_null": bool, "entry": "<cell>"}`
/// - On error: `{"error": "error message"}`
///
/// The `cell_name` parameter specifies which cell to execute (default: `"main"`).
#[wasm_bindgen]
pub fn run(source: &str, cell_name: Option<String>) -> LumenResult {
    if let Some(e) = too_large(source) {
        return e;
    }
    contained(|| run_inner(source, cell_name.as_deref().unwrap_or("main")))
}

/// Compile and execute a documentation or playground snippet.
///
/// Preserves explicit `cell main` and explicit `cell_name` execution while
/// allowing top-level expression/statement snippets and single/multi zero-arg
/// cells to be exercised interactively in the browser without requiring users
/// to rewrite every documentation fence with a `main` cell.
#[wasm_bindgen]
pub fn run_snippet(source: &str, cell_name: Option<String>) -> LumenResult {
    if let Some(e) = too_large(source) {
        return e;
    }
    contained(|| {
        let requested = cell_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let (info, runnable_src) = analyze_source(source);
        if let Some(src) = runnable_src {
            let target = match requested {
                Some(cell)
                    if info.default_entry.as_deref() != Some(SNIPPET_ENTRY_CELL)
                        && (info.mode != "snippet_harness"
                            || info.entry_cells.iter().any(|c| c == cell)) =>
                {
                    cell
                }
                _ => info.default_entry.as_deref().unwrap_or("main"),
            };
            return run_inner(&src, target);
        }

        if let Some(cell) = requested {
            return run_inner(&to_compiler_source(source), cell);
        }

        LumenResult::err(
            info.reason
                .unwrap_or_else(|| "Snippet cannot be executed directly.".to_string()),
        )
    })
}

fn run_inner(source: &str, cell: &str) -> LumenResult {
    let module = match lumen_compiler::compile(source) {
        Ok(m) => m,
        Err(err) => return LumenResult::err(format_compile_error(&err, source)),
    };

    let (_, code, _) = extract_directives_and_code(source);
    let scan = scan_tokens(&code);

    if !module.cells.iter().any(|c| c.name == cell) {
        return LumenResult::err(build_missing_entry_diagnostic(&module, cell, &scan));
    }

    let mut vm = VM::new();
    // Untrusted source runs here (playground): bound the work so an infinite loop
    // returns an error instead of freezing the page.
    vm.set_instruction_limit(RUN_INSTRUCTION_BUDGET);
    vm.load(module);

    match vm.execute(cell, vec![]) {
        Ok(result) => {
            let value_str = format_value_resolved(&result, &vm.strings, false);
            let is_null = matches!(result, Value::Null);
            let stdout = vm.output;
            let combined = if !stdout.is_empty() {
                if is_null {
                    stdout.join("\n")
                } else {
                    format!("{}\n{}", stdout.join("\n"), value_str)
                }
            } else {
                value_str.clone()
            };
            LumenResult::ok_run(combined, stdout, value_str, is_null, cell)
        }
        Err(e) => {
            if e.is_tool_error() {
                LumenResult::err(format!(
                    "External tool execution is unavailable in the browser WASM sandbox. Run locally with `lumen run` and configured providers.\nDetail: {}",
                    e
                ))
            } else {
                LumenResult::err(format!("Runtime error: {}", e))
            }
        }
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

    fn parse_ok_json(res: &LumenResult) -> serde_json::Value {
        let outer: serde_json::Value = serde_json::from_str(&res.to_json()).expect("valid json");
        let ok_str = outer["ok"].as_str().expect("ok string");
        serde_json::from_str(ok_str).expect("valid inspect json")
    }

    #[test]
    fn test_check_valid() {
        let source = "```lumen\ncell main() -> Int\n    42\nend\n```";
        let result = check(source);
        assert!(result.is_ok());
    }

    #[test]
    fn test_check_invalid_strips_ansi() {
        let source = "```lumen\ncell main() -> Int\n    undefined_var\nend\n```";
        let result = check(source);
        assert!(result.is_err());
        assert!(!result.to_json().contains("\\u001b"));
        assert!(!result.to_json().contains('\x1b'));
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
        assert!(result.is_ok(), "unexpected error: {}", result.to_json());
        let outer: serde_json::Value = serde_json::from_str(&result.to_json()).unwrap();
        assert_eq!(outer["ok"], "42");
        assert_eq!(outer["entry"], "main");
    }

    #[test]
    fn test_run_arithmetic() {
        let source = "```lumen\ncell main() -> Int\n    2 + 3\nend\n```";
        let result = run(source, Some("main".to_string()));
        assert!(result.is_ok(), "unexpected error: {}", result.to_json());
    }

    #[test]
    fn test_run_preserves_explicit_entry_point_semantics() {
        let source = "```lumen\ncell example() -> Int\n  return 42\nend\n```";
        let missing = run(source, None);
        assert!(missing.is_err(), "run() without main must still fail");
        let msg = missing.to_json();
        assert!(msg.contains("Available zero-argument cell(s): example"));

        let explicit = run(source, Some("example".to_string()));
        assert!(explicit.is_ok(), "explicit cell_name must succeed");
        let outer: serde_json::Value = serde_json::from_str(&explicit.to_json()).unwrap();
        assert_eq!(outer["ok"], "42");
        assert_eq!(outer["entry"], "example");
    }

    #[test]
    fn test_run_captures_print_stdout() {
        let null_return = "```lumen\ncell main() -> Null\n  print(\"What is your name?\")\n  print(\"Hello, World!\")\n  return null\nend\n```";
        let res = run(null_return, None);
        assert!(res.is_ok(), "unexpected error: {}", res.to_json());
        let outer: serde_json::Value = serde_json::from_str(&res.to_json()).unwrap();
        assert_eq!(outer["ok"], "What is your name?\nHello, World!");
        assert_eq!(outer["is_null"], true);

        let value_return =
            "```lumen\ncell main() -> Int\n  print(\"step 1\")\n  return 99\nend\n```";
        let res2 = run(value_return, None);
        assert!(res2.is_ok());
        let outer2: serde_json::Value = serde_json::from_str(&res2.to_json()).unwrap();
        assert_eq!(outer2["ok"], "step 1\n99");
        assert_eq!(outer2["value"], "99");
        assert_eq!(outer2["is_null"], false);
    }

    #[test]
    fn test_run_resolves_union_enum_display() {
        let src = "```lumen\nenum Color\n  Red\n  Green\nend\n\ncell main() -> Color\n  return Color.Red\nend\n```";
        let res = run(src, None);
        assert!(res.is_ok(), "err: {}", res.to_json());
        let outer: serde_json::Value = serde_json::from_str(&res.to_json()).unwrap();
        assert_eq!(outer["ok"], "Red");
    }

    #[test]
    fn test_inspect_all_classes() {
        // 1. Explicit main
        let explicit_main = inspect("cell main() -> Int\n  return 1\nend");
        assert!(explicit_main.is_ok());
        let j1 = parse_ok_json(&explicit_main);
        assert_eq!(j1["kind"], "runnable");
        assert_eq!(j1["mode"], "explicit_main");
        assert_eq!(j1["default_entry"], "main");

        // 2. Single zero-arg cell without main
        let single_zero = inspect(
            "record Point\n  x: Int\nend\n\ncell example() -> Point\n  return Point(x: 7)\nend",
        );
        let j2 = parse_ok_json(&single_zero);
        assert_eq!(j2["kind"], "runnable");
        assert_eq!(j2["mode"], "entry_cell");
        assert_eq!(j2["default_entry"], "example");

        // 3. Multi zero-arg cells without main
        let multi_zero = inspect(
            "cell first_one() -> Int\n  return 1\nend\n\ncell second_one() -> Int\n  return 2\nend",
        );
        let j3 = parse_ok_json(&multi_zero);
        assert_eq!(j3["kind"], "runnable");
        assert_eq!(j3["mode"], "entry_cell");
        assert_eq!(j3["default_entry"], "first_one");
        assert_eq!(
            j3["entry_cells"],
            serde_json::json!(["first_one", "second_one"])
        );

        // 4. Top-level expression (map, filter, let)
        let top_map = inspect("map([1, 2, 3], fn(x) => x * 2)");
        let j4 = parse_ok_json(&top_map);
        assert_eq!(j4["kind"], "runnable");
        assert_eq!(j4["mode"], "snippet_harness");
        assert_eq!(j4["has_top_level_script"], true);

        // 5. Library fragment (parameterized cell & record-only)
        let lib_frag =
            inspect("cell greet(name: String) -> String\n  return \"Hello, {name}!\"\nend");
        let j5 = parse_ok_json(&lib_frag);
        assert_eq!(j5["kind"], "fragment");
        assert_eq!(j5["compiles"], true);

        let type_frag = inspect("record Product\n  name: String\nend");
        let j5b = parse_ok_json(&type_frag);
        assert_eq!(j5b["kind"], "fragment");
        assert_eq!(j5b["compiles"], true);

        // 6. Requires tools
        let tool_frag = inspect("use tool llm.chat as Chat\n\ncell main() -> String / {llm}\n  return Chat(prompt: \"hi\")\nend");
        let j6 = parse_ok_json(&tool_frag);
        assert_eq!(j6["kind"], "requires_tools");

        // 7. Requires imports
        let import_frag =
            inspect("import math: add\n\ncell main() -> Int\n  return add(1, 2)\nend");
        let j7 = parse_ok_json(&import_frag);
        assert_eq!(j7["kind"], "requires_imports");

        // 8. Incomplete / comment-only
        let incomplete = inspect("let Point(x, y) = my_point");
        let j8 = parse_ok_json(&incomplete);
        assert_eq!(j8["kind"], "non_runnable");
        assert_eq!(j8["compiles"], false);

        let comment_only = inspect("# just a comment");
        let j9 = parse_ok_json(&comment_only);
        assert_eq!(j9["kind"], "non_runnable");
        assert_eq!(j9["compiles"], false);
    }

    #[test]
    fn test_run_snippet_top_level_and_zero_arg_cells() {
        let map_res = run_snippet("map([1, 2, 3], fn(x) => x * 2)", None);
        assert!(map_res.is_ok(), "map err: {}", map_res.to_json());
        let j1: serde_json::Value = serde_json::from_str(&map_res.to_json()).unwrap();
        assert_eq!(j1["ok"], "[2, 4, 6]");

        let filter_res = run_snippet("filter([1, 2, 3, 4, 5], fn(x) => x > 2)", None);
        assert!(filter_res.is_ok(), "filter err: {}", filter_res.to_json());
        let j2: serde_json::Value = serde_json::from_str(&filter_res.to_json()).unwrap();
        assert_eq!(j2["ok"], "[3, 4, 5]");

        let cell_res = run_snippet("cell example() -> Int\n  return 123\nend", None);
        assert!(cell_res.is_ok(), "cell err: {}", cell_res.to_json());
        let j3: serde_json::Value = serde_json::from_str(&cell_res.to_json()).unwrap();
        assert_eq!(j3["ok"], "123");
        assert_eq!(j3["entry"], "example");

        let frag_res = run_snippet(
            "cell greet(name: String) -> String\n  return name\nend",
            None,
        );
        assert!(frag_res.is_err());
        assert!(frag_res.to_json().contains("greet"));
    }

    #[test]
    fn test_run_snippet_edge_cases_from_review() {
        // Explicit cell_name selection on multi zero-arg cells and explicit main
        let multi = "cell first_one() -> Int\n  return 10\nend\n\ncell second_one() -> Int\n  return 20\nend";
        let r_second = run_snippet(multi, Some("second_one".to_string()));
        assert!(r_second.is_ok(), "err: {}", r_second.to_json());
        let j_second: serde_json::Value = serde_json::from_str(&r_second.to_json()).unwrap();
        assert_eq!(j_second["ok"], "20");
        assert_eq!(j_second["entry"], "second_one");

        let explicit = "cell main() -> String\n  return \"hello\"\nend";
        let r_main = run_snippet(explicit, None);
        assert!(r_main.is_ok());
        let j_main: serde_json::Value = serde_json::from_str(&r_main.to_json()).unwrap();
        assert_eq!(j_main["ok"], "hello");

        // Multi-line expression + shared leading indentation
        let multiline_map = "  let nums = [1, 2, 3]\n  map(\n    nums,\n    fn(x) => x * 10\n  )";
        let r_multi = run_snippet(multiline_map, None);
        assert!(r_multi.is_ok(), "multiline err: {}", r_multi.to_json());
        let j_multi: serde_json::Value = serde_json::from_str(&r_multi.to_json()).unwrap();
        assert_eq!(j_multi["ok"], "[10, 20, 30]");

        // Contextual keyword `memory` as variable name is NOT treated as a top-level declaration
        let mem_var = "let memory = [1, 2, 3]\nlen(memory)";
        let r_mem = run_snippet(mem_var, None);
        assert!(r_mem.is_ok(), "mem var err: {}", r_mem.to_json());
        let j_mem: serde_json::Value = serde_json::from_str(&r_mem.to_json()).unwrap();
        assert_eq!(j_mem["ok"], "3");

        // @directive hoisting after leading # comment
        let directive_after_comment = "# demo\n@deterministic true\n1 + 2";
        let r_dir = run_snippet(directive_after_comment, None);
        assert!(r_dir.is_ok(), "directive err: {}", r_dir.to_json());
        let j_dir: serde_json::Value = serde_json::from_str(&r_dir.to_json()).unwrap();
        assert_eq!(j_dir["ok"], "3");

        // Nested triple backticks in snippet
        let nested_ticks = "let s = \"```lumen\"\nlen(s)";
        let r_ticks = run_snippet(nested_ticks, None);
        assert!(r_ticks.is_ok(), "ticks err: {}", r_ticks.to_json());
        let j_ticks: serde_json::Value = serde_json::from_str(&r_ticks.to_json()).unwrap();
        assert_eq!(j_ticks["ok"], "8");

        // `cell main` inside an `agent` must NOT classify as explicit_main
        let agent_main = "agent Bot\n  cell main() -> Int\n    return 1\n  end\nend";
        let ins_agent = parse_ok_json(&inspect(agent_main));
        assert_ne!(ins_agent["mode"], "explicit_main");

        // Malformed `use tool` without `as` should report parse error (non_runnable), not requires_tools
        let bad_tool = parse_ok_json(&inspect("use tool llm.chat"));
        assert_eq!(bad_tool["kind"], "non_runnable");

        // Union with string payload quotes inner string & large float formats cleanly
        let union_src = "cell main() -> result[String, String]\n  return ok(\"hello\")\nend";
        let r_union = run(union_src, None);
        assert!(r_union.is_ok(), "union err: {}", r_union.to_json());
        let j_union: serde_json::Value = serde_json::from_str(&r_union.to_json()).unwrap();
        assert_eq!(j_union["ok"], "ok(\"hello\")");

        let mut vm = VM::new();
        let tag_ok = vm.strings.intern("ok");
        let u = Value::Union(lumen_runtime::vm::values::UnionValue {
            tag: tag_ok,
            payload: std::sync::Arc::new(Value::Float(1e20)),
        });
        assert_eq!(
            format_value_resolved(&u, &vm.strings, false),
            "ok(100000000000000000000)"
        );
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
        for r in [
            check(&big),
            compile(&big),
            inspect(&big),
            run(&big, None),
            run_snippet(&big, None),
        ] {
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

    #[test]
    fn wasm_parity_lexical_block_scoping_preserves_outer_bindings_and_mutations() {
        let valid = r#"cell check_if_and_loops() -> String
  let x = 10
  if false
    let x = 99
  end

  let y = 1
  if true
    let y = "s"
    print(y)
  end
  let y_after = y + 1

  let mut wsum = 0
  let mut wi = 0
  while wi < 3
    wsum = wsum + x
    let x = 99
    wi = wi + 1
  end
  let w_res = wsum + x

  let xs = [1, 2, 3]
  let mut fsum = 0
  for xs in xs
    fsum = fsum + xs
  end
  let f_res = len(xs) * 10 + fsum

  let mut lsum = 0
  let mut li = 0
  loop
    if li >= 3
      break
    end
    li = li + 1
    if li == 2
      let x = 77
      continue
    end
    lsum = lsum + x
    let x = 99
  end
  let l_res = lsum + x

  return "{x}|{y_after}|{w_res}|{f_res}|{l_res}"
end

cell check_mut_comp_and_closures() -> String
  let x = 10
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
  let comp_sum = doubled[0] + doubled[1] + doubled[2]

  let f_outer = fn() -> Int => x
  if true
    let x = 99
    let _inner = x
  end
  let c_outer = f_outer() * 100 + x

  let mut f_inner = fn() -> Int => 0
  if true
    let x = 99
    f_inner = fn() -> Int => x
  end
  let c_inner = f_inner() * 100 + x

  return "{m}|{comp_sum}:{cx}|{c_outer}|{c_inner}"
end

cell main() -> String
  return "{check_if_and_loops()}|{check_mut_comp_and_closures()}"
end
"#;

        let chk = check(valid);
        assert!(
            chk.is_ok(),
            "valid lexical block-scoping program must pass check in WASM: {}",
            chk.to_json()
        );

        let res = run(valid, None);
        assert!(
            res.is_ok(),
            "valid lexical block-scoping program must run in WASM: {}",
            res.to_json()
        );
        let parsed: serde_json::Value =
            serde_json::from_str(&res.to_json()).expect("valid WASM run JSON");
        assert_eq!(
            parsed["ok"].as_str(),
            Some("s\n10|2|40|36|30|25|12:105|1010|9910"),
            "unexpected WASM ok output: {}",
            res.to_json()
        );
        assert_eq!(
            parsed["stdout"],
            serde_json::json!(["s"]),
            "unexpected WASM stdout: {}",
            res.to_json()
        );
        assert_eq!(
            parsed["value"].as_str(),
            Some("10|2|40|36|30|25|12:105|1010|9910"),
            "unexpected WASM return value: {}",
            res.to_json()
        );

        let inner_escape = r"cell main() -> Int
  if true
    let only_inner = 1
  end
  return only_inner
end
";
        let chk_escape = check(inner_escape);
        assert!(
            chk_escape.is_err(),
            "block-local binding escape must fail check in WASM"
        );
        let escape_json = chk_escape.to_json();
        assert!(
            escape_json.to_lowercase().contains("undefined variable")
                && escape_json.contains("only_inner"),
            "unexpected WASM escape diagnostic: {escape_json}"
        );
        assert!(
            run(inner_escape, None).is_err(),
            "block-local binding escape must fail run in WASM"
        );

        let immut_outer = r"cell main() -> Int
  let x = 10
  if true
    x = 20
  end
  return x
end
";
        let chk_immut_outer = check(immut_outer);
        assert!(
            chk_immut_outer.is_err(),
            "assigning immutable outer binding in block must fail check in WASM"
        );
        let immut_outer_json = chk_immut_outer.to_json();
        assert!(
            immut_outer_json.to_lowercase().contains("immutable"),
            "unexpected WASM immutable-outer diagnostic: {immut_outer_json}"
        );

        let immut_inner_shadow = r"cell main() -> Int
  let mut x = 10
  if true
    let x = 99
    x = 100
  end
  return x
end
";
        let chk_immut_inner = check(immut_inner_shadow);
        assert!(
            chk_immut_inner.is_err(),
            "assigning immutable inner shadow of outer let mut must fail check in WASM"
        );
        let immut_inner_json = chk_immut_inner.to_json();
        assert!(
            immut_inner_json.to_lowercase().contains("immutable"),
            "unexpected WASM immutable-inner diagnostic: {immut_inner_json}"
        );
    }

    #[test]
    fn test_host_clock_builtins_match_target_capabilities() {
        let ts_src = "```lumen\ncell main() -> Float\n  return timestamp()\nend\n```";
        let hr_src = "```lumen\ncell main() -> Int\n  return hrtime()\nend\n```";
        let rand_src = "```lumen\ncell main() -> Int\n  return random_int(1, 10)\nend\n```";

        let ts_res = run(ts_src, None);
        let hr_res = run(hr_src, None);
        let rand_res = run(rand_src, None);

        assert!(
            rand_res.is_ok(),
            "random_int should work on all targets: {}",
            rand_res.to_json()
        );

        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            assert!(
                ts_res.is_ok(),
                "timestamp() should succeed on native and WASI targets: {}",
                ts_res.to_json()
            );
            let ts_json: serde_json::Value = serde_json::from_str(&ts_res.to_json()).unwrap();
            let ts_val: f64 = ts_json["ok"]
                .as_str()
                .expect("timestamp ok string")
                .parse()
                .expect("timestamp float");
            assert!(
                ts_val > 0.0,
                "expected positive unix timestamp, got {ts_val}"
            );

            assert!(
                hr_res.is_ok(),
                "hrtime() should succeed on native and WASI targets: {}",
                hr_res.to_json()
            );
            let hr_json: serde_json::Value = serde_json::from_str(&hr_res.to_json()).unwrap();
            let hr_val: i64 = hr_json["ok"]
                .as_str()
                .expect("hrtime ok string")
                .parse()
                .expect("hrtime int");
            assert!(hr_val >= 0, "expected non-negative hrtime, got {hr_val}");
        }

        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            assert!(ts_res.is_err());
            assert!(ts_res.to_json().contains("host clock"));
            assert!(hr_res.is_err());
            assert!(hr_res.to_json().contains("host clock"));
        }
    }

    #[test]
    fn test_run_formats_named_enum_variants_without_double_wrapping() {
        let single_field = r#"enum Shape
  Circle(radius: Float)
  Point
end

cell main() -> Shape
  return Circle(radius: 5.0)
end
"#;
        let res_single = run(single_field, None);
        assert!(
            res_single.is_ok(),
            "single-field named enum failed: {}",
            res_single.to_json()
        );
        let j_single: serde_json::Value = serde_json::from_str(&res_single.to_json()).unwrap();
        assert_eq!(j_single["value"], "Circle(radius: 5.0)");
        assert_eq!(j_single["ok"], "Circle(radius: 5.0)");
        assert_ne!(j_single["value"], "Circle(Circle(radius: 5.0))");

        let single_snippet = r#"enum Shape
  Circle(radius: Float)
  Point
end

cell example() -> Shape
  return Circle(radius: 5.0)
end
"#;
        let res_snippet = run_snippet(single_snippet, None);
        assert!(
            res_snippet.is_ok(),
            "run_snippet named enum failed: {}",
            res_snippet.to_json()
        );
        let j_snippet: serde_json::Value = serde_json::from_str(&res_snippet.to_json()).unwrap();
        assert_eq!(j_snippet["value"], "Circle(radius: 5.0)");
        assert_eq!(j_snippet["ok"], "Circle(radius: 5.0)");
        assert_eq!(j_snippet["entry"], "example");

        let multi_field = r#"enum Event
  Msg(code: Int, text: String)
end

cell main() -> Event
  return Msg(code: 200, text: "hi")
end
"#;
        let res_multi = run(multi_field, None);
        assert!(
            res_multi.is_ok(),
            "multi-field named enum failed: {}",
            res_multi.to_json()
        );
        let j_multi: serde_json::Value = serde_json::from_str(&res_multi.to_json()).unwrap();
        assert_eq!(j_multi["value"], "Msg(code: 200, text: \"hi\")");
        assert_eq!(j_multi["ok"], "Msg(code: 200, text: \"hi\")");

        let recursive = r#"enum Node
  Cons(value: Int, next: Node)
  Nil
end

cell main() -> Node
  return Cons(value: 1, next: Cons(value: 2, next: Nil))
end
"#;
        let res_rec = run(recursive, None);
        assert!(
            res_rec.is_ok(),
            "recursive named enum failed: {}",
            res_rec.to_json()
        );
        let j_rec: serde_json::Value = serde_json::from_str(&res_rec.to_json()).unwrap();
        assert_eq!(
            j_rec["value"],
            "Cons(next: Cons(next: Nil, value: 2), value: 1)"
        );
        assert_eq!(
            j_rec["ok"],
            "Cons(next: Cons(next: Nil, value: 2), value: 1)"
        );

        let list_container = r#"enum Shape
  Circle(radius: Float)
  Point
end

cell main() -> list[Shape]
  return [Circle(radius: 5.0), Point]
end
"#;
        let res_list = run(list_container, None);
        assert!(
            res_list.is_ok(),
            "list container named enum failed: {}",
            res_list.to_json()
        );
        let j_list: serde_json::Value = serde_json::from_str(&res_list.to_json()).unwrap();
        assert_eq!(j_list["value"], "[Circle(radius: 5.0), Point]");
        assert_eq!(j_list["ok"], "[Circle(radius: 5.0), Point]");

        let tuple_container = r#"enum Shape
  Circle(radius: Float)
  Point
end

cell main() -> tuple[Shape, Shape]
  return (Circle(radius: 5.0), Point)
end
"#;
        let res_tuple = run(tuple_container, None);
        assert!(
            res_tuple.is_ok(),
            "tuple container named enum failed: {}",
            res_tuple.to_json()
        );
        let j_tuple: serde_json::Value = serde_json::from_str(&res_tuple.to_json()).unwrap();
        assert_eq!(j_tuple["value"], "(Circle(radius: 5.0), Point)");
        assert_eq!(j_tuple["ok"], "(Circle(radius: 5.0), Point)");
    }

    #[test]
    fn test_run_preserves_positional_record_enum_and_neighboring_controls() {
        let positional_record = r#"record Pt
  x: Int
  y: Int
end

enum Holder
  Wrap(Pt)
end

cell main() -> Holder
  return Wrap(Pt(x: 1, y: 2))
end
"#;
        let res_wrap = run(positional_record, None);
        assert!(
            res_wrap.is_ok(),
            "positional record enum failed: {}",
            res_wrap.to_json()
        );
        let j_wrap: serde_json::Value = serde_json::from_str(&res_wrap.to_json()).unwrap();
        assert_eq!(j_wrap["value"], "Wrap(Pt(x: 1, y: 2))");
        assert_eq!(j_wrap["ok"], "Wrap(Pt(x: 1, y: 2))");

        let bare_record = r#"record Pt
  x: Int
  y: Int
end

cell main() -> Pt
  return Pt(x: 1, y: 2)
end
"#;
        let res_rec = run(bare_record, None);
        assert!(
            res_rec.is_ok(),
            "bare record return failed: {}",
            res_rec.to_json()
        );
        let j_rec: serde_json::Value = serde_json::from_str(&res_rec.to_json()).unwrap();
        assert_eq!(j_rec["value"], "Pt(x: 1, y: 2)");
        assert_eq!(j_rec["ok"], "Pt(x: 1, y: 2)");

        let unit_variant = r#"enum Shape
  Circle(radius: Float)
  Point
end

cell main() -> Shape
  return Point
end
"#;
        let res_unit = run(unit_variant, None);
        assert!(
            res_unit.is_ok(),
            "unit enum variant failed: {}",
            res_unit.to_json()
        );
        let j_unit: serde_json::Value = serde_json::from_str(&res_unit.to_json()).unwrap();
        assert_eq!(j_unit["value"], "Point");
        assert_eq!(j_unit["ok"], "Point");

        let scalar_variant = r#"enum Switch
  On(Int)
  Off
end

cell main() -> Switch
  return On(7)
end
"#;
        let res_scalar = run(scalar_variant, None);
        assert!(
            res_scalar.is_ok(),
            "scalar positional enum variant failed: {}",
            res_scalar.to_json()
        );
        let j_scalar: serde_json::Value = serde_json::from_str(&res_scalar.to_json()).unwrap();
        assert_eq!(j_scalar["value"], "On(7)");
        assert_eq!(j_scalar["ok"], "On(7)");

        let union_narrowing = r#"cell main() -> String
  let x: Int | String = "hi"
  match x
    n: Int -> return to_string(n)
    s: String -> return s
  end
end
"#;
        let res_union = run(union_narrowing, None);
        assert!(
            res_union.is_ok(),
            "untagged union narrowing failed: {}",
            res_union.to_json()
        );
        let j_union: serde_json::Value = serde_json::from_str(&res_union.to_json()).unwrap();
        assert_eq!(j_union["value"], "hi");
        assert_eq!(j_union["ok"], "hi");
    }

    #[test]
    fn test_format_value_resolved_unresolved_union_tag_does_not_elide_unknown_record() {
        let strings = StringTable::new();
        assert_eq!(strings.resolve(9999), None);

        let mut fields = std::collections::BTreeMap::new();
        fields.insert("x".to_string(), Value::Int(1));
        let rec = Value::Record(std::sync::Arc::new(
            lumen_runtime::vm::values::RecordValue {
                type_name: "<unknown>".to_string(),
                fields,
            },
        ));
        let u = Value::Union(lumen_runtime::vm::values::UnionValue {
            tag: 9999,
            payload: std::sync::Arc::new(rec),
        });
        assert_eq!(
            format_value_resolved(&u, &strings, false),
            "<unknown>(<unknown>(x: 1))"
        );
    }

    #[test]
    fn test_run_snippet_playground_records_presets() {
        // Surface A: Playground sidebar `Records` preset (`main` tail-calls `distance`
        // which requires more registers than `main`).
        let sidebar_records = r#"```lumen
record Point
  x: Float
  y: Float
end

cell distance(p1: Point, p2: Point) -> Float
  let dx = p2.x - p1.x
  let dy = p2.y - p1.y
  return (dx * dx + dy * dy) ** 0.5
end

cell main() -> Float
  let a = Point(x: 0.0, y: 0.0)
  let b = Point(x: 3.0, y: 4.0)
  return distance(a, b)
end
```"#;
        let check_a = check(sidebar_records);
        assert!(
            check_a.is_ok(),
            "sidebar records check failed: {}",
            check_a.to_json()
        );
        let run_a = run_snippet(sidebar_records, Some("main".to_string()));
        assert!(
            run_a.is_ok(),
            "sidebar records run_snippet failed: {}",
            run_a.to_json()
        );
        let j_a: serde_json::Value = serde_json::from_str(&run_a.to_json()).unwrap();
        assert_eq!(j_a["ok"], "5.0");
        assert_eq!(j_a["value"], "5.0");
        assert_eq!(j_a["entry"], "main");

        // Surface B: Docs `Records with Constraints` preset (`docs/playground.md`).
        let docs_records = r#"```lumen
record Product
  name: String where length(name) > 0
  price: Float where price >= 0.0
end

cell total(products: list[Product]) -> Float
  let mut sum = 0.0
  for p in products
    sum += p.price
  end
  return sum
end

cell main() -> Float
  let items = [
    Product(name: "Apple", price: 1.50),
    Product(name: "Banana", price: 0.75)
  ]
  return total(items)
end
```"#;
        let check_b = check(docs_records);
        assert!(
            check_b.is_ok(),
            "docs records check failed: {}",
            check_b.to_json()
        );
        let run_b = run_snippet(docs_records, Some("main".to_string()));
        assert!(
            run_b.is_ok(),
            "docs records run_snippet failed: {}",
            run_b.to_json()
        );
        let j_b: serde_json::Value = serde_json::from_str(&run_b.to_json()).unwrap();
        assert_eq!(j_b["ok"], "2.25");
        assert_eq!(j_b["value"], "2.25");
        assert_eq!(j_b["entry"], "main");
    }
}
