# Lumen #213 Language Conformance Baseline

- **Issue:** `#213` (Language Conformance lane; independent from `#214` / PR `#215`)
- **Base commit:** `7ff2cd7` (`origin/main`)
- **Executable suite:** `rust/lumen-cli/tests/conformance_matrix.rs` (real `lumen check` and `lumen run` execution on deterministic local fixtures; zero network or paid providers)
- **Runtime regressions:** `rust/lumen-runtime/src/vm/vm/mod.rs` (`test_algebraic_effect_*`)

---

## 1. Verification of Open Work `#15` and `#16`

Before planning any compiler-bootstrap or lexer/parser work under `#3`, open PRs `#15` and `#16` were verified via `gh pr view`:

| PR | State | Draft | Labels | Head -> Base | Owner Status (2026-03-12) |
|----|-------|-------|--------|--------------|---------------------------|
| `#15` — `feat(selfhost): self-hosted Lumen lexer — Phase 1 complete (S051–S090)` | `OPEN` | `true` | `needs-decision` | `feat/selfhost-phase9-lexer` -> `fix/wasm-cranelift-ci` | Parked as draft per roadmap: *"self-hosting is tabled for now. Keep branch/PR intact; resume after synthetic direction is defined."* |
| `#16` — `feat(selfhost): self-hosted Lumen Pratt parser — Phase 2 complete (S091–S160)` | `OPEN` | `true` | `needs-decision` | `feat/selfhost-phase9-parser` -> `feat/selfhost-phase9-lexer` | Same owner directive: parked as draft; do not duplicate or rebase self-hosting work under `#3` until synthetic direction is decided. |

---

## 2. Executable Conformance Matrix Summary

The matrix in `rust/lumen-cli/tests/conformance_matrix.rs` exercises real CLI compilation (`lumen check`) and VM execution (`lumen run --no-jit` and default JIT-enabled `lumen run`) across four documented domains:

| Domain | Documented References | Normal Execution Cases | Failure Diagnostic Cases | Status |
|--------|-----------------------|------------------------|--------------------------|--------|
| **Types** | `SPEC.md` §3–4, §7; `docs/reference/types.md`, `declarations.md` | Primitives & collections, `T?` + `?.`/`??`/`!`, `Int \| String` + `is`, `result[T,E]` + `?`, generic records + defaults + `where`, positional-payload enums + `match`, type aliases + `fn` types | Runtime `where` constraint halt, compile-time `IncompleteMatch`, type mismatch, missing record field | 7/7 passing (+3 known-drift repros) |
| **Effects** | `SPEC.md` §9, §11.4; `docs/learn/advanced/effects.md`, `docs/reference/directives/{strict,deterministic}.md` | Declared `/ {emit}`, pure `@deterministic true`, algebraic `effect`/`perform`/`handle`/`resume` (cross-cell args, multi-arg, multi-clause abort, stateful locals, nested delegation, early `return`, strict discharge, JIT parity) | Partial-row `UndeclaredEffect`, missing grant for external `/ {http}`, `@deterministic` rejecting `uuid()`/`timestamp()`, `perform` arg type mismatch, runtime `unhandled effect`, stray `resume` after abort | 7/7 passing (4 flipped FAIL->PASS after fix; +1 known-drift repro) |
| **Markdown Source** | `SPEC.md` §1; `docs/reference/source-model.md` | Multi-block `.lm.md`/`.lumen.md` with prose & ignored non-lumen fences, unfenced `.lm`/`.lumen` + triple-backtick docstrings, 4-backtick nested fences, `@doc_mode true`, directives inside/outside fences | Original-line fidelity on `.lm.md` type error, `unterminated markdown block` on unclosed fence, prose-only module `undefined cell: main` on run | 5/5 passing (+1 known-drift repro) |
| **Module Handling** | `SPEC.md` §4.12, §12; `docs/reference/source-model.md`, `declarations.md` | Named imports, aliased cell imports (`as`), wildcard imports (`*`), `pub enum`/`pub type` imports, simple transitive cell import, dotted paths (`pkg.sub`), directory modules (`mod.lumen.md`, `main.lumen`), mixed extensions | Explicit & wildcard `PrivateImport`, `ModuleNotFound`, `ImportedSymbolNotFound`, `CircularImport` | 4/4 passing (+2 known-drift repros) |

---

## 3. First Confirmed High-Impact Drift Fixed (Scoped Slice 1)

### Issue: End-to-end Algebraic Effects (`effect` / `perform` / `handle` / `resume`)

**Spec references:** `SPEC.md` §9.2 (lines 1185–1271), `README.md` (lines 120–137).

**Reproduced failures on baseline `7ff2cd7`:**
1. **Handler parameters failed to compile:** The canonical `SPEC.md` §9.2 example (`http.get(url) => resume("mock response for " + url)`) failed `lumen check` with `UNDEFINED VARIABLE: I cannot find a variable named url` (`typecheck.rs` never bound `handler.params` in scope; `lower.rs` never allocated/bound them; VM `OpCode::Perform` never copied arguments).
2. **Cross-cell `perform` silently skipped handlers:** Calling a helper cell that performed an effect (`let x = perform Ask.val(); return x + 1`) crashed at runtime (`arithmetic on non-numeric types: null (Null) and 1 (Int)`), because VM `OpCode::Perform` mutated `frames[scope.frame_idx].ip` without truncating `self.frames` and then reloaded `self.frames.last()` (still the callee frame).
3. **Multi-clause / aborting handlers fell through into the next clause:** A non-resuming clause (`Fail.abort(msg) => "caught:" + msg`) followed by `Fail.other() => resume("other")` executed the next clause and returned `"unreachable:other"`, because `lower.rs` neither stored abort values into `dest` nor jumped past remaining clauses, and nested `handle` blocks corrupted `effect_handler_metas` indexing.
4. **Handled effects were not discharged by `handle`:** Under `@strict true`, a cell wrapping `helper() -> Int / {Ask}` in `handle ... with Ask.number() => resume(41) end` still failed with `UndeclaredEffect` / `EffectContractViolation` for `ask`.
5. **Optimizer/liveness hazards on effect opcodes:** `lower.rs` treated `OpCode::Perform` and `OpCode::Resume` as reading only `a` (missing perform args `a+1..` and resume value `b`), and `hoist_loop_invariants` re-encoded `OpCode::HandlePush` (`abx`) with `Instruction::sax`.

**Scoped fix applied:**
- `rust/lumen-compiler/src/compiler/lir.rs`: Added `#[serde(default)] param_base: Option<u8>` and `#[serde(default)] group_offset: u8` to `LirEffectHandlerMeta` (backwards-compatible with existing LIR JSON and hand-assembled bytecode tests).
- `rust/lumen-compiler/src/compiler/regalloc.rs`: Added `RegAlloc::clear_free_temps()` so inline handler temporaries cannot alias live body temporaries across in-frame `perform`/`resume`.
- `rust/lumen-compiler/src/compiler/resolve.rs`: Discharged handled effect names from `HandleExpr` body in `collect_expr_call_requirements`, `collect_expr_effect_evidence`, and `infer_expr_effects`.
- `rust/lumen-compiler/src/compiler/typecheck.rs`: Checked `Perform` arguments and return type against declared `effect` operations in `symbols.cells`; scoped and bound `handler.params` (inferring types from declared effect ops when unannotated) and inferred `HandleExpr` body type.
- `rust/lumen-compiler/src/compiler/lower.rs`: Fixed `is_block_boundary`, `instr_reads_reg`, and `hoist_loop_invariants` for `HandlePush`/`Perform`/`Resume`; tracked `(push_idx, meta_idx)` per clause (fixing nested `handle` metadata corruption); allocated & bound `handler.params`; captured abort values into `dest`; emitted `HandlePop(1)` + `Jmp after_handlers` on abort.
- `rust/lumen-runtime/src/vm/vm/mod.rs`: Unwound `frames`, `effect_handlers` (by `scope_base`), and `register_top` in `OpCode::Perform`; copied `perform` args to `param_base`; used a stack of `SuspendedContinuation`s (enabling nested handler delegation) that snapshots callee registers strictly above the handler frame (preserving mutated handler-frame locals across `resume`); added `HandlePop(1)` abort cleanup and `OpCode::Return` cleanup for early returns out of `handle` blocks.

**Regression coverage:**
- `rust/lumen-cli/tests/conformance_matrix.rs`: `effects_algebraic_spec_cross_cell_with_arg_and_resume`, `effects_algebraic_multi_clause_abort_stateful_and_nested_handlers`, `effects_algebraic_discharge_under_strict_and_arg_type_diagnostic`, `effects_algebraic_unhandled_and_stray_resume_runtime_diagnostics` (4/4 passing; verified in both `--no-jit` and default JIT-enabled CLI modes).
- `rust/lumen-runtime/src/vm/vm/mod.rs`: `test_algebraic_effect_cross_cell_args_and_resume`, `test_algebraic_effect_abort_does_not_fall_through_or_leak_continuation`, `test_algebraic_effect_stateful_handler_preserves_locals_across_resumes` (3/3 passing).

---

## 4. Documented Actual Limitations & Remaining Confirmed Drifts

All items below were reproduced on clean `main` (`7ff2cd7`). Items with runnable characterization tests in `rust/lumen-cli/tests/conformance_matrix.rs` are marked with their test name.

| # | Domain | Source / Doc Reference | Expected Behavior | Observed Behavior on `main` | Runnable Repro / Code Location |
|---|--------|------------------------|-------------------|-----------------------------|-------------------------------|
| L1 | Types | `docs/reference/types.md:85-91`, `SPEC.md` §7.1 | `match v` on `v: Int \| String` accepts typed arms `n: Int -> ...`, `s: String -> ...` | Fails `lumen check`: `expected Int, got Int \| String` (compatibility check direction reversed in `bind_match_pattern`) | `known_drift_union_typed_match_rejected_in_typechecker`; `rust/lumen-compiler/src/compiler/typecheck.rs:1654` |
| L2 | Types | `docs/reference/types.md:148-151`, `docs/reference/declarations.md:76-96` | Named-field enum variants (`MyOk(value: Int)`) construct and destructure payload (`42`) | Compiles cleanly, returns `null` at runtime | `known_drift_named_enum_variant_payload_evaluates_to_null` |
| L3 | Types | `README.md:98`, `docs/reference/source-model.md:202` | Record constraint `email: String where email.contains("@")` validates or is rejected cleanly at compile time | Compiles without error, then crashes VM (`cannot call Null`) because `constraints.rs` only inspects `Expr::Ident` callees and lowering emits `GetIndex` on `String` | `known_drift_where_method_call_crashes_at_runtime`; `rust/lumen-compiler/src/compiler/constraints.rs:81` |
| L4 | Types | `SPEC.md` §2.4, `docs/reference/types.md:13` | Hex bytes literal `b"4869"` evaluates to `Bytes` of length 2 | Lexer decodes `[0x48, 0x69]`, but `lower.rs` lowers `Expr::BytesLit` to `Constant::String("4869")` (`type_of == "String"`, `length == 4`) | `known_drift_bytes_literal_lowers_to_hex_string`; `rust/lumen-compiler/src/compiler/lower.rs:4756-4762` |
| L5 | Effects | `SPEC.md` §4.10, §9.2 (lines 1274–1283) | Top-level `handler MockDb ... end` provides default effect implementation when no inline `handle` is installed | Compiles cleanly, fails at runtime with `unhandled effect: database.query` (top-level handlers are not wired into VM `Perform` dispatch) | `known_drift_top_level_handler_unhandled_at_runtime`; `rust/lumen-runtime/src/vm/vm/mod.rs` (`OpCode::Perform`) |
| L6 | Effects | `docs/reference/directives/strict.md:25-33`, `docs/learn/advanced/effects.md:101-110` | Under `@strict true`, a cell omitting `/ { ... }` that calls an effectful cell reports `UndeclaredEffect` | Omitted effect rows (`declared.is_empty()`) silently infer effects; `UndeclaredEffect` is only raised when a non-empty effect row is explicitly declared | `rust/lumen-compiler/src/compiler/resolve.rs:3609-3628` |
| L7 | Markdown | `docs/reference/source-model.md:115-125` | Non-lumen fences (` ```python `, ` ````markdown `) are completely ignored by extraction | `extract_blocks` only tracks `in_fence` for `lumen`/`lm` blocks, so `@deterministic true` inside ` ```python ` leaks into directives and ` ```lumen ` inside ` ````markdown ` is extracted as code | `known_drift_markdown_non_lumen_fence_leaks_directive`; `rust/lumen-compiler/src/markdown/extract.rs:65-103` |
| L8 | Modules | `SPEC.md` §12 | Transitive imports (`main` -> `mid` -> `leaf`) export `mid`'s public symbols even when `mid` uses types/cells imported from `leaf` | `compile_with_imports_internal` re-runs standalone `resolve(&imported_program)` without `mid`'s imports, swallows `Err` via `if let Ok(...)`, and silently drops all exports of `mid` | `known_drift_transitive_import_drops_exports_when_mid_imports_record`; `rust/lumen-compiler/src/lib.rs:451-458` |
| L9 | Modules | `SPEC.md` §4.4, §12 | `pub const ANSWER: Int = 42` can be imported from another module | Fails with `imported symbol 'ANSWER' not found in module` (`lib.rs` only imports `cells`, `types`, and `type_aliases`; omits `consts`, `effects`, `traits`) | `known_drift_pub_const_import_not_found`; `rust/lumen-compiler/src/lib.rs:460-546` |
| L10 | Modules | `SPEC.md` §12.3, `examples/import_test/circular_a.lm.md` | Circular import diagnostic reports deterministic cycle chain (`a -> b -> a`) | `compilation_stack` is an unordered `HashSet<String>` and does not seed the root module, yielding non-deterministic / duplicated chains (`circular_a -> circular_b -> circular_b`) | `rust/lumen-compiler/src/lib.rs:282, 378-385` |
| L11 | Docs / Spec Parity | `README.md:124-137`, `docs/reference/source-model.md:134,138`, `docs/reference/declarations.md:332-338`, `SPEC.md` §12.2 | Documented snippets match implemented syntax and resolution order | `README.md` uses non-existent `Unit`/`unit` and top-level `handle ... -> ...`; `source-model.md` uses `export cell` instead of `pub cell`; `SPEC.md` §12.2 / `declarations.md` list `.lm.md` before `.lm` whereas `module_resolver.rs` checks `.lm`, `.lumen`, `.lm.md`, `.lumen.md` | `README.md`, `docs/reference/source-model.md`, `docs/reference/declarations.md`, `SPEC.md`, `rust/lumen-cli/src/module_resolver.rs:89-102` |

### Offline `examples/*.lm.md` Execution Baseline (`7ff2cd7`)

All 30 top-level `examples/*.lm.md` files pass `lumen check` (matching CI's `mise run examples` job). Running the 22 offline (non-tool) examples + `examples/import_test/main.lm.md` via `lumen run` confirms Issue `#213`'s finding that type-checking alone misses runtime failures:

- **Passing execution (16):** `calculator`, `data_pipeline`, `expect_schema`, `fibonacci`, `hello`, `intrinsics_test`, `language_features`, `math_lib`, `record_validation`, `role_interpolation`, `role_repro`, `string_utils`, `syntax_sugar`, `todo_manager`, `typecheck_pass`, `where_constraints`, plus `import_test/main`.
- **No `main` cell (1, expected for test demo):** `tests_demo.lm.md` (designed for `lumen test`).
- **Runtime failure / wrong output / infinite loop (5):**
  - `examples/linked_list.lm.md`: crashes at runtime (`arithmetic on non-numeric types: 1 (Int) and null (Null)`) due to named-field enum payload / `.next` access (L2).
  - `examples/sorting.lm.md`: passes `lumen check`, then crashes at runtime (`undefined cell: get` inside `is_sorted`).
  - `examples/state_machine.lm.md`: prints `speed: null` and `After red light: null` (tuple-style `.0` enum payload access + nested match result).
  - `examples/task_tracker.lm.md`: hangs (infinite loop: `let i = i + 1` shadows loop variable instead of `let mut i` + `i = i + 1`).
  - `examples/text_analyzer.lm.md`: hangs (infinite loop: same `let i = i + 1` shadowing pattern).

---

## 5. Proposed Independent Follow-On Slices

Each slice below is scoped for a small, self-contained PR independent of `#214` / PR `#215` and tabled self-hosting (`#15`, `#16`):

1. **Slice 2 — Markdown Fence Isolation (`extract.rs`) [L7]:** Track non-lumen opening/closing fences in `extract_blocks` so directives and nested code fences inside non-lumen blocks (e.g., ` ```python `, ` ````markdown `) are ignored; promote `known_drift_markdown_non_lumen_fence_leaks_directive`.
2. **Slice 3 — Module Import Symbol Propagation, `pub const`, and Deterministic Cycles (`lib.rs`) [L8, L9, L10]:** Return resolved `SymbolTable` from recursive `compile_with_imports_internal` (eliminating the broken standalone re-resolve), import `pub const` / `pub effect` / `pub trait`, and replace `HashSet<String>` cycle stack with an ordered `Vec<String>` seeded with the entry module; promote L8/L9 characterization tests and assert deterministic cycle chains.
3. **Slice 4 — Type System Conformance: Union Typed Match, `BytesLit`, Named Enum Payloads, and `where` Validation (`typecheck.rs`, `lower.rs`, `constraints.rs`) [L1, L2, L3, L4]:** Fix reversed `Pattern::TypeCheck` compatibility in `bind_match_pattern`, emit real `Value::Bytes` for `Expr::BytesLit`, reject or properly lower method calls in `where` constraints, and either implement named-field enum destructuring or diagnose unsupported syntax at compile time.
4. **Slice 5 — Effect System Polish: Top-Level `handler` Dispatch & `@strict` Omitted-Row Policy (`resolve.rs`, `vm/vm/mod.rs`) [L5, L6]:** Decide and align `@strict true` omitted-row behavior with docs (`SPEC.md` §9.1 vs `docs/reference/directives/strict.md`), and wire top-level `handler` declarations into VM `Perform` fallback (or clearly document as declaration-only).
5. **Slice 6 — Offline Example Execution Gate & Doc Drift Alignment (`examples/`, `README.md`, `docs/reference/`, `SPEC.md`) [L11]:** Fix the 5 broken/hanging offline examples (`linked_list`, `sorting`, `state_machine`, `task_tracker`, `text_analyzer`), add a deterministic offline execution check alongside `scripts/check-examples.sh`, and reconcile `README.md` / `source-model.md` / `declarations.md` / `SPEC.md` syntax and resolution-order docs (leaving docs playground and WASM UX untouched for `#214`).
