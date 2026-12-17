# Lumen #213 Language Conformance Baseline

- **Issue:** `#213` (Language Conformance lane; independent from `#214` / PR `#215`)
- **Base commit:** `7ff2cd7` (`origin/main`)
- **Executable suite:** `rust/lumen-cli/tests/conformance_matrix.rs` (34 tests; real `lumen check`, `lumen run --no-jit`, and default JIT-enabled `lumen run` execution on deterministic local fixtures; zero network or paid providers)
- **Runtime regressions:** `rust/lumen-runtime/src/vm/vm/mod.rs` (`test_algebraic_effect_*`, `test_resume_bytecode_outside_handler_errors`)
- **Cross-surface parity:** `rust/lumen-lsp/tests/stdio.rs` (`lsp_diagnostics_parity_for_algebraic_effects_and_where_constraints`) and `rust/lumen-wasm/src/lib.rs` (`wasm_parity_*`, verified on host tests and `wasm32-unknown-unknown` target)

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
| **Types** | `SPEC.md` §3–4, §7; `docs/reference/types.md`, `declarations.md` | Primitives, real `Bytes` literals (`b"4869"` equality, indexing, truthiness, intrinsics, `comptime`), collections, `T?` + `?.`/`??`/`!`, `Int \| String` + `is` + union typed `match` (`Int`, `String`, `Null`, `Point`, `Color`, `list[Int]`, `Bytes`, aliases), `result[T,E]` + `?`, generic records + defaults + `where` (`contains(...)`, unary `-`), positional & named-field enums + qualified patterns + dot access (`examples/linked_list.lm.md`), type aliases + `fn` types (JIT on/off + LSP + WASM parity) | Runtime `where` constraint halt, runtime OOB bytes indexing, compile-time `ConstraintError` on method-call/arity/local-record `where`, impossible union typed match arm & `MatchExpr` scope isolation, named-enum unknown/missing/wrong-type field & exhaustiveness, compile-time `IncompleteMatch`, type mismatch, missing record field | 10/10 passing (L1, L2, L3, L4 fixed) |
| **Effects** | `SPEC.md` §9, §11.4; `docs/learn/advanced/effects.md`, `docs/reference/directives/{strict,deterministic}.md` | Declared `/ {emit}`, pure `@deterministic true`, algebraic `effect`/`perform`/`handle`/`resume` (cross-cell args, multi-arg, multi-clause abort, conditional `if ... then resume(...) else ...`, `match`/`if` tails, contextual keyword clauses like `State.set(v)`, stateful locals, live-temp pinning, tail calls & `break` inside `handle`, closures with `handle`, nested two-op outer+inner handlers, exact lexical scope, method calls inside clauses, early `return`, strict discharge, JIT on/off + LSP + WASM parity) | Partial-row `UndeclaredEffect`, missing grant for external `/ {http}`, `@deterministic` rejecting `uuid()`/`timestamp()`, two-op partial handler retention (direct, helper, `defer`, `StringInterp`, handler self-escape, closure escape, runtime unhandled op), perform/clause arity & param type mismatches, duplicate handler clauses, wrong effect casing & unknown op on declared effect, wrong-type abort (`if`/`match`/`when`) & resume, out-of-scope `resume(...)` (including annotated lambdas), non-tail `resume(...)`, runtime VM arity guard & native HOF boundary guard, malformed effect syntax | 11/11 passing (+1 known-drift repro) |
| **Markdown Source** | `SPEC.md` §1; `docs/reference/source-model.md` | Multi-block `.lm.md`/`.lumen.md` with prose & ignored non-lumen fences (backtick, tilde, 4-backtick nested markdown), unfenced `.lm`/`.lumen` + triple-backtick docstrings, 4-backtick nested lumen fences, `@doc_mode true`, directives inside/outside fences (JIT on/off + LSP + WASM parity) | Original-line fidelity on `.lm.md` type error (including after closed non-lumen fences), `unterminated markdown block` on unclosed lumen fence, prose-only module `undefined cell: main` on run | 6/6 passing (L7 fixed) |
| **Module Handling** | `SPEC.md` §4.12, §12; `docs/reference/source-model.md`, `declarations.md` | Named imports, aliased imports (`as`), wildcard imports (`*`), `pub enum`/`pub type`/`pub const`/`pub effect`/`pub trait` imports, `pub import` re-exports, transitive record/enum exports, diamond imports, `LirModule::merge` string/tool/lambda remapping, dotted paths (`pkg.sub`), directory modules (`mod.lumen.md`, `main.lumen`), mixed extensions (JIT on/off + LSP/WASM decl parity) | Explicit & wildcard `PrivateImport` (cells, types, consts, effects, traits), imported trait missing supertrait method & signature mismatch, `ModuleNotFound`, `ImportedSymbolNotFound`, deterministic `CircularImport` (2-way & 3-way) | 6/6 passing (L8, L9, L10 fixed) |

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
- `rust/lumen-cli/tests/conformance_matrix.rs`: `effects_algebraic_spec_cross_cell_with_arg_and_resume`, `effects_algebraic_multi_clause_abort_stateful_and_nested_handlers`, `effects_algebraic_discharge_under_strict_and_arg_type_diagnostic`, `effects_algebraic_unhandled_and_stray_resume_runtime_diagnostics`, `effects_algebraic_two_op_partial_handler_with_and_without_outer`, `effects_algebraic_arity_and_clause_signature_validation`, `effects_algebraic_abort_resume_types_scope_and_malformed_inputs`, `effects_algebraic_soundness_hardening_regressions`, and `types_records_defaults_generics_and_where_constraints` (verified in both `--no-jit` and default JIT-enabled CLI modes).
- `rust/lumen-runtime/src/vm/vm/mod.rs`: `test_algebraic_effect_cross_cell_args_and_resume`, `test_algebraic_effect_abort_does_not_fall_through_or_leak_continuation`, `test_algebraic_effect_stateful_handler_preserves_locals_across_resumes`, `test_algebraic_effect_two_op_with_and_without_outer_handler`, `test_algebraic_effect_runtime_arity_mismatch_rejected`, `test_resume_bytecode_outside_handler_errors`, and `test_algebraic_effect_outer_abort_truncates_inner_continuations` (7/7 passing).
- `rust/lumen-lsp/tests/stdio.rs`: `lsp_diagnostics_parity_for_algebraic_effects_and_where_constraints` (real `lumen-lsp` stdio `publishDiagnostics` parity on valid two-operation nested handlers and 13 error cases).
- `rust/lumen-wasm/src/lib.rs`: `wasm_parity_algebraic_effects_two_op_with_and_without_outer` and `wasm_parity_wrong_abort_resume_arity_signature_and_where_constraint` (real `lumen_wasm::check`/`run` host tests plus `wasm32-unknown-unknown` target check).

### Follow-Up Hardening (PR #216 Review Block & `L3` Constraint Crash Fix)

Addressing independent release review findings and subsequent solver/lowering/QA audit blockers on algebraic effect soundness plus the documented `L3` runtime crash:

1. **Operation-level partial effect handling and exact scope (`resolve.rs`):** Replaced coarse effect-name discharge (`HashSet<String>`) with exact `(effect_name, operation)` tracking (`HandledOps = BTreeSet<(String, String)>`). A `perform E.op` is discharged only when `(E, op)` is handled with matching case; regular callee effect rows are discharged only when every declared operation of `E` is handled (`is_effect_completely_handled`), while direct `ToolCall`/tool-alias calls are never falsely discharged. Handler clause bodies are checked in the enclosing `handled_ops` scope (not self-discharging); `Expr::Lambda` and `Stmt::Defer` reset `handled_ops`; and `StringInterp`, `Break.value`, `AssignTarget::Index`/`Field`, and `RangeExpr` are walked consistently across all three effect walkers.
2. **Arity, clause signatures, abort/resume types, and conditional tails (`typecheck.rs`, `lower.rs`, `regalloc.rs`):**
   - `lookup_declared_effect_op` matches only declared `effect` blocks and rejects wrong effect casing and unknown operations.
   - `Expr::Perform` checks exact argument count (`TypeError::ArgCount`) and per-argument type compatibility.
   - `Expr::HandleExpr` rejects duplicate `(Effect, op)` clauses, validates clause parameter counts and explicit parameter annotations, enforces tail-only `resume(...)` against `resume_type_stack` (always checking `Expr::Lambda` bodies even with explicit `-> T` annotations so escaped lambda `resume(...)` is rejected statically), checks `return` statements against `current_return_type`, and unifies every non-resuming abort path (`Stmt::Expr`, `Stmt::If`, `Stmt::Match`, `Expr::IfExpr`, `Expr::MatchExpr`, `Expr::WhenExpr`, `Expr::BlockExpr`, and empty clauses/bodies) with match exhaustiveness checks.
   - `lower.rs` pins live temporaries (`regalloc.rs::pin_live_temps`/`unpin_live_temps`) so `free_statement_temps()` cannot clobber `dest` or suspended body temps across same-frame `resume`, disables `OpCode::TailCall` when `handle_depth > 0`, emits LIFO `HandlePop`s when `break`/`continue` crosses active `handle` boundaries, preserves `effect_handler_metas` and free-variable captures inside `Expr::Lambda`, lowers `handle`/`match` tails via `lower_branch_as_tail` with binding snapshots, deduplicates effect/op string constants, and guards encoding limits.
3. **Runtime VM soundness & parser lookahead (`lower.rs`, `vm/vm/mod.rs`, `parser.rs`):**
   - `lower.rs` loads `Constant::Int(args.len())` into `Perform`'s `dest` register and sets `param_base: Some(...)` for every compiled handler clause (including 0-arg clauses).
   - `vm/vm/mod.rs` enforces exact runtime argument counts and register-window bounds in `OpCode::Perform`, rejects `Perform` across re-entrant native higher-order builtin boundaries (`scope.frame_idx < limit`), records `suspended_cont_base` so outer aborts (`HandlePop 1`) truncate abandoned inner continuations, runs unified `cleanup_frame_effects` on every frame exit (`Return`, `TailCall` JIT fast path, `Halt`, `fail_current_future`, fall-off-end), and uses bounds-checked constant/slice accesses.
   - `parser.rs::is_effect_handler_start` accepts contextual-keyword effect/operation names (e.g., `State.set(v) => ...`) via `can_be_ident` while requiring a matching `)` followed by `=>` so method calls such as `buf.append(msg)` inside clauses are not misparsed as new handler arms.
4. **`L3` record `where` constraint VM crash fix (`constraints.rs`):** Rejected non-ident call targets like `email.contains("@")` at compile time with `ConstraintError::Invalid`, extended validation recursively to `Stmt::LocalRecord`, removed non-existent `"is_valid_email"` and `BinOp::Compose`, enforced exact arities for `length`/`count` (1) and `matches`/`contains`/`starts_with`/`ends_with` (2), and enabled unary `-` in `where` constraints.

### Slice 2 — Markdown Fence Isolation (`extract.rs`) [L7 Fixed]

- Replaced `in_fence: bool` in `rust/lumen-compiler/src/markdown/extract.rs` with a CommonMark §4.5 3-state fence machine (`FenceState::None`, `FenceState::Lumen`, `FenceState::Ignored`) supporting 3+ backtick or tilde fences, 0–3 leading spaces, backtick info-string validation (preventing inline `` ```foo``` `` from opening a fence), and closing fences with matching character and length `>= opening_len`.
- Non-lumen fences (` ```python `, ` ~~~yaml `, ` ````markdown `, bare fences) no longer leak `@directive` lines, no longer extract nested ` ```lumen ` blocks, and no longer trigger the unfenced-source fallback; fixed `byte_offset` drift across closing fences.
- Promoted `markdown_non_lumen_fence_isolation_ignores_directives_and_nested_blocks` into Section 3 of `conformance_matrix.rs` (JIT on/off), added 10 unit tests in `extract.rs`, and verified LSP (`stdio.rs`) and WASM (`lumen-wasm/src/lib.rs`) parity.

### Slice 3 — Module Import Symbol Propagation, `pub const`/`pub effect`/`pub trait`, Deterministic Cycles & `LirModule::merge` Remapping [L8, L9, L10 Fixed]

- **Unified import pipeline & `ModuleExports` (`lib.rs`, `L8`):** Unified markdown and raw import compilation into `compile_with_imports_internal` returning `CompiledModule { module, exports }`, eliminating the broken standalone re-parse/re-resolve that silently dropped transitive exports when an intermediate module imported a type from a leaf module. `ModuleExports` collects only top-level declared items plus `pub import` re-exports (preventing private transitive leaks and diamond collisions).
- **`LirModule::merge` instruction remapping (`lir.rs`):** Fixed cross-module bytecode corruption where `LirModule::merge` built `string_remap` without applying it — now remaps `NewRecord`, `IsVariant`, `Schema`, `GetField`, `SetField` string indices, `ToolCall` tool indices, and `Closure`/`Spawn` cell indices (uniquifying colliding `<lambda/...>`/`<compose/...>` names) and deduplicates `addons`.
- **`pub const`, `pub effect`, `pub trait` imports (`ast.rs`, `parser.rs`, `resolve.rs`, `typecheck.rs`, `lower.rs`, `lib.rs`, `fmt.rs`, `L9`):** Added `is_pub` to `ConstDeclDef`/`EffectDecl` and `ConstInfo`/`EffectInfo`/`TraitInfo`, wired named/aliased/wildcard imports and private visibility enforcement (including `UndefinedTrait`, `MissingEffectGrant`, `UndeclaredEffect`, and `private_imports` checks), expanded intra-module const references on export so imported consts cannot capture caller locals, preserved canonical `EffectInfo.name` for runtime VM dispatch of aliased effects, flattened supertrait methods and validated imported trait signatures via `table.traits`, and updated `lumen fmt` to emit `pub ` on `pub const`/`pub effect`.
- **Deterministic cycle diagnostics (`lib.rs`, `module_resolver.rs`, `bin/lumen.rs`, `L10`):** Replaced `HashSet<String>` `compilation_stack` with ordered `Vec<String>` seeded from `CompileOptions::entry_module` (populated via `ModuleResolver::entry_module_name`), guaranteeing deterministic `"cycle_a -> cycle_b -> cycle_a"` and multi-hop cycle chains.
- Promoted `modules_transitive_record_exports_diamond_and_lir_merge_remapping` and `modules_pub_const_pub_effect_and_pub_trait_imports_execute` into Section 4 of `conformance_matrix.rs` (JIT on/off), tightened deterministic cycle assertions, and verified LSP/WASM syntax parity.

### Slice 4a — Union Typed Match & Real `Bytes` Literals [L1, L4 Fixed]

- **Union typed match (`typecheck.rs`, `lower.rs`, `vm/vm/mod.rs`, `L1`):** Replaced the reversed assignability check in `bind_match_pattern` (`Pattern::TypeCheck`) with symmetric `types_overlap` (accepting narrowing on unions while rejecting disjoint types and `Int` vs `Float`); preserved union/any annotations on `Stmt::Let`; added scope isolation and arm unification in `Expr::MatchExpr`; expanded `lower_match_pattern` (`emit_type_expr_check`) to handle `Null`, `List`, `Map`, `Set`, `Tuple`, `Fn`, `Result`, `Union`, and type aliases (checking before moving into bindings) plus arm binding snapshots in `Stmt::Match`; updated VM `OpCode::Is` to match `"Any"`, `"Result"`, and declared enum type names via `self.types`.
- **Real `Bytes` literals (`lir.rs`, `lower.rs`, `typecheck.rs`, `codegen/{lower,jit,wasm}.rs`, `vm/{values,vm/mod,vm/intrinsics}.rs`, `L4`):** Added `Constant::Bytes(Vec<u8>)` across LIR, lowering, `comptime` folding, VM `LoadK`, and Cranelift/WASM codegen (excluding `Constant::Bytes` from experimental JIT for clean VM fallback); implemented `Value::Bytes` equality (`PartialEq` and `values_equal`), truthiness, negative/bounds-checked `GetIndex`, `Schema`/`validate_schema`, and `is_empty`/`count`/`slice`/`hash` intrinsics.
- Promoted `types_union_typed_match_and_type_narrowing_execute` and `types_bytes_literals_indexing_equality_and_intrinsics_execute` into Section 1 of `conformance_matrix.rs` (JIT on/off) and added LSP (`stdio.rs`) and WASM (`lumen-wasm/src/lib.rs`) parity regressions.

### Slice 4b — Named-Field Enum Variant Payloads & Slice 3 QA Follow-Ups [L2 Fixed]

- **Named-field enum payloads (`ast.rs`, `parser.rs`, `typecheck.rs`, `lower.rs`, `vm/{vm/mod,values}.rs`, `fmt.rs`, `L2`):** Added `EnumVariant.fields: Vec<(String, TypeExpr)>` preserving named payload fields through parsing and `lumen fmt`; added full typechecking for bare and qualified enum variant constructors, named/shorthand/open/positional/qualified destructuring patterns (`Node.Cons`, `Node.Nil`), exhaustiveness tracking, and enum field dot access (`list.value`, `list.next`). Lowered named-field variants as `Value::Record` payloads inside `Value::Union` (order-independent equality, clean `as_string_resolved` display without double-wrapping, and `OpCode::GetField`/`OpCode::GetIndex` union field & `.0`/tuple indexing). This also resolves the runtime crash in `examples/linked_list.lm.md` (`Length: 3`, `Sum: 60`).
- **Slice 3 QA follow-ups (`lib.rs`, `typecheck.rs`, `lower.rs`):** Fixed aliased record constructors (`import leaf: Item as LocalItem`, `pub import leaf: Item as ReItem`) to emit `NewRecord` with canonical record names, and propagated cross-module `impl` methods attached to exported `pub` types (`RemoteCard.tag`, `RCard.render`).
- Promoted `types_named_enum_variant_payloads_and_qualified_patterns_execute` into Section 1 of `conformance_matrix.rs` (including real `examples/linked_list.lm.md` execution on JIT off & on), updated `todo3_probe_callsite_typecheck_enum_variant`, and added LSP (`stdio.rs`) and WASM (`lumen-wasm/src/lib.rs`) parity tests.

---

## 4. Documented Actual Limitations & Remaining Confirmed Drifts

All items below were reproduced on clean `main` (`7ff2cd7`). Items with runnable characterization tests in `rust/lumen-cli/tests/conformance_matrix.rs` are marked with their test name. *(Note: `L1`, `L2`, `L3`, `L4`, `L7`, `L8`, `L9`, and `L10` have been resolved in Section 3 above; existing IDs `L1`–`L11` are preserved for traceability.)*

| # | Domain | Source / Doc Reference | Expected Behavior | Observed Behavior on `main` | Runnable Repro / Code Location |
|---|--------|------------------------|-------------------|-----------------------------|-------------------------------|
| L5 | Effects | `SPEC.md` §4.10, §9.2 (lines 1274–1283) | Top-level `handler MockDb ... end` provides default effect implementation when no inline `handle` is installed | Compiles cleanly, fails at runtime with `unhandled effect: database.query` (top-level handlers are not wired into VM `Perform` dispatch) | `known_drift_top_level_handler_unhandled_at_runtime`; `rust/lumen-runtime/src/vm/vm/mod.rs` (`OpCode::Perform`) |
| L6 | Effects | `docs/reference/directives/strict.md:25-33`, `docs/learn/advanced/effects.md:101-110` | Under `@strict true`, a cell omitting `/ { ... }` that calls an effectful cell reports `UndeclaredEffect` | Omitted effect rows (`declared.is_empty()`) silently infer effects; `UndeclaredEffect` is only raised when a non-empty effect row is explicitly declared | `rust/lumen-compiler/src/compiler/resolve.rs:3609-3628` |
| L11 | Docs / Spec Parity | `README.md:124-137`, `docs/reference/source-model.md:134,138`, `docs/reference/declarations.md:332-338`, `SPEC.md` §12.2 | Documented snippets match implemented syntax and resolution order | `README.md` uses non-existent `Unit`/`unit` and top-level `handle ... -> ...`; `source-model.md` uses `export cell` instead of `pub cell`; `SPEC.md` §12.2 / `declarations.md` list `.lm.md` before `.lm` whereas `module_resolver.rs` checks `.lm`, `.lumen`, `.lm.md`, `.lumen.md` | `README.md`, `docs/reference/source-model.md`, `docs/reference/declarations.md`, `SPEC.md`, `rust/lumen-cli/src/module_resolver.rs:89-102` |

### Offline `examples/*.lm.md` Execution Baseline (`7ff2cd7`)

All 30 top-level `examples/*.lm.md` files pass `lumen check` (matching CI's `mise run examples` job). Running the 22 offline (non-tool) examples + `examples/import_test/main.lm.md` via `lumen run` confirms Issue `#213`'s finding that type-checking alone misses runtime failures:

- **Passing execution (17):** `calculator`, `data_pipeline`, `expect_schema`, `fibonacci`, `hello`, `intrinsics_test`, `language_features`, `linked_list` *(fixed by L2)*, `math_lib`, `record_validation`, `role_interpolation`, `role_repro`, `string_utils`, `syntax_sugar`, `todo_manager`, `typecheck_pass`, `where_constraints`, plus `import_test/main`.
- **No `main` cell (1, expected for test demo):** `tests_demo.lm.md` (designed for `lumen test`).
- **Runtime failure / wrong output / infinite loop (4):**
  - `examples/sorting.lm.md`: passes `lumen check`, then crashes at runtime (`undefined cell: get` inside `is_sorted`).
  - `examples/state_machine.lm.md`: prints `speed: null` and `After red light: null` (nested match result / `.0` access).
  - `examples/task_tracker.lm.md`: hangs (infinite loop: `let i = i + 1` shadows loop variable instead of `let mut i` + `i = i + 1`).
  - `examples/text_analyzer.lm.md`: hangs (infinite loop: same `let i = i + 1` shadowing pattern).

---

## 5. Proposed Independent Follow-On Slices

Each slice below is scoped for a small, self-contained PR independent of `#214` / PR `#215` and tabled self-hosting (`#15`, `#16`):

1. **Slice 2 — Markdown Fence Isolation (`extract.rs`) [L7]:** **COMPLETED** (promoted in `conformance_matrix.rs`, verified across CLI JIT on/off, LSP, and WASM).
2. **Slice 3 — Module Import Symbol Propagation, `pub const`/`pub effect`/`pub trait`, Deterministic Cycles & `LirModule::merge` Remapping (`lib.rs`, `lir.rs`, `resolve.rs`, `typecheck.rs`, `lower.rs`, `parser.rs`, `ast.rs`, `module_resolver.rs`, `bin/lumen.rs`, `fmt.rs`) [L8, L9, L10]:** **COMPLETED** (promoted in `conformance_matrix.rs`, verified across CLI JIT on/off, LSP, and WASM).
3. **Slice 4 — Type System Conformance (`ast.rs`, `parser.rs`, `typecheck.rs`, `lower.rs`, `lir.rs`, `vm/`, `fmt.rs`) [L1, L2, L4]:** **COMPLETED** (union typed match `L1`, real `Bytes` literals `L4`, and named-field enum variant payloads `L2` including `examples/linked_list.lm.md` all promoted and verified across CLI JIT on/off, LSP, and WASM).
4. **Slice 5 — Effect System Polish: Top-Level `handler` Dispatch & `@strict` Omitted-Row Policy (`resolve.rs`, `vm/vm/mod.rs`) [L5, L6]:** Decide and align `@strict true` omitted-row behavior with docs (`SPEC.md` §9.1 vs `docs/reference/directives/strict.md`), and wire top-level `handler` declarations into VM `Perform` fallback (or clearly document as declaration-only).
5. **Slice 6 — Offline Example Execution Gate & Doc Drift Alignment (`examples/`, `README.md`, `docs/reference/`, `SPEC.md`) [L11]:** Fix the 5 broken/hanging offline examples (`linked_list`, `sorting`, `state_machine`, `task_tracker`, `text_analyzer`), add a deterministic offline execution check alongside `scripts/check-examples.sh`, and reconcile `README.md` / `source-model.md` / `declarations.md` / `SPEC.md` syntax and resolution-order docs (leaving docs playground and WASM UX untouched for `#214`).
