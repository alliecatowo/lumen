# Tests: compiler

```lumen
import std.compiler.span: Span, make_source, merge_spans, error_at, format_diagnostic
import std.compiler.types: Type, TypeListPayload, TypeMapPayload, TypeFnPayload, TypeError, MismatchError, format_type, format_type_error
import std.compiler.lir: instr_abx, instr_sax, get_bx, get_ax, get_sax, new_module, OpCode
import std.compiler.tokens: Token, TokenKind, make_token, is_keyword, is_operator, is_literal, IntLitVal
import std.compiler.ast: NamedTypeExpr, TypeExpr

cell test_spans_and_diagnostics()
  let src = make_source("a.lm", "ab\ncd\n")
  assert_eq(src.lines, [0, 3, 6])
  let a = Span(file: "a.lm", start: 4, end_pos: 6, start_line: 2, start_col: 2)
  let b = Span(file: "a.lm", start: 0, end_pos: 2, start_line: 1, start_col: 1)
  let m = merge_spans(a, b)
  assert(m.start == 0 and m.end_pos == 6 and m.start_line == 1 and m.start_col == 1, "merge")
  assert_eq(format_diagnostic(error_at(a, "bad"), src), "error: bad\n  --> a.lm:2:2")
end

cell test_type_formatting()
  let list_of_int = TList(TypeListPayload(element: TInt))
  assert_eq(format_type(list_of_int), "list[Int]")
  assert_eq(format_type(TMap(TypeMapPayload(key: TString, value: list_of_int))), "map[String, list[Int]]")
  assert_eq(format_type(TFn(TypeFnPayload(params: [TInt, TBool], ret: TNull))), "fn(Int, Bool) -> Null")
  let err = Mismatch(MismatchError(expected: "Int", actual: "String", line: 3))
  assert_eq(format_type_error(err), "type mismatch at line 3: expected Int, got String")
end

cell test_instruction_encoding()
  let abx = instr_abx(OpAdd, 1, 513)
  assert_eq(abx.b, 2)
  assert_eq(get_bx(abx), 513)
  assert_eq(get_sax(instr_sax(Jmp, -5)), -5)
  assert_eq(get_ax(instr_sax(Jmp, -1)), 16777215)
  assert_eq(new_module("h").version, "1.0.0")
end

cell test_token_classes()
  let span = Span(file: "", start: 0, end_pos: 0, start_line: 1, start_col: 1)
  assert(is_keyword(make_token(KwLet, "let", span)), "let")
  assert(is_operator(make_token(Plus, "+", span)), "plus")
  assert(is_literal(make_token(IntLit(IntLitVal(value: 1)), "1", span)), "int")
  assert(not is_keyword(make_token(Plus, "+", span)), "plus is no keyword")
end
```
