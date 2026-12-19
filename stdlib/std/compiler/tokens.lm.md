# std.compiler.tokens — Lexer Token Types

Complete token type definitions for the Lumen lexer, ported from
`rust/lumen-compiler/src/compiler/tokens.rs`.

```lumen
import std.compiler.span: Span

# ── Token kind ───────────────────────────────────────────────────
#
# Every token produced by the lexer carries one of these kinds.
# Payload-bearing variants use records (e.g. IntLitVal) because
# Lumen enum variants take at most one payload field.

# Payload wrappers for literal variants
pub record IntLitVal
  value: Int
end
pub record FloatLitVal
  value: Float
end
pub record StringLitVal
  value: String
end
pub record BoolLitVal
  value: Bool
end
pub record BytesLitVal
  value: list[Int]
end
pub record IdentVal
  name: String
end
pub record DirectiveVal
  name: String
end
pub record SymbolVal
  ch: String
end

# String interpolation segment: is_expr=true means expression hole
pub record InterpSegment
  is_expr: Bool
  text: String
  format_spec: String?
end
pub record StringInterpVal
  segments: list[InterpSegment]
end

pub enum TokenKind
  # ── Literals ────────────────────────────────────────────────
  IntLit(payload: IntLitVal)
  FloatLit(payload: FloatLitVal)
  StringLit(payload: StringLitVal)
  StringInterpLit(payload: StringInterpVal)
  BoolLit(payload: BoolLitVal)
  RawStringLit(payload: StringLitVal)
  MarkdownBlock(payload: StringLitVal)
  BytesLit(payload: BytesLitVal)
  NullLit

  # ── Identifiers ────────────────────────────────────────────
  Ident(payload: IdentVal)

  # ── Keywords ───────────────────────────────────────────────
  KwRecord
  KwEnum
  KwCell
  KwLet
  KwIf
  KwElse
  KwFor
  KwIn
  KwMatch
  KwReturn
  KwHalt
  KwEnd
  KwUse
  KwTool
  KwAs
  KwGrant
  KwExpect
  KwSchema
  KwRole
  KwWhere
  KwAnd
  KwOr
  KwNot
  KwNull
  KwResult
  KwOk
  KwErr
  KwList
  KwMap
  KwWhile
  KwLoop
  KwBreak
  KwContinue
  KwMut
  KwConst
  KwPub
  KwImport
  KwFrom
  KwAsync
  KwAwait
  KwParallel
  KwFn
  KwTrait
  KwImpl
  KwType
  KwSet
  KwTuple
  KwEmit
  KwYield
  KwMod
  KwSelf
  KwWith
  KwTry
  KwUnion
  KwStep
  KwComptime
  KwMacro
  KwExtern
  KwThen
  KwWhen
  KwIs
  KwDefer
  KwPerform
  KwHandle
  KwResume
  # Type keywords
  KwBool
  KwInt
  KwFloat
  KwString
  KwBytes
  KwJson

  # ── Operators ──────────────────────────────────────────────
  Plus               # +
  Minus              # -
  Star               # *
  Slash              # /
  Percent            # %
  Eq                 # ==
  NotEq              # !=
  Lt                 # <
  LtEq               # <=
  Gt                 # >
  GtEq               # >=
  Assign             # =
  Arrow              # ->
  Dot                # .
  Comma              # ,
  Colon              # :
  Semicolon          # ;
  Pipe               # |
  At                 # @
  Hash               # #

  # Compound assignments
  PlusAssign         # +=
  MinusAssign        # -=
  StarAssign         # *=
  SlashAssign        # /=
  PercentAssign      # %=
  StarStarAssign     # **=
  AmpAssign          # &=
  PipeAssign         # |=
  CaretAssign        # ^=

  # Extended operators
  StarStar           # **
  DotDot             # ..
  DotDotEq           # ..=
  PipeForward        # |>
  ComposeArrow       # ~>
  LeftShift          # <<
  RightShift         # >>
  QuestionQuestion   # ??
  QuestionDot        # ?.
  Bang               # !
  Question           # ?
  DotDotDot          # ...
  FatArrow           # =>
  PlusPlus           # ++
  Ampersand          # &
  Tilde              # ~
  Caret              # ^
  FloorDiv           # //
  FloorDivAssign     # //=
  QuestionBracket    # ?[
  Spaceship          # <=>

  # ── Delimiters ─────────────────────────────────────────────
  Symbol(payload: SymbolVal)
  LParen             # (
  RParen             # )
  LBracket           # [
  RBracket           # ]
  LBrace             # {
  RBrace             # }

  # ── Indentation ────────────────────────────────────────────
  Indent
  Dedent
  Newline

  # ── Special ────────────────────────────────────────────────
  Eof

  # ── Directives ─────────────────────────────────────────────
  Directive(payload: DirectiveVal)
end

# ── Token record ─────────────────────────────────────────────────

pub record Token
  kind: TokenKind
  lexeme: String
  span: Span
end

# ── Helper cells ─────────────────────────────────────────────────

# Create a token at a given span.
pub cell make_token(kind: TokenKind, lexeme: String, span: Span) -> Token
  return Token(kind: kind, lexeme: lexeme, span: span)
end

# Check if a token is a keyword.
pub cell is_keyword(tok: Token) -> Bool
  return match tok.kind
    KwRecord -> true
    KwEnum -> true
    KwCell -> true
    KwLet -> true
    KwIf -> true
    KwElse -> true
    KwFor -> true
    KwIn -> true
    KwMatch -> true
    KwReturn -> true
    KwHalt -> true
    KwEnd -> true
    KwUse -> true
    KwTool -> true
    KwAs -> true
    KwGrant -> true
    KwExpect -> true
    KwSchema -> true
    KwRole -> true
    KwWhere -> true
    KwAnd -> true
    KwOr -> true
    KwNot -> true
    KwNull -> true
    KwResult -> true
    KwOk -> true
    KwErr -> true
    KwList -> true
    KwMap -> true
    KwWhile -> true
    KwLoop -> true
    KwBreak -> true
    KwContinue -> true
    KwMut -> true
    KwConst -> true
    KwPub -> true
    KwImport -> true
    KwFrom -> true
    KwAsync -> true
    KwAwait -> true
    KwParallel -> true
    KwFn -> true
    KwTrait -> true
    KwImpl -> true
    KwType -> true
    KwSet -> true
    KwTuple -> true
    KwEmit -> true
    KwYield -> true
    KwMod -> true
    KwSelf -> true
    KwWith -> true
    KwTry -> true
    KwUnion -> true
    KwStep -> true
    KwComptime -> true
    KwMacro -> true
    KwExtern -> true
    KwThen -> true
    KwWhen -> true
    KwIs -> true
    KwDefer -> true
    KwPerform -> true
    KwHandle -> true
    KwResume -> true
    KwBool -> true
    KwInt -> true
    KwFloat -> true
    KwString -> true
    KwBytes -> true
    KwJson -> true
    _ -> false
  end
end

# Check if a token is a literal.
pub cell is_literal(tok: Token) -> Bool
  return match tok.kind
    IntLit(_) -> true
    FloatLit(_) -> true
    StringLit(_) -> true
    StringInterpLit(_) -> true
    BoolLit(_) -> true
    RawStringLit(_) -> true
    BytesLit(_) -> true
    NullLit -> true
    _ -> false
  end
end

# Check if a token is an operator.
pub cell is_operator(tok: Token) -> Bool
  return match tok.kind
    Plus -> true
    Minus -> true
    Star -> true
    Slash -> true
    Percent -> true
    Eq -> true
    NotEq -> true
    Lt -> true
    LtEq -> true
    Gt -> true
    GtEq -> true
    StarStar -> true
    PipeForward -> true
    ComposeArrow -> true
    PlusPlus -> true
    Ampersand -> true
    Tilde -> true
    Caret -> true
    FloorDiv -> true
    LeftShift -> true
    RightShift -> true
    Spaceship -> true
    _ -> false
  end
end
```
