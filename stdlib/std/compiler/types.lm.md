# std.compiler.types — Type System Types

Resolved type representation and type error definitions, ported from
`rust/lumen-compiler/src/compiler/typecheck.rs`.

```lumen
import std.compiler.span: Span

# ══════════════════════════════════════════════════════════════════
# Resolved types
# ══════════════════════════════════════════════════════════════════
#
# After type checking, every expression is assigned a resolved Type.
# These mirror the Rust `Type` enum from typecheck.rs.

pub enum Type
  # Primitive types
  TString
  TInt
  TFloat
  TBool
  TBytes
  TJson
  TNull

  # Collection types
  TList(payload: TypeListPayload)
  TMap(payload: TypeMapPayload)
  TSet(payload: TypeSetPayload)
  TTuple(payload: TypeTuplePayload)

  # Composite types
  TRecord(payload: TypeNamePayload)
  TEnum(payload: TypeNamePayload)
  TResult(payload: TypeResultPayload)
  TUnion(payload: TypeUnionPayload)

  # Function type
  TFn(payload: TypeFnPayload)

  # Generic / parametric
  TGeneric(payload: TypeNamePayload)
  TTypeRef(payload: TypeRefPayload)

  # Fallback
  TAny
end

# Payload records for parameterized Type variants
pub record TypeListPayload
  element: Type
end
pub record TypeMapPayload
  key: Type
  value: Type
end
pub record TypeSetPayload
  element: Type
end
pub record TypeTuplePayload
  elements: list[Type]
end
pub record TypeNamePayload
  name: String
end
pub record TypeResultPayload
  ok: Type
  err: Type
end
pub record TypeUnionPayload
  members: list[Type]
end
pub record TypeFnPayload
  params: list[Type]
  ret: Type
end
pub record TypeRefPayload
  name: String
  args: list[Type]
end

# ══════════════════════════════════════════════════════════════════
# Type errors
# ══════════════════════════════════════════════════════════════════

pub enum TypeError
  # Type mismatch: expected vs actual at a line
  Mismatch(payload: MismatchError)
  # Undefined variable reference
  UndefinedVar(payload: UndefinedVarError)
  # Attempting to call a non-callable expression
  NotCallable(payload: NotCallableError)
  # Wrong number of arguments
  ArgCount(payload: ArgCountError)
  # Unknown field on a record/type
  UnknownField(payload: UnknownFieldError)
  # Reference to an undefined type name
  UndefinedType(payload: UndefinedTypeError)
  # Cell missing a return value
  MissingReturn(payload: MissingReturnError)
  # Assignment to immutable variable
  ImmutableAssign(payload: ImmutableAssignError)
  # Non-exhaustive match on an enum
  IncompleteMatch(payload: IncompleteMatchError)
  # Unused result of @must_use cell
  MustUseIgnored(payload: MustUseIgnoredError)
end

pub record MismatchError
  expected: String
  actual: String
  line: Int
end

pub record UndefinedVarError
  name: String
  line: Int
end

pub record NotCallableError
  line: Int
end

pub record ArgCountError
  expected: Int
  actual: Int
  line: Int
end

pub record UnknownFieldError
  field: String
  ty: String
  line: Int
  suggestions: list[String]
end

pub record UndefinedTypeError
  name: String
  line: Int
end

pub record MissingReturnError
  name: String
  line: Int
end

pub record ImmutableAssignError
  name: String
  line: Int
end

pub record IncompleteMatchError
  enum_name: String
  missing: list[String]
  line: Int
end

pub record MustUseIgnoredError
  name: String
  line: Int
end

# ══════════════════════════════════════════════════════════════════
# Type display / formatting
# ══════════════════════════════════════════════════════════════════

# Format a Type as a human-readable string.
pub cell format_type(ty: Type) -> String
  return match ty
    TString -> "String"
    TInt -> "Int"
    TFloat -> "Float"
    TBool -> "Bool"
    TBytes -> "Bytes"
    TJson -> "Json"
    TNull -> "Null"
    TAny -> "Any"
    TList(payload) -> "list[{format_type(payload.element)}]"
    TMap(payload) -> "map[{format_type(payload.key)}, {format_type(payload.value)}]"
    TSet(payload) -> "set[{format_type(payload.element)}]"
    TTuple(payload) ->
      let parts = map(payload.elements, fn(t: Type) -> String => format_type(t))
      "({join(parts, ", ")})"
    TRecord(payload) -> payload.name
    TEnum(payload) -> payload.name
    TResult(payload) -> "result[{format_type(payload.ok)}, {format_type(payload.err)}]"
    TUnion(payload) ->
      let parts = map(payload.members, fn(t: Type) -> String => format_type(t))
      join(parts, " | ")
    TFn(payload) ->
      let ps = map(payload.params, fn(t: Type) -> String => format_type(t))
      "fn({join(ps, ", ")}) -> {format_type(payload.ret)}"
    TGeneric(payload) -> payload.name
    TTypeRef(payload) ->
      let args = map(payload.args, fn(t: Type) -> String => format_type(t))
      "{payload.name}[{join(args, ", ")}]"
  end
end

# Format a TypeError as a human-readable string.
pub cell format_type_error(err: TypeError) -> String
  return match err
    Mismatch(payload) ->
      "type mismatch at line {payload.line}: expected {payload.expected}, got {payload.actual}"
    UndefinedVar(payload) ->
      "undefined variable '{payload.name}' at line {payload.line}"
    NotCallable(payload) ->
      "not callable at line {payload.line}"
    ArgCount(payload) ->
      "wrong number of arguments at line {payload.line}: expected {payload.expected}, got {payload.actual}"
    UnknownField(payload) ->
      "unknown field '{payload.field}' on type '{payload.ty}' at line {payload.line}"
    UndefinedType(payload) ->
      "undefined type '{payload.name}' at line {payload.line}"
    MissingReturn(payload) ->
      "missing return in cell '{payload.name}' at line {payload.line}"
    ImmutableAssign(payload) ->
      "cannot assign to immutable variable '{payload.name}' at line {payload.line}"
    IncompleteMatch(payload) ->
      "incomplete match at line {payload.line}: missing variants {join(payload.missing, ", ")}"
    MustUseIgnored(payload) ->
      "unused result of @must_use cell '{payload.name}' at line {payload.line}"
  end
end
```
