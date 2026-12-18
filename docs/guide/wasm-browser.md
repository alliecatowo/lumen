# Browser WASM Guide

This page runs Lumen directly in your browser with `rust/lumen-wasm`.

## Interactive Playground

The runner below executes real `check`, `compile`, and `run` calls through WebAssembly.

<WasmPlayground />

## How This Works

At deploy time, GitHub Pages builds `rust/lumen-wasm` and ships these assets with the docs:

- `wasm/lumen_wasm.js`
- `wasm/lumen_wasm_bg.wasm`

The playground dynamically imports that module and calls:

- `check(source)` — type-checks Lumen source
- `compile(source)` — compiles to LIR JSON
- `inspect(source)` — classifies runnable programs, zero-argument entry cells, top-level snippets, and non-runnable fragments without changing explicit entry-point semantics
- `run(source, cellName)` — executes an explicit entry cell (default `"main"`)
- `run_snippet(source, cellName)` — executes runnable documentation snippets (explicit `main`, discovered zero-argument entry cells, or top-level expression/statement snippets)
- `version()`

## Documentation Snippets vs. Explicit Entry Points

Lumen preserves explicit entry-point semantics (`cell main()` or `--cell <name>`) in the compiler, CLI, and `run(source, cellName)`. In the docs and browser playground, `inspect(source)` and `run_snippet(source, cellName)` classify each fenced block so readers can exercise snippets directly:

- **Complete programs (`Runnable`)**: blocks with `cell main()` run directly.
- **Zero-argument cells (`Entry: <cell>()`)**: blocks without `main` that define one or more zero-argument cells can run and switch between entry cells in the Playground.
- **Top-level snippets (`Snippet`)**: expression/statement blocks run inside the browser snippet harness without modifying language entry-point rules.
- **Fragments, CLI-tool, and multi-file examples**: labeled clearly (`Fragment`, `CLI · Tools`, `Multi-file`, or `Illustrative`) with `Check` and `Playground` actions instead of misleading `Run` errors.

## Run Locally

### 1) Build WASM package

```bash
cd rust/lumen-wasm
wasm-pack build --target web --release
```

### 2) Start docs dev server

```bash
cd docs
npm ci
npm run docs:dev
```

If you want a standalone HTML version, see `examples/wasm_browser.html`.

## Troubleshooting

- If the runner says WASM module failed to load, verify the module exists at `.../wasm/lumen_wasm.js`.
- If `compile` succeeds but `run` fails, check the returned runtime error in the output panel.
- Host clock builtins (`timestamp()`, `hrtime()`) require a native or WASI host clock and return a browser diagnostic on `wasm32-unknown-unknown` instead of trapping. If a WASM export throws unexpectedly, the playground surfaces the diagnostic and reloads a fresh WASM instance on retry.
- For product direction and constraints, see `docs/WASM_STRATEGY.md`.
