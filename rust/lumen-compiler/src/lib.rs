//! Lumen Compiler
//!
//! Transforms Lumen source files (`.lm`, `.lumen`, `.lm.md`, `.lumen.md`) into LIR modules.

#[cfg(feature = "jit")]
pub mod codegen;
pub mod compiler;
pub mod diagnostics;
pub mod lang_ref;
pub mod markdown;

use compiler::ast::{Directive, ImportDecl, ImportList, Item};
use compiler::debug_info::DebugInfo;
use compiler::lir::LirModule;
use compiler::resolve::SymbolTable;
use std::collections::{HashMap, HashSet};

use thiserror::Error;

// ── Compile options ─────────────────────────────────────────────────

/// Controls when ownership analysis violations are treated as hard errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OwnershipCheckMode {
    /// Ownership analysis is completely skipped (default: there is no warning channel
    /// yet, so analysing in `Warn` mode would only do work whose result is discarded).
    #[default]
    Off,
    /// Ownership violations are computed but not reported; use `Error` to enforce them.
    Warn,
    /// Ownership violations are treated as compile errors.
    Error,
}

/// Options controlling optional analysis passes in the compile pipeline.
///
/// All fields have sensible defaults: ownership analysis defaults to `Warn`
/// mode, and typestate / session type checking are opt-in (disabled by default
/// since they require explicit declarations).
#[derive(Debug, Clone)]
pub struct CompileOptions {
    /// Ownership analysis mode. Default: `Warn`.
    pub ownership_mode: OwnershipCheckMode,
    /// Typestate declarations to check against (opt-in per type).
    /// Map from type name → typestate declaration.
    pub typestate_declarations:
        std::collections::HashMap<String, compiler::typestate::TypestateDecl>,
    /// Session protocol declarations to check against (opt-in per protocol).
    /// Map from protocol name → session type.
    pub session_protocols: std::collections::HashMap<String, compiler::session::SessionType>,
    /// Session action sequences to verify (opt-in per protocol).
    /// Map from protocol name → sequence of (action, span) pairs.
    pub session_actions:
        std::collections::HashMap<String, Vec<(compiler::session::Action, compiler::tokens::Span)>>,
    /// Allow unstable features without errors. Default: `false`.
    pub allow_unstable: bool,
    /// Record source debug information and skip peephole passes. Only
    /// [`compile_with_debug_info`] returns the information. Default: `false`.
    pub debug_info: bool,
    /// Language edition for forward-compatibility. Default: `"2026"`.
    pub edition: String,
    /// Optional logical module name of the entry source (e.g., `"cycle_a"` or `"pkg.main"`).
    ///
    /// When provided, seeds the circular-import detection stack so cycles back to the entry
    /// module produce deterministic chains starting from the entry module. Default: `None`.
    pub entry_module: Option<String>,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            ownership_mode: OwnershipCheckMode::default(),
            typestate_declarations: std::collections::HashMap::new(),
            session_protocols: std::collections::HashMap::new(),
            session_actions: std::collections::HashMap::new(),
            allow_unstable: false,
            debug_info: false,
            edition: "2026".to_string(),
            entry_module: None,
        }
    }
}

#[derive(Debug, Error)]
pub enum CompileError {
    #[error("lex error: {0}")]
    Lex(#[from] compiler::lexer::LexError),
    #[error("parse errors: {0:?}")]
    Parse(Vec<compiler::parser::ParseError>),
    #[error("resolve errors: {0:?}")]
    Resolve(Vec<compiler::resolve::ResolveError>),
    #[error("type errors: {0:?}")]
    Type(Vec<compiler::typecheck::TypeError>),
    #[error("constraint errors: {0:?}")]
    Constraint(Vec<compiler::constraints::ConstraintError>),
    #[error("ownership errors: {0:?}")]
    Ownership(Vec<compiler::ownership::OwnershipError>),
    #[error("typestate errors: {0:?}")]
    Typestate(Vec<compiler::typestate::TypestateError>),
    #[error("session type errors: {0:?}")]
    Session(Vec<compiler::session::SessionError>),
    #[error("lowering error: {0}")]
    Lower(String),
    #[error("multiple errors: {0:?}")]
    Multiple(Vec<CompileError>),
}

impl CompileError {
    /// Construct a `CompileError` from a list of errors.
    /// Returns `None` if the list is empty, unwraps single-element lists,
    /// and flattens nested `Multiple` variants.
    pub fn from_multiple(errors: Vec<CompileError>) -> Option<CompileError> {
        let flattened: Vec<CompileError> = errors
            .into_iter()
            .flat_map(|e| match e {
                CompileError::Multiple(inner) => inner,
                other => vec![other],
            })
            .collect();
        match flattened.len() {
            0 => None,
            1 => Some(flattened.into_iter().next().unwrap()),
            _ => Some(CompileError::Multiple(flattened)),
        }
    }
}

impl From<compiler::parser::ParseError> for CompileError {
    fn from(err: compiler::parser::ParseError) -> Self {
        CompileError::Parse(vec![err])
    }
}

/// Run the three optional analysis passes (ownership, typestate, session types).
///
/// Returns any hard errors produced by analyses running in `Error` mode.
/// Analyses in `Warn` mode or `Off` mode do not contribute errors.
fn run_optional_analyses(
    program: &compiler::ast::Program,
    symbols: &SymbolTable,
    options: &CompileOptions,
) -> Vec<CompileError> {
    let mut errors = Vec::new();

    // 1. Ownership analysis
    if options.ownership_mode != OwnershipCheckMode::Off {
        let ownership_errors = compiler::ownership::check_program(program, symbols);
        if !ownership_errors.is_empty() && options.ownership_mode == OwnershipCheckMode::Error {
            errors.push(CompileError::Ownership(ownership_errors));
        }
        // In Warn mode, errors are detected but silently discarded.
    }

    // 2. Typestate checking (opt-in: only if declarations are provided)
    if !options.typestate_declarations.is_empty() {
        let mut all_typestate_errors = Vec::new();
        for item in &program.items {
            let cells: Vec<&compiler::ast::CellDef> = match item {
                Item::Cell(c) => vec![c],
                Item::Agent(a) => a.cells.iter().collect(),
                Item::Process(p) => p.cells.iter().collect(),
                _ => vec![],
            };
            for cell in cells {
                let mut checker = compiler::typestate::TypestateChecker::new();
                let cell_errors = checker.check_cell(cell, &options.typestate_declarations);
                all_typestate_errors.extend(cell_errors);
            }
        }
        if !all_typestate_errors.is_empty() {
            errors.push(CompileError::Typestate(all_typestate_errors));
        }
    }

    // 3. Session type checking (opt-in: only if protocols are provided)
    if !options.session_protocols.is_empty() {
        let mut all_session_errors = Vec::new();
        let mut checker = compiler::session::SessionChecker::new();
        for (name, protocol) in &options.session_protocols {
            checker.declare_protocol(name, protocol.clone());
        }
        // Verify action sequences against declared protocols.
        for (protocol_name, actions) in &options.session_actions {
            let end_span = actions
                .last()
                .map(|(_, s)| *s)
                .unwrap_or(compiler::tokens::Span::dummy());
            let session_errors = checker.check_complete_session(protocol_name, actions, end_span);
            all_session_errors.extend(session_errors);
        }
        if !all_session_errors.is_empty() {
            errors.push(CompileError::Session(all_session_errors));
        }
    }

    errors
}

/// Stack size for the compiler thread. Every pass is recursive over the AST and
/// the parser caps nesting at `MAX_AST_DEPTH`, so this comfortably covers the
/// worst accepted program even in unoptimised builds; pages are only committed
/// when touched.
#[cfg(not(target_arch = "wasm32"))]
const COMPILER_STACK_BYTES: usize = 256 * 1024 * 1024;

/// Run `f` on a thread with a large stack (compilation is deeply recursive and
/// callers such as the LSP, tests and the playground run on small stacks).
/// Falls back to running inline if the thread cannot be spawned (or on wasm).
///
/// All `compile*` entry points already do this. Tools that drive the
/// individual passes themselves (lexer, parser, resolver, typechecker) should
/// wrap that work in this function too.
#[cfg(not(target_arch = "wasm32"))]
pub fn with_compiler_stack<R, F: FnOnce() -> R>(f: F) -> R {
    // The closure is run to completion while the calling thread blocks in
    // `join`, so borrowed data (including non-`Sync` callbacks) is never
    // accessed concurrently; `SendPtr` only asserts that to the type system.
    struct AssertSend<T>(T);
    unsafe impl<T> Send for AssertSend<T> {}

    let mut f = Some(AssertSend(f));
    let mut out: Option<AssertSend<R>> = None;
    let spawned = std::thread::scope(|scope| {
        let f = &mut f;
        let out = &mut out;
        let handle = std::thread::Builder::new()
            .name("lumen-compiler".into())
            .stack_size(COMPILER_STACK_BYTES)
            .spawn_scoped(scope, move || {
                let task = f.take().expect("task present");
                *out = Some(AssertSend((task.0)()));
            });
        match handle {
            Ok(h) => match h.join() {
                Ok(()) => true,
                Err(payload) => std::panic::resume_unwind(payload),
            },
            Err(_) => false,
        }
    });
    if spawned {
        out.expect("compiler thread produced a result").0
    } else {
        (f.take().expect("task present").0)()
    }
}

#[cfg(target_arch = "wasm32")]
pub fn with_compiler_stack<R, F: FnOnce() -> R>(f: F) -> R {
    f()
}

/// Safe wrapper around the lowering pass that converts register allocation
/// panics into proper `CompileError::Lower` errors instead of crashing.
fn lower_safe(
    program: &compiler::ast::Program,
    symbols: &SymbolTable,
    source: &str,
    debug: bool,
) -> Result<(LirModule, DebugInfo), CompileError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        compiler::lower::lower_with_debug(program, symbols, source, debug)
    }))
    .map_err(|panic_val| {
        let msg = if let Some(s) = panic_val.downcast_ref::<String>() {
            s.clone()
        } else if let Some(s) = panic_val.downcast_ref::<&str>() {
            (*s).to_string()
        } else {
            "internal lowering error".to_string()
        };
        CompileError::Lower(msg)
    })
}

/// Exported effect declaration together with its operation cell signatures.
#[derive(Clone)]
struct EffectExport {
    info: compiler::resolve::EffectInfo,
    ops: Vec<(String, compiler::resolve::CellInfo)>,
}

/// Top-level symbols exported (or private, for diagnostics) by a compiled module.
#[derive(Default, Clone)]
struct ModuleExports {
    cells: HashMap<String, compiler::resolve::CellInfo>,
    types: HashMap<String, compiler::resolve::TypeInfo>,
    type_aliases: HashMap<String, (compiler::ast::TypeExpr, bool)>,
    consts: HashMap<String, compiler::resolve::ConstInfo>,
    effects: HashMap<String, EffectExport>,
    traits: HashMap<String, compiler::resolve::TraitInfo>,
    /// Methods from `impl Trait for Type` blocks keyed by exported type name.
    impl_methods: HashMap<String, Vec<(String, compiler::resolve::CellInfo)>>,
}

/// Output of compiling a single module through the unified import-aware pipeline.
struct CompiledModule {
    module: LirModule,
    debug: DebugInfo,
    exports: ModuleExports,
}

/// Compile with access to external modules for import resolution.
///
/// The `resolve_import` callback takes a module path (e.g., "mathlib") and returns
/// the source content of that module if it exists, or None if not found.
pub fn compile_with_imports(
    source: &str,
    resolve_import: &dyn Fn(&str) -> Option<String>,
) -> Result<LirModule, CompileError> {
    compile_with_imports_and_options(source, resolve_import, &CompileOptions::default())
}

/// Compile with access to external modules and optional analysis passes.
pub fn compile_with_imports_and_options(
    source: &str,
    resolve_import: &dyn Fn(&str) -> Option<String>,
    options: &CompileOptions,
) -> Result<LirModule, CompileError> {
    compile_with_imports_and_origin(source, resolve_import, options).map_err(|pair| (*pair).0)
}

/// On failure, return the logical import name, or None for an entry-file error.
pub fn compile_with_imports_and_origin(
    source: &str,
    resolve_import: &dyn Fn(&str) -> Option<String>,
    options: &CompileOptions,
) -> Result<LirModule, Box<(CompileError, Option<String>)>> {
    compile_imports_with_origin(source, resolve_import, options).map(|compiled| compiled.module)
}

/// A compile error and the logical name of the import it came from.
pub type OriginError = Box<(CompileError, Option<String>)>;

/// Like [`compile_with_imports_and_origin`], but produces a debug build: the
/// module plus the source information a debugger needs.
pub fn compile_with_debug_info(
    source: &str,
    resolve_import: &dyn Fn(&str) -> Option<String>,
    options: &CompileOptions,
) -> Result<(LirModule, DebugInfo), OriginError> {
    let mut options = options.clone();
    options.debug_info = true;
    compile_imports_with_origin(source, resolve_import, &options)
        .map(|compiled| (compiled.module, compiled.debug))
}

fn compile_imports_with_origin(
    source: &str,
    resolve_import: &dyn Fn(&str) -> Option<String>,
    options: &CompileOptions,
) -> Result<CompiledModule, Box<(CompileError, Option<String>)>> {
    with_compiler_stack(|| {
        let mut compilation_stack = Vec::new();
        if let Some(root) = options.entry_module.as_deref().filter(|s| !s.is_empty()) {
            compilation_stack.push(root.to_string());
        }
        let root_depth = compilation_stack.len();
        compile_with_imports_internal(
            source,
            resolve_import,
            &mut compilation_stack,
            options,
            true,
        )
        .map_err(|error| {
            let origin = if compilation_stack.len() > root_depth {
                compilation_stack.pop()
            } else {
                None
            };
            Box::new((error, origin))
        })
    })
}

/// Compile raw .lm source with access to external modules for import resolution.
///
/// The `resolve_import` callback takes a module path (e.g., "mathlib") and returns
/// the source content of that module if it exists, or None if not found.
pub fn compile_raw_with_imports(
    source: &str,
    resolve_import: &dyn Fn(&str) -> Option<String>,
) -> Result<LirModule, CompileError> {
    let options = CompileOptions::default();
    with_compiler_stack(|| {
        let mut compilation_stack = Vec::new();
        compile_with_imports_internal(
            source,
            resolve_import,
            &mut compilation_stack,
            &options,
            false,
        )
        .map(|compiled| compiled.module)
    })
}

/// Unified internal compilation pipeline supporting both markdown-extracted and raw sources,
/// transitive module exports, and deterministic circular-import detection.
fn compile_with_imports_internal(
    source: &str,
    resolve_import: &dyn Fn(&str) -> Option<String>,
    compilation_stack: &mut Vec<String>,
    options: &CompileOptions,
    extract_markdown: bool,
) -> Result<CompiledModule, CompileError> {
    let (full_code, directives) = if extract_markdown {
        // 1. Extract Markdown blocks
        let extracted = markdown::extract::extract_blocks(source);

        // 2. Build directives
        let directives: Vec<Directive> = extracted
            .directives
            .iter()
            .map(|d| Directive {
                name: d.name.clone(),
                value: d.value.clone(),
                span: d.span,
            })
            .collect();

        // 3. Concatenate all code blocks preserving line numbers
        let mut full_code = String::new();
        let mut current_line = 1;

        for block in &extracted.code_blocks {
            // Pad with newlines to reach the block's start line
            while current_line < block.code_start_line {
                full_code.push('\n');
                current_line += 1;
            }

            full_code.push_str(&block.code);

            let lines_in_block = block.code.chars().filter(|&c| c == '\n').count();
            current_line += lines_in_block;
        }

        (full_code, directives)
    } else {
        (source.to_string(), Vec::new())
    };

    if full_code.trim().is_empty() {
        return Ok(CompiledModule {
            module: LirModule::new("sha256:empty".to_string()),
            debug: DebugInfo::default(),
            exports: ModuleExports::default(),
        });
    }

    // 4. Lex (line 1 because markdown blocks are padded to match original file lines)
    let mut lexer = compiler::lexer::Lexer::new(&full_code, 1, 0);
    let tokens = lexer.tokenize()?;

    // 5. Parse
    let mut parser = compiler::parser::Parser::with_edition(tokens, options.edition.clone());
    let (program, parse_errors) = parser.parse_program_with_recovery(directives);
    if !parse_errors.is_empty() {
        return Err(CompileError::Parse(parse_errors));
    }

    // 6. Process imports before resolution
    let mut base_symbols = SymbolTable::new();
    let mut import_errors = Vec::new();
    let mut imported_modules: Vec<(String, LirModule, DebugInfo)> = Vec::new();
    let mut reexports = ModuleExports::default();
    // (original cell name, local alias) for `import m: name as alias`
    let mut cell_aliases: Vec<(String, String)> = Vec::new();
    // Private symbols skipped by wildcard imports: name -> module, so a use of one
    // is reported as a private import rather than a bare "undefined".
    let mut wildcard_private: HashMap<String, String> = HashMap::new();

    // Collect all imports
    let imports: Vec<&ImportDecl> = program
        .items
        .iter()
        .filter_map(|item| {
            if let Item::Import(imp) = item {
                Some(imp)
            } else {
                None
            }
        })
        .collect();

    // Process each import
    for import in imports {
        let module_path = import.path.join(".");

        // Deterministic circular import detection
        if let Some(cycle_start) = compilation_stack.iter().position(|m| m == &module_path) {
            let mut chain_nodes = compilation_stack[cycle_start..].to_vec();
            chain_nodes.push(module_path.clone());
            return Err(CompileError::Resolve(vec![
                compiler::resolve::ResolveError::CircularImport {
                    module: module_path,
                    chain: chain_nodes.join(" -> "),
                },
            ]));
        }

        // Resolve the module source
        let imported_source = match resolve_import(&module_path) {
            Some(src) => src,
            None => {
                import_errors.push(compiler::resolve::ResolveError::ModuleNotFound {
                    module: module_path.clone(),
                    line: import.span.line,
                });
                continue;
            }
        };

        // Keep the failing import chain for diagnostics. Pop successes before visiting siblings.
        compilation_stack.push(module_path.clone());
        let compiled_result = compile_with_imports_internal(
            &imported_source,
            resolve_import,
            compilation_stack,
            options,
            true,
        );
        let compiled = compiled_result?;
        compilation_stack.pop();

        // Keep the compiled module for later merging
        imported_modules.push((module_path.clone(), compiled.module, compiled.debug));

        // Import the requested symbols directly from compiled.exports
        match &import.names {
            ImportList::Wildcard => {
                for (name, info) in compiled.exports.cells {
                    if info.is_pub {
                        if import.is_pub {
                            reexports.cells.insert(name.clone(), info.clone());
                        }
                        base_symbols.import_cell(name, info);
                    } else {
                        wildcard_private
                            .entry(name)
                            .or_insert_with(|| module_path.clone());
                    }
                }
                for (name, info) in compiled.exports.types {
                    if info.is_public() {
                        if import.is_pub {
                            reexports.types.insert(name.clone(), info.clone());
                        }
                        if let Some(methods) = compiled.exports.impl_methods.get(&name) {
                            if import.is_pub {
                                let entry = reexports.impl_methods.entry(name.clone()).or_default();
                                for (mname, minfo) in methods {
                                    if !entry.iter().any(|(existing, _)| existing == mname) {
                                        entry.push((mname.clone(), minfo.clone()));
                                    }
                                }
                            }
                            for (mname, minfo) in methods {
                                base_symbols
                                    .import_cell(format!("{}.{}", name, mname), minfo.clone());
                            }
                        }
                        base_symbols.import_type(name, info);
                    } else {
                        wildcard_private
                            .entry(name)
                            .or_insert_with(|| module_path.clone());
                    }
                }
                for (name, (type_expr, is_pub)) in compiled.exports.type_aliases {
                    if is_pub {
                        if import.is_pub {
                            reexports
                                .type_aliases
                                .insert(name.clone(), (type_expr.clone(), true));
                        }
                        base_symbols.import_type_alias(name, type_expr);
                    } else {
                        wildcard_private
                            .entry(name)
                            .or_insert_with(|| module_path.clone());
                    }
                }
                for (name, info) in compiled.exports.consts {
                    if info.is_pub {
                        if import.is_pub {
                            reexports.consts.insert(name.clone(), info.clone());
                        }
                        base_symbols.import_const(name, info);
                    } else {
                        wildcard_private
                            .entry(name)
                            .or_insert_with(|| module_path.clone());
                    }
                }
                for (name, eff_export) in compiled.exports.effects {
                    if eff_export.info.is_pub {
                        if import.is_pub {
                            reexports.effects.insert(name.clone(), eff_export.clone());
                        }
                        base_symbols.import_effect(name, eff_export.info, eff_export.ops);
                    } else {
                        wildcard_private
                            .entry(name)
                            .or_insert_with(|| module_path.clone());
                    }
                }
                for (name, info) in compiled.exports.traits {
                    if info.is_pub {
                        if import.is_pub {
                            reexports.traits.insert(name.clone(), info.clone());
                        }
                        base_symbols.import_trait(name, info);
                    } else {
                        wildcard_private
                            .entry(name)
                            .or_insert_with(|| module_path.clone());
                    }
                }
            }
            ImportList::Names(names) => {
                for import_name in names {
                    let symbol_name = &import_name.name;
                    let local_name = import_name.alias.as_ref().unwrap_or(symbol_name);

                    let is_private = compiled
                        .exports
                        .cells
                        .get(symbol_name)
                        .is_some_and(|c| !c.is_pub)
                        || compiled
                            .exports
                            .types
                            .get(symbol_name)
                            .is_some_and(|t| !t.is_public())
                        || compiled
                            .exports
                            .type_aliases
                            .get(symbol_name)
                            .is_some_and(|(_, is_pub)| !*is_pub)
                        || compiled
                            .exports
                            .consts
                            .get(symbol_name)
                            .is_some_and(|c| !c.is_pub)
                        || compiled
                            .exports
                            .effects
                            .get(symbol_name)
                            .is_some_and(|e| !e.info.is_pub)
                        || compiled
                            .exports
                            .traits
                            .get(symbol_name)
                            .is_some_and(|t| !t.is_pub);

                    if is_private {
                        import_errors.push(compiler::resolve::ResolveError::PrivateImport {
                            symbol: symbol_name.clone(),
                            module: module_path.clone(),
                            line: import_name.span.line,
                        });
                        continue;
                    }

                    let mut found = false;

                    if let Some(cell_info) = compiled.exports.cells.get(symbol_name) {
                        let mut info = cell_info.clone();
                        if import.is_pub {
                            info.is_pub = true;
                            reexports.cells.insert(local_name.clone(), info.clone());
                        }
                        base_symbols.import_cell(local_name.clone(), info);
                        if local_name != symbol_name {
                            cell_aliases.push((symbol_name.clone(), local_name.clone()));
                        }
                        found = true;
                    }

                    if let Some(type_info) = compiled.exports.types.get(symbol_name) {
                        // Preserve canonical `RecordDef.name` / `EnumDef.name` inside `type_info`
                        // (matching `LirModule.types` and `NewRecord`) while keying
                        // `base_symbols.types` and `reexports.types` under `local_name`.
                        if import.is_pub {
                            reexports
                                .types
                                .insert(local_name.clone(), type_info.clone());
                        }
                        base_symbols.import_type(local_name.clone(), type_info.clone());
                        if let Some(methods) = compiled.exports.impl_methods.get(symbol_name) {
                            if import.is_pub {
                                let entry = reexports
                                    .impl_methods
                                    .entry(local_name.clone())
                                    .or_default();
                                for (mname, minfo) in methods {
                                    if !entry.iter().any(|(existing, _)| existing == mname) {
                                        entry.push((mname.clone(), minfo.clone()));
                                    }
                                }
                            }
                            for (mname, minfo) in methods {
                                let local_fq = format!("{}.{}", local_name, mname);
                                base_symbols.import_cell(local_fq.clone(), minfo.clone());
                                if local_name != symbol_name {
                                    cell_aliases
                                        .push((format!("{}.{}", symbol_name, mname), local_fq));
                                }
                            }
                        }
                        found = true;
                    }

                    if let Some((type_expr, _)) = compiled.exports.type_aliases.get(symbol_name) {
                        if import.is_pub {
                            reexports
                                .type_aliases
                                .insert(local_name.clone(), (type_expr.clone(), true));
                        }
                        base_symbols.import_type_alias(local_name.clone(), type_expr.clone());
                        found = true;
                    }

                    if let Some(const_info) = compiled.exports.consts.get(symbol_name) {
                        let mut info = const_info.clone();
                        info.name = local_name.clone();
                        if import.is_pub {
                            info.is_pub = true;
                            reexports.consts.insert(local_name.clone(), info.clone());
                        }
                        base_symbols.import_const(local_name.clone(), info);
                        found = true;
                    }

                    if let Some(eff_export) = compiled.exports.effects.get(symbol_name) {
                        // Preserve canonical `eff_info.name` for runtime VM dispatch while
                        // keying `symbols.effects` and `reexports.effects` under `local_name`.
                        let mut eff_info = eff_export.info.clone();
                        if import.is_pub {
                            eff_info.is_pub = true;
                            reexports.effects.insert(
                                local_name.clone(),
                                EffectExport {
                                    info: eff_info.clone(),
                                    ops: eff_export.ops.clone(),
                                },
                            );
                        }
                        base_symbols.import_effect(
                            local_name.clone(),
                            eff_info,
                            eff_export.ops.clone(),
                        );
                        found = true;
                    }

                    if let Some(trait_info) = compiled.exports.traits.get(symbol_name) {
                        let mut info = trait_info.clone();
                        info.name = local_name.clone();
                        if import.is_pub {
                            info.is_pub = true;
                            reexports.traits.insert(local_name.clone(), info.clone());
                        }
                        base_symbols.import_trait(local_name.clone(), info);
                        found = true;
                    }

                    if !found {
                        import_errors.push(
                            compiler::resolve::ResolveError::ImportedSymbolNotFound {
                                symbol: symbol_name.clone(),
                                module: module_path.clone(),
                                line: import_name.span.line,
                            },
                        );
                    }
                }
            }
        }
    }

    // 7. Resolve with imported symbols pre-populated (collect errors, continue with partial table)
    base_symbols.private_imports = wildcard_private.clone();
    let (symbols, resolve_errors) =
        compiler::resolve::resolve_with_base_partial(&program, base_symbols);
    let mut resolve_errors = private_wildcard_errors(resolve_errors, &wildcard_private);
    let mut all_errors: Vec<CompileError> = Vec::new();
    if !import_errors.is_empty() {
        all_errors.push(CompileError::Resolve(import_errors));
    }
    let type_errors = compiler::typecheck::typecheck(&program, &symbols).err();
    let type_errors = match type_errors {
        Some(errs) => {
            let (rest, private_uses) = split_private_uses(errs, &wildcard_private);
            resolve_errors.extend(private_uses);
            rest
        }
        None => Vec::new(),
    };
    if !resolve_errors.is_empty() {
        all_errors.push(CompileError::Resolve(resolve_errors));
    }

    // 8. Typecheck (run even if resolve had errors, using partial symbol table)
    if !type_errors.is_empty() {
        all_errors.push(CompileError::Type(type_errors));
    }

    // 9. Validate constraints
    if let Err(constraint_errors) = compiler::constraints::validate_constraints(&program) {
        all_errors.push(CompileError::Constraint(constraint_errors));
    }

    // 10. Run optional analysis passes (ownership, typestate, session types)
    all_errors.extend(run_optional_analyses(&program, &symbols, options));

    // If there were any errors, report them all
    if let Some(combined) = CompileError::from_multiple(all_errors) {
        return Err(combined);
    }

    // 11. Build module exports from top-level declarations + `pub import` re-exports
    let exports = build_module_exports(&program, &symbols, reexports);

    // 12. Lower to LIR
    let (mut module, mut debug) = lower_safe(&program, &symbols, source, options.debug_info)?;

    // 13. Merge imported modules
    for (path, imported_module, imported_debug) in imported_modules {
        let renames = module.merge(&imported_module);
        debug.merge(&imported_debug, &path, &renames);
    }
    add_cell_aliases(&mut module, &cell_aliases);
    for (original, alias) in &cell_aliases {
        debug.alias(original, alias);
    }

    Ok(CompiledModule {
        module,
        debug,
        exports,
    })
}

/// Build `ModuleExports` strictly from a module's own top-level declarations plus
/// any `pub import` re-exports.
fn build_module_exports(
    program: &compiler::ast::Program,
    symbols: &SymbolTable,
    reexports: ModuleExports,
) -> ModuleExports {
    let mut exports = reexports;

    for item in &program.items {
        match item {
            Item::Cell(c) => {
                if let Some(info) = symbols.cells.get(&c.name) {
                    exports.cells.insert(c.name.clone(), info.clone());
                }
            }
            Item::Record(r) => {
                if let Some(info) = symbols.types.get(&r.name) {
                    exports.types.insert(r.name.clone(), info.clone());
                }
            }
            Item::Enum(e) => {
                if let Some(info) = symbols.types.get(&e.name) {
                    exports.types.insert(e.name.clone(), info.clone());
                }
            }
            Item::TypeAlias(ta) => {
                exports
                    .type_aliases
                    .insert(ta.name.clone(), (ta.type_expr.clone(), ta.is_pub));
            }
            Item::ConstDecl(c) => {
                if let Some(info) = symbols.consts.get(&c.name) {
                    let mut exported = info.clone();
                    if let Some(val) = exported.value.take() {
                        let mut visiting = HashSet::new();
                        visiting.insert(c.name.clone());
                        exported.value =
                            Some(expand_const_expr(&val, &symbols.consts, &mut visiting));
                    }
                    exports.consts.insert(c.name.clone(), exported);
                }
            }
            Item::Effect(e) => {
                if let Some(info) = symbols.effects.get(&e.name) {
                    let mut ops = Vec::with_capacity(e.operations.len());
                    for op in &e.operations {
                        let fq_name = format!("{}.{}", e.name, op.name);
                        if let Some(cell_info) = symbols.cells.get(&fq_name) {
                            ops.push((op.name.clone(), cell_info.clone()));
                        }
                    }
                    exports.effects.insert(
                        e.name.clone(),
                        EffectExport {
                            info: info.clone(),
                            ops,
                        },
                    );
                }
            }
            Item::Trait(t) => {
                if let Some(flattened) = flatten_trait_info(&t.name, &symbols.traits) {
                    exports.traits.insert(t.name.clone(), flattened);
                }
            }
            _ => {}
        }
    }

    // Export `impl Trait for Type` methods for any type present in `exports.types`
    // (including both locally declared types and `pub import` re-exported types).
    for item in &program.items {
        if let Item::Impl(imp) = item {
            if exports.types.contains_key(&imp.target_type) {
                let entry = exports
                    .impl_methods
                    .entry(imp.target_type.clone())
                    .or_default();
                for method in &imp.cells {
                    let fq_name = format!("{}.{}", imp.target_type, method.name);
                    if let Some(cell_info) = symbols.cells.get(&fq_name) {
                        if !entry.iter().any(|(existing, _)| existing == &method.name) {
                            entry.push((method.name.clone(), cell_info.clone()));
                        }
                    }
                }
            }
        }
    }

    exports
}

/// Flatten inherited supertrait `methods` and `method_defs` into a `TraitInfo` so an
/// importer implementing a subtrait still validates supertrait requirements even if the
/// supertrait was not imported directly.
fn flatten_trait_info(
    name: &str,
    traits: &HashMap<String, compiler::resolve::TraitInfo>,
) -> Option<compiler::resolve::TraitInfo> {
    struct FlattenState {
        visited: HashSet<String>,
        methods: Vec<String>,
        seen_methods: HashSet<String>,
        method_defs: Vec<compiler::ast::CellDef>,
        seen_method_defs: HashSet<String>,
    }

    fn walk(
        name: &str,
        traits: &HashMap<String, compiler::resolve::TraitInfo>,
        state: &mut FlattenState,
    ) {
        if !state.visited.insert(name.to_string()) {
            return;
        }
        let Some(info) = traits.get(name) else {
            return;
        };
        for parent in &info.parent_traits {
            walk(parent, traits, state);
        }
        for method in &info.methods {
            if state.seen_methods.insert(method.clone()) {
                state.methods.push(method.clone());
            }
        }
        for method_def in &info.method_defs {
            if state.seen_method_defs.insert(method_def.name.clone()) {
                state.method_defs.push(method_def.clone());
            }
        }
    }

    let root = traits.get(name)?;
    let mut state = FlattenState {
        visited: HashSet::new(),
        methods: Vec::new(),
        seen_methods: HashSet::new(),
        method_defs: Vec::new(),
        seen_method_defs: HashSet::new(),
    };
    walk(name, traits, &mut state);

    let mut flattened = root.clone();
    flattened.methods = state.methods;
    flattened.method_defs = state.method_defs;
    Some(flattened)
}

/// Recursively expand references to in-scope `const` definitions inside `expr`,
/// guarding against cyclic constant definitions via `visiting`.
fn expand_const_expr(
    expr: &compiler::ast::Expr,
    consts: &HashMap<String, compiler::resolve::ConstInfo>,
    visiting: &mut HashSet<String>,
) -> compiler::ast::Expr {
    let shadowed = HashSet::new();
    expand_const_expr_scoped(expr, consts, visiting, &shadowed)
}

fn expand_const_expr_scoped(
    expr: &compiler::ast::Expr,
    consts: &HashMap<String, compiler::resolve::ConstInfo>,
    visiting: &mut HashSet<String>,
    shadowed: &HashSet<String>,
) -> compiler::ast::Expr {
    use compiler::ast::{
        ComprehensionClause, EffectHandler, Expr, LambdaBody, MatchArm, Param, StringSegment,
        WhenArm,
    };

    match expr {
        Expr::IntLit(..)
        | Expr::BigIntLit(..)
        | Expr::FloatLit(..)
        | Expr::StringLit(..)
        | Expr::BoolLit(..)
        | Expr::NullLit(..)
        | Expr::RawStringLit(..)
        | Expr::BytesLit(..) => expr.clone(),

        Expr::Ident(name, _) => {
            let const_val = (!shadowed.contains(name))
                .then(|| consts.get(name).and_then(|info| info.value.as_ref()))
                .flatten();
            if let Some(inner) = const_val {
                if visiting.insert(name.clone()) {
                    let module_scope = HashSet::new();
                    let expanded = expand_const_expr_scoped(inner, consts, visiting, &module_scope);
                    visiting.remove(name);
                    return expanded;
                }
            }
            expr.clone()
        }

        Expr::StringInterp(segments, span) => Expr::StringInterp(
            segments
                .iter()
                .map(|seg| match seg {
                    StringSegment::Literal(s) => StringSegment::Literal(s.clone()),
                    StringSegment::Interpolation(e) => StringSegment::Interpolation(Box::new(
                        expand_const_expr_scoped(e, consts, visiting, shadowed),
                    )),
                    StringSegment::FormattedInterpolation(e, spec) => {
                        StringSegment::FormattedInterpolation(
                            Box::new(expand_const_expr_scoped(e, consts, visiting, shadowed)),
                            spec.clone(),
                        )
                    }
                })
                .collect(),
            *span,
        ),

        Expr::ListLit(elems, span) => Expr::ListLit(
            elems
                .iter()
                .map(|e| expand_const_expr_scoped(e, consts, visiting, shadowed))
                .collect(),
            *span,
        ),

        Expr::MapLit(entries, span) => Expr::MapLit(
            entries
                .iter()
                .map(|(k, v)| {
                    (
                        expand_const_expr_scoped(k, consts, visiting, shadowed),
                        expand_const_expr_scoped(v, consts, visiting, shadowed),
                    )
                })
                .collect(),
            *span,
        ),

        Expr::RecordLit(name, fields, span) => Expr::RecordLit(
            name.clone(),
            fields
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        expand_const_expr_scoped(v, consts, visiting, shadowed),
                    )
                })
                .collect(),
            *span,
        ),

        Expr::BinOp(l, op, r, span) => Expr::BinOp(
            Box::new(expand_const_expr_scoped(l, consts, visiting, shadowed)),
            *op,
            Box::new(expand_const_expr_scoped(r, consts, visiting, shadowed)),
            *span,
        ),

        Expr::UnaryOp(op, inner, span) => Expr::UnaryOp(
            *op,
            Box::new(expand_const_expr_scoped(inner, consts, visiting, shadowed)),
            *span,
        ),

        Expr::Call(callee, args, span) => Expr::Call(
            Box::new(expand_const_expr_scoped(callee, consts, visiting, shadowed)),
            args.iter()
                .map(|a| expand_const_call_arg(a, consts, visiting, shadowed))
                .collect(),
            *span,
        ),

        Expr::ToolCall(callee, args, span) => Expr::ToolCall(
            Box::new(expand_const_expr_scoped(callee, consts, visiting, shadowed)),
            args.iter()
                .map(|a| expand_const_call_arg(a, consts, visiting, shadowed))
                .collect(),
            *span,
        ),

        Expr::DotAccess(base, field, span) => Expr::DotAccess(
            Box::new(expand_const_expr_scoped(base, consts, visiting, shadowed)),
            field.clone(),
            *span,
        ),

        Expr::IndexAccess(base, idx, span) => Expr::IndexAccess(
            Box::new(expand_const_expr_scoped(base, consts, visiting, shadowed)),
            Box::new(expand_const_expr_scoped(idx, consts, visiting, shadowed)),
            *span,
        ),

        Expr::RoleBlock(role, inner, span) => Expr::RoleBlock(
            role.clone(),
            Box::new(expand_const_expr_scoped(inner, consts, visiting, shadowed)),
            *span,
        ),

        Expr::ExpectSchema(inner, schema, span) => Expr::ExpectSchema(
            Box::new(expand_const_expr_scoped(inner, consts, visiting, shadowed)),
            schema.clone(),
            *span,
        ),

        Expr::Lambda {
            params,
            return_type,
            body,
            span,
        } => {
            let expanded_params: Vec<Param> = params
                .iter()
                .map(|p| Param {
                    name: p.name.clone(),
                    ty: p.ty.clone(),
                    default_value: p
                        .default_value
                        .as_ref()
                        .map(|d| expand_const_expr_scoped(d, consts, visiting, shadowed)),
                    variadic: p.variadic,
                    span: p.span,
                })
                .collect();
            let mut inner_shadowed = shadowed.clone();
            for p in params {
                inner_shadowed.insert(p.name.clone());
            }
            let expanded_body = match body {
                LambdaBody::Expr(e) => LambdaBody::Expr(Box::new(expand_const_expr_scoped(
                    e,
                    consts,
                    visiting,
                    &inner_shadowed,
                ))),
                LambdaBody::Block(stmts) => {
                    LambdaBody::Block(expand_const_stmts(stmts, consts, visiting, &inner_shadowed))
                }
            };
            Expr::Lambda {
                params: expanded_params,
                return_type: return_type.clone(),
                body: expanded_body,
                span: *span,
            }
        }

        Expr::TupleLit(elems, span) => Expr::TupleLit(
            elems
                .iter()
                .map(|e| expand_const_expr_scoped(e, consts, visiting, shadowed))
                .collect(),
            *span,
        ),

        Expr::SetLit(elems, span) => Expr::SetLit(
            elems
                .iter()
                .map(|e| expand_const_expr_scoped(e, consts, visiting, shadowed))
                .collect(),
            *span,
        ),

        Expr::RangeExpr {
            start,
            end,
            inclusive,
            step,
            span,
        } => Expr::RangeExpr {
            start: start
                .as_ref()
                .map(|e| Box::new(expand_const_expr_scoped(e, consts, visiting, shadowed))),
            end: end
                .as_ref()
                .map(|e| Box::new(expand_const_expr_scoped(e, consts, visiting, shadowed))),
            inclusive: *inclusive,
            step: step
                .as_ref()
                .map(|e| Box::new(expand_const_expr_scoped(e, consts, visiting, shadowed))),
            span: *span,
        },

        Expr::TryExpr(inner, span) => Expr::TryExpr(
            Box::new(expand_const_expr_scoped(inner, consts, visiting, shadowed)),
            *span,
        ),

        Expr::TryElse {
            expr: inner,
            error_binding,
            handler,
            span,
        } => {
            let expanded_inner = expand_const_expr_scoped(inner, consts, visiting, shadowed);
            let mut inner_shadowed = shadowed.clone();
            inner_shadowed.insert(error_binding.clone());
            let expanded_handler =
                expand_const_expr_scoped(handler, consts, visiting, &inner_shadowed);
            Expr::TryElse {
                expr: Box::new(expanded_inner),
                error_binding: error_binding.clone(),
                handler: Box::new(expanded_handler),
                span: *span,
            }
        }

        Expr::NullCoalesce(l, r, span) => Expr::NullCoalesce(
            Box::new(expand_const_expr_scoped(l, consts, visiting, shadowed)),
            Box::new(expand_const_expr_scoped(r, consts, visiting, shadowed)),
            *span,
        ),

        Expr::NullSafeAccess(base, field, span) => Expr::NullSafeAccess(
            Box::new(expand_const_expr_scoped(base, consts, visiting, shadowed)),
            field.clone(),
            *span,
        ),

        Expr::NullSafeIndex(base, idx, span) => Expr::NullSafeIndex(
            Box::new(expand_const_expr_scoped(base, consts, visiting, shadowed)),
            Box::new(expand_const_expr_scoped(idx, consts, visiting, shadowed)),
            *span,
        ),

        Expr::NullAssert(inner, span) => Expr::NullAssert(
            Box::new(expand_const_expr_scoped(inner, consts, visiting, shadowed)),
            *span,
        ),

        Expr::SpreadExpr(inner, span) => Expr::SpreadExpr(
            Box::new(expand_const_expr_scoped(inner, consts, visiting, shadowed)),
            *span,
        ),

        Expr::IfExpr {
            cond,
            then_val,
            else_val,
            span,
        } => Expr::IfExpr {
            cond: Box::new(expand_const_expr_scoped(cond, consts, visiting, shadowed)),
            then_val: Box::new(expand_const_expr_scoped(
                then_val, consts, visiting, shadowed,
            )),
            else_val: Box::new(expand_const_expr_scoped(
                else_val, consts, visiting, shadowed,
            )),
            span: *span,
        },

        Expr::AwaitExpr(inner, span) => Expr::AwaitExpr(
            Box::new(expand_const_expr_scoped(inner, consts, visiting, shadowed)),
            *span,
        ),

        Expr::Comprehension {
            body,
            var,
            iter,
            extra_clauses,
            condition,
            kind,
            span,
        } => {
            let expanded_iter = expand_const_expr_scoped(iter, consts, visiting, shadowed);
            let mut inner_shadowed = shadowed.clone();
            inner_shadowed.insert(var.clone());
            let mut expanded_clauses = Vec::with_capacity(extra_clauses.len());
            for clause in extra_clauses {
                let clause_iter =
                    expand_const_expr_scoped(&clause.iter, consts, visiting, &inner_shadowed);
                inner_shadowed.insert(clause.var.clone());
                expanded_clauses.push(ComprehensionClause {
                    var: clause.var.clone(),
                    iter: clause_iter,
                });
            }
            Expr::Comprehension {
                body: Box::new(expand_const_expr_scoped(
                    body,
                    consts,
                    visiting,
                    &inner_shadowed,
                )),
                var: var.clone(),
                iter: Box::new(expanded_iter),
                extra_clauses: expanded_clauses,
                condition: condition.as_ref().map(|c| {
                    Box::new(expand_const_expr_scoped(
                        c,
                        consts,
                        visiting,
                        &inner_shadowed,
                    ))
                }),
                kind: *kind,
                span: *span,
            }
        }

        Expr::MatchExpr {
            subject,
            arms,
            span,
        } => Expr::MatchExpr {
            subject: Box::new(expand_const_expr_scoped(
                subject, consts, visiting, shadowed,
            )),
            arms: arms
                .iter()
                .map(|arm| {
                    let mut arm_shadowed = shadowed.clone();
                    collect_pattern_bindings(&arm.pattern, &mut arm_shadowed);
                    MatchArm {
                        pattern: expand_const_pattern(
                            &arm.pattern,
                            consts,
                            visiting,
                            shadowed,
                            &arm_shadowed,
                        ),
                        body: expand_const_stmts(&arm.body, consts, visiting, &arm_shadowed),
                        span: arm.span,
                    }
                })
                .collect(),
            span: *span,
        },

        Expr::BlockExpr(stmts, span) => {
            Expr::BlockExpr(expand_const_stmts(stmts, consts, visiting, shadowed), *span)
        }

        Expr::Pipe { left, right, span } => Expr::Pipe {
            left: Box::new(expand_const_expr_scoped(left, consts, visiting, shadowed)),
            right: Box::new(expand_const_expr_scoped(right, consts, visiting, shadowed)),
            span: *span,
        },

        Expr::IsType {
            expr: inner,
            type_name,
            span,
        } => Expr::IsType {
            expr: Box::new(expand_const_expr_scoped(inner, consts, visiting, shadowed)),
            type_name: type_name.clone(),
            span: *span,
        },

        Expr::TypeCast {
            expr: inner,
            target_type,
            span,
        } => Expr::TypeCast {
            expr: Box::new(expand_const_expr_scoped(inner, consts, visiting, shadowed)),
            target_type: target_type.clone(),
            span: *span,
        },

        Expr::WhenExpr {
            arms,
            else_body,
            span,
        } => Expr::WhenExpr {
            arms: arms
                .iter()
                .map(|arm| WhenArm {
                    condition: expand_const_expr_scoped(&arm.condition, consts, visiting, shadowed),
                    body: expand_const_expr_scoped(&arm.body, consts, visiting, shadowed),
                    span: arm.span,
                })
                .collect(),
            else_body: else_body
                .as_ref()
                .map(|e| Box::new(expand_const_expr_scoped(e, consts, visiting, shadowed))),
            span: *span,
        },

        Expr::ComptimeExpr(inner, span) => Expr::ComptimeExpr(
            Box::new(expand_const_expr_scoped(inner, consts, visiting, shadowed)),
            *span,
        ),

        Expr::Perform {
            effect_name,
            operation,
            args,
            span,
        } => Expr::Perform {
            effect_name: effect_name.clone(),
            operation: operation.clone(),
            args: args
                .iter()
                .map(|a| expand_const_expr_scoped(a, consts, visiting, shadowed))
                .collect(),
            span: *span,
        },

        Expr::HandleExpr {
            body,
            handlers,
            span,
        } => Expr::HandleExpr {
            body: expand_const_stmts(body, consts, visiting, shadowed),
            handlers: handlers
                .iter()
                .map(|h| {
                    let mut handler_shadowed = shadowed.clone();
                    for p in &h.params {
                        handler_shadowed.insert(p.name.clone());
                    }
                    EffectHandler {
                        effect_name: h.effect_name.clone(),
                        operation: h.operation.clone(),
                        params: h.params.clone(),
                        body: expand_const_stmts(&h.body, consts, visiting, &handler_shadowed),
                        span: h.span,
                    }
                })
                .collect(),
            span: *span,
        },

        Expr::ResumeExpr(inner, span) => Expr::ResumeExpr(
            Box::new(expand_const_expr_scoped(inner, consts, visiting, shadowed)),
            *span,
        ),
    }
}

fn expand_const_call_arg(
    arg: &compiler::ast::CallArg,
    consts: &HashMap<String, compiler::resolve::ConstInfo>,
    visiting: &mut HashSet<String>,
    shadowed: &HashSet<String>,
) -> compiler::ast::CallArg {
    use compiler::ast::CallArg;
    match arg {
        CallArg::Positional(e) => {
            CallArg::Positional(expand_const_expr_scoped(e, consts, visiting, shadowed))
        }
        CallArg::Named(k, e, s) => CallArg::Named(
            k.clone(),
            expand_const_expr_scoped(e, consts, visiting, shadowed),
            *s,
        ),
        CallArg::Role(k, e, s) => CallArg::Role(
            k.clone(),
            expand_const_expr_scoped(e, consts, visiting, shadowed),
            *s,
        ),
    }
}

fn expand_const_assign_target(
    target: &compiler::ast::AssignTarget,
    consts: &HashMap<String, compiler::resolve::ConstInfo>,
    visiting: &mut HashSet<String>,
    shadowed: &HashSet<String>,
) -> compiler::ast::AssignTarget {
    use compiler::ast::AssignTarget;
    match target {
        AssignTarget::Variable(name) => AssignTarget::Variable(name.clone()),
        AssignTarget::Index(base, idx) => AssignTarget::Index(
            Box::new(expand_const_expr_scoped(base, consts, visiting, shadowed)),
            Box::new(expand_const_expr_scoped(idx, consts, visiting, shadowed)),
        ),
        AssignTarget::Field(base, field) => AssignTarget::Field(
            Box::new(expand_const_expr_scoped(base, consts, visiting, shadowed)),
            field.clone(),
        ),
    }
}

fn expand_const_stmts(
    stmts: &[compiler::ast::Stmt],
    consts: &HashMap<String, compiler::resolve::ConstInfo>,
    visiting: &mut HashSet<String>,
    outer_shadowed: &HashSet<String>,
) -> Vec<compiler::ast::Stmt> {
    use compiler::ast::{
        AssignStmt, BreakStmt, CompoundAssignStmt, DeferStmt, EmitStmt, ExprStmt, ForStmt,
        HaltStmt, IfStmt, LetStmt, LoopStmt, MatchArm, MatchStmt, ReturnStmt, Stmt, WhileStmt,
        YieldStmt,
    };

    let mut shadowed = outer_shadowed.clone();
    let mut out = Vec::with_capacity(stmts.len());

    for stmt in stmts {
        let expanded = match stmt {
            Stmt::Let(s) => {
                let value = expand_const_expr_scoped(&s.value, consts, visiting, &shadowed);
                shadowed.insert(s.name.clone());
                if let Some(ref pat) = s.pattern {
                    collect_pattern_bindings(pat, &mut shadowed);
                }
                Stmt::Let(LetStmt {
                    name: s.name.clone(),
                    mutable: s.mutable,
                    pattern: s.pattern.clone(),
                    ty: s.ty.clone(),
                    value,
                    span: s.span,
                })
            }
            Stmt::If(s) => Stmt::If(IfStmt {
                condition: expand_const_expr_scoped(&s.condition, consts, visiting, &shadowed),
                then_body: expand_const_stmts(&s.then_body, consts, visiting, &shadowed),
                else_body: s
                    .else_body
                    .as_ref()
                    .map(|eb| expand_const_stmts(eb, consts, visiting, &shadowed)),
                span: s.span,
            }),
            Stmt::For(s) => {
                let iter = expand_const_expr_scoped(&s.iter, consts, visiting, &shadowed);
                let mut loop_shadowed = shadowed.clone();
                loop_shadowed.insert(s.var.clone());
                if let Some(ref pat) = s.pattern {
                    collect_pattern_bindings(pat, &mut loop_shadowed);
                }
                Stmt::For(ForStmt {
                    label: s.label.clone(),
                    var: s.var.clone(),
                    pattern: s.pattern.clone(),
                    iter,
                    filter: s
                        .filter
                        .as_ref()
                        .map(|f| expand_const_expr_scoped(f, consts, visiting, &loop_shadowed)),
                    body: expand_const_stmts(&s.body, consts, visiting, &loop_shadowed),
                    span: s.span,
                })
            }
            Stmt::Match(s) => Stmt::Match(MatchStmt {
                subject: expand_const_expr_scoped(&s.subject, consts, visiting, &shadowed),
                arms: s
                    .arms
                    .iter()
                    .map(|arm| {
                        let mut arm_shadowed = shadowed.clone();
                        collect_pattern_bindings(&arm.pattern, &mut arm_shadowed);
                        MatchArm {
                            pattern: expand_const_pattern(
                                &arm.pattern,
                                consts,
                                visiting,
                                &shadowed,
                                &arm_shadowed,
                            ),
                            body: expand_const_stmts(&arm.body, consts, visiting, &arm_shadowed),
                            span: arm.span,
                        }
                    })
                    .collect(),
                span: s.span,
            }),
            Stmt::Return(s) => Stmt::Return(ReturnStmt {
                value: expand_const_expr_scoped(&s.value, consts, visiting, &shadowed),
                span: s.span,
            }),
            Stmt::Halt(s) => Stmt::Halt(HaltStmt {
                message: expand_const_expr_scoped(&s.message, consts, visiting, &shadowed),
                span: s.span,
            }),
            Stmt::Assign(s) => Stmt::Assign(AssignStmt {
                target: expand_const_assign_target(&s.target, consts, visiting, &shadowed),
                value: expand_const_expr_scoped(&s.value, consts, visiting, &shadowed),
                span: s.span,
            }),
            Stmt::Expr(s) => Stmt::Expr(ExprStmt {
                expr: expand_const_expr_scoped(&s.expr, consts, visiting, &shadowed),
                span: s.span,
            }),
            Stmt::While(s) => Stmt::While(WhileStmt {
                label: s.label.clone(),
                condition: expand_const_expr_scoped(&s.condition, consts, visiting, &shadowed),
                body: expand_const_stmts(&s.body, consts, visiting, &shadowed),
                span: s.span,
            }),
            Stmt::Loop(s) => Stmt::Loop(LoopStmt {
                label: s.label.clone(),
                body: expand_const_stmts(&s.body, consts, visiting, &shadowed),
                span: s.span,
            }),
            Stmt::Break(s) => Stmt::Break(BreakStmt {
                label: s.label.clone(),
                value: s
                    .value
                    .as_ref()
                    .map(|v| expand_const_expr_scoped(v, consts, visiting, &shadowed)),
                span: s.span,
            }),
            Stmt::Continue(s) => Stmt::Continue(s.clone()),
            Stmt::Emit(s) => Stmt::Emit(EmitStmt {
                value: expand_const_expr_scoped(&s.value, consts, visiting, &shadowed),
                span: s.span,
            }),
            Stmt::CompoundAssign(s) => Stmt::CompoundAssign(CompoundAssignStmt {
                target: expand_const_assign_target(&s.target, consts, visiting, &shadowed),
                op: s.op.clone(),
                value: expand_const_expr_scoped(&s.value, consts, visiting, &shadowed),
                span: s.span,
            }),
            Stmt::Defer(s) => Stmt::Defer(DeferStmt {
                body: expand_const_stmts(&s.body, consts, visiting, &shadowed),
                span: s.span,
            }),
            Stmt::Yield(s) => Stmt::Yield(YieldStmt {
                value: expand_const_expr_scoped(&s.value, consts, visiting, &shadowed),
                span: s.span,
            }),
            Stmt::LocalRecord(r) => Stmt::LocalRecord(r.clone()),
            Stmt::LocalEnum(e) => Stmt::LocalEnum(e.clone()),
            Stmt::LocalCell(c) => Stmt::LocalCell(c.clone()),
        };
        out.push(expanded);
    }

    out
}

fn expand_const_pattern(
    pat: &compiler::ast::Pattern,
    consts: &HashMap<String, compiler::resolve::ConstInfo>,
    visiting: &mut HashSet<String>,
    shadowed: &HashSet<String>,
    arm_shadowed: &HashSet<String>,
) -> compiler::ast::Pattern {
    use compiler::ast::Pattern;
    match pat {
        Pattern::Literal(e) => {
            Pattern::Literal(expand_const_expr_scoped(e, consts, visiting, shadowed))
        }
        Pattern::Variant(name, sub, span) => Pattern::Variant(
            name.clone(),
            sub.as_ref().map(|p| {
                Box::new(expand_const_pattern(
                    p,
                    consts,
                    visiting,
                    shadowed,
                    arm_shadowed,
                ))
            }),
            *span,
        ),
        Pattern::Wildcard(span) => Pattern::Wildcard(*span),
        Pattern::Ident(name, span) => Pattern::Ident(name.clone(), *span),
        Pattern::Guard {
            inner,
            condition,
            span,
        } => Pattern::Guard {
            inner: Box::new(expand_const_pattern(
                inner,
                consts,
                visiting,
                shadowed,
                arm_shadowed,
            )),
            condition: Box::new(expand_const_expr_scoped(
                condition,
                consts,
                visiting,
                arm_shadowed,
            )),
            span: *span,
        },
        Pattern::Or { patterns, span } => Pattern::Or {
            patterns: patterns
                .iter()
                .map(|p| expand_const_pattern(p, consts, visiting, shadowed, arm_shadowed))
                .collect(),
            span: *span,
        },
        Pattern::ListDestructure {
            elements,
            rest,
            span,
        } => Pattern::ListDestructure {
            elements: elements
                .iter()
                .map(|p| expand_const_pattern(p, consts, visiting, shadowed, arm_shadowed))
                .collect(),
            rest: rest.clone(),
            span: *span,
        },
        Pattern::TupleDestructure { elements, span } => Pattern::TupleDestructure {
            elements: elements
                .iter()
                .map(|p| expand_const_pattern(p, consts, visiting, shadowed, arm_shadowed))
                .collect(),
            span: *span,
        },
        Pattern::RecordDestructure {
            type_name,
            fields,
            open,
            span,
        } => Pattern::RecordDestructure {
            type_name: type_name.clone(),
            fields: fields
                .iter()
                .map(|(k, p)| {
                    (
                        k.clone(),
                        p.as_ref().map(|sub| {
                            expand_const_pattern(sub, consts, visiting, shadowed, arm_shadowed)
                        }),
                    )
                })
                .collect(),
            open: *open,
            span: *span,
        },
        Pattern::TypeCheck {
            name,
            type_expr,
            span,
        } => Pattern::TypeCheck {
            name: name.clone(),
            type_expr: type_expr.clone(),
            span: *span,
        },
        Pattern::Range {
            start,
            end,
            inclusive,
            span,
        } => Pattern::Range {
            start: Box::new(expand_const_expr_scoped(start, consts, visiting, shadowed)),
            end: Box::new(expand_const_expr_scoped(end, consts, visiting, shadowed)),
            inclusive: *inclusive,
            span: *span,
        },
    }
}

fn collect_pattern_bindings(pat: &compiler::ast::Pattern, out: &mut HashSet<String>) {
    use compiler::ast::Pattern;
    match pat {
        Pattern::Literal(_) | Pattern::Wildcard(_) | Pattern::Range { .. } => {}
        Pattern::Ident(name, _) | Pattern::TypeCheck { name, .. } => {
            out.insert(name.clone());
        }
        Pattern::Variant(_, sub, _) => {
            if let Some(p) = sub {
                collect_pattern_bindings(p, out);
            }
        }
        Pattern::Guard { inner, .. } => collect_pattern_bindings(inner, out),
        Pattern::Or { patterns, .. } => {
            for p in patterns {
                collect_pattern_bindings(p, out);
            }
        }
        Pattern::ListDestructure { elements, rest, .. } => {
            for p in elements {
                collect_pattern_bindings(p, out);
            }
            if let Some(r) = rest {
                out.insert(r.clone());
            }
        }
        Pattern::TupleDestructure { elements, .. } => {
            for p in elements {
                collect_pattern_bindings(p, out);
            }
        }
        Pattern::RecordDestructure { fields, .. } => {
            for (field_name, sub) in fields {
                if let Some(p) = sub {
                    collect_pattern_bindings(p, out);
                } else {
                    out.insert(field_name.clone());
                }
            }
        }
    }
}

/// Turn "undefined cell/type/trait" and missing/undeclared effect errors for names a
/// wildcard import skipped because they are private into `PrivateImport` errors.
fn private_wildcard_errors(
    errors: Vec<compiler::resolve::ResolveError>,
    private: &HashMap<String, String>,
) -> Vec<compiler::resolve::ResolveError> {
    use compiler::resolve::ResolveError;
    let find_private_ci = |target: &str| -> Option<(&String, &String)> {
        if let Some((k, v)) = private.get_key_value(target) {
            return Some((k, v));
        }
        private.iter().find(|(k, _)| k.eq_ignore_ascii_case(target))
    };

    errors
        .into_iter()
        .map(|e| {
            let replacement = match &e {
                ResolveError::UndefinedCell { name, line, .. }
                | ResolveError::UndefinedType { name, line, .. }
                | ResolveError::UndefinedTrait { name, line } => private
                    .get(name)
                    .map(|module| (module.clone(), name.clone(), *line)),
                ResolveError::MissingEffectGrant { effect, line, .. }
                | ResolveError::UndeclaredEffect { effect, line, .. } => find_private_ci(effect)
                    .map(|(orig_symbol, module)| (module.clone(), orig_symbol.clone(), *line)),
                _ => None,
            };
            match replacement {
                Some((module, symbol, line)) => ResolveError::PrivateImport {
                    module,
                    symbol,
                    line,
                },
                None => e,
            }
        })
        .collect()
}

/// Split typecheck errors into those that are really uses of a private name skipped by a
/// wildcard import (reported as `PrivateImport`) and the rest.
fn split_private_uses(
    errors: Vec<compiler::typecheck::TypeError>,
    private: &HashMap<String, String>,
) -> (
    Vec<compiler::typecheck::TypeError>,
    Vec<compiler::resolve::ResolveError>,
) {
    use compiler::typecheck::TypeError;
    let mut rest = Vec::new();
    let mut privates: Vec<compiler::resolve::ResolveError> = Vec::new();
    for e in errors {
        match e {
            TypeError::UndefinedVar { name, line } if private.contains_key(&name) => {
                let dup = privates.iter().any(|p| {
                    matches!(p, compiler::resolve::ResolveError::PrivateImport { symbol, line: l, .. } if *symbol == name && *l == line)
                });
                if !dup {
                    if let Some(module) = private.get(&name) {
                        privates.push(compiler::resolve::ResolveError::PrivateImport {
                            module: module.clone(),
                            symbol: name,
                            line,
                        });
                    }
                }
            }
            other => rest.push(other),
        }
    }
    (rest, privates)
}

/// Make `import m: name as alias` callable at runtime: the symbol table already
/// resolves `alias`, but calls are dispatched by cell name, so add a cell named
/// `alias` that is a copy of `name` (its internal calls still reach the
/// original). An alias never replaces an existing cell.
fn add_cell_aliases(module: &mut LirModule, aliases: &[(String, String)]) {
    for (original, alias) in aliases {
        if module.cells.iter().any(|c| &c.name == alias) {
            continue;
        }
        if let Some(cell) = module.cells.iter().find(|c| &c.name == original).cloned() {
            let mut copy = cell;
            copy.name = alias.clone();
            module.cells.push(copy);
        }
    }
}

/// Compile a `.lm` raw Lumen source file to a LIR module.
/// This skips markdown extraction and processes the source directly.
pub fn compile_raw(source: &str) -> Result<LirModule, CompileError> {
    compile_raw_with_options(source, &CompileOptions::default())
}

/// Compile a `.lm` raw Lumen source file with optional analysis passes.
pub fn compile_raw_with_options(
    source: &str,
    options: &CompileOptions,
) -> Result<LirModule, CompileError> {
    with_compiler_stack(|| compile_raw_with_options_inner(source, options))
}

fn compile_raw_with_options_inner(
    source: &str,
    options: &CompileOptions,
) -> Result<LirModule, CompileError> {
    if source.trim().is_empty() {
        return Ok(LirModule::new("sha256:empty".to_string()));
    }

    // 1. Lex (start at line 1, offset 0)
    let mut lexer = compiler::lexer::Lexer::new(source, 1, 0);
    let tokens = lexer.tokenize()?;

    // 2. Parse (no directives for raw source)
    let mut parser = compiler::parser::Parser::with_edition(tokens, options.edition.clone());
    let (program, parse_errors) = parser.parse_program_with_recovery(vec![]);
    if !parse_errors.is_empty() {
        return Err(CompileError::Parse(parse_errors));
    }

    // 3. Resolve (collect errors but continue with partial symbol table)
    let (symbols, mut resolve_errors) = compiler::resolve::resolve_partial(&program);
    let mut all_errors: Vec<CompileError> = Vec::new();
    let type_errors = compiler::typecheck::typecheck(&program, &symbols).err();
    let type_errors = match type_errors {
        Some(errs) => {
            let (rest, private_uses) = split_private_uses(errs, &Default::default());
            resolve_errors.extend(private_uses);
            rest
        }
        None => Vec::new(),
    };
    if !resolve_errors.is_empty() {
        all_errors.push(CompileError::Resolve(resolve_errors));
    }

    // 4. Typecheck (run even if resolve had errors, using partial symbol table)
    if !type_errors.is_empty() {
        all_errors.push(CompileError::Type(type_errors));
    }

    // 5. Validate constraints
    if let Err(constraint_errors) = compiler::constraints::validate_constraints(&program) {
        all_errors.push(CompileError::Constraint(constraint_errors));
    }

    // 6. Run optional analysis passes (ownership, typestate, session types)
    all_errors.extend(run_optional_analyses(&program, &symbols, options));

    // If there were any errors, report them all
    if let Some(combined) = CompileError::from_multiple(all_errors) {
        return Err(combined);
    }

    // 7. Lower to LIR
    let (module, _) = lower_safe(&program, &symbols, source, false)?;

    Ok(module)
}

pub fn compile(source: &str) -> Result<LirModule, CompileError> {
    compile_with_options(source, &CompileOptions::default())
}

/// Compile a markdown Lumen source file with optional analysis passes.
pub fn compile_with_options(
    source: &str,
    options: &CompileOptions,
) -> Result<LirModule, CompileError> {
    with_compiler_stack(|| compile_with_options_inner(source, options))
}

fn compile_with_options_inner(
    source: &str,
    options: &CompileOptions,
) -> Result<LirModule, CompileError> {
    // 1. Extract Markdown blocks
    let extracted = markdown::extract::extract_blocks(source);

    // 2. Build directives
    let directives: Vec<Directive> = extracted
        .directives
        .iter()
        .map(|d| Directive {
            name: d.name.clone(),
            value: d.value.clone(),
            span: d.span,
        })
        .collect();

    // 3. Concatenate all code blocks preserving line numbers
    let mut full_code = String::new();
    let mut current_line = 1;

    for block in extracted.code_blocks.iter() {
        while current_line < block.code_start_line {
            full_code.push('\n');
            current_line += 1;
        }
        full_code.push_str(&block.code);
        let lines_in_block = block.code.chars().filter(|&c| c == '\n').count();
        current_line += lines_in_block;
    }

    if full_code.trim().is_empty() {
        return Ok(LirModule::new("sha256:empty".to_string()));
    }

    // 4. Lex
    let mut lexer = compiler::lexer::Lexer::new(&full_code, 1, 0);
    let tokens = lexer.tokenize()?;

    // 5. Parse
    let mut parser = compiler::parser::Parser::with_edition(tokens, options.edition.clone());
    let (program, parse_errors) = parser.parse_program_with_recovery(directives);
    if !parse_errors.is_empty() {
        return Err(CompileError::Parse(parse_errors));
    }

    // 6. Resolve (collect errors but continue with partial symbol table)
    let (symbols, mut resolve_errors) = compiler::resolve::resolve_partial(&program);
    let mut all_errors: Vec<CompileError> = Vec::new();
    let type_errors = compiler::typecheck::typecheck(&program, &symbols).err();
    let type_errors = match type_errors {
        Some(errs) => {
            let (rest, private_uses) = split_private_uses(errs, &Default::default());
            resolve_errors.extend(private_uses);
            rest
        }
        None => Vec::new(),
    };
    if !resolve_errors.is_empty() {
        all_errors.push(CompileError::Resolve(resolve_errors));
    }

    // 7. Typecheck (run even if resolve had errors, using partial symbol table)
    if !type_errors.is_empty() {
        all_errors.push(CompileError::Type(type_errors));
    }

    // 8. Validate constraints
    if let Err(constraint_errors) = compiler::constraints::validate_constraints(&program) {
        all_errors.push(CompileError::Constraint(constraint_errors));
    }

    // 9. Run optional analysis passes (ownership, typestate, session types)
    all_errors.extend(run_optional_analyses(&program, &symbols, options));

    // If there were any errors, report them all
    if let Some(combined) = CompileError::from_multiple(all_errors) {
        return Err(combined);
    }

    // 10. Lower to LIR
    let (module, _) = lower_safe(&program, &symbols, source, false)?;

    Ok(module)
}

/// Format a compile error with rich diagnostics (colors, source snippets, suggestions).
///
/// This is a convenience function that wraps `diagnostics::format_compile_error`
/// and renders all diagnostics with ANSI colors for terminal display.
pub fn format_error(error: &CompileError, source: &str, filename: &str) -> String {
    diagnostics::format_compile_error(error, source, filename)
        .iter()
        .map(|d| d.render_ansi())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compile_simple() {
        let src = r#"# Test

```lumen
cell main() -> Int
  return 42
end
```
"#;
        let module = compile(src).unwrap();
        assert_eq!(module.cells.len(), 1);
        assert_eq!(module.cells[0].name, "main");
    }

    #[test]
    fn test_compile_with_record() {
        let src = r#"# Test

```lumen
record Point
  x: Int
  y: Int
end
```

```lumen
cell origin() -> Point
  return Point(x: 0, y: 0)
end
```
"#;
        let module = compile(src).unwrap();
        assert_eq!(module.types.len(), 1);
        assert_eq!(module.cells.len(), 1);
    }

    #[test]
    fn test_compile_full_example() {
        let src = r#"@lumen 1
@package "test"

# Hello World

```lumen
record Greeting
  message: String
end
```

```lumen
cell greet(name: String) -> Greeting
  let msg = "Hello, " + name
  return Greeting(message: msg)
end
```
"#;
        let module = compile(src).unwrap();
        assert_eq!(module.types.len(), 1);
        assert_eq!(module.cells.len(), 1);
        assert_eq!(module.version, "1.0.0");
    }

    #[test]
    fn test_compile_raw_collects_multiple_parse_errors() {
        let src = r#"
cell bad1() -> Int
  let x =
  return 1
end

cell bad2(param Int) -> Int
  return param
end

record Broken
  x:
end

cell bad3() -> Int
  return
end
"#;

        let err = compile_raw(src).expect_err("expected parse errors");
        match err {
            CompileError::Parse(errors) => {
                assert!(
                    errors.len() >= 3,
                    "expected at least 3 parse errors, got {}",
                    errors.len()
                );
            }
            other => panic!("expected parse errors, got {:?}", other),
        }
    }

    #[test]
    fn test_compile_markdown_collects_multiple_parse_errors() {
        let src = r#"# Broken

```lumen
cell bad1() -> Int
  let x =
  return 1
end

cell bad2(param Int) -> Int
  return param
end

record Broken
  x:
end

cell bad3() -> Int
  return
end
```
"#;

        let err = compile(src).expect_err("expected parse errors");
        match err {
            CompileError::Parse(errors) => {
                assert!(
                    errors.len() >= 3,
                    "expected at least 3 parse errors, got {}",
                    errors.len()
                );
            }
            other => panic!("expected parse errors, got {:?}", other),
        }
    }

    #[test]
    fn test_deterministic_circular_import_with_entry_module() {
        let mod_a = "import b: *\npub cell fa() -> Int\n  return 1\nend\n";
        let mod_b = "import a: *\npub cell fb() -> Int\n  return 2\nend\n";
        let opts = CompileOptions {
            entry_module: Some("a".to_string()),
            ..Default::default()
        };
        let err = compile_with_imports_and_options(
            mod_a,
            &|name| match name {
                "a" => Some(mod_a.to_string()),
                "b" => Some(mod_b.to_string()),
                _ => None,
            },
            &opts,
        )
        .expect_err("expected circular import error");

        match err {
            CompileError::Resolve(errors) => {
                assert_eq!(errors.len(), 1);
                match &errors[0] {
                    compiler::resolve::ResolveError::CircularImport { module, chain } => {
                        assert_eq!(module, "a");
                        assert_eq!(chain, "a -> b -> a");
                    }
                    other => panic!("expected CircularImport, got {:?}", other),
                }
            }
            other => panic!("expected Resolve error, got {:?}", other),
        }

        // Direct self-import
        let self_mod = "import self_mod: *\npub cell f() -> Int\n  return 1\nend\n";
        let self_opts = CompileOptions {
            entry_module: Some("self_mod".to_string()),
            ..Default::default()
        };
        let self_err = compile_with_imports_and_options(
            self_mod,
            &|name| (name == "self_mod").then(|| self_mod.to_string()),
            &self_opts,
        )
        .expect_err("expected self circular import");
        match self_err {
            CompileError::Resolve(errors) => match &errors[0] {
                compiler::resolve::ResolveError::CircularImport { module, chain } => {
                    assert_eq!(module, "self_mod");
                    assert_eq!(chain, "self_mod -> self_mod");
                }
                other => panic!("expected CircularImport, got {:?}", other),
            },
            other => panic!("expected Resolve error, got {:?}", other),
        }
    }

    #[test]
    fn test_transitive_import_preserves_exports() {
        let leaf = "pub record Item\n  label: String\nend\n";
        let mid = "import leaf: Item\n\npub enum Kind\n  Alpha\nend\n\npub cell make_item(s: String) -> Item\n  return Item(label: s)\nend\n";
        let main = "import mid: make_item, Kind\n\ncell main() -> String\n  let _k: Kind = Alpha\n  return make_item(\"x\").label\nend\n";
        let result = compile_with_imports(main, &|name| match name {
            "leaf" => Some(leaf.to_string()),
            "mid" => Some(mid.to_string()),
            _ => None,
        });
        assert!(
            result.is_ok(),
            "transitive import should succeed: {:?}",
            result.err()
        );
    }

    #[test]
    fn test_pub_const_effect_trait_and_reexport_imports() {
        let consts = "const BASE: Int = 40\npub const ANSWER: Int = BASE + 2\n";
        let effs = "pub effect Ask\n  cell ask() -> Int\nend\n\neffect SecretEff\n  cell ping() -> Int\nend\n";
        let traits = "trait Base\n  cell base_fn(n: Int) -> Int\nend\n\npub trait Sub: Base\n  cell sub_fn(n: Int) -> Int\nend\n";
        let leaf = "pub cell leaf_val() -> Int\n  return 7\nend\n";
        let reexp = "pub import leaf: leaf_val\n";
        let main = r#"import consts: ANSWER as ANS
import effs: Ask as MyAsk
import traits: Sub
import reexp: leaf_val

record Foo
  x: Int
end

impl Sub for Foo
  cell base_fn(n: Int) -> Int
    return n
  end
  cell sub_fn(n: Int) -> Int
    return n + 1
  end
end

cell main() -> Int
  let v = handle
    perform MyAsk.ask()
  with
    MyAsk.ask() =>
      resume(ANS)
  end
  return v + leaf_val()
end
"#;
        let resolver = |name: &str| match name {
            "consts" => Some(consts.to_string()),
            "effs" => Some(effs.to_string()),
            "traits" => Some(traits.to_string()),
            "leaf" => Some(leaf.to_string()),
            "reexp" => Some(reexp.to_string()),
            _ => None,
        };
        let result = compile_raw_with_imports(main, &resolver);
        assert!(
            result.is_ok(),
            "expected const/effect/trait/reexport imports to compile: {:?}",
            result.err()
        );

        // Missing supertrait method should fail even though `Base` wasn't imported directly
        let missing_super = r#"import traits: Sub

record Bar
  x: Int
end

impl Sub for Bar
  cell sub_fn(n: Int) -> Int
    return n
  end
end
"#;
        let err = compile_raw_with_imports(missing_super, &resolver)
            .expect_err("missing supertrait method should fail");
        assert!(
            format!("{err:?}").contains("TraitMissingMethods")
                && format!("{err:?}").contains("base_fn"),
            "expected TraitMissingMethods for base_fn, got: {err:?}"
        );

        // Wrong supertrait method signature should also fail via flattened `method_defs`
        let bad_sig_super = r#"import traits: Sub

record Baz
  x: Int
end

impl Sub for Baz
  cell base_fn(n: String) -> Int
    return 1
  end
  cell sub_fn(n: Int) -> Int
    return n
  end
end
"#;
        let err = compile_raw_with_imports(bad_sig_super, &resolver)
            .expect_err("supertrait signature mismatch should fail");
        assert!(
            format!("{err:?}").contains("TraitMethodSignatureMismatch")
                && format!("{err:?}").contains("base_fn"),
            "expected TraitMethodSignatureMismatch for base_fn, got: {err:?}"
        );

        // Private effect used via wildcard import should be rewritten to PrivateImport
        let priv_eff_wildcard =
            "import effs: *\n\ncell f() -> Int / {SecretEff}\n  return 1\nend\n";
        let err = compile_raw_with_imports(priv_eff_wildcard, &resolver)
            .expect_err("private effect via wildcard should fail");
        assert!(
            format!("{err:?}").contains("PrivateImport")
                && format!("{err:?}").contains("SecretEff"),
            "expected PrivateImport for SecretEff, got: {err:?}"
        );
    }

    #[test]
    fn test_named_field_enum_variant_compile_and_typecheck() {
        // Named-field construction, dot access, record-style destructuring,
        // positional destructuring, and qualified enum paths.
        let src = r#"
enum Node
  Cons(value: Int, next: Node)
  Nil
end

cell sum_named(list: Node) -> Int
  match list
    Cons(value: v, next: rest) -> return v + sum_named(rest)
    Nil -> return 0
  end
end

cell sum_dot(list: Node) -> Int
  match list
    Cons -> return list.value + sum_dot(list.next)
    Nil -> return 0
  end
end

cell sum_qualified(list: Node) -> Int
  match list
    Node.Cons(h, t) -> return h + sum_qualified(t)
    Node.Nil -> return 0
  end
end

cell main() -> Int
  let a = Cons(value: 1, next: Nil)
  let b = Node.Cons(value: 2, next: a)
  return sum_named(b) + sum_dot(b) + sum_qualified(b)
end
"#;
        let module = compile_raw(src).expect("named-field enum program should compile");
        let main_cell = module
            .cells
            .iter()
            .find(|c| c.name == "main")
            .expect("main cell");
        let has_cons_record = main_cell.instructions.iter().any(|i| {
            i.op == compiler::lir::OpCode::NewRecord
                && module.strings.get(i.bx() as usize).map(String::as_str) == Some("Cons")
        });
        assert!(
            has_cons_record,
            "named-field variant Cons should emit NewRecord(\"Cons\") payload"
        );
        let named_union_count = main_cell
            .instructions
            .iter()
            .filter(|i| i.op == compiler::lir::OpCode::NewNamedUnion)
            .count();
        assert_eq!(
            named_union_count, 2,
            "both Cons and Node.Cons named-field constructors should emit NewNamedUnion"
        );
        let positional_union_count = main_cell
            .instructions
            .iter()
            .filter(|i| i.op == compiler::lir::OpCode::NewUnion)
            .count();
        assert_eq!(
            positional_union_count, 1,
            "unit variant Nil should emit NewUnion"
        );

        // Unknown field in named-field enum variant constructor
        let bad_field = r#"
enum Node
  Cons(value: Int, next: Node)
  Nil
end

cell main() -> Node
  return Cons(value: 1, bogus: Nil)
end
"#;
        let err = compile_raw(bad_field).expect_err("unknown variant field should fail");
        assert!(
            format!("{err:?}").contains("UnknownField"),
            "expected UnknownField, got: {err:?}"
        );

        // Wrong field type in named-field enum variant constructor
        let bad_type = r#"
enum Node
  Cons(value: Int, next: Node)
  Nil
end

cell main() -> Node
  return Cons(value: "oops", next: Nil)
end
"#;
        let err = compile_raw(bad_type).expect_err("wrong variant field type should fail");
        assert!(
            format!("{err:?}").contains("Mismatch"),
            "expected Mismatch, got: {err:?}"
        );

        // Unknown field in RecordDestructure match pattern on enum variant
        let bad_destructure = r#"
enum Node
  Cons(value: Int, next: Node)
  Nil
end

cell f(n: Node) -> Int
  match n
    Cons(nope: v) -> return 1
    Nil -> return 0
  end
end
"#;
        let err = compile_raw(bad_destructure).expect_err("unknown destructure field should fail");
        assert!(
            format!("{err:?}").contains("UnknownField"),
            "expected UnknownField, got: {err:?}"
        );
    }

    #[test]
    fn test_aliased_record_constructor_and_reexport() {
        let leaf = "pub record Boxed\n  v: Int\nend\n";
        let mid = "pub import leaf: Boxed as ReBox\n";
        let main = r#"import leaf: Boxed as MyBox
import mid: ReBox

cell main() -> Int
  let a = MyBox(v: 40)
  let b = ReBox(v: 2)
  return a.v + b.v
end
"#;
        let resolver = |name: &str| match name {
            "leaf" => Some(leaf.to_string()),
            "mid" => Some(mid.to_string()),
            _ => None,
        };
        let module = compile_raw_with_imports(main, &resolver)
            .expect("aliased record ctor and re-export should compile");
        let main_cell = module
            .cells
            .iter()
            .find(|c| c.name == "main")
            .expect("main cell");
        let boxed_new_records = main_cell
            .instructions
            .iter()
            .filter(|i| {
                i.op == compiler::lir::OpCode::NewRecord
                    && module.strings.get(i.bx() as usize).map(String::as_str) == Some("Boxed")
            })
            .count();
        assert_eq!(
            boxed_new_records, 2,
            "both MyBox and ReBox constructors should emit NewRecord(\"Boxed\")"
        );
    }

    #[test]
    fn test_cross_module_impl_methods_and_aliases() {
        let cross_defs = r#"
pub record Card
  label: String
end

pub trait Pretty
  cell fmt(c: Card, prefix: String) -> String
end

impl Pretty for Card
  cell fmt(c: Card, prefix: String) -> String
    return prefix + ":" + c.label
  end
end
"#;
        let reexp = "pub import cross_defs: Card as ReCard\n";
        let main = r#"import cross_defs: Card, Pretty
import cross_defs: Card as MyCard
import reexp: ReCard

cell main() -> String
  let c1 = Card(label: "a")
  let c2 = MyCard(label: "b")
  let c3 = ReCard(label: "c")
  return Card.fmt(c1, "q") + MyCard.fmt(c2, "r") + ReCard.fmt(c3, "s")
end
"#;
        let resolver = |name: &str| match name {
            "cross_defs" => Some(cross_defs.to_string()),
            "reexp" => Some(reexp.to_string()),
            _ => None,
        };
        let module = compile_raw_with_imports(main, &resolver)
            .expect("cross-module impl methods should compile");
        let cell_names: Vec<&str> = module.cells.iter().map(|c| c.name.as_str()).collect();
        assert!(
            cell_names.contains(&"Card.fmt"),
            "expected Card.fmt in LIR cells: {cell_names:?}"
        );
        assert!(
            cell_names.contains(&"MyCard.fmt"),
            "expected MyCard.fmt alias in LIR cells: {cell_names:?}"
        );
        assert!(
            cell_names.contains(&"ReCard.fmt"),
            "expected ReCard.fmt alias in LIR cells: {cell_names:?}"
        );
    }
}
