//! Find references and workspace symbols.
//!
//! AST spans point at the start of a construct rather than at the name, so
//! positions come from the lexer: every identifier token in a document is
//! indexed, and an AST walk in source order pairs local bindings and their uses
//! with those tokens, following the compiler's block scoping.
//!
//! Names that are not local bindings (cells, types, constants, ...) match across
//! the defining file and the files that import from it. Fields, variants and
//! methods are matched by name and syntactic position (`.name`, `name:`), not by
//! the receiver's type.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use lsp_types::{Location, Position, Range, SymbolInformation, SymbolKind, Uri};
use lumen_compiler::compiler::ast::*;
use lumen_compiler::compiler::lexer::Lexer;
use lumen_compiler::compiler::parser::Parser;
use lumen_compiler::compiler::tokens::{Span, TokenKind};
use lumen_compiler::markdown::extract::extract_blocks;

use crate::position::{byte_to_utf16_col, utf16_col_to_byte};

/// Upper bound on files read from the workspace folders for one request.
const MAX_WORKSPACE_FILES: usize = 2000;
const SOURCE_SUFFIXES: [&str; 3] = [".lm.md", ".lm", ".lumen"];

struct Name {
    text: String,
    /// Byte offset in `Doc::code`.
    offset: usize,
    /// Local binding this token declares or uses.
    local: Option<usize>,
    declaration: bool,
}

struct Symbol {
    token: usize,
    kind: SymbolKind,
    container: Option<String>,
    member: bool,
}

/// An indexed source file.
struct Doc {
    uri: Uri,
    /// Lumen code with line numbers matching the document.
    code: String,
    line_starts: Vec<usize>,
    /// Document column (bytes) minus code column, per line.
    indents: Vec<usize>,
    lines: Vec<String>,
    names: Vec<Name>,
    symbols: Vec<Symbol>,
    imports: Vec<ImportDecl>,
}

impl Doc {
    fn new(uri: Uri, text: &str) -> Option<Doc> {
        let path = uri.path().as_str();
        let (code, directives) = if path.ends_with(".md") || path.ends_with(".lumen") {
            markdown_code(text)
        } else {
            (text.to_string(), Vec::new())
        };

        let tokens = Lexer::new(&code, 1, 0).tokenize().ok()?;
        let mut names = Vec::new();
        for token in &tokens {
            collect_names(
                &code,
                &token.kind,
                token.span.start,
                token.span.end,
                &mut names,
            );
        }
        names.sort_by_key(|n: &Name| n.offset);
        names.dedup_by_key(|n| n.offset);

        let (program, _errors) = Parser::new(tokens).parse_program_with_recovery(directives);

        let mut line_starts = vec![0];
        line_starts.extend(code.match_indices('\n').map(|(i, _)| i + 1));
        let lines: Vec<String> = text
            .split('\n')
            .map(|l| l.trim_end_matches('\r').to_string())
            .collect();
        let indents = code
            .split('\n')
            .enumerate()
            .map(|(i, code_line)| {
                lines
                    .get(i)
                    .and_then(|l| l.find(code_line.trim_end_matches('\r')))
                    .unwrap_or(0)
            })
            .collect();

        let mut doc = Doc {
            uri,
            code,
            line_starts,
            indents,
            lines,
            names,
            symbols: Vec::new(),
            imports: Vec::new(),
        };
        let variants = variant_names(&program);
        let mut walker = Walker {
            doc: &mut doc,
            variants,
            cursor: 0,
            scopes: Vec::new(),
            bindings: 0,
        };
        walker.program(&program);
        Some(doc)
    }

    fn line_of(&self, offset: usize) -> usize {
        self.line_starts.partition_point(|&s| s <= offset) - 1
    }

    fn range(&self, token: usize) -> Range {
        let name = &self.names[token];
        let line = self.line_of(name.offset);
        let start = name.offset - self.line_starts[line] + self.indents.get(line).unwrap_or(&0);
        let text = self.lines.get(line).map(String::as_str).unwrap_or("");
        Range {
            start: Position::new(line as u32, byte_to_utf16_col(text, start)),
            end: Position::new(
                line as u32,
                byte_to_utf16_col(text, start + name.text.len()),
            ),
        }
    }

    /// The identifier under (or immediately before) the cursor.
    fn token_at(&self, position: Position) -> Option<usize> {
        let text = self.lines.get(position.line as usize)?;
        let column = byte_to_utf16_col(text, utf16_col_to_byte(text, position.character));
        let on_line = |i: &usize| {
            let range = self.range(*i);
            range.start.line == position.line
                && range.start.character <= column
                && column <= range.end.character
        };
        // Prefer the token that starts at the cursor over one that ends there.
        (0..self.names.len()).filter(on_line).last()
    }

    fn prev_char(&self, token: usize) -> (Option<char>, Option<char>) {
        let mut before = self.code[..self.names[token].offset]
            .trim_end()
            .chars()
            .rev();
        (before.next(), before.next())
    }

    /// Preceded by `.`, as in `point.x` or `Color.Red`.
    fn is_member_access(&self, token: usize) -> bool {
        let (last, before) = self.prev_char(token);
        last == Some('.') && before != Some('.')
    }

    /// Followed by `:`, as in a field declaration or a named argument.
    fn is_label(&self, token: usize) -> bool {
        let name = &self.names[token];
        let after = self.code[name.offset + name.text.len()..].trim_start_matches([' ', '\t']);
        after.starts_with(':') && !after.starts_with("::")
    }

    fn declares(&self, name: &str, member: bool) -> bool {
        self.symbols
            .iter()
            .any(|s| s.member == member && self.names[s.token].text == name)
    }

    /// Non-local tokens spelling `name`, in member or plain position.
    fn matching(&self, name: &str, member: bool) -> Vec<usize> {
        let member_declarations: HashSet<usize> = self
            .symbols
            .iter()
            .filter(|s| s.member)
            .map(|s| s.token)
            .collect();
        let variant = self
            .symbols
            .iter()
            .any(|s| s.kind == SymbolKind::ENUM_MEMBER && self.names[s.token].text == name);
        (0..self.names.len())
            .filter(|&i| {
                let n = &self.names[i];
                if n.text != name || n.local.is_some() {
                    return false;
                }
                let as_member = self.is_member_access(i)
                    || self.is_label(i)
                    || member_declarations.contains(&i);
                if member {
                    // Variants are also written bare: `Red`, `Some(x)`.
                    as_member || variant
                } else {
                    !as_member
                }
            })
            .collect()
    }
}

/// Code blocks padded so that line numbers match the Markdown document.
fn markdown_code(text: &str) -> (String, Vec<Directive>) {
    let extracted = extract_blocks(text);
    let mut code = String::new();
    let mut line = 1;
    for block in &extracted.code_blocks {
        while line < block.code_start_line {
            code.push('\n');
            line += 1;
        }
        code.push_str(&block.code);
        line += block.code.matches('\n').count();
    }
    let directives = extracted
        .directives
        .iter()
        .map(|d| Directive {
            name: d.name.clone(),
            value: d.value.clone(),
            span: d.span,
        })
        .collect();
    (code, directives)
}

/// Record the identifier at `start`, descending into string interpolations.
fn collect_names(code: &str, kind: &TokenKind, start: usize, end: usize, out: &mut Vec<Name>) {
    match kind {
        TokenKind::StringInterpLit(_) => interpolation_names(code, start, end, out),
        TokenKind::StringLit(_)
        | TokenKind::RawStringLit(_)
        | TokenKind::BytesLit(_)
        | TokenKind::MarkdownBlock(_)
        | TokenKind::Newline
        | TokenKind::Indent
        | TokenKind::Dedent
        | TokenKind::Eof => {}
        _ => {
            let Some(rest) = code.get(start..) else {
                return;
            };
            if !rest.starts_with(|c: char| c.is_alphabetic() || c == '_') {
                return;
            }
            let len = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            out.push(Name {
                text: rest[..len].to_string(),
                offset: start,
                local: None,
                declaration: false,
            });
        }
    }
}

/// Lex each `{...}` of the string literal at `start..end` in place.
fn interpolation_names(code: &str, start: usize, end: usize, out: &mut Vec<Name>) {
    let Some(literal) = code.get(start..end) else {
        return;
    };
    let mut depth = 0usize;
    let mut open = 0;
    let mut escaped = false;
    for (i, c) in literal.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if depth == 0 => escaped = true,
            '{' => {
                if depth == 0 {
                    open = i + 1;
                }
                depth += 1;
            }
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    let base = start + open;
                    let Ok(tokens) = Lexer::new(&literal[open..i], 1, 0).tokenize() else {
                        continue;
                    };
                    for t in tokens {
                        collect_names(code, &t.kind, base + t.span.start, base + t.span.end, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn variant_names(program: &Program) -> HashSet<String> {
    program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Enum(e) => Some(&e.variants),
            _ => None,
        })
        .flatten()
        .map(|v| v.name.clone())
        .collect()
}

type Scope = HashMap<String, usize>;

/// Walks the AST in source order, consuming identifier tokens as it goes.
struct Walker<'a> {
    doc: &'a mut Doc,
    variants: HashSet<String>,
    cursor: usize,
    scopes: Vec<Scope>,
    bindings: usize,
}

impl Walker<'_> {
    /// Skip to the line a construct starts on. Never moves backwards.
    fn anchor(&mut self, span: Span) {
        let Some(&start) = span
            .line
            .checked_sub(1)
            .and_then(|l| self.doc.line_starts.get(l))
        else {
            return;
        };
        while self
            .doc
            .names
            .get(self.cursor)
            .is_some_and(|n| n.offset < start)
        {
            self.cursor += 1;
        }
    }

    /// Consume the next token spelling `name` that is not a member access.
    fn claim(&mut self, name: &str) -> Option<usize> {
        let found = (self.cursor..self.doc.names.len())
            .find(|&i| self.doc.names[i].text == name && !self.doc.is_member_access(i))?;
        self.cursor = found + 1;
        Some(found)
    }

    fn lookup(&self, name: &str) -> Option<usize> {
        self.scopes.iter().rev().find_map(|s| s.get(name).copied())
    }

    fn reference(&mut self, name: &str) {
        let binding = self.lookup(name);
        if let Some(token) = self.claim(name) {
            self.doc.names[token].local = binding;
        }
    }

    fn bind_at(&mut self, token: usize, name: &str) {
        // Alternatives of an or-pattern bind the same variable.
        let existing = self.scopes.last().and_then(|s| s.get(name).copied());
        let id = existing.unwrap_or_else(|| {
            self.bindings += 1;
            self.bindings
        });
        self.doc.names[token].local = Some(id);
        self.doc.names[token].declaration = existing.is_none();
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), id);
        }
    }

    fn declare(&mut self, name: &str) {
        if let Some(token) = self.claim(name) {
            self.bind_at(token, name);
        }
    }

    fn symbol(&mut self, name: &str, kind: SymbolKind, container: Option<&str>, member: bool) {
        let Some(token) = self.claim(name) else {
            return;
        };
        self.doc.names[token].declaration = true;
        self.doc.symbols.push(Symbol {
            token,
            kind,
            container: container.map(str::to_string),
            member,
        });
    }

    fn scoped(&mut self, f: impl FnOnce(&mut Self)) -> Scope {
        self.scopes.push(Scope::new());
        f(self);
        self.scopes.pop().unwrap_or_default()
    }

    fn extend_scope(&mut self, bindings: Scope) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.extend(bindings);
        }
    }

    fn program(&mut self, program: &Program) {
        for item in &program.items {
            self.anchor(item.span());
            self.item(item);
        }
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Cell(c) => {
                self.symbol(&c.name, SymbolKind::FUNCTION, None, false);
                self.cell_body(c);
            }
            Item::Record(r) => self.record(r),
            Item::Enum(e) => self.enum_def(e),
            Item::Agent(a) => {
                self.symbol(&a.name, SymbolKind::CLASS, None, false);
                self.methods(&a.cells, &a.name);
            }
            Item::Process(p) => {
                self.symbol(&p.name, SymbolKind::CLASS, None, false);
                for value in p.configs.values() {
                    self.expr(value);
                }
                let mut children: Vec<(usize, Result<&CellDef, &MachineStateDecl>)> = p
                    .cells
                    .iter()
                    .map(|c| (c.span.line, Ok(c)))
                    .chain(p.machine_states.iter().map(|s| (s.span.line, Err(s))))
                    .collect();
                children.sort_by_key(|c| c.0);
                for (_, child) in children {
                    match child {
                        Ok(cell) => self.method(cell, &p.name),
                        Err(state) => self.machine_state(state, &p.name),
                    }
                }
            }
            Item::Effect(e) => {
                self.symbol(&e.name, SymbolKind::INTERFACE, None, false);
                self.methods(&e.operations, &e.name);
            }
            Item::Handler(h) => {
                self.symbol(&h.name, SymbolKind::CLASS, None, false);
                self.methods(&h.handles, &h.name);
            }
            Item::Trait(t) => {
                self.symbol(&t.name, SymbolKind::INTERFACE, None, false);
                self.methods(&t.methods, &t.name);
            }
            Item::Impl(i) => self.methods(&i.cells, &i.target_type),
            Item::TypeAlias(t) => self.symbol(&t.name, SymbolKind::INTERFACE, None, false),
            Item::ConstDecl(c) => {
                self.symbol(&c.name, SymbolKind::CONSTANT, None, false);
                self.expr(&c.value);
            }
            Item::MacroDecl(m) => {
                self.symbol(&m.name, SymbolKind::FUNCTION, None, false);
                self.scoped(|w| {
                    for param in &m.params {
                        w.declare(param);
                    }
                    w.block(&m.body);
                });
            }
            Item::Import(i) => self.doc.imports.push(i.clone()),
            Item::EffectBind(_) | Item::Addon(_) | Item::UseTool(_) | Item::Grant(_) => {}
        }
    }

    fn record(&mut self, record: &RecordDef) {
        self.symbol(&record.name, SymbolKind::STRUCT, None, false);
        for field in &record.fields {
            self.anchor(field.span);
            self.symbol(&field.name, SymbolKind::FIELD, Some(&record.name), true);
            for expr in field.default_value.iter().chain(&field.constraint) {
                self.expr(expr);
            }
        }
    }

    fn enum_def(&mut self, e: &EnumDef) {
        self.symbol(&e.name, SymbolKind::ENUM, None, false);
        for variant in &e.variants {
            self.anchor(variant.span);
            self.symbol(&variant.name, SymbolKind::ENUM_MEMBER, Some(&e.name), true);
        }
        self.methods(&e.methods, &e.name);
    }

    fn methods(&mut self, cells: &[CellDef], container: &str) {
        for cell in cells {
            self.method(cell, container);
        }
    }

    fn method(&mut self, cell: &CellDef, container: &str) {
        self.anchor(cell.span);
        self.symbol(&cell.name, SymbolKind::METHOD, Some(container), true);
        self.cell_body(cell);
    }

    fn machine_state(&mut self, state: &MachineStateDecl, container: &str) {
        self.anchor(state.span);
        self.symbol(&state.name, SymbolKind::ENUM_MEMBER, Some(container), true);
        self.scoped(|w| {
            w.params(&state.params);
            if let Some(guard) = &state.guard {
                w.expr(guard);
            }
            for arg in &state.transition_args {
                w.expr(arg);
            }
        });
    }

    fn params(&mut self, params: &[Param]) {
        for param in params {
            self.declare(&param.name);
            if let Some(default) = &param.default_value {
                self.expr(default);
            }
        }
    }

    fn cell_body(&mut self, cell: &CellDef) {
        self.scoped(|w| {
            w.params(&cell.params);
            for clause in &cell.where_clauses {
                w.expr(clause);
            }
            w.block(&cell.body);
        });
    }

    fn block(&mut self, stmts: &[Stmt]) {
        self.scoped(|w| {
            for stmt in stmts {
                w.stmt(stmt);
            }
        });
    }

    fn stmt(&mut self, stmt: &Stmt) {
        self.anchor(stmt.span());
        match stmt {
            Stmt::Let(s) => {
                // The new names are not visible inside their own initializer.
                let bound = self.scoped(|w| match &s.pattern {
                    Some(pattern) => w.pattern(pattern),
                    None => w.declare(&s.name),
                });
                self.expr(&s.value);
                self.extend_scope(bound);
            }
            Stmt::If(s) => {
                self.expr(&s.condition);
                self.block(&s.then_body);
                if let Some(body) = &s.else_body {
                    self.block(body);
                }
            }
            Stmt::For(s) => {
                let bound = self.scoped(|w| match &s.pattern {
                    Some(pattern) => w.pattern(pattern),
                    None => w.declare(&s.var),
                });
                self.expr(&s.iter);
                self.scoped(|w| {
                    w.extend_scope(bound);
                    if let Some(filter) = &s.filter {
                        w.expr(filter);
                    }
                    w.block(&s.body);
                });
            }
            Stmt::Match(s) => {
                self.expr(&s.subject);
                self.arms(&s.arms);
            }
            Stmt::Return(s) => self.expr(&s.value),
            Stmt::Halt(s) => self.expr(&s.message),
            Stmt::Assign(s) => {
                self.target(&s.target);
                self.expr(&s.value);
            }
            Stmt::CompoundAssign(s) => {
                self.target(&s.target);
                self.expr(&s.value);
            }
            Stmt::Expr(s) => self.expr(&s.expr),
            Stmt::While(s) => {
                self.expr(&s.condition);
                self.block(&s.body);
            }
            Stmt::Loop(s) => self.block(&s.body),
            Stmt::Break(s) => {
                if let Some(value) = &s.value {
                    self.expr(value);
                }
            }
            Stmt::Continue(_) => {}
            Stmt::Emit(s) => self.expr(&s.value),
            Stmt::Defer(s) => self.block(&s.body),
            Stmt::Yield(s) => self.expr(&s.value),
            Stmt::LocalRecord(r) => self.record(r),
            Stmt::LocalEnum(e) => self.enum_def(e),
            Stmt::LocalCell(c) => {
                self.declare(&c.name);
                self.cell_body(c);
            }
        }
    }

    fn target(&mut self, target: &AssignTarget) {
        match target {
            AssignTarget::Variable(name) => self.reference(name),
            AssignTarget::Index(base, index) => {
                self.expr(base);
                self.expr(index);
            }
            AssignTarget::Field(base, _) => self.expr(base),
        }
    }

    fn arms(&mut self, arms: &[MatchArm]) {
        for arm in arms {
            self.anchor(arm.span);
            self.scoped(|w| {
                w.pattern(&arm.pattern);
                w.block(&arm.body);
            });
        }
    }

    fn pattern(&mut self, pattern: &Pattern) {
        match pattern {
            Pattern::Literal(expr) => self.expr(expr),
            Pattern::Variant(name, inner, _) => {
                self.claim(name);
                if let Some(inner) = inner {
                    self.pattern(inner);
                }
            }
            Pattern::Wildcard(_) => {}
            Pattern::Ident(name, _) => {
                if self.variants.contains(name) {
                    self.claim(name);
                } else {
                    self.declare(name);
                }
            }
            Pattern::Guard {
                inner, condition, ..
            } => {
                self.pattern(inner);
                self.expr(condition);
            }
            Pattern::Or { patterns, .. } => {
                for p in patterns {
                    self.pattern(p);
                }
            }
            Pattern::ListDestructure { elements, rest, .. } => {
                for p in elements {
                    self.pattern(p);
                }
                if let Some(rest) = rest {
                    self.declare(rest);
                }
            }
            Pattern::TupleDestructure { elements, .. } => {
                for p in elements {
                    self.pattern(p);
                }
            }
            Pattern::RecordDestructure {
                type_name, fields, ..
            } => {
                self.claim(type_name);
                for (field, sub) in fields {
                    match sub {
                        Some(sub) => {
                            self.claim(field);
                            self.pattern(sub);
                        }
                        // Shorthand `field:` binds a variable of the same name.
                        None => self.declare(field),
                    }
                }
            }
            Pattern::TypeCheck { name, .. } => self.declare(name),
            Pattern::Range { start, end, .. } => {
                self.expr(start);
                self.expr(end);
            }
        }
    }

    /// A `label: value` pair, including the shorthand `label:`.
    fn labelled(&mut self, label: &str, value: &Expr) {
        let token = self.claim(label);
        let shorthand = token.filter(|&t| {
            let n = &self.doc.names[t];
            let after = self.doc.code[n.offset + n.text.len()..].trim_start();
            after
                .strip_prefix(':')
                .is_some_and(|rest| rest.trim_start().starts_with([',', ')']))
        });
        match shorthand {
            Some(token) => self.doc.names[token].local = self.lookup(label),
            None => self.expr(value),
        }
    }

    /// Find the `var` of a `for var in` clause at or after the cursor.
    fn for_variable(&self, var: &str) -> Option<usize> {
        (self.cursor.max(1)..self.doc.names.len())
            .find(|&i| self.doc.names[i].text == var && self.doc.names[i - 1].text == "for")
    }

    fn exprs<'e>(&mut self, exprs: impl IntoIterator<Item = &'e Expr>) {
        for expr in exprs {
            self.expr(expr);
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Ident(name, _) => self.reference(name),
            Expr::IntLit(..)
            | Expr::BigIntLit(..)
            | Expr::FloatLit(..)
            | Expr::StringLit(..)
            | Expr::BoolLit(..)
            | Expr::NullLit(_)
            | Expr::RawStringLit(..)
            | Expr::BytesLit(..) => {}
            Expr::StringInterp(segments, _) => {
                for segment in segments {
                    match segment {
                        StringSegment::Interpolation(e)
                        | StringSegment::FormattedInterpolation(e, _) => self.expr(e),
                        StringSegment::Literal(_) => {}
                    }
                }
            }
            Expr::ListLit(items, _) | Expr::TupleLit(items, _) | Expr::SetLit(items, _) => {
                self.exprs(items)
            }
            Expr::MapLit(entries, _) => {
                for (k, v) in entries {
                    self.expr(k);
                    self.expr(v);
                }
            }
            Expr::RecordLit(type_name, fields, _) => {
                self.claim(type_name);
                for (label, value) in fields {
                    self.labelled(label, value);
                }
            }
            Expr::Call(callee, args, _) | Expr::ToolCall(callee, args, _) => {
                self.expr(callee);
                for arg in args {
                    match arg {
                        CallArg::Positional(e) | CallArg::Role(_, e, _) => self.expr(e),
                        CallArg::Named(label, e, _) => self.labelled(label, e),
                    }
                }
            }
            Expr::BinOp(a, _, b, _)
            | Expr::IndexAccess(a, b, _)
            | Expr::NullCoalesce(a, b, _)
            | Expr::NullSafeIndex(a, b, _) => {
                self.expr(a);
                self.expr(b);
            }
            Expr::UnaryOp(_, e, _)
            | Expr::DotAccess(e, _, _)
            | Expr::RoleBlock(_, e, _)
            | Expr::ExpectSchema(e, _, _)
            | Expr::TryExpr(e, _)
            | Expr::NullSafeAccess(e, _, _)
            | Expr::NullAssert(e, _)
            | Expr::SpreadExpr(e, _)
            | Expr::AwaitExpr(e, _)
            | Expr::ComptimeExpr(e, _)
            | Expr::ResumeExpr(e, _)
            | Expr::IsType { expr: e, .. }
            | Expr::TypeCast { expr: e, .. } => self.expr(e),
            Expr::Lambda { params, body, .. } => {
                self.scoped(|w| {
                    w.params(params);
                    match body {
                        LambdaBody::Expr(e) => w.expr(e),
                        LambdaBody::Block(stmts) => w.block(stmts),
                    }
                });
            }
            Expr::RangeExpr {
                start, end, step, ..
            } => self.exprs([start, end, step].into_iter().filter_map(|e| e.as_deref())),
            Expr::TryElse {
                expr,
                error_binding,
                handler,
                ..
            } => {
                self.expr(expr);
                self.scoped(|w| {
                    w.declare(error_binding);
                    w.expr(handler);
                });
            }
            Expr::IfExpr {
                cond,
                then_val,
                else_val,
                ..
            } => self.exprs([&**cond, &**then_val, &**else_val]),
            Expr::Comprehension {
                body,
                var,
                iter,
                extra_clauses,
                condition,
                ..
            } => {
                // The body is written before the clause that binds its variable.
                let body_start = self.cursor;
                let Some(first) = self.for_variable(var) else {
                    return;
                };
                // The first iterable cannot see the variables bound here.
                self.cursor = first + 1;
                self.expr(iter);
                let mut resume = self.cursor;
                self.scoped(|w| {
                    w.bind_at(first, var);
                    for clause in extra_clauses {
                        let Some(token) = w.for_variable(&clause.var) else {
                            break;
                        };
                        w.cursor = token + 1;
                        w.expr(&clause.iter);
                        resume = w.cursor;
                        w.bind_at(token, &clause.var);
                        w.cursor = resume;
                    }
                    w.cursor = body_start;
                    w.expr(body);
                    w.cursor = resume;
                    if let Some(condition) = condition {
                        w.expr(condition);
                    }
                });
            }
            Expr::MatchExpr { subject, arms, .. } => {
                self.expr(subject);
                self.arms(arms);
            }
            Expr::BlockExpr(stmts, _) => self.block(stmts),
            Expr::Pipe { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            Expr::WhenExpr {
                arms, else_body, ..
            } => {
                for arm in arms {
                    self.expr(&arm.condition);
                    self.expr(&arm.body);
                }
                if let Some(e) = else_body {
                    self.expr(e);
                }
            }
            Expr::Perform { args, .. } => self.exprs(args),
            Expr::HandleExpr { body, handlers, .. } => {
                self.block(body);
                for handler in handlers {
                    self.anchor(handler.span);
                    self.claim(&handler.effect_name);
                    self.scoped(|w| {
                        w.params(&handler.params);
                        w.block(&handler.body);
                    });
                }
            }
        }
    }
}

/// The documents a request can see: open editors first, then workspace files.
pub struct Workspace<'a> {
    pub roots: &'a [PathBuf],
    pub open: Vec<(&'a Uri, &'a str)>,
}

impl Workspace<'_> {
    fn documents(&self) -> Vec<Doc> {
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let mut docs = Vec::new();
        for (uri, text) in &self.open {
            if let Some(path) = uri_to_path(uri) {
                seen.insert(path);
            }
            docs.extend(Doc::new((*uri).clone(), text));
        }
        let mut files = Vec::new();
        for root in self.roots {
            source_files(root, &mut files);
        }
        files.sort();
        for path in files {
            if !seen.insert(path.clone()) {
                continue;
            }
            let (Some(uri), Ok(text)) = (path_to_uri(&path), std::fs::read_to_string(&path)) else {
                continue;
            };
            docs.extend(Doc::new(uri, &text));
        }
        docs
    }

    pub fn references(
        &self,
        uri: &Uri,
        position: Position,
        include_declaration: bool,
    ) -> Vec<Location> {
        let Some((_, text)) = self.open.iter().find(|(u, _)| *u == uri) else {
            return Vec::new();
        };
        let Some(doc) = Doc::new(uri.clone(), text) else {
            return Vec::new();
        };
        let Some(token) = doc.token_at(position) else {
            return Vec::new();
        };
        let name = doc.names[token].text.clone();
        if crate::rename::is_keyword(&name) {
            return Vec::new();
        }

        let locations = |doc: &Doc, tokens: Vec<usize>| -> Vec<Location> {
            tokens
                .into_iter()
                .filter(|&t| include_declaration || !doc.names[t].declaration)
                .map(|t| Location {
                    uri: doc.uri.clone(),
                    range: doc.range(t),
                })
                .collect()
        };

        if let Some(binding) = doc.names[token].local {
            let tokens = (0..doc.names.len())
                .filter(|&i| doc.names[i].local == Some(binding))
                .collect();
            return locations(&doc, tokens);
        }

        let member = doc.is_member_access(token)
            || doc.is_label(token)
            || (doc.declares(&name, true) && !doc.declares(&name, false));

        let others: Vec<Doc> = self
            .documents()
            .into_iter()
            .filter(|d| d.uri != *uri)
            .collect();
        let all: Vec<&Doc> = std::iter::once(&doc).chain(&others).collect();

        // Files that define the symbol the cursor refers to.
        let definers: Vec<&Doc> = if doc.declares(&name, member) {
            vec![&doc]
        } else {
            others
                .iter()
                .filter(|d| d.declares(&name, member) && self.imports_from(&doc, d, &name, member))
                .collect()
        };

        let mut result = Vec::new();
        for d in all {
            let related = d.uri == *uri
                || definers.iter().any(|def| {
                    d.uri == def.uri
                        || (!d.declares(&name, member) && self.imports_from(d, def, &name, member))
                });
            if related {
                result.extend(locations(d, d.matching(&name, member)));
            }
        }
        result
    }

    /// Whether `importer` has an import of `module` that can expose `name`.
    fn imports_from(&self, importer: &Doc, module: &Doc, name: &str, member: bool) -> bool {
        let (Some(from), Some(target)) = (uri_to_path(&importer.uri), uri_to_path(&module.uri))
        else {
            return false;
        };
        importer.imports.iter().any(|import| {
            // Members travel with their type, so any import of the module counts.
            let named = member
                || match &import.names {
                    ImportList::Wildcard => true,
                    ImportList::Names(names) => names.iter().any(|n| n.name == name),
                };
            named && self.resolves_to(&from, &import.path, &target)
        })
    }

    fn resolves_to(&self, from: &Path, segments: &[String], target: &Path) -> bool {
        let relative: PathBuf = segments.iter().collect();
        let bases = from
            .parent()
            .map(Path::to_path_buf)
            .into_iter()
            .chain(self.roots.iter().flat_map(|r| [r.join("src"), r.clone()]));
        for base in bases {
            let module = base.join(&relative);
            for suffix in SOURCE_SUFFIXES {
                let mut file = module.clone().into_os_string();
                file.push(suffix);
                if target == Path::new(&file)
                    || ["mod", "main"]
                        .iter()
                        .any(|m| target == module.join(format!("{m}{suffix}")))
                {
                    return true;
                }
            }
        }
        false
    }

    /// Symbols whose name contains the query's characters in order, ignoring case.
    #[allow(deprecated)] // `SymbolInformation::deprecated` must still be initialized.
    pub fn symbols(&self, query: &str) -> Vec<SymbolInformation> {
        let query = query.to_lowercase();
        let mut result = Vec::new();
        for doc in self.documents() {
            for symbol in &doc.symbols {
                let name = &doc.names[symbol.token].text;
                let lower = name.to_lowercase();
                let mut chars = lower.chars();
                if !query.chars().all(|q| chars.any(|c| c == q)) {
                    continue;
                }
                result.push(SymbolInformation {
                    name: name.clone(),
                    kind: symbol.kind,
                    tags: None,
                    deprecated: None,
                    location: Location {
                        uri: doc.uri.clone(),
                        range: doc.range(symbol.token),
                    },
                    container_name: symbol.container.clone(),
                });
            }
        }
        result
    }
}

fn source_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_WORKSPACE_FILES {
            return;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        // Symlinks are neither, which also rules out directory cycles.
        if kind.is_dir() {
            if !name.starts_with('.') && name != "target" && name != "node_modules" {
                source_files(&entry.path(), out);
            }
        } else if kind.is_file() && SOURCE_SUFFIXES.iter().any(|s| name.ends_with(s)) {
            out.push(entry.path());
        }
    }
}

/// The local path of a `file:` URI.
pub fn uri_to_path(uri: &Uri) -> Option<PathBuf> {
    if !uri.scheme()?.as_str().eq_ignore_ascii_case("file") {
        return None;
    }
    let encoded = uri.path().as_str().as_bytes();
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut i = 0;
    while i < encoded.len() {
        let escape = (encoded[i] == b'%')
            .then(|| encoded.get(i + 1..i + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escape {
            Some(byte) => {
                bytes.push(byte);
                i += 3;
            }
            None => {
                bytes.push(encoded[i]);
                i += 1;
            }
        }
    }
    let mut path = String::from_utf8(bytes).ok()?;
    // `/C:/dir` is a Windows drive path.
    if cfg!(windows) && path.get(2..3) == Some(":") {
        path.remove(0);
    }
    Some(PathBuf::from(path))
}

fn path_to_uri(path: &Path) -> Option<Uri> {
    let path = path.to_str()?.replace('\\', "/");
    let mut uri = String::from("file://");
    if !path.starts_with('/') {
        uri.push('/');
    }
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~:".contains(&byte) {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(path: &str) -> Uri {
        path.parse().unwrap()
    }

    /// (line, column) of each reference to the `nth` occurrence of `needle`.
    fn refs(source: &str, needle: &str, nth: usize) -> Vec<(u32, u32)> {
        let uri = uri("file:///t.lm");
        let (offset, _) = source.match_indices(needle).nth(nth).expect("needle");
        let line = source[..offset].matches('\n').count() as u32;
        let start = source[..offset].rfind('\n').map_or(0, |i| i + 1);
        let column = source[start..offset].encode_utf16().count() as u32;
        let workspace = Workspace {
            roots: &[],
            open: vec![(&uri, source)],
        };
        workspace
            .references(&uri, Position::new(line, column), true)
            .into_iter()
            .map(|l| (l.range.start.line, l.range.start.character))
            .collect()
    }

    #[test]
    fn locals_stay_inside_their_cell_and_block() {
        let source = "cell a(x: Int) -> Int\n  let y = x\n  if y > 0\n    let x = y\n    return x\n  end\n  return x\nend\n\ncell b(x: Int) -> Int\n  return x\nend\n";
        assert_eq!(refs(source, "x", 0), [(0, 7), (1, 10), (6, 9)]);
        assert_eq!(refs(source, "x", 2), [(3, 8), (4, 11)]);
        assert_eq!(refs(source, "x", 5), [(9, 7), (10, 9)]);
    }

    #[test]
    fn shadowing_let_reads_the_previous_binding() {
        let source = "cell a() -> Int\n  let n = 1\n  let n = n + 1\n  return n\nend\n";
        assert_eq!(refs(source, "n =", 0), [(1, 6), (2, 10)]);
        assert_eq!(refs(source, "n =", 1), [(2, 6), (3, 9)]);
    }

    #[test]
    fn interpolations_lambdas_loops_and_comprehensions_are_covered() {
        let source = "cell a(v: Int) -> String\n  let f = fn(v: Int) => v + 1\n  let l = [v * 2 for v in [v]]\n  for v in l\n    print(\"{v}\")\n  end\n  return \"é {v}\"\nend\n";
        assert_eq!(refs(source, "v", 0), [(0, 7), (2, 27), (6, 13)]);
        assert_eq!(refs(source, "v: Int", 1), [(1, 13), (1, 24)]);
        assert_eq!(refs(source, "v * 2", 0), [(2, 11), (2, 21)]);
        assert_eq!(refs(source, "v in l", 0), [(3, 6), (4, 12)]);
    }

    #[test]
    fn globals_and_fields_are_told_apart() {
        let source = "record P\n  size: Int\nend\n\ncell size(p: P) -> Int\n  let q = P(size: p.size)\n  return size(q)\nend\n";
        // The cell: its declaration and the call, not the field.
        assert_eq!(refs(source, "size(p", 0), [(4, 5), (6, 9)]);
        // The field: declaration, label and access.
        assert_eq!(refs(source, "size", 0), [(1, 2), (5, 12), (5, 20)]);
        assert_eq!(refs(source, "P", 0), [(0, 7), (4, 13), (5, 10)]);
    }

    #[test]
    fn declaration_can_be_excluded_and_markdown_lines_match() {
        let source = "# Title\n\n```lumen\ncell one() -> Int\n  return 1\nend\n```\n\ntext one\n\n```lumen\ncell main() -> Int\n  return one()\nend\n```\n";
        let uri = uri("file:///t.lm.md");
        let workspace = Workspace {
            roots: &[],
            open: vec![(&uri, source)],
        };
        let lines: Vec<u32> = workspace
            .references(&uri, Position::new(12, 10), false)
            .iter()
            .map(|l| l.range.start.line)
            .collect();
        assert_eq!(lines, [12]);
    }

    #[test]
    fn keywords_and_blank_space_have_no_references() {
        let source = "cell a() -> Int\n  return 1\nend\n";
        assert_eq!(refs(source, "cell", 0), []);
        assert_eq!(refs(source, "  return", 0), []);
    }

    #[test]
    fn symbols_are_filtered_by_subsequence() {
        let uri = uri("file:///t.lm");
        let source = "enum Color\n  Red\nend\n\ncell paint_red() -> Int\n  return 1\nend\n";
        let workspace = Workspace {
            roots: &[],
            open: vec![(&uri, source)],
        };
        let names =
            |q: &str| -> Vec<String> { workspace.symbols(q).into_iter().map(|s| s.name).collect() };
        assert_eq!(names(""), ["Color", "Red", "paint_red"]);
        assert_eq!(names("pRd"), ["paint_red"]);
        let red = &workspace.symbols("Red")[0];
        assert_eq!(red.container_name.as_deref(), Some("Color"));
        assert_eq!(red.location.range.start, Position::new(1, 2));
    }

    #[test]
    fn file_uris_round_trip() {
        let path = Path::new("/tmp/a b/é.lm");
        assert_eq!(
            uri_to_path(&path_to_uri(path).unwrap()).as_deref(),
            Some(path)
        );
    }
}
