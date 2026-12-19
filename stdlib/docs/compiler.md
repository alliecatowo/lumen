# std.compiler

Data types for writing Lumen compiler tooling in Lumen. They mirror the Rust
compiler's definitions; they are types and small helpers, not a working compiler.

| Module | Contents |
|---|---|
| `std.compiler.span` | `Span`, `Source`, `Diagnostic`; `make_source`, `merge_spans`, `format_diagnostic`, `error_at`, `warning_at`, `note_at` |
| `std.compiler.tokens` | `Token`, `TokenKind`; `make_token`, `is_keyword`, `is_literal`, `is_operator` |
| `std.compiler.ast` | Syntax tree records and enums |
| `std.compiler.types` | `Type`, `TypeError`; `format_type`, `format_type_error` |
| `std.compiler.lir` | `OpCode`, `Instruction`, `Constant`, `LirModule`; `instr_*`, `get_bx`, `get_ax`, `get_sax`, `new_module` |

```lumen
import std.compiler.span: Span, make_source, format_diagnostic, error_at
```

Behaviour tests: [`../tests/compiler_test.lm.md`](../tests/compiler_test.lm.md).
