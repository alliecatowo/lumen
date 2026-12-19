//! AST → LIR lowering. Converts typed AST to LIR instructions.

use crate::compiler::ast::*;
use crate::compiler::debug_info::{CellDebug, DebugInfo, StmtMark};
use crate::compiler::lir::*;
use crate::compiler::regalloc::RegAlloc;
use crate::compiler::resolve::SymbolTable;
use crate::compiler::tokens::Span;
use num_bigint::BigInt;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// Map a string name to an IntrinsicId, if it corresponds to a built-in function.
fn get_intrinsic_id(name: &str) -> Option<IntrinsicId> {
    match name {
        // "print" and "format" are variadic and should be lowered as Calls
        // to call_builtin instead of Intrinsic opcodes.
        "len" | "length" => Some(IntrinsicId::Length),
        "range" => Some(IntrinsicId::Range),
        "string" => Some(IntrinsicId::ToString),
        "int" => Some(IntrinsicId::ToInt),
        "float" => Some(IntrinsicId::ToFloat),
        "type" | "type_of" => Some(IntrinsicId::TypeOf),
        "keys" => Some(IntrinsicId::Keys),
        "values" => Some(IntrinsicId::Values),
        "join" => Some(IntrinsicId::Join),
        "split" => Some(IntrinsicId::Split),
        "append" => Some(IntrinsicId::Append),
        "contains" | "has" => Some(IntrinsicId::Contains),
        "slice" => Some(IntrinsicId::Slice),
        "min" => Some(IntrinsicId::Min),
        "max" => Some(IntrinsicId::Max),
        "confirm" | "matches" => Some(IntrinsicId::Matches),
        "trace_ref" => Some(IntrinsicId::TraceRef),
        "abs" => Some(IntrinsicId::Abs),
        // Collection operations
        "sort" => Some(IntrinsicId::Sort),
        "reverse" => Some(IntrinsicId::Reverse),
        "map" => Some(IntrinsicId::Map),
        "filter" => Some(IntrinsicId::Filter),
        "reduce" => Some(IntrinsicId::Reduce),
        "flat_map" => Some(IntrinsicId::FlatMap),
        "zip" => Some(IntrinsicId::Zip),
        "enumerate" => Some(IntrinsicId::Enumerate),
        "any" => Some(IntrinsicId::Any),
        "all" => Some(IntrinsicId::All),
        "find" => Some(IntrinsicId::Find),
        "position" => Some(IntrinsicId::Position),
        "group_by" => Some(IntrinsicId::GroupBy),
        "chunk" => Some(IntrinsicId::Chunk),
        "window" => Some(IntrinsicId::Window),
        "flatten" => Some(IntrinsicId::Flatten),
        "unique" => Some(IntrinsicId::Unique),
        "take" => Some(IntrinsicId::Take),
        "drop" => Some(IntrinsicId::Drop),
        "first" => Some(IntrinsicId::First),
        "last" => Some(IntrinsicId::Last),
        "is_empty" => Some(IntrinsicId::IsEmpty),
        // String operations
        "chars" => Some(IntrinsicId::Chars),
        "starts_with" => Some(IntrinsicId::StartsWith),
        "ends_with" => Some(IntrinsicId::EndsWith),
        "index_of" => Some(IntrinsicId::IndexOf),
        "pad_left" => Some(IntrinsicId::PadLeft),
        "pad_right" => Some(IntrinsicId::PadRight),
        "trim" => Some(IntrinsicId::Trim),
        "upper" => Some(IntrinsicId::Upper),
        "lower" => Some(IntrinsicId::Lower),
        "replace" => Some(IntrinsicId::Replace),
        // Math operations
        "round" => Some(IntrinsicId::Round),
        "ceil" => Some(IntrinsicId::Ceil),
        "floor" => Some(IntrinsicId::Floor),
        "sqrt" => Some(IntrinsicId::Sqrt),
        "pow" => Some(IntrinsicId::Pow),
        "log" => Some(IntrinsicId::Log),
        "sin" => Some(IntrinsicId::Sin),
        "cos" => Some(IntrinsicId::Cos),
        "clamp" => Some(IntrinsicId::Clamp),
        // Utility operations
        "clone" => Some(IntrinsicId::Clone),
        "sizeof" => Some(IntrinsicId::Sizeof),
        "debug" => Some(IntrinsicId::Debug),
        "count" => Some(IntrinsicId::Count),
        "hash" => Some(IntrinsicId::Hash),
        "diff" => Some(IntrinsicId::Diff),
        "patch" => Some(IntrinsicId::Patch),
        "redact" => Some(IntrinsicId::Redact),
        "validate" => Some(IntrinsicId::Validate),
        // Map/Set operations
        "has_key" => Some(IntrinsicId::HasKey),
        "merge" => Some(IntrinsicId::Merge),
        "size" => Some(IntrinsicId::Size),
        "add" => Some(IntrinsicId::Add),
        "remove" => Some(IntrinsicId::Remove),
        "entries" => Some(IntrinsicId::Entries),
        "to_set" => Some(IntrinsicId::ToSet),
        // Formatting / filesystem / process
        // "format" => Some(IntrinsicId::Format),
        "partition" => Some(IntrinsicId::Partition),
        "read_dir" => Some(IntrinsicId::ReadDir),
        "exists" => Some(IntrinsicId::Exists),
        "mkdir" => Some(IntrinsicId::Mkdir),
        "eval" => Some(IntrinsicId::Eval),
        "guardrail" => Some(IntrinsicId::Guardrail),
        "pattern" => Some(IntrinsicId::Pattern),
        "exit" => Some(IntrinsicId::Exit),
        "read_lines" => Some(IntrinsicId::ReadLines),
        "walk_dir" => Some(IntrinsicId::WalkDir),
        "glob" => Some(IntrinsicId::GlobMatch),
        "path_join" => Some(IntrinsicId::PathJoin),
        "path_parent" => Some(IntrinsicId::PathParent),
        "path_extension" => Some(IntrinsicId::PathExtension),
        "path_filename" => Some(IntrinsicId::PathFilename),
        "path_stem" => Some(IntrinsicId::PathStem),
        "exec" => Some(IntrinsicId::Exec),
        "read_stdin" => Some(IntrinsicId::ReadStdin),
        "eprint" => Some(IntrinsicId::Eprint),
        "eprintln" => Some(IntrinsicId::Eprintln),
        "csv_parse" => Some(IntrinsicId::CsvParse),
        "csv_encode" => Some(IntrinsicId::CsvEncode),
        "toml_parse" => Some(IntrinsicId::TomlParse),
        "toml_encode" => Some(IntrinsicId::TomlEncode),
        "regex_match" => Some(IntrinsicId::RegexMatch),
        "regex_replace" => Some(IntrinsicId::RegexReplace),
        "regex_find_all" => Some(IntrinsicId::RegexFindAll),
        "read_line" => Some(IntrinsicId::ReadLine),
        "string_concat" => Some(IntrinsicId::StringConcat),
        // HTTP client builtins
        "http_get" => Some(IntrinsicId::HttpGet),
        "http_post" => Some(IntrinsicId::HttpPost),
        "http_put" => Some(IntrinsicId::HttpPut),
        "http_delete" => Some(IntrinsicId::HttpDelete),
        "http_request" => Some(IntrinsicId::HttpRequest),
        // TCP/UDP networking builtins
        "tcp_connect" => Some(IntrinsicId::TcpConnect),
        "tcp_listen" => Some(IntrinsicId::TcpListen),
        "tcp_send" => Some(IntrinsicId::TcpSend),
        "tcp_recv" => Some(IntrinsicId::TcpRecv),
        "udp_bind" => Some(IntrinsicId::UdpBind),
        "udp_send" => Some(IntrinsicId::UdpSend),
        "udp_recv" => Some(IntrinsicId::UdpRecv),
        "tcp_close" => Some(IntrinsicId::TcpClose),
        // Wave 4A: stdlib completeness (T361-T370)
        "map_sorted_keys" => Some(IntrinsicId::MapSortedKeys),
        "parse_int" => Some(IntrinsicId::ParseInt),
        "parse_float" => Some(IntrinsicId::ParseFloat),
        "log2" => Some(IntrinsicId::Log2),
        "log10" => Some(IntrinsicId::Log10),
        "is_nan" => Some(IntrinsicId::IsNan),
        "is_infinite" => Some(IntrinsicId::IsInfinite),
        "math_pi" => Some(IntrinsicId::MathPi),
        "math_e" => Some(IntrinsicId::MathE),
        "sort_asc" => Some(IntrinsicId::SortAsc),
        "sort_desc" => Some(IntrinsicId::SortDesc),
        "sort_by" => Some(IntrinsicId::SortBy),
        "binary_search" => Some(IntrinsicId::BinarySearch),
        "hrtime" => Some(IntrinsicId::Hrtime),
        "format_time" => Some(IntrinsicId::FormatTime),
        "args" => Some(IntrinsicId::Args),
        "set_env" => Some(IntrinsicId::SetEnv),
        "env_vars" => Some(IntrinsicId::EnvVars),
        _ => None,
    }
}

/// Return the LIR constant for a built-in math constant name, if any.
fn builtin_math_constant_value(name: &str) -> Option<Constant> {
    match name {
        "PI" => Some(Constant::Float(std::f64::consts::PI)),
        "E" => Some(Constant::Float(std::f64::consts::E)),
        "TAU" => Some(Constant::Float(std::f64::consts::TAU)),
        "INFINITY" => Some(Constant::Float(f64::INFINITY)),
        "NAN" => Some(Constant::Float(f64::NAN)),
        "MAX_INT" => Some(Constant::Int(i64::MAX)),
        "MIN_INT" => Some(Constant::Int(i64::MIN)),
        _ => None,
    }
}

fn collect_effect_tool_bindings(program: &Program) -> HashMap<String, String> {
    let mut bindings = HashMap::new();
    for item in &program.items {
        if let Item::EffectBind(bind) = item {
            bindings
                .entry(bind.effect_path.clone())
                .or_insert(bind.tool_alias.clone());
        }
    }
    bindings
}

fn collect_effect_handler_cells(program: &Program) -> HashMap<String, String> {
    let mut handlers = HashMap::new();
    for item in &program.items {
        if let Item::Handler(handler) = item {
            for handle in &handler.handles {
                handlers.entry(handle.name.clone()).or_insert_with(|| {
                    format!("{}.handle_{}", handler.name, handle.name.replace('.', "_"))
                });
            }
        }
    }
    handlers
}

fn effect_operation_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::DotAccess(obj, field, _) => {
            if let Expr::Ident(owner, _) = obj.as_ref() {
                Some(format!("{}.{}", owner, field))
            } else {
                None
            }
        }
        Expr::Ident(name, _) if name.contains('.') => Some(name.clone()),
        _ => None,
    }
}

/// Split an optionally qualified enum variant name (`"Enum.Variant"` or `"Variant"`)
/// into `(Some("Enum"), "Variant")` or `(None, "Variant")`.
fn split_enum_variant(name: &str) -> (Option<&str>, &str) {
    match name.rsplit_once('.') {
        Some((enum_name, variant_name)) => (Some(enum_name), variant_name),
        None => (None, name),
    }
}

/// Returns `true` when `CallArg::Named` was synthesized by the parser's uppercase
/// property-shorthand rule (`Foo(x)`) without an explicit `:`.
fn is_parser_shorthand_arg(name: &str, expr: &Expr, arg_span: Span) -> bool {
    matches!(expr, Expr::Ident(ident, id_span) if ident == name && *id_span == arg_span)
}

fn desugar_pipe_application(input: &Expr, stage: &Expr, span: Span) -> Expr {
    match stage {
        Expr::Call(callee, args, call_span) => {
            let mut call_args = Vec::with_capacity(args.len() + 1);
            call_args.push(CallArg::Positional(input.clone()));
            call_args.extend(args.clone());
            Expr::Call(callee.clone(), call_args, *call_span)
        }
        Expr::ToolCall(callee, args, call_span) => {
            let mut call_args = Vec::with_capacity(args.len() + 1);
            call_args.push(CallArg::Positional(input.clone()));
            call_args.extend(args.clone());
            Expr::ToolCall(callee.clone(), call_args, *call_span)
        }
        _ => Expr::Call(
            Box::new(stage.clone()),
            vec![CallArg::Positional(input.clone())],
            span,
        ),
    }
}

/// Post-lowering peephole pass: eliminate redundant `Move` instructions that
/// copy a temporary result back to a source operand.
///
/// Pattern:
///   `<Op> rX = rY op rZ; Move rY = rX`  (where rX is a dead temporary)
/// Becomes:
///   `<Op> rY = rY op rZ; Nop`
///
/// This is safe when rX (the temporary) is not read again before being
/// overwritten or the end of the basic block.
fn eliminate_redundant_moves(instrs: &mut [Instruction]) {
    let len = instrs.len();
    if len < 2 {
        return;
    }

    let mut i = 0;
    while i + 1 < instrs.len() {
        let curr = instrs[i];
        let next = instrs[i + 1];

        // Pattern: <Op> rX = rY op rZ; Move rY = rX
        // → <Op> rY = rY op rZ; Nop
        if next.op == OpCode::Move {
            let move_dst = next.a; // rY — where we want the result
            let move_src = next.b; // rX — the temporary

            // curr must write to move_src (rX) and be a safe-to-transform op
            if curr.a == move_src && is_move_elim_candidate(curr.op) {
                // move_dst (rY) must be one of curr's source operands
                let dst_is_source = if is_unary_op(curr.op) {
                    curr.b == move_dst
                } else {
                    curr.b == move_dst || curr.c == move_dst
                };

                if dst_is_source {
                    // Check: move_src (rX) is not used after the Move before
                    // being overwritten or end of basic block
                    if !is_reg_live_after(instrs, i + 2, move_src) {
                        // Transform: redirect curr's dest to move_dst, nop the Move
                        instrs[i] = Instruction::abc(curr.op, move_dst, curr.b, curr.c);
                        instrs[i + 1] = Instruction::abc(OpCode::Nop, 0, 0, 0);
                    }
                }
            }
        }
        i += 1;
    }
}

/// Returns true if the opcode is a candidate for redundant-Move elimination.
/// We limit to opcodes where field `a` is the destination and `b`/`c` are
/// source operands with well-known semantics.
fn is_move_elim_candidate(op: OpCode) -> bool {
    matches!(
        op,
        OpCode::Add
            | OpCode::Sub
            | OpCode::Mul
            | OpCode::Div
            | OpCode::Mod
            | OpCode::Pow
            | OpCode::Neg
            | OpCode::FloorDiv
            | OpCode::BitOr
            | OpCode::BitAnd
            | OpCode::BitXor
            | OpCode::BitNot
            | OpCode::Shl
            | OpCode::Shr
            | OpCode::Concat
            | OpCode::And
            | OpCode::Or
            | OpCode::Not
            | OpCode::NullCo
            | OpCode::Intrinsic
    )
}

/// Returns true if the opcode is a unary operation (only reads field `b`, not `c`).
fn is_unary_op(op: OpCode) -> bool {
    matches!(op, OpCode::Neg | OpCode::Not | OpCode::BitNot)
}

/// Check if register `reg` is read between position `start` and the next
/// write to `reg` or end of basic block. Returns true if the register is
/// still live (i.e., someone will read it).
fn is_reg_live_after(instrs: &[Instruction], start: usize, reg: u8) -> bool {
    for instr in &instrs[start..] {
        // Hit a basic-block boundary — conservatively assume live
        if is_block_boundary(instr.op) {
            // But first check if this boundary instruction itself reads reg
            if instr_reads_reg(instr, reg) {
                return true;
            }
            // End of block — reg is not used within this block
            return false;
        }
        // Check if this instruction READS reg (it's still live)
        if instr_reads_reg(instr, reg) {
            return true;
        }
        // Check if this instruction WRITES reg (reg is dead from here)
        if instr_writes_to_a(instr.op) && instr.a == reg {
            return false;
        }
    }
    // Reached end of instructions — reg is not used
    false
}

/// Post-lowering peephole pass: convert `Move` to `MoveOwn` when the source
/// register is provably dead (overwritten before being read again within the
/// same basic block).
///
/// This eliminates unnecessary Rc refcount increments so that subsequent
/// `Arc::make_mut()` on lists/strings can mutate in-place, turning O(n²)
/// accumulation patterns into O(n).
fn optimize_move_own(instrs: &mut [Instruction]) {
    let len = instrs.len();
    for i in 0..len {
        if instrs[i].op != OpCode::Move {
            continue;
        }
        let src = instrs[i].b;
        let dst = instrs[i].a;
        // Don't convert self-moves (shouldn't exist but be safe)
        if src == dst {
            continue;
        }
        // Scan forward within the same basic block to determine if `src` is
        // written before it is read.
        let mut can_convert = false;
        for j in (i + 1)..len {
            let op = instrs[j].op;
            let ja = instrs[j].a;
            let _jb = instrs[j].b;
            let _jc = instrs[j].c;

            // Basic-block boundary: check for backward Jmp (loop back-edge).
            if is_block_boundary(op) {
                // If this is a backward Jmp, we can continue analysis across
                // the loop boundary. A backward jump means the next iteration
                // will execute from the jump target forward through the
                // instructions *before* the Move at index `i`. If `src` is
                // written before being read in that prefix, it is dead at the
                // Move and we can safely convert to MoveOwn.
                if op == OpCode::Jmp {
                    let offset = instrs[j].sax_val();
                    if offset < 0 {
                        let target = (j as i32 + 1 + offset) as usize;
                        if target <= i {
                            // Scan from the jump target through instructions
                            // before the Move at `i`.
                            let mut loop_safe = false;
                            for kinstr in &instrs[target..i] {
                                // If this instruction reads `src`, it's still
                                // live — cannot convert.
                                if instr_reads_reg(kinstr, src) {
                                    break;
                                }
                                // If this instruction writes to `src`, it is
                                // dead at the Move — safe to convert.
                                if instr_writes_to_a(kinstr.op) && kinstr.a == src {
                                    loop_safe = true;
                                    break;
                                }
                                if kinstr.op == OpCode::Call && kinstr.a == src {
                                    loop_safe = true;
                                    break;
                                }
                                // If we hit another block boundary inside the
                                // loop prefix, stop conservatively.
                                if is_block_boundary(kinstr.op) {
                                    break;
                                }
                            }
                            if loop_safe {
                                can_convert = true;
                            }
                        }
                    }
                }
                break;
            }

            // Check if this instruction reads `src`.
            if instr_reads_reg(&instrs[j], src) {
                // src is read before being overwritten — cannot convert.
                break;
            }

            // Check if this instruction writes to `src` (i.e. src is the
            // destination register `a`).
            if instr_writes_to_a(op) && ja == src {
                can_convert = true;
                break;
            }

            // Call writes to registers a..a+b, check if src falls in that
            // range (the result is placed at base=a after call returns).
            if op == OpCode::Call && ja == src {
                can_convert = true;
                break;
            }
        }

        if can_convert {
            instrs[i].op = OpCode::MoveOwn;
        }
    }
}

/// Returns true if the opcode marks a basic-block boundary (control flow).
fn is_block_boundary(op: OpCode) -> bool {
    matches!(
        op,
        OpCode::Jmp
            | OpCode::Test
            | OpCode::Return
            | OpCode::Halt
            | OpCode::Break
            | OpCode::Continue
            | OpCode::Loop
            | OpCode::ForPrep
            | OpCode::ForLoop
            | OpCode::ForIn
            | OpCode::TailCall
            | OpCode::HandlePush
            | OpCode::HandlePop
            | OpCode::Perform
            | OpCode::Resume
    )
}

/// Returns true if the given opcode writes its result to field `a`.
fn instr_writes_to_a(op: OpCode) -> bool {
    matches!(
        op,
        OpCode::Move
            | OpCode::MoveOwn
            | OpCode::LoadK
            | OpCode::LoadNil
            | OpCode::LoadBool
            | OpCode::LoadInt
            | OpCode::Add
            | OpCode::Sub
            | OpCode::Mul
            | OpCode::Div
            | OpCode::Mod
            | OpCode::Pow
            | OpCode::Neg
            | OpCode::Concat
            | OpCode::FloorDiv
            | OpCode::BitOr
            | OpCode::BitAnd
            | OpCode::BitXor
            | OpCode::BitNot
            | OpCode::Shl
            | OpCode::Shr
            | OpCode::Not
            | OpCode::And
            | OpCode::Or
            | OpCode::In
            | OpCode::Is
            | OpCode::NullCo
            | OpCode::NewList
            | OpCode::NewMap
            | OpCode::NewRecord
            | OpCode::NewUnion
            | OpCode::NewNamedUnion
            | OpCode::NewTuple
            | OpCode::NewSet
            | OpCode::GetField
            | OpCode::GetIndex
            | OpCode::GetTuple
            | OpCode::Eq
            | OpCode::Lt
            | OpCode::Le
            | OpCode::Intrinsic
            | OpCode::Closure
            | OpCode::GetUpval
            | OpCode::Unbox
            | OpCode::Await
    )
}

/// Returns true if the instruction reads the given register.
fn instr_reads_reg(instr: &Instruction, reg: u8) -> bool {
    let op = instr.op;
    let a = instr.a;
    let b = instr.b;
    let c = instr.c;

    match op {
        // Move/MoveOwn read field b
        OpCode::Move | OpCode::MoveOwn => b == reg,
        // Unary ops read field b
        OpCode::Neg | OpCode::BitNot | OpCode::Not => b == reg,
        // Unbox reads field b
        OpCode::Unbox => b == reg,
        // Append reads fields a (the list) and b (the element)
        OpCode::Append => a == reg || b == reg,
        // Binary arithmetic/logic read fields b and c
        OpCode::Add
        | OpCode::Sub
        | OpCode::Mul
        | OpCode::Div
        | OpCode::FloorDiv
        | OpCode::Mod
        | OpCode::Pow
        | OpCode::Concat
        | OpCode::BitOr
        | OpCode::BitAnd
        | OpCode::BitXor
        | OpCode::Shl
        | OpCode::Shr
        | OpCode::And
        | OpCode::Or
        | OpCode::In
        | OpCode::Is
        | OpCode::NullCo => b == reg || c == reg,
        // Comparison ops read fields b and c
        OpCode::Eq | OpCode::Lt | OpCode::Le => b == reg || c == reg,
        // Test reads field a
        OpCode::Test => a == reg,
        // Return reads field a
        OpCode::Return => a == reg,
        // SetField reads a, b, c
        OpCode::SetField => a == reg || b == reg || c == reg,
        // SetIndex reads a, b, c
        OpCode::SetIndex => a == reg || b == reg || c == reg,
        // SetUpval reads a and c
        OpCode::SetUpval => a == reg || c == reg,
        // GetField/GetIndex/GetTuple read b (and c for field name/index)
        OpCode::GetField | OpCode::GetIndex | OpCode::GetTuple => b == reg || c == reg,
        // Await reads b
        OpCode::Await => b == reg,
        // Call reads registers a through a+b (callee + args)
        OpCode::Call | OpCode::TailCall => reg >= a && reg <= a.saturating_add(b),
        // Intrinsic reads args starting at c (number depends on intrinsic,
        // but conservatively treat c as read)
        OpCode::Intrinsic => c == reg,
        // Emit, Schema, Halt read field a
        OpCode::Emit | OpCode::Schema | OpCode::Halt => a == reg,
        // NewList/NewTuple/NewSet read a+1..a+b
        OpCode::NewList | OpCode::NewTuple | OpCode::NewSet => {
            reg > a && reg <= a.saturating_add(b)
        }
        // NewMap reads a+1..a+2*b
        OpCode::NewMap => reg > a && reg <= a.saturating_add(b.saturating_mul(2)),
        // NewRecord: reads registers after a (fields), conservatively treat as reading a range
        OpCode::NewRecord => reg > a,
        // NewUnion and NewNamedUnion read b and c
        OpCode::NewUnion | OpCode::NewNamedUnion => b == reg || c == reg,
        // ToolCall reads a (args map)
        OpCode::ToolCall => a == reg,
        // Perform reads arguments placed in registers a+1..
        OpCode::Perform => reg >= a,
        // Resume reads field b (the resumed value register)
        OpCode::Resume => b == reg,
        // LoadK, LoadNil, LoadBool, LoadInt, Closure, GetUpval: only write, don't read
        // Jmp, Break, Continue, Loop, Nop, HandlePush, HandlePop: no register reads
        // ForPrep, ForLoop, ForIn, Spawn, IsVariant, TraceRef: handled conservatively
        _ => false,
    }
}

/// Opcodes whose only register effects are: write `a`, read `b` and `c`.
fn is_plain_abc_op(op: OpCode) -> bool {
    matches!(
        op,
        OpCode::Move
            | OpCode::MoveOwn
            | OpCode::Add
            | OpCode::Sub
            | OpCode::Mul
            | OpCode::Div
            | OpCode::Mod
            | OpCode::Pow
            | OpCode::Neg
            | OpCode::FloorDiv
            | OpCode::BitOr
            | OpCode::BitAnd
            | OpCode::BitXor
            | OpCode::BitNot
            | OpCode::Shl
            | OpCode::Shr
            | OpCode::Not
            | OpCode::And
            | OpCode::Or
            | OpCode::Eq
            | OpCode::Lt
            | OpCode::Le
    )
}

/// Opcodes that have no register effects (their `a`/`b`/`c` bits are offsets).
fn has_no_register_effects(op: OpCode) -> bool {
    matches!(
        op,
        OpCode::Jmp | OpCode::Break | OpCode::Continue | OpCode::Nop | OpCode::Loop
    )
}

/// Conservative over-approximation: may `instr` read register `r`?
/// Unknown opcodes answer `true`.
fn hoist_may_read(instr: &Instruction, r: u8) -> bool {
    let (a, b, c) = (instr.a, instr.b, instr.c);
    match instr.op {
        op if has_no_register_effects(op) => false,
        OpCode::LoadK | OpCode::LoadBool | OpCode::LoadInt | OpCode::LoadNil => false,
        op if is_plain_abc_op(op) => b == r || c == r,
        OpCode::Test | OpCode::Return => a == r,
        OpCode::GetField | OpCode::GetIndex | OpCode::GetTuple => b == r || c == r,
        OpCode::SetField | OpCode::SetIndex => a == r || b == r || c == r,
        OpCode::Append => a == r || b == r,
        OpCode::Call | OpCode::TailCall => r >= a && r <= a.saturating_add(b),
        OpCode::NewList | OpCode::NewTuple | OpCode::NewSet => r > a && r <= a.saturating_add(b),
        OpCode::NewMap => r > a && r <= a.saturating_add(b.saturating_mul(2)),
        OpCode::NewRecord | OpCode::NewUnion | OpCode::NewNamedUnion => r > a || b == r || c == r,
        OpCode::Intrinsic => r >= c,
        _ => true,
    }
}

/// Conservative over-approximation: may `instr` write register `r`?
/// Unknown opcodes answer `true`.
fn hoist_may_write(instr: &Instruction, r: u8) -> bool {
    let (a, b) = (instr.a, instr.b);
    match instr.op {
        op if has_no_register_effects(op) => false,
        OpCode::LoadK | OpCode::LoadBool | OpCode::LoadInt => a == r,
        OpCode::LoadNil => r >= a && r <= a.saturating_add(b),
        op if is_plain_abc_op(op) => a == r,
        OpCode::Test | OpCode::Return => false,
        OpCode::GetField | OpCode::GetIndex | OpCode::GetTuple => a == r,
        // The container is mutated in place (copy-on-write) through `a`.
        OpCode::SetField | OpCode::SetIndex | OpCode::Append => a == r,
        OpCode::Call | OpCode::TailCall => r >= a && r <= a.saturating_add(b),
        OpCode::NewList
        | OpCode::NewTuple
        | OpCode::NewSet
        | OpCode::NewMap
        | OpCode::NewRecord
        | OpCode::NewUnion
        | OpCode::NewNamedUnion
        | OpCode::Intrinsic => a == r,
        _ => true,
    }
}

/// Is `instr` a pure overwrite of `r` that does not read it (so any path
/// reaching it no longer depends on the old value of `r`)?
fn hoist_kills(instr: &Instruction, r: u8) -> bool {
    match instr.op {
        OpCode::LoadK | OpCode::LoadBool | OpCode::LoadInt => instr.a == r,
        op if is_plain_abc_op(op) => instr.a == r && instr.b != r && instr.c != r,
        _ => false,
    }
}

/// Control-flow successors of `pc`, or `None` if the instruction makes control
/// flow too hard to follow (the caller then gives up conservatively).
fn hoist_successors(instrs: &[Instruction], pc: usize) -> Option<Vec<usize>> {
    let inst = instrs[pc];
    Some(match inst.op {
        OpCode::Jmp | OpCode::Break | OpCode::Continue => {
            let t = pc as i64 + 1 + inst.sax_val() as i64;
            if t < 0 {
                return None;
            }
            vec![t as usize]
        }
        OpCode::Test => vec![pc + 1, pc + 2],
        OpCode::LoadBool if inst.c != 0 => vec![pc + 2],
        OpCode::Return | OpCode::TailCall | OpCode::Halt => vec![],
        OpCode::HandlePush
        | OpCode::HandlePop
        | OpCode::Perform
        | OpCode::Resume
        | OpCode::ForPrep
        | OpCode::ForLoop
        | OpCode::ForIn => return None,
        _ => vec![pc + 1],
    })
}

/// Can the value of `r` at a loop exit still be observed? True if any path out
/// of the loop reads `r` before overwriting it (or we cannot tell).
fn live_after_loop(instrs: &[Instruction], header: usize, back_edge: usize, r: u8) -> bool {
    let n = instrs.len();
    let mut stack: Vec<usize> = vec![back_edge + 1];
    for pc in header..=back_edge {
        if let Some(succs) = hoist_successors(instrs, pc) {
            for s in succs {
                if s > back_edge || s < header {
                    stack.push(s);
                }
            }
        } else {
            return true;
        }
    }
    let mut seen = vec![false; n + 3];
    while let Some(pc) = stack.pop() {
        if pc >= n {
            continue;
        }
        if seen[pc] {
            continue;
        }
        seen[pc] = true;
        let inst = &instrs[pc];
        if hoist_may_read(inst, r) {
            return true;
        }
        if hoist_kills(inst, r) {
            continue;
        }
        match hoist_successors(instrs, pc) {
            Some(succs) => stack.extend(succs),
            None => return true,
        }
    }
    false
}

/// Does every iteration that reaches `pc` execute it unconditionally, i.e. is
/// there no forward branch inside the loop that can jump over `pc` and still
/// stay in the loop?
fn runs_every_iteration(
    instrs: &[Instruction],
    header: usize,
    back_edge: usize,
    pc: usize,
) -> bool {
    for (s, &inst) in instrs.iter().enumerate().take(pc).skip(header) {
        let target = match inst.op {
            OpCode::Jmp | OpCode::Break | OpCode::Continue => {
                let t = s as i64 + 1 + inst.sax_val() as i64;
                if t < 0 {
                    return false;
                }
                t as usize
            }
            OpCode::Test => s + 2,
            OpCode::LoadBool if inst.c != 0 => s + 2,
            OpCode::HandlePush | OpCode::Perform | OpCode::Resume => return false,
            _ => continue,
        };
        if target > pc && target <= back_edge {
            return false;
        }
    }
    true
}

/// Post-lowering pass: hoist loop-invariant `LoadK`, `LoadBool`, and `LoadInt`
/// instructions out of loops.
///
/// A "loop" is identified by a backward `Jmp` (negative offset) whose target
/// is the loop header. A constant load `r = K` at `pc` is hoisted only when
/// all of the following hold, so that moving it before the header cannot
/// change what any instruction observes:
///
///  1. No other instruction in the loop may write `r`.
///  2. `pc` runs on every iteration that stays in the loop (no forward branch
///     in the loop skips it).
///  3. Nothing earlier in the loop body may read `r` (it would see the old value
///     on the first iteration).
///  4. `r` is dead at every loop exit (a zero-iteration loop must not leave the
///     constant in `r` where the original program would have left the old value).
///
/// Hoisted instructions are inserted immediately before the loop header and the
/// original slot becomes `Nop`. Jumps are re-targeted: back edges (from inside
/// the loop) keep pointing at the header instruction, while jumps from outside
/// the loop that targeted the header now enter at the hoisted instructions.
/// All remembered loop boundaries are shifted after every insertion so nested
/// loops are analysed against their true extents.
fn hoist_loop_invariants(instrs: &mut Vec<Instruction>) {
    if instrs.len() < 3 {
        return;
    }

    #[derive(Clone, Copy)]
    struct LoopRegion {
        header: usize,
        back_edge: usize,
    }
    let mut loops: Vec<LoopRegion> = Vec::new();
    for (pc, inst) in instrs.iter().enumerate() {
        if matches!(inst.op, OpCode::Jmp | OpCode::Break | OpCode::Continue) {
            let offset = inst.sax_val();
            if offset < 0 {
                let target = (pc as i32 + 1 + offset) as usize;
                if target < pc {
                    loops.push(LoopRegion {
                        header: target,
                        back_edge: pc,
                    });
                }
            }
        }
    }

    // Several backward jumps can share a header (`continue` plus the real back
    // edge): keep the outermost extent per header.
    loops.sort_by(|a, b| a.header.cmp(&b.header).then(b.back_edge.cmp(&a.back_edge)));
    loops.dedup_by_key(|l| l.header);
    // Innermost loops first: process by header descending.
    loops.sort_by_key(|l| std::cmp::Reverse(l.header));

    let mut i = 0;
    while i < loops.len() {
        let LoopRegion { header, back_edge } = loops[i];
        i += 1;

        let mut hoistable: Vec<usize> = Vec::new();
        for pc in header..=back_edge {
            let inst = instrs[pc];
            if !matches!(inst.op, OpCode::LoadK | OpCode::LoadBool | OpCode::LoadInt) {
                continue;
            }
            // LoadBool with c != 0 also skips the next instruction: not a pure load.
            if inst.op == OpCode::LoadBool && inst.c != 0 {
                continue;
            }
            let r = inst.a;
            let other_writer =
                (header..=back_edge).any(|p2| p2 != pc && hoist_may_write(&instrs[p2], r));
            if other_writer {
                continue;
            }
            if (header..pc).any(|p2| hoist_may_read(&instrs[p2], r)) {
                continue;
            }
            if !runs_every_iteration(instrs, header, back_edge, pc) {
                continue;
            }
            if live_after_loop(instrs, header, back_edge, r) {
                continue;
            }
            hoistable.push(pc);
        }

        if hoistable.is_empty() {
            continue;
        }
        let n = hoistable.len();
        let to_insert: Vec<Instruction> = hoistable.iter().map(|&pc| instrs[pc]).collect();
        for &pc in &hoistable {
            instrs[pc] = Instruction::abc(OpCode::Nop, 0, 0, 0);
        }

        // Re-target jumps for an insertion of `n` instructions at `header`.
        let insert_point = header;
        for (src, slot) in instrs.iter_mut().enumerate() {
            let inst = *slot;
            match inst.op {
                OpCode::Jmp | OpCode::Break | OpCode::Continue => {
                    let old_offset = inst.sax_val();
                    let old_tgt = (src as i32 + 1 + old_offset) as usize;
                    let new_src = if src >= insert_point { src + n } else { src };
                    let from_inside = (header..=back_edge).contains(&src);
                    let new_tgt =
                        if old_tgt > insert_point || (old_tgt == insert_point && from_inside) {
                            // Targets after the header, and back edges to the header
                            // itself, keep pointing at the same original instruction.
                            old_tgt + n
                        } else {
                            // Targets before the header, and jumps from outside the loop
                            // that landed on the header, enter at the hoisted loads.
                            old_tgt
                        };
                    let new_offset = new_tgt as i32 - new_src as i32 - 1;
                    if new_offset != old_offset {
                        *slot = Instruction::sax(inst.op, new_offset);
                    }
                }
                OpCode::HandlePush => {
                    let old_bx = inst.bx() as usize;
                    let old_tgt = src + old_bx;
                    let new_src = if src >= insert_point { src + n } else { src };
                    let from_inside = (header..=back_edge).contains(&src);
                    let new_tgt =
                        if old_tgt > insert_point || (old_tgt == insert_point && from_inside) {
                            old_tgt + n
                        } else {
                            old_tgt
                        };
                    let new_bx = new_tgt.saturating_sub(new_src);
                    if new_bx != old_bx {
                        *slot = Instruction::abx(OpCode::HandlePush, inst.a, new_bx as u16);
                    }
                }
                _ => {}
            }
        }
        for (idx, inst) in to_insert.into_iter().enumerate() {
            instrs.insert(insert_point + idx, inst);
        }

        // Shift the remembered extents of loops processed later.
        for l in loops.iter_mut().skip(i) {
            if l.header >= insert_point {
                l.header += n;
            }
            if l.back_edge >= insert_point {
                l.back_edge += n;
            }
        }
    }
}

/// Peephole pass: eliminate redundant `Eq(bool, true)` comparisons.
///
/// The lowerer generates the following pattern for boolean conditions in
/// `if`/`while`/`for` guards:
///
/// ```text
/// [i]   <cmp> a=X ...       # produces Bool in rX  (Lt, Le, Eq, etc.)
/// [i+1] LoadBool a=Y, b=1   # load `true` into rY
/// [i+2] Eq a=Z, b=X, c=Y   # Z = (X == true), which is just X
/// [i+3] Test a=Z            # test Z
/// ```
///
/// The `LoadBool + Eq` is redundant because comparing a boolean to `true`
/// yields the same boolean. This pass replaces the pattern with:
///
/// ```text
/// [i]   <cmp> a=X ...       # produces Bool in rX
/// [i+1] Nop                 # was LoadBool
/// [i+2] Nop                 # was Eq
/// [i+3] Test a=X            # test X directly
/// ```
///
/// The Nops are cleaned up by the subsequent `strip_nops` pass.
fn eliminate_redundant_bool_eq(instrs: &mut [Instruction]) {
    if instrs.len() < 4 {
        return;
    }
    let mut i = 0;
    while i + 3 < instrs.len() {
        let cmp_instr = instrs[i];
        let loadbool = instrs[i + 1];
        let eq_instr = instrs[i + 2];
        let test_instr = instrs[i + 3];

        // Check pattern:
        // [i]   comparison op that writes Bool to cmp_instr.a
        // [i+1] LoadBool rY, 1, 0   (load true)
        // [i+2] Eq rZ, rX, rY       (where rX == cmp_instr.a, rY == loadbool.a)
        // [i+3] Test rZ              (where rZ == eq_instr.a)
        let is_comparison = matches!(
            cmp_instr.op,
            OpCode::Lt | OpCode::Le | OpCode::Eq | OpCode::Not | OpCode::In | OpCode::Is
        );
        if is_comparison
            && loadbool.op == OpCode::LoadBool
            && loadbool.b == 1           // loading `true`
            && loadbool.c == 0           // no skip
            && eq_instr.op == OpCode::Eq
            && eq_instr.b == cmp_instr.a // comparing the comparison result
            && eq_instr.c == loadbool.a  // against the `true` register
            && test_instr.op == OpCode::Test
            && test_instr.a == eq_instr.a
        // testing the Eq result
        {
            // Replace: Test the comparison result directly
            instrs[i + 1] = Instruction::abc(OpCode::Nop, 0, 0, 0);
            instrs[i + 2] = Instruction::abc(OpCode::Nop, 0, 0, 0);
            instrs[i + 3] = Instruction::abc(OpCode::Test, cmp_instr.a, test_instr.b, test_instr.c);
            i += 4;
        } else {
            i += 1;
        }
    }
}

/// Post-lowering pass: remove all `Nop` instructions from the instruction
/// stream and adjust jump offsets to maintain correct control flow.
///
/// This runs as the final optimization pass, after all other passes that may
/// leave Nop placeholders (loop-invariant hoisting, redundant-Move
/// elimination, redundant bool-eq elimination).
///
/// Algorithm:
/// 1. Build a mapping from old instruction index to new index (skipping Nops).
///    Nop positions map to the next non-Nop position (for jump targets that
///    land on a Nop).
/// 2. For each jump instruction (`Jmp`, `Break`, `Continue`), recalculate the
///    offset using the mapping.
/// 3. For each `HandlePush` instruction, recalculate the `bx` offset.
/// 4. Remove all Nop instructions.
fn strip_nops(instrs: &mut Vec<Instruction>) {
    if instrs.is_empty() {
        return;
    }

    // Count Nops early to skip work when there are none.
    let nop_count = instrs.iter().filter(|i| i.op == OpCode::Nop).count();
    if nop_count == 0 {
        return;
    }

    let old_len = instrs.len();

    // Build old_to_new mapping. For non-Nop instructions, this is their new
    // position. For Nop instructions, they map to the next non-Nop's new
    // position (so jumps targeting the Nop land on the correct successor).
    let mut old_to_new = vec![0usize; old_len + 1];
    let mut new_idx: usize = 0;
    for old_idx in 0..old_len {
        old_to_new[old_idx] = new_idx;
        if instrs[old_idx].op != OpCode::Nop {
            new_idx += 1;
        }
    }
    // Sentinel: one past the end (used when a jump targets past the last
    // instruction, e.g. break jumps to after_loop).
    old_to_new[old_len] = new_idx;

    // Nop positions map forward to the next non-Nop's new position. Walk
    // backwards to propagate: if a Nop is at the end, it maps to the
    // sentinel. Otherwise it maps to the same new_idx as the next entry.
    // Actually, the above forward pass already does this correctly for Nops:
    // consecutive Nops all get the same new_idx because new_idx doesn't
    // advance for Nops. Let's verify with an example:
    //   instr: [A, Nop, Nop, B, Nop, C]
    //   new_idx: A→0, Nop→1, Nop→1, B→1, Nop→2, C→2, sentinel→3
    // A Jmp targeting old=1 (first Nop) maps to new=1 which is B's position.
    // A Jmp targeting old=4 (Nop before C) maps to new=2 which is C's position.
    // This is correct — jumps to Nops land on the next real instruction.

    // Adjust jump offsets. The VM semantics for Jmp/Break/Continue:
    //   target = (pos + 1) + offset  =>  offset = target - pos - 1
    // After remapping:
    //   new_offset = new_target - new_pos - 1
    for old_pos in 0..old_len {
        let inst = instrs[old_pos];
        match inst.op {
            OpCode::Jmp | OpCode::Break | OpCode::Continue => {
                let old_offset = inst.sax_val();
                // Compute old target: ip is pos+1 after fetch, then ip += offset
                let old_target = (old_pos as i32 + 1 + old_offset) as usize;
                // Clamp to valid range for the mapping lookup
                let old_target_clamped = old_target.min(old_len);
                let new_pos = old_to_new[old_pos];
                let new_target = old_to_new[old_target_clamped];
                let new_offset = new_target as i32 - new_pos as i32 - 1;
                if new_offset != old_offset {
                    instrs[old_pos] = Instruction::sax(inst.op, new_offset);
                }
            }
            OpCode::HandlePush => {
                // HandlePush uses abx encoding: bx = offset
                // VM semantics: handler_ip = (ip - 1) + offset = pos + offset
                // So old_target = pos + bx
                let old_bx = inst.bx() as usize;
                let old_target = old_pos + old_bx;
                let old_target_clamped = old_target.min(old_len);
                let new_pos = old_to_new[old_pos];
                let new_target = old_to_new[old_target_clamped];
                let new_bx = new_target - new_pos;
                if new_bx != old_bx {
                    instrs[old_pos] = Instruction::abx(OpCode::HandlePush, inst.a, new_bx as u16);
                }
            }
            _ => {}
        }
    }

    // Remove all Nop instructions by retaining only non-Nops.
    instrs.retain(|i| i.op != OpCode::Nop);
}

/// Recursively scan a cell body for local definitions and lift them to module
/// level. Local records/enums become LIR types; local cells become LIR cells.
fn lift_local_defs(body: &[Stmt], module: &mut LirModule, lowerer: &mut Lowerer) {
    for stmt in body {
        match stmt {
            Stmt::LocalRecord(r) => {
                module.types.push(lowerer.lower_record(r));
            }
            Stmt::LocalEnum(e) => {
                module.types.push(lowerer.lower_enum(e));
            }
            Stmt::LocalCell(c) => {
                module.cells.push(lowerer.lower_cell(c));
                // Recurse into the nested cell's body
                lift_local_defs(&c.body, module, lowerer);
            }
            Stmt::If(s) => {
                lift_local_defs(&s.then_body, module, lowerer);
                if let Some(ref eb) = s.else_body {
                    lift_local_defs(eb, module, lowerer);
                }
            }
            Stmt::For(s) => lift_local_defs(&s.body, module, lowerer),
            Stmt::While(s) => lift_local_defs(&s.body, module, lowerer),
            Stmt::Loop(s) => lift_local_defs(&s.body, module, lowerer),
            Stmt::Match(s) => {
                for arm in &s.arms {
                    lift_local_defs(&arm.body, module, lowerer);
                }
            }
            Stmt::Defer(s) => lift_local_defs(&s.body, module, lowerer),
            _ => {}
        }
    }
}

/// Lower an entire program to a LIR module.
pub fn lower(program: &Program, symbols: &SymbolTable, source: &str) -> LirModule {
    lower_with_debug(program, symbols, source, false).0
}

/// Lower a program, optionally recording source debug information. A debug
/// build skips the peephole passes.
pub fn lower_with_debug(
    program: &Program,
    symbols: &SymbolTable,
    source: &str,
    debug: bool,
) -> (LirModule, DebugInfo) {
    let doc_hash = format!(
        "sha256:{}",
        Sha256::digest(source.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    let mut module = LirModule::new(doc_hash);
    let mut lowerer = Lowerer::new(
        symbols,
        collect_effect_tool_bindings(program),
        collect_effect_handler_cells(program),
    );
    lowerer.debug = debug;
    for item in &program.items {
        if let Item::Cell(c) = item {
            lowerer.cell_params.insert(
                c.name.clone(),
                c.params
                    .iter()
                    .map(|p| (p.name.clone(), p.default_value.clone(), p.variadic))
                    .collect(),
            );
        }
    }

    for d in &program.directives {
        let name = match &d.value {
            Some(v) => format!("{}={}", d.name, v),
            None => d.name.clone(),
        };
        module.addons.push(LirAddon {
            kind: "directive".to_string(),
            name: Some(name),
        });
    }

    let mut tool_aliases: Vec<String> = symbols.tools.keys().cloned().collect();
    tool_aliases.sort();
    for alias in tool_aliases {
        if let Some(tool) = symbols.tools.get(&alias) {
            module.tools.push(LirTool {
                alias: alias.clone(),
                tool_id: tool.tool_path.clone(),
                version: "1.0.0".to_string(),
                mcp_url: tool.mcp_url.clone(),
            });
        }
    }

    // Lower types
    for item in &program.items {
        match item {
            Item::Record(r) => module.types.push(lowerer.lower_record(r)),
            Item::Enum(e) => module.types.push(lowerer.lower_enum(e)),
            Item::Cell(c) => module.cells.push(lowerer.lower_cell(c)),
            Item::Agent(a) => {
                module.types.push(lowerer.lower_agent_type(a));
                module.cells.push(lowerer.lower_agent_constructor(a));
                module.agents.push(LirAgent {
                    name: a.name.clone(),
                    methods: a.cells.iter().map(|c| c.name.clone()).collect(),
                });
                for cell in &a.cells {
                    let mut method = cell.clone();
                    method.name = format!("{}.{}", a.name, cell.name);
                    module.cells.push(lowerer.lower_cell(&method));
                }
                for g in &a.grants {
                    let mut grants = serde_json::Map::new();
                    for c in &g.constraints {
                        let val = match &c.value {
                            Expr::StringLit(s, _) => serde_json::Value::String(s.clone()),
                            Expr::IntLit(n, _) => serde_json::json!(*n),
                            Expr::FloatLit(f, _) => serde_json::json!(*f),
                            Expr::BoolLit(b, _) => serde_json::json!(*b),
                            _ => serde_json::Value::Null,
                        };
                        grants.insert(c.key.clone(), val);
                    }
                    module.policies.push(LirPolicy {
                        tool_alias: g.tool_alias.clone(),
                        grants: serde_json::Value::Object(grants),
                    });
                }
            }
            Item::Process(p) => {
                module.types.push(lowerer.lower_process_type(p));
                module.cells.push(lowerer.lower_process_constructor(p));
                module.addons.push(LirAddon {
                    kind: p.kind.clone(),
                    name: Some(p.name.clone()),
                });
                for (key, val) in &p.configs {
                    let json_val = if let Some(cv) = try_const_eval(val) {
                        match cv {
                            ConstValue::Int(n) => n.to_string(),
                            ConstValue::BigInt(n) => n.to_string(),
                            ConstValue::Float(f) => f.to_string(),
                            ConstValue::String(s) => {
                                serde_json::to_string(&s).unwrap_or_else(|_| format!("\"{}\"", s))
                            }
                            ConstValue::Bytes(b) => {
                                serde_json::to_string(&b).unwrap_or_else(|_| "[]".to_string())
                            }
                            ConstValue::Bool(b) => b.to_string(),
                            ConstValue::Null => "null".to_string(),
                        }
                    } else {
                        "null".to_string()
                    };
                    module.addons.push(LirAddon {
                        kind: "process.config".to_string(),
                        name: Some(format!("{}.{}={}", p.name, key, json_val)),
                    });
                }
                if !p.pipeline_stages.is_empty() {
                    let stages_json = serde_json::to_string(&p.pipeline_stages).unwrap_or_default();
                    module.addons.push(LirAddon {
                        kind: "pipeline.stages".to_string(),
                        name: Some(format!("{}={}", p.name, stages_json)),
                    });
                }
                if p.kind == "machine" && !p.machine_states.is_empty() {
                    let initial = p
                        .machine_initial
                        .clone()
                        .or_else(|| p.machine_states.first().map(|s| s.name.clone()))
                        .unwrap_or_default();
                    module.addons.push(LirAddon {
                        kind: "machine.initial".to_string(),
                        name: Some(format!("{}={}", p.name, initial)),
                    });
                    for state in &p.machine_states {
                        let params: Vec<serde_json::Value> = state
                            .params
                            .iter()
                            .map(|param| {
                                serde_json::json!({
                                    "name": param.name,
                                    "type": format_type_expr(&param.ty),
                                })
                            })
                            .collect();
                        let guard = state.guard.as_ref().and_then(encode_machine_expr);
                        let transition_args: Vec<serde_json::Value> = state
                            .transition_args
                            .iter()
                            .filter_map(encode_machine_expr)
                            .collect();
                        let payload = serde_json::json!({
                            "machine": p.name,
                            "state": state.name,
                            "terminal": state.terminal,
                            "transition_to": state.transition_to,
                            "params": params,
                            "guard": guard,
                            "transition_args": transition_args,
                        });
                        module.addons.push(LirAddon {
                            kind: "machine.state".to_string(),
                            name: Some(payload.to_string()),
                        });
                    }
                }
                for cell in &p.cells {
                    let mut lowered = cell.clone();
                    lowered.name = format!("{}.{}", p.name, cell.name);
                    module.cells.push(lowerer.lower_cell(&lowered));
                }
                if p.kind == "pipeline"
                    && !p.pipeline_stages.is_empty()
                    && !p.cells.iter().any(|c| c.name == "run")
                {
                    let span = p.span;
                    let value_name = "__pipeline_value".to_string();
                    let mut body = vec![Stmt::Let(LetStmt {
                        name: value_name.clone(),
                        mutable: true,
                        pattern: None,
                        ty: Some(TypeExpr::Named("Any".to_string(), span)),
                        value: Expr::Ident("input".to_string(), span),
                        span,
                    })];
                    for stage in &p.pipeline_stages {
                        let callee = pipeline_stage_callee_expr(stage, span);
                        let call = Expr::Call(
                            Box::new(callee),
                            vec![CallArg::Positional(Expr::Ident(value_name.clone(), span))],
                            span,
                        );
                        body.push(Stmt::Assign(AssignStmt {
                            target: AssignTarget::Variable(value_name.clone()),
                            value: call,
                            span,
                        }));
                    }
                    body.push(Stmt::Return(ReturnStmt {
                        value: Expr::Ident(value_name, span),
                        span,
                    }));
                    let generated = CellDef {
                        name: format!("{}.run", p.name),
                        generic_params: vec![],
                        params: vec![
                            Param {
                                name: "self".to_string(),
                                ty: TypeExpr::Named("Json".to_string(), span),
                                default_value: None,
                                variadic: false,
                                span,
                            },
                            Param {
                                name: "input".to_string(),
                                ty: TypeExpr::Named("Any".to_string(), span),
                                default_value: None,
                                variadic: false,
                                span,
                            },
                        ],
                        return_type: Some(TypeExpr::Named("Any".to_string(), span)),
                        effects: vec![],
                        body,
                        is_pub: false,
                        is_async: false,
                        is_extern: false,
                        must_use: false,
                        where_clauses: vec![],
                        span,
                        doc: None,
                        deprecated: None,
                    };
                    module.cells.push(lowerer.lower_cell(&generated));
                }
                for g in &p.grants {
                    let mut grants = serde_json::Map::new();
                    for c in &g.constraints {
                        let val = match &c.value {
                            Expr::StringLit(s, _) => serde_json::Value::String(s.clone()),
                            Expr::IntLit(n, _) => serde_json::json!(*n),
                            Expr::FloatLit(f, _) => serde_json::json!(*f),
                            Expr::BoolLit(b, _) => serde_json::json!(*b),
                            _ => serde_json::Value::Null,
                        };
                        grants.insert(c.key.clone(), val);
                    }
                    module.policies.push(LirPolicy {
                        tool_alias: g.tool_alias.clone(),
                        grants: serde_json::Value::Object(grants),
                    });
                }
            }
            Item::Effect(e) => module.effects.push(lowerer.lower_effect(e)),
            Item::EffectBind(b) => module.effect_binds.push(LirEffectBind {
                effect_path: b.effect_path.clone(),
                tool_alias: b.tool_alias.clone(),
            }),
            Item::Handler(h) => {
                module
                    .handlers
                    .push(lowerer.lower_handler(h, &mut module.cells));
            }
            Item::Addon(a) => module.addons.push(LirAddon {
                kind: a.kind.clone(),
                name: a.name.clone(),
            }),
            Item::UseTool(_) => {}
            Item::Grant(g) => {
                let mut grants = serde_json::Map::new();
                for c in &g.constraints {
                    let val = match &c.value {
                        Expr::StringLit(s, _) => serde_json::Value::String(s.clone()),
                        Expr::IntLit(n, _) => serde_json::json!(*n),
                        Expr::FloatLit(f, _) => serde_json::json!(*f),
                        Expr::BoolLit(b, _) => serde_json::json!(*b),
                        _ => serde_json::Value::Null,
                    };
                    grants.insert(c.key.clone(), val);
                }
                module.policies.push(LirPolicy {
                    tool_alias: g.tool_alias.clone(),
                    grants: serde_json::Value::Object(grants),
                });
            }
            Item::TypeAlias(ta) => module.addons.push(LirAddon {
                kind: "type_alias".into(),
                name: Some(ta.name.clone()),
            }),
            Item::Trait(t) => module.addons.push(LirAddon {
                kind: "trait".into(),
                name: Some(t.name.clone()),
            }),
            Item::Impl(i) => {
                module.addons.push(LirAddon {
                    kind: "impl".into(),
                    name: Some(format!("{} for {}", i.trait_name, i.target_type)),
                });
                // T208: lower each impl method as a module-level cell
                for method in &i.cells {
                    let mut lifted = method.clone();
                    lifted.name = format!("{}.{}", i.target_type, method.name);
                    module.cells.push(lowerer.lower_cell(&lifted));
                }
            }
            Item::Import(i) => module.addons.push(LirAddon {
                kind: "import".into(),
                name: Some(i.path.join(".")),
            }),
            Item::ConstDecl(c) => module.addons.push(LirAddon {
                kind: "const".into(),
                name: Some(c.name.clone()),
            }),
            Item::MacroDecl(m) => module.addons.push(LirAddon {
                kind: "macro_decl".into(),
                name: Some(m.name.clone()),
            }),
        }
    }

    // Lift local definitions (nested records, enums, cells) from cell bodies
    // to module level.
    for item in &program.items {
        let bodies: Vec<&[Stmt]> = match item {
            Item::Cell(c) => vec![&c.body],
            Item::Process(p) => p.cells.iter().map(|c| c.body.as_slice()).collect(),
            Item::Agent(a) => a.cells.iter().map(|c| c.body.as_slice()).collect(),
            _ => vec![],
        };
        for body in bodies {
            lift_local_defs(body, &mut module, &mut lowerer);
        }
    }

    // Lambda cells are appended after top-level cells. Patch closure opcodes
    // to absolute module cell indices before we append.
    let lambda_base = module.cells.len() as u16;
    for cell in &mut module.cells {
        patch_lambda_closure_indices(cell, lambda_base);
    }
    for cell in &mut lowerer.lambda_cells {
        patch_lambda_closure_indices(cell, lambda_base);
    }
    module.cells.append(&mut lowerer.lambda_cells);

    // Collect string table
    module.strings = lowerer.strings;
    (module, lowerer.debug_info)
}

/// Result of compile-time constant evaluation for `comptime` expressions.
#[derive(Debug, Clone)]
enum ConstValue {
    Int(i64),
    BigInt(BigInt),
    Float(f64),
    String(String),
    Bytes(Vec<u8>),
    Bool(bool),
    Null,
}

/// Attempt to evaluate an expression at compile time.
///
/// Returns `Some(ConstValue)` if the expression can be fully reduced to a
/// constant, `None` otherwise (e.g. when it references variables or calls).
fn try_const_eval(expr: &Expr) -> Option<ConstValue> {
    match expr {
        // Leaf literals
        Expr::IntLit(n, _) => Some(ConstValue::Int(*n)),
        Expr::BigIntLit(n, _) => Some(ConstValue::BigInt(n.clone())),
        Expr::FloatLit(f, _) => Some(ConstValue::Float(*f)),
        Expr::StringLit(s, _) | Expr::RawStringLit(s, _) => Some(ConstValue::String(s.clone())),
        Expr::BytesLit(bytes, _) => Some(ConstValue::Bytes(bytes.clone())),
        Expr::BoolLit(b, _) => Some(ConstValue::Bool(*b)),
        Expr::NullLit(_) => Some(ConstValue::Null),

        // Unary operators
        Expr::UnaryOp(op, inner, _) => {
            let val = try_const_eval(inner)?;
            match (op, val) {
                (UnaryOp::Neg, ConstValue::Int(n)) => Some(ConstValue::Int(n.wrapping_neg())),
                (UnaryOp::Neg, ConstValue::Float(f)) => Some(ConstValue::Float(-f)),
                (UnaryOp::Neg, ConstValue::BigInt(n)) => {
                    let negated = -n;
                    // If the negated BigInt fits in i64, fold to Int
                    use num_traits::ToPrimitive;
                    if let Some(i) = negated.to_i64() {
                        Some(ConstValue::Int(i))
                    } else {
                        Some(ConstValue::BigInt(negated))
                    }
                }
                (UnaryOp::Not, ConstValue::Bool(b)) => Some(ConstValue::Bool(!b)),
                (UnaryOp::BitNot, ConstValue::Int(n)) => Some(ConstValue::Int(!n)),
                _ => None,
            }
        }

        // Binary operators
        Expr::BinOp(lhs, op, rhs, _) => {
            let l = try_const_eval(lhs)?;
            let r = try_const_eval(rhs)?;
            match (l, op, r) {
                // Int arithmetic
                (ConstValue::Int(a), BinOp::Add, ConstValue::Int(b)) => {
                    Some(ConstValue::Int(a.wrapping_add(b)))
                }
                (ConstValue::Int(a), BinOp::Sub, ConstValue::Int(b)) => {
                    Some(ConstValue::Int(a.wrapping_sub(b)))
                }
                (ConstValue::Int(a), BinOp::Mul, ConstValue::Int(b)) => {
                    Some(ConstValue::Int(a.wrapping_mul(b)))
                }
                (ConstValue::Int(a), BinOp::Div, ConstValue::Int(b)) if b != 0 => {
                    Some(ConstValue::Int(a / b))
                }
                (ConstValue::Int(a), BinOp::FloorDiv, ConstValue::Int(b)) if b != 0 => {
                    Some(ConstValue::Int(a.div_euclid(b)))
                }
                (ConstValue::Int(a), BinOp::Mod, ConstValue::Int(b)) if b != 0 => {
                    Some(ConstValue::Int(a.rem_euclid(b)))
                }
                (ConstValue::Int(a), BinOp::Pow, ConstValue::Int(b)) if b >= 0 => {
                    Some(ConstValue::Int(a.wrapping_pow(b as u32)))
                }
                (ConstValue::Int(a), BinOp::BitAnd, ConstValue::Int(b)) => {
                    Some(ConstValue::Int(a & b))
                }
                (ConstValue::Int(a), BinOp::BitOr, ConstValue::Int(b)) => {
                    Some(ConstValue::Int(a | b))
                }
                (ConstValue::Int(a), BinOp::BitXor, ConstValue::Int(b)) => {
                    Some(ConstValue::Int(a ^ b))
                }
                (ConstValue::Int(a), BinOp::Shl, ConstValue::Int(b)) if (0..64).contains(&b) => {
                    Some(ConstValue::Int(a.wrapping_shl(b as u32)))
                }
                (ConstValue::Int(a), BinOp::Shr, ConstValue::Int(b)) if (0..64).contains(&b) => {
                    Some(ConstValue::Int(a.wrapping_shr(b as u32)))
                }

                // Float arithmetic
                (ConstValue::Float(a), BinOp::Add, ConstValue::Float(b)) => {
                    Some(ConstValue::Float(a + b))
                }
                (ConstValue::Float(a), BinOp::Sub, ConstValue::Float(b)) => {
                    Some(ConstValue::Float(a - b))
                }
                (ConstValue::Float(a), BinOp::Mul, ConstValue::Float(b)) => {
                    Some(ConstValue::Float(a * b))
                }
                (ConstValue::Float(a), BinOp::Div, ConstValue::Float(b)) if b != 0.0 => {
                    Some(ConstValue::Float(a / b))
                }
                (ConstValue::Float(a), BinOp::Pow, ConstValue::Float(b)) => {
                    Some(ConstValue::Float(a.powf(b)))
                }

                // Mixed int/float promotion
                (ConstValue::Int(a), BinOp::Add, ConstValue::Float(b)) => {
                    Some(ConstValue::Float(a as f64 + b))
                }
                (ConstValue::Float(a), BinOp::Add, ConstValue::Int(b)) => {
                    Some(ConstValue::Float(a + b as f64))
                }
                (ConstValue::Int(a), BinOp::Sub, ConstValue::Float(b)) => {
                    Some(ConstValue::Float(a as f64 - b))
                }
                (ConstValue::Float(a), BinOp::Sub, ConstValue::Int(b)) => {
                    Some(ConstValue::Float(a - b as f64))
                }
                (ConstValue::Int(a), BinOp::Mul, ConstValue::Float(b)) => {
                    Some(ConstValue::Float(a as f64 * b))
                }
                (ConstValue::Float(a), BinOp::Mul, ConstValue::Int(b)) => {
                    Some(ConstValue::Float(a * b as f64))
                }
                (ConstValue::Int(a), BinOp::Div, ConstValue::Float(b)) if b != 0.0 => {
                    Some(ConstValue::Float(a as f64 / b))
                }
                (ConstValue::Float(a), BinOp::Div, ConstValue::Int(b)) if b != 0 => {
                    Some(ConstValue::Float(a / b as f64))
                }

                // String concatenation
                (ConstValue::String(a), BinOp::Add, ConstValue::String(b)) => {
                    Some(ConstValue::String(format!("{}{}", a, b)))
                }
                (ConstValue::String(a), BinOp::Concat, ConstValue::String(b)) => {
                    Some(ConstValue::String(format!("{}{}", a, b)))
                }

                // Comparison (Int)
                (ConstValue::Int(a), BinOp::Eq, ConstValue::Int(b)) => {
                    Some(ConstValue::Bool(a == b))
                }
                (ConstValue::Int(a), BinOp::NotEq, ConstValue::Int(b)) => {
                    Some(ConstValue::Bool(a != b))
                }
                (ConstValue::Int(a), BinOp::Lt, ConstValue::Int(b)) => {
                    Some(ConstValue::Bool(a < b))
                }
                (ConstValue::Int(a), BinOp::LtEq, ConstValue::Int(b)) => {
                    Some(ConstValue::Bool(a <= b))
                }
                (ConstValue::Int(a), BinOp::Gt, ConstValue::Int(b)) => {
                    Some(ConstValue::Bool(a > b))
                }
                (ConstValue::Int(a), BinOp::GtEq, ConstValue::Int(b)) => {
                    Some(ConstValue::Bool(a >= b))
                }

                // Boolean logic
                (ConstValue::Bool(a), BinOp::And, ConstValue::Bool(b)) => {
                    Some(ConstValue::Bool(a && b))
                }
                (ConstValue::Bool(a), BinOp::Or, ConstValue::Bool(b)) => {
                    Some(ConstValue::Bool(a || b))
                }

                // Spaceship (Int)
                (ConstValue::Int(a), BinOp::Spaceship, ConstValue::Int(b)) => {
                    Some(ConstValue::Int(if a < b {
                        -1
                    } else if a == b {
                        0
                    } else {
                        1
                    }))
                }

                _ => None,
            }
        }

        // Block expressions: evaluate if the block is a single expression statement
        Expr::BlockExpr(stmts, _) => {
            if stmts.len() == 1 {
                if let Stmt::Expr(ExprStmt { expr: inner, .. }) = &stmts[0] {
                    return try_const_eval(inner);
                }
                if let Stmt::Return(ReturnStmt { value: inner, .. }) = &stmts[0] {
                    return try_const_eval(inner);
                }
            }
            None
        }

        // Nested comptime just recurses
        Expr::ComptimeExpr(inner, _) => try_const_eval(inner),

        // Anything else (variables, calls, etc.) is not a compile-time constant
        _ => None,
    }
}

/// Literals with more elements than this are built incrementally (see `ListLit`).
const MAX_INLINE_LITERAL_ELEMS: usize = 64;

/// Key the parser gives a `...expr` entry inside a map literal.
const MAP_SPREAD_KEY: &str = "__spread";

/// A map literal needs incremental lowering if it spreads another map or is too
/// big for the 1 + 2N consecutive-register form.
fn map_lit_needs_incremental_lowering(pairs: &[(Expr, Expr)]) -> bool {
    pairs.len() > MAX_INLINE_LITERAL_ELEMS / 2
        || pairs
            .iter()
            .any(|(k, _)| matches!(k, Expr::StringLit(name, _) if name == MAP_SPREAD_KEY))
}

/// Tracks an active enclosing `handle` body or handler clause so `break` and
/// `continue` statements can emit matching `HandlePop` cleanup instructions.
#[derive(Clone, Copy, Debug)]
enum ActiveHandleScope {
    Body { clause_count: usize },
    Clause,
}

/// Tracks a loop for break/continue patching
struct LoopContext {
    label: Option<String>,
    /// Register that receives the value of `break <expr>` (`loop` used as an expression).
    result_reg: Option<u8>,
    break_jumps: Vec<usize>,
    /// Indices of continue Jmp instructions that need forward-patching.
    /// For for-loops, these jump to the iterator-advance (idx += 1) section
    /// rather than to `start` (which would skip the increment and cause
    /// infinite loops).
    continue_jumps: Vec<usize>,
    /// Depth of `active_handle_scopes` when this loop was entered.
    /// `break`/`continue` targeting this loop must unwind any handle scopes above this depth.
    handle_scope_depth: usize,
}

struct Lowerer<'a> {
    symbols: &'a SymbolTable,
    tool_indices: HashMap<String, u16>,
    effect_tool_bindings: HashMap<String, String>,
    effect_handler_cells: HashMap<String, String>,
    strings: Vec<String>,
    loop_stack: Vec<LoopContext>,
    lambda_cells: Vec<LirCell>,
    /// Numbers `<lambda/N>` and `<compose/N>` cells uniquely.
    lambda_counter: usize,
    /// Whether to record source debug information.
    debug: bool,
    debug_info: DebugInfo,
    /// Statement marks of the cell currently being lowered.
    marks: Vec<StmtMark>,
    /// Defer blocks registered so far in the current function scope, each with the
    /// register of its "has been registered at runtime" flag and the lexical
    /// variable-to-register bindings captured at the `defer` site. Blocks are emitted
    /// in LIFO order before returns, guarded by the flag, so a `defer` inside a branch
    /// that was not taken does not run.
    defer_stack: Vec<(u8, Vec<Stmt>, HashMap<String, u16>)>,
    /// Flag registers allocated for the current function scope (zeroed at entry).
    defer_flags: Vec<u8>,
    /// Result register for the next `loop` statement (set when a `loop` is used as
    /// an expression so that `break value` has somewhere to put its value).
    pending_loop_result: Option<u8>,
    /// Accumulated effect handler metadata for the current cell being lowered.
    /// Each entry corresponds to one HandlePush instruction emitted.
    effect_handler_metas: Vec<LirEffectHandlerMeta>,
    /// Nesting depth of active `handle` bodies and handler clauses in the current cell.
    /// When `> 0`, `OpCode::TailCall` is disabled so `OpCode::Return` cleans up handlers.
    handle_depth: usize,
    /// Stack of active `handle` bodies and handler clauses in the current cell.
    active_handle_scopes: Vec<ActiveHandleScope>,
    /// Parameter lists of the module's top-level cells: (name, default, variadic).
    /// Used to bind named arguments by name and to fill in defaults at call sites.
    cell_params: HashMap<String, Vec<(String, Option<Expr>, bool)>>,
}

impl<'a> Lowerer<'a> {
    fn new(
        symbols: &'a SymbolTable,
        effect_tool_bindings: HashMap<String, String>,
        effect_handler_cells: HashMap<String, String>,
    ) -> Self {
        let mut tool_aliases: Vec<String> = symbols.tools.keys().cloned().collect();
        tool_aliases.sort();
        let tool_indices = tool_aliases
            .into_iter()
            .enumerate()
            .map(|(idx, alias)| (alias, idx as u16))
            .collect();
        Self {
            symbols,
            tool_indices,
            effect_tool_bindings,
            effect_handler_cells,
            strings: Vec::new(),
            loop_stack: Vec::new(),
            lambda_cells: Vec::new(),
            lambda_counter: 0,
            debug: false,
            debug_info: DebugInfo::default(),
            marks: Vec::new(),
            defer_stack: Vec::new(),
            defer_flags: Vec::new(),
            pending_loop_result: None,
            effect_handler_metas: Vec::new(),
            handle_depth: 0,
            active_handle_scopes: Vec::new(),
            cell_params: HashMap::new(),
        }
    }

    /// Emit `HandlePop` instructions in reverse order for every active `handle`
    /// body or handler clause entered after `target_depth`.
    fn emit_handle_pops_to_depth(&self, target_depth: usize, instrs: &mut Vec<Instruction>) {
        if target_depth < self.active_handle_scopes.len() {
            for scope in self.active_handle_scopes[target_depth..].iter().rev() {
                match *scope {
                    ActiveHandleScope::Body { clause_count } => {
                        for _ in 0..clause_count {
                            instrs.push(Instruction::ax(OpCode::HandlePop, 0));
                        }
                    }
                    ActiveHandleScope::Clause => {
                        instrs.push(Instruction::ax(OpCode::HandlePop, 1));
                    }
                }
            }
        }
    }

    /// Rewrite a call to a known top-level cell so that the arguments are
    /// positional, in parameter order, with named arguments bound by name and
    /// defaults filled in. Returns `None` when no rewrite is needed (or possible).
    fn normalize_call_args(&self, name: &str, args: &[CallArg]) -> Option<Vec<CallArg>> {
        let params = self.cell_params.get(name)?;
        if args.iter().any(|a| matches!(a, CallArg::Role(..))) {
            return None;
        }
        let positional: Vec<&CallArg> = args
            .iter()
            .filter(|a| matches!(a, CallArg::Positional(_)))
            .collect();
        let has_named = args.iter().any(|a| matches!(a, CallArg::Named(..)));
        let fixed = params.iter().filter(|p| !p.2).count();
        if !has_named && positional.len() >= fixed {
            return None;
        }
        let mut out: Vec<CallArg> = Vec::with_capacity(params.len());
        let mut next = 0usize;
        for (pname, default, variadic) in params {
            if *variadic {
                out.extend(positional[next..].iter().map(|a| (*a).clone()));
                next = positional.len();
            } else if next < positional.len() {
                out.push(positional[next].clone());
                next += 1;
            } else if let Some(named) = args
                .iter()
                .find(|a| matches!(a, CallArg::Named(n, _, _) if n == pname))
            {
                match named {
                    CallArg::Named(_, e, _) => out.push(CallArg::Positional(e.clone())),
                    _ => unreachable!(),
                }
            } else if let Some(d) = default {
                out.push(CallArg::Positional(d.clone()));
            } else {
                return None;
            }
        }
        if next < positional.len() {
            return None;
        }
        Some(out)
    }

    fn intern_string(&mut self, s: &str) -> u16 {
        if let Some(idx) = self.strings.iter().position(|x| x == s) {
            idx as u16
        } else {
            let idx = self.strings.len() as u16;
            self.strings.push(s.to_string());
            idx
        }
    }

    fn resolve_effect_tool_binding<'b>(&'b self, effect_path: &'b str) -> Option<&'b str> {
        if let Some(alias) = self.effect_tool_bindings.get(effect_path) {
            return Some(alias.as_str());
        }
        let mut prefix = effect_path;
        while let Some((head, _)) = prefix.rsplit_once('.') {
            if let Some(alias) = self.effect_tool_bindings.get(head) {
                return Some(alias.as_str());
            }
            prefix = head;
        }
        None
    }

    fn lower_call_arg_regs(
        &mut self,
        args: &[CallArg],
        implicit_self_arg: Option<u8>,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) -> Vec<u8> {
        let mut arg_regs = Vec::new();
        if let Some(self_reg) = implicit_self_arg {
            arg_regs.push(self_reg);
        }
        for arg in args {
            match arg {
                CallArg::Positional(e) | CallArg::Named(_, e, _) => {
                    arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                }
                CallArg::Role(name, content, _) => {
                    let content_reg = self.lower_expr(content, ra, consts, instrs);
                    let prefix_reg = ra.alloc_temp();
                    let kidx = consts.len() as u16;
                    consts.push(Constant::String(format!("{}: ", name)));
                    instrs.push(Instruction::abx(OpCode::LoadK, prefix_reg, kidx));
                    let dest = ra.alloc_temp();
                    instrs.push(Instruction::abc(
                        OpCode::Concat,
                        dest,
                        prefix_reg,
                        content_reg,
                    ));
                    arg_regs.push(dest);
                }
            }
        }
        arg_regs
    }

    fn emit_call_with_regs(
        &mut self,
        callee_reg: u8,
        arg_regs: &[u8],
        ra: &mut RegAlloc,
        instrs: &mut Vec<Instruction>,
    ) -> u8 {
        let base = ra.alloc_block(1 + arg_regs.len() as u8);
        if callee_reg != base {
            instrs.push(Instruction::abc(OpCode::Move, base, callee_reg, 0));
        }

        // Move arguments in reverse order to avoid overwriting source registers
        // that might also be destinations (e.g., moving r3->r5 then r5->r6)
        for (i, &reg) in arg_regs.iter().enumerate().rev() {
            let target = base + 1 + i as u8;
            if reg != target {
                instrs.push(Instruction::abc(OpCode::Move, target, reg, 0));
            }
        }

        let result_reg = ra.alloc_temp();
        instrs.push(Instruction::abc(
            OpCode::Call,
            base,
            arg_regs.len() as u8,
            1,
        ));
        instrs.push(Instruction::abc(OpCode::Move, result_reg, base, 0));
        result_reg
    }

    /// Emit a tail call: sets up callee and args in consecutive registers,
    /// then emits TailCall instead of Call+Return.
    fn emit_tail_call_with_regs(
        &mut self,
        callee_reg: u8,
        arg_regs: &[u8],
        ra: &mut RegAlloc,
        instrs: &mut Vec<Instruction>,
    ) {
        // Note: For tail calls we don't free temps - the call never returns
        // to this frame, so register cleanup happens naturally
        let base = ra.alloc_block(1 + arg_regs.len() as u8);
        if callee_reg != base {
            instrs.push(Instruction::abc(OpCode::Move, base, callee_reg, 0));
        }

        for (i, &reg) in arg_regs.iter().enumerate() {
            let target = base + 1 + i as u8;
            if reg != target {
                instrs.push(Instruction::abc(OpCode::Move, target, reg, 0));
            }
        }

        instrs.push(Instruction::abc(
            OpCode::TailCall,
            base,
            arg_regs.len() as u8,
            0,
        ));
    }

    fn lower_named_call_target(
        &mut self,
        callee_name: &str,
        args: &[CallArg],
        implicit_self_arg: Option<u8>,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) -> u8 {
        let callee_reg = ra.alloc_temp();
        let callee_idx = consts.len() as u16;
        consts.push(Constant::String(callee_name.to_string()));
        instrs.push(Instruction::abx(OpCode::LoadK, callee_reg, callee_idx));
        let arg_regs = self.lower_call_arg_regs(args, implicit_self_arg, ra, consts, instrs);
        let arg_regs = self.pack_variadic_args(callee_name, arg_regs, ra, consts, instrs);
        self.emit_call_with_regs(callee_reg, &arg_regs, ra, instrs)
    }

    /// If `callee_name` refers to a cell with a variadic last parameter,
    /// pack the extra arguments beyond the fixed params into a list.
    fn pack_variadic_args(
        &self,
        callee_name: &str,
        arg_regs: Vec<u8>,
        ra: &mut RegAlloc,
        _consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) -> Vec<u8> {
        if let Some(cell_info) = self.symbols.cells.get(callee_name) {
            let has_variadic = cell_info.params.last().is_some_and(|(_, _, v)| *v);
            if has_variadic && !cell_info.params.is_empty() {
                let fixed_count = cell_info.params.len() - 1;
                if arg_regs.len() >= fixed_count {
                    let mut result = arg_regs[..fixed_count].to_vec();
                    let variadic_regs = &arg_regs[fixed_count..];
                    // Create a new list and append each variadic arg
                    let list_reg = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::NewList, list_reg, 0, 0));
                    for &reg in variadic_regs {
                        instrs.push(Instruction::abc(OpCode::Append, list_reg, reg, 0));
                    }
                    result.push(list_reg);
                    return result;
                }
            }
        }
        arg_regs
    }

    fn lower_record(&mut self, r: &RecordDef) -> LirType {
        self.intern_string(&r.name);
        LirType {
            kind: "record".to_string(),
            name: r.name.clone(),
            fields: r
                .fields
                .iter()
                .map(|f| {
                    self.intern_string(&f.name);
                    LirField {
                        name: f.name.clone(),
                        ty: format_type_expr(&f.ty),
                        constraints: if f.constraint.is_some() {
                            vec!["has_constraint".into()]
                        } else {
                            vec![]
                        },
                    }
                })
                .collect(),
            variants: vec![],
        }
    }

    fn lower_enum(&mut self, e: &EnumDef) -> LirType {
        self.intern_string(&e.name);
        LirType {
            kind: "enum".to_string(),
            name: e.name.clone(),
            fields: vec![],
            variants: e
                .variants
                .iter()
                .map(|v| {
                    self.intern_string(&v.name);
                    LirVariant {
                        name: v.name.clone(),
                        payload: v.payload.as_ref().map(format_type_expr),
                    }
                })
                .collect(),
        }
    }

    fn lower_agent_type(&mut self, a: &AgentDecl) -> LirType {
        self.intern_string(&a.name);
        LirType {
            kind: "record".to_string(),
            name: a.name.clone(),
            fields: a
                .cells
                .iter()
                .map(|c| {
                    self.intern_string(&c.name);
                    LirField {
                        name: c.name.clone(),
                        ty: "String".to_string(),
                        constraints: vec![],
                    }
                })
                .collect(),
            variants: vec![],
        }
    }

    fn process_runtime_method_names<'b>(&self, p: &'b ProcessDecl) -> Vec<&'b str> {
        let mut methods: Vec<&'b str> = p.cells.iter().map(|c| c.name.as_str()).collect();
        match p.kind.as_str() {
            "memory" => {
                methods.extend([
                    "append", "recent", "remember", "recall", "upsert", "get", "query", "store",
                ]);
            }
            "machine" => {
                methods.extend([
                    "run",
                    "start",
                    "step",
                    "is_terminal",
                    "current_state",
                    "resume_from",
                ]);
            }
            "pipeline" | "orchestration" => {
                methods.push("run");
            }
            _ => {
                // Unknown/custom process kinds: no built-in methods added.
                // User-defined cells are already collected above.
            }
        }
        methods.sort_unstable();
        methods.dedup();
        methods
    }

    fn lower_process_type(&mut self, p: &ProcessDecl) -> LirType {
        self.intern_string(&p.name);
        let methods = self.process_runtime_method_names(p);
        LirType {
            kind: "record".to_string(),
            name: p.name.clone(),
            fields: methods
                .iter()
                .map(|name| {
                    self.intern_string(name);
                    LirField {
                        name: (*name).to_string(),
                        ty: "String".to_string(),
                        constraints: vec![],
                    }
                })
                .collect(),
            variants: vec![],
        }
    }

    fn lower_effect(&mut self, e: &EffectDecl) -> LirEffect {
        self.intern_string(&e.name);
        LirEffect {
            name: e.name.clone(),
            operations: e
                .operations
                .iter()
                .map(|op| LirEffectOp {
                    name: op.name.clone(),
                    params: op
                        .params
                        .iter()
                        .map(|p| LirParam {
                            name: p.name.clone(),
                            ty: format_type_expr(&p.ty),
                            register: 0,
                            variadic: false,
                        })
                        .collect(),
                    returns: op.return_type.as_ref().map(format_type_expr),
                    effects: op.effects.clone(),
                })
                .collect(),
        }
    }

    fn lower_handler(&mut self, h: &HandlerDecl, cells: &mut Vec<LirCell>) -> LirHandler {
        self.intern_string(&h.name);
        let mut handles = Vec::new();
        for handle in &h.handles {
            let mut lowered = handle.clone();
            let sanitized_op = handle.name.replace('.', "_");
            lowered.name = format!("{}.handle_{}", h.name, sanitized_op);
            let lowered_name = lowered.name.clone();
            cells.push(self.lower_cell(&lowered));
            handles.push(LirHandle {
                operation: handle.name.clone(),
                cell: lowered_name,
            });
        }
        LirHandler {
            name: h.name.clone(),
            handles,
        }
    }

    fn lower_process_constructor(&mut self, p: &ProcessDecl) -> LirCell {
        self.intern_string(&p.name);
        let mut ra = RegAlloc::new(&p.name);
        let mut constants: Vec<Constant> = Vec::new();
        let mut instructions: Vec<Instruction> = Vec::new();

        let dest = ra.alloc_temp();
        let type_idx = self.intern_string(&p.name);
        instructions.push(Instruction::abx(OpCode::NewRecord, dest, type_idx));

        for method in self.process_runtime_method_names(p) {
            let val_reg = ra.alloc_temp();
            let kidx = constants.len() as u16;
            constants.push(Constant::String(format!("{}.{}", p.name, method)));
            instructions.push(Instruction::abx(OpCode::LoadK, val_reg, kidx));
            self.emit_set_field(
                dest,
                method,
                val_reg,
                &mut ra,
                &mut constants,
                &mut instructions,
            );
        }

        instructions.push(Instruction::abc(OpCode::Return, dest, 1, 0));

        LirCell {
            name: p.name.clone(),
            params: vec![],
            returns: Some(p.name.clone()),
            registers: ra.max_regs(),
            constants,
            instructions,
            effect_handler_metas: vec![],
        }
    }

    fn lower_agent_constructor(&mut self, a: &AgentDecl) -> LirCell {
        self.intern_string(&a.name);
        let mut ra = RegAlloc::new(&a.name);
        let mut constants: Vec<Constant> = Vec::new();
        let mut instructions: Vec<Instruction> = Vec::new();

        let dest = ra.alloc_temp();
        let type_idx = self.intern_string(&a.name);
        instructions.push(Instruction::abx(OpCode::NewRecord, dest, type_idx));

        for cell in &a.cells {
            let val_reg = ra.alloc_temp();
            let kidx = constants.len() as u16;
            constants.push(Constant::String(format!("{}.{}", a.name, cell.name)));
            instructions.push(Instruction::abx(OpCode::LoadK, val_reg, kidx));
            self.emit_set_field(
                dest,
                &cell.name,
                val_reg,
                &mut ra,
                &mut constants,
                &mut instructions,
            );
        }

        instructions.push(Instruction::abc(OpCode::Return, dest, 1, 0));

        LirCell {
            name: a.name.clone(),
            params: vec![],
            returns: Some(a.name.clone()),
            registers: ra.max_regs(),
            constants,
            instructions,
            effect_handler_metas: vec![],
        }
    }

    fn next_lambda_number(&mut self) -> usize {
        self.lambda_counter += 1;
        self.lambda_counter - 1
    }

    /// Record that a statement on `line` starts at instruction `pc`.
    fn mark(&mut self, pc: usize, line: usize, ra: &RegAlloc) {
        if self.debug {
            self.marks.push(StmtMark {
                pc,
                line,
                vars: ra.named_bindings(),
            });
        }
    }

    /// Store the current cell's marks under `name`. `prologue` is the number of
    /// instructions inserted before the body after the marks were taken.
    fn finish_marks(&mut self, name: &str, prologue: usize) {
        if !self.debug {
            return;
        }
        let mut marks = std::mem::take(&mut self.marks);
        for mark in &mut marks {
            mark.pc += prologue;
        }
        // Stable sort: where statements share a start, the innermost (pushed
        // last) wins.
        marks.sort_by_key(|m| m.pc);
        marks.reverse();
        marks.dedup_by_key(|m| m.pc);
        marks.reverse();
        self.debug_info.cells.push(CellDebug {
            name: name.to_string(),
            module: None,
            stmts: marks,
        });
    }

    fn lower_cell(&mut self, cell: &CellDef) -> LirCell {
        self.intern_string(&cell.name);
        let mut ra = RegAlloc::new(&cell.name);
        let mut constants: Vec<Constant> = Vec::new();
        let mut instructions: Vec<Instruction> = Vec::new();

        // Save and reset defer stack for this cell scope
        let saved_defers = std::mem::take(&mut self.defer_stack);
        let saved_defer_flags = std::mem::take(&mut self.defer_flags);
        // Save and reset effect handler state for this cell scope
        let saved_metas = std::mem::take(&mut self.effect_handler_metas);
        let saved_handle_depth = std::mem::take(&mut self.handle_depth);
        let saved_active_handle_scopes = std::mem::take(&mut self.active_handle_scopes);
        let saved_marks = std::mem::take(&mut self.marks);

        // Allocate param registers
        let params: Vec<LirParam> = cell
            .params
            .iter()
            .map(|p| {
                let reg = ra.alloc_named(&p.name);
                LirParam {
                    name: p.name.clone(),
                    ty: format_type_expr(&p.ty),
                    register: reg,
                    variadic: p.variadic,
                }
            })
            .collect();

        // Lower body with implicit return support
        let has_return_type = cell.return_type.is_some();
        let body_len = cell.body.len();
        for (idx, stmt) in cell.body.iter().enumerate() {
            let is_last = idx == body_len - 1;
            self.mark(instructions.len(), stmt.span().line, &ra);
            // Implicit return: if last statement is an expression and cell has a return type
            if is_last && has_return_type {
                if let Stmt::Expr(es) = stmt {
                    let val_reg =
                        self.lower_expr(&es.expr, &mut ra, &mut constants, &mut instructions);
                    // Emit accumulated defer blocks in LIFO order before return
                    self.emit_defers(&mut ra, &mut constants, &mut instructions);
                    instructions.push(Instruction::abc(OpCode::Return, val_reg, 1, 0));
                    continue;
                }
                // Support match as implicit return value
                if let Stmt::Match(ms) = stmt {
                    let match_expr = Expr::MatchExpr {
                        subject: Box::new(ms.subject.clone()),
                        arms: ms.arms.clone(),
                        span: ms.span,
                    };
                    let val_reg =
                        self.lower_expr(&match_expr, &mut ra, &mut constants, &mut instructions);
                    self.emit_defers(&mut ra, &mut constants, &mut instructions);
                    instructions.push(Instruction::abc(OpCode::Return, val_reg, 1, 0));
                    continue;
                }
                // Support for-loop as implicit return value (collects into list)
                if let Stmt::For(fs) = stmt {
                    let result_reg = ra.alloc_temp();
                    instructions.push(Instruction::abc(OpCode::NewList, result_reg, 0, 0));
                    self.lower_for_as_expr(
                        fs,
                        result_reg,
                        &mut ra,
                        &mut constants,
                        &mut instructions,
                    );
                    self.emit_defers(&mut ra, &mut constants, &mut instructions);
                    instructions.push(Instruction::abc(OpCode::Return, result_reg, 1, 0));
                    continue;
                }
                // Support if/else as implicit return value
                if let Stmt::If(ifs) = stmt {
                    let result_reg = ra.alloc_temp();
                    self.lower_if_as_tail(
                        ifs,
                        result_reg,
                        &mut ra,
                        &mut constants,
                        &mut instructions,
                    );
                    self.emit_defers(&mut ra, &mut constants, &mut instructions);
                    instructions.push(Instruction::abc(OpCode::Return, result_reg, 1, 0));
                    continue;
                }
            }
            self.lower_stmt(stmt, &mut ra, &mut constants, &mut instructions);
        }

        // Ensure return at end
        if instructions.is_empty()
            || !matches!(
                instructions.last().map(|i| i.op),
                Some(OpCode::Return) | Some(OpCode::Halt)
            )
        {
            // Emit accumulated defer blocks in LIFO order before implicit return
            self.emit_defers(&mut ra, &mut constants, &mut instructions);
            let r = ra.alloc_temp();
            instructions.push(Instruction::abc(OpCode::LoadNil, r, 0, 0));
            instructions.push(Instruction::abc(OpCode::Return, r, 1, 0));
        }

        // Zero the defer flags on entry so returns on paths that never reached a
        // `defer` statement skip it.
        let body_start = instructions.len();
        Self::prepend_defer_flag_init(&self.defer_flags, &mut instructions);
        self.finish_marks(&cell.name, instructions.len() - body_start);
        self.marks = saved_marks;
        // Restore defer stack and collect effect handler metas
        self.defer_stack = saved_defers;
        self.defer_flags = saved_defer_flags;
        let effect_handler_metas = std::mem::replace(&mut self.effect_handler_metas, saved_metas);
        self.handle_depth = saved_handle_depth;
        self.active_handle_scopes = saved_active_handle_scopes;

        // Peephole optimizations (they reorder and drop instructions and move
        // values out of variables, so debug builds skip them).
        if !self.debug {
            hoist_loop_invariants(&mut instructions);
            eliminate_redundant_moves(&mut instructions);
            optimize_move_own(&mut instructions);
            eliminate_redundant_bool_eq(&mut instructions);
            strip_nops(&mut instructions);
        }

        LirCell {
            name: cell.name.clone(),
            params,
            returns: cell.return_type.as_ref().map(format_type_expr),
            registers: ra.max_regs(),
            constants,
            instructions,
            effect_handler_metas,
        }
    }

    fn lower_stmt(
        &mut self,
        stmt: &Stmt,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) {
        self.mark(instrs.len(), stmt.span().line, ra);
        match stmt {
            Stmt::Let(ls) => {
                let val_reg = self.lower_expr(&ls.value, ra, consts, instrs);
                if let Some(ref pattern) = ls.pattern {
                    self.lower_let_pattern(pattern, val_reg, ra, consts, instrs);
                } else {
                    let dest = ra.alloc_named(&ls.name);
                    if dest != val_reg {
                        instrs.push(Instruction::abc(OpCode::Move, dest, val_reg, 0));
                    }
                }
            }
            Stmt::If(ifs) => {
                let cond_reg = self.lower_expr(&ifs.condition, ra, consts, instrs);
                // Compare with True
                let true_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::LoadBool, true_reg, 1, 0));

                // Result register for Eq (fixes VM restriction on A=0 mode)
                let cmp_dest = ra.alloc_temp();

                // Skip if Equal (cond == true)
                // Eq(dest, cond, true) -> dest = (cond == true)
                instrs.push(Instruction::abc(OpCode::Eq, cmp_dest, cond_reg, true_reg));

                // If cmp_dest is FALSE, we want to JUMP to Else.
                // Test(cmp_dest, 0) -> If cmp_dest is Truthy (True) != 0 (False) -> True -> Skip Next.
                // So if True, Skip Jump.
                // If False, Don't Skip Jump -> Jump.
                instrs.push(Instruction::abc(OpCode::Test, cmp_dest, 0, 0));

                let jmp_idx = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // Jump to else/end

                let saved = ra.snapshot_bindings();
                for s in &ifs.then_body {
                    self.lower_stmt(s, ra, consts, instrs);
                }

                if let Some(ref else_body) = ifs.else_body {
                    let else_jmp_idx = instrs.len();
                    instrs.push(Instruction::sax(OpCode::Jmp, 0)); // skip else
                    let else_start = instrs.len();
                    // Patch the conditional jump
                    let offset = (else_start - jmp_idx - 1) as i32;
                    instrs[jmp_idx] = Instruction::sax(OpCode::Jmp, offset);

                    ra.restore_bindings(saved.clone());
                    for s in else_body {
                        self.lower_stmt(s, ra, consts, instrs);
                    }
                    ra.restore_bindings(saved);

                    let after_else = instrs.len();
                    let else_offset = (after_else - else_jmp_idx - 1) as i32;
                    instrs[else_jmp_idx] = Instruction::sax(OpCode::Jmp, else_offset);
                } else {
                    ra.restore_bindings(saved);
                    let after = instrs.len();
                    let offset = (after - jmp_idx - 1) as i32;
                    instrs[jmp_idx] = Instruction::sax(OpCode::Jmp, offset);
                }
                // After if statement completes, free any temps used for condition checking
                ra.free_statement_temps();
            }
            Stmt::For(fs) => {
                let iter_reg = self.lower_expr(&fs.iter, ra, consts, instrs);
                let idx_reg = ra.alloc_temp();
                let len_reg = ra.alloc_temp();
                let saved = ra.snapshot_bindings();
                let elem_reg = ra.alloc_named(&fs.var);

                // idx = 0
                let zero_idx = consts.len() as u16;
                consts.push(Constant::Int(0));
                instrs.push(Instruction::abx(OpCode::LoadK, idx_reg, zero_idx));
                // len = length(iter)
                instrs.push(Instruction::abc(
                    OpCode::Intrinsic,
                    len_reg,
                    IntrinsicId::Length as u8,
                    iter_reg,
                ));

                let loop_start = instrs.len();
                // if idx >= len, break
                // Lt evaluates to True if idx < len.
                // We want to Continue (Skip Break) if idx < len.
                // Break if Not (idx < len).
                let lt_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Lt, lt_reg, idx_reg, len_reg));

                // If lt_reg is True, Skip Next (Break).
                // Test(lt, 0): Skip if True.
                instrs.push(Instruction::abc(OpCode::Test, lt_reg, 0, 0));
                let break_jmp = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder

                // elem = iter[idx]
                instrs.push(Instruction::abc(
                    OpCode::GetIndex,
                    elem_reg,
                    iter_reg,
                    idx_reg,
                ));

                self.loop_stack.push(LoopContext {
                    label: fs.label.clone(),
                    result_reg: None,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                    handle_scope_depth: self.active_handle_scopes.len(),
                });

                // If there's a filter condition, skip the body if it's false
                if let Some(filter) = &fs.filter {
                    let cond_reg = self.lower_expr(filter, ra, consts, instrs);
                    let true_reg = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::LoadBool, true_reg, 1, 0));
                    let cmp_reg = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::Eq, cmp_reg, cond_reg, true_reg));
                    // If condition is false, skip body (jump to increment)
                    instrs.push(Instruction::abc(OpCode::Test, cmp_reg, 0, 0));
                    let skip_jmp = instrs.len();
                    instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder

                    for s in &fs.body {
                        self.lower_stmt(s, ra, consts, instrs);
                    }

                    // Patch skip jump to point past the body (to the increment)
                    let body_end = instrs.len();
                    instrs[skip_jmp] =
                        Instruction::sax(OpCode::Jmp, (body_end - skip_jmp - 1) as i32);
                } else {
                    for s in &fs.body {
                        self.lower_stmt(s, ra, consts, instrs);
                    }
                }

                ra.restore_bindings(saved);

                // idx = idx + 1
                // Continue jumps target this increment section (not loop_start)
                let increment_start = instrs.len();
                let one_idx = consts.len() as u16;
                consts.push(Constant::Int(1));
                let one_reg = ra.alloc_temp();
                instrs.push(Instruction::abx(OpCode::LoadK, one_reg, one_idx));
                instrs.push(Instruction::abc(OpCode::Add, idx_reg, idx_reg, one_reg));

                // Jump back to loop start (negative offset)
                let back_offset = loop_start as i32 - instrs.len() as i32 - 1;
                instrs.push(Instruction::sax(OpCode::Jmp, back_offset));

                // Patch break jump (forward offset, always positive)
                let after_loop = instrs.len();
                let break_offset = (after_loop - break_jmp - 1) as i32;
                instrs[break_jmp] = Instruction::sax(OpCode::Jmp, break_offset);

                // Patch any break jumps from the loop body
                let ctx = self.loop_stack.pop().unwrap();
                for bj in ctx.break_jumps {
                    instrs[bj] = Instruction::sax(OpCode::Jmp, (after_loop - bj - 1) as i32);
                }
                // Patch continue jumps to the increment section
                for cj in ctx.continue_jumps {
                    instrs[cj] = Instruction::sax(OpCode::Jmp, (increment_start - cj - 1) as i32);
                }
                // After for loop completes, free any temps used for iteration
                ra.free_statement_temps();
            }
            Stmt::Match(ms) => {
                let subj_reg = self.lower_expr(&ms.subject, ra, consts, instrs);
                let mut end_jumps = Vec::new();

                for arm in &ms.arms {
                    let saved_bindings = ra.snapshot_bindings();
                    let mut fail_jumps = Vec::new();
                    self.lower_match_pattern(
                        &arm.pattern,
                        subj_reg,
                        ra,
                        consts,
                        instrs,
                        &mut fail_jumps,
                    );

                    for s in &arm.body {
                        self.lower_stmt(s, ra, consts, instrs);
                    }
                    ra.restore_bindings(saved_bindings);
                    end_jumps.push(instrs.len());
                    instrs.push(Instruction::sax(OpCode::Jmp, 0));

                    let next_arm = instrs.len();
                    for j in fail_jumps {
                        instrs[j] = Instruction::sax(OpCode::Jmp, (next_arm - j - 1) as i32);
                    }
                }

                let end = instrs.len();
                for jmp_idx in end_jumps {
                    instrs[jmp_idx] = Instruction::sax(OpCode::Jmp, (end - jmp_idx - 1) as i32);
                }
                // After match statement completes, free any temps used for subject/patterns
                ra.free_statement_temps();
            }
            Stmt::Return(rs) => {
                // Tail call optimization: if returning a direct call to a
                // user-defined cell with no pending defers and outside any
                // active `handle` body or handler clause, emit TailCall
                // instead of Call+Return.  Only applies to plain cell calls —
                // intrinsics, tool calls, record/enum constructors are excluded
                // because they lower to different opcodes.
                if self.defer_stack.is_empty() && self.handle_depth == 0 {
                    if let Expr::Call(ref callee, ref args, _) = rs.value {
                        if let Expr::Ident(ref name, _) = **callee {
                            let is_user_cell = self.symbols.cells.contains_key(name);
                            let is_tool = self.tool_indices.contains_key(name);
                            let is_type = self.symbols.types.contains_key(name);
                            let is_agent = self.symbols.agents.contains_key(name);
                            let is_process =
                                self.symbols.processes.values().any(|p| p.name == *name);
                            let is_result = name == "ok" || name == "err";

                            if is_user_cell
                                && !is_tool
                                && !is_type
                                && !is_agent
                                && !is_process
                                && !is_result
                            {
                                let callee_reg = ra.alloc_temp();
                                let callee_idx = consts.len() as u16;
                                consts.push(Constant::String(name.to_string()));
                                instrs.push(Instruction::abx(
                                    OpCode::LoadK,
                                    callee_reg,
                                    callee_idx,
                                ));
                                let normalized = if ra.lookup(name).is_none() {
                                    self.normalize_call_args(name, args)
                                } else {
                                    None
                                };
                                let call_args: &[CallArg] = normalized.as_deref().unwrap_or(args);
                                let arg_regs =
                                    self.lower_call_arg_regs(call_args, None, ra, consts, instrs);
                                self.emit_tail_call_with_regs(callee_reg, &arg_regs, ra, instrs);
                                return;
                            }
                        }
                    }
                }
                let val_reg = self.lower_expr(&rs.value, ra, consts, instrs);
                // Emit accumulated defer blocks in LIFO order before return
                self.emit_defers(ra, consts, instrs);
                instrs.push(Instruction::abc(OpCode::Return, val_reg, 1, 0));
            }
            Stmt::Halt(hs) => {
                let msg_reg = self.lower_expr(&hs.message, ra, consts, instrs);
                instrs.push(Instruction::abc(OpCode::Halt, msg_reg, 0, 0));
            }
            Stmt::Assign(asgn) => {
                // ── Optimization: `x = append(x, elem)` → in-place OpCode::Append ──
                // When the assignment target is a variable and the RHS is
                // `append(same_var, elem)`, we can emit the dedicated Append
                // opcode which mutates the list in-place.  This avoids an
                // intermediate Intrinsic result register that would keep the
                // Arc refcount ≥ 2 across loop iterations, causing O(n)
                // copies per append (and O(n²) overall).
                if let AssignTarget::Variable(target_name) = &asgn.target {
                    if let Expr::Call(callee, args, _) = &asgn.value {
                        if let Expr::Ident(fn_name, _) = callee.as_ref() {
                            if fn_name == "append"
                                && args.len() == 2
                                && !self.symbols.cells.contains_key(fn_name.as_str())
                            {
                                // Check that the first arg is the same variable as the target
                                let first_arg_expr = match &args[0] {
                                    CallArg::Positional(e)
                                    | CallArg::Named(_, e, _)
                                    | CallArg::Role(_, e, _) => e,
                                };
                                if let Expr::Ident(arg_name, _) = first_arg_expr {
                                    if arg_name == target_name {
                                        if let Some(list_reg) = ra.lookup(target_name) {
                                            let elem_expr = match &args[1] {
                                                CallArg::Positional(e)
                                                | CallArg::Named(_, e, _)
                                                | CallArg::Role(_, e, _) => e,
                                            };
                                            let elem_reg =
                                                self.lower_expr(elem_expr, ra, consts, instrs);
                                            instrs.push(Instruction::abc(
                                                OpCode::Append,
                                                list_reg,
                                                elem_reg,
                                                0,
                                            ));
                                            // Skip normal lowering — the list is mutated in-place
                                            return;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                let val_reg = self.lower_expr(&asgn.value, ra, consts, instrs);
                match &asgn.target {
                    AssignTarget::Variable(name) => {
                        if let Some(dest) = ra.lookup(name) {
                            if dest != val_reg {
                                instrs.push(Instruction::abc(OpCode::Move, dest, val_reg, 0));
                            }
                        } else {
                            let dest = ra.alloc_named(name);
                            if dest != val_reg {
                                instrs.push(Instruction::abc(OpCode::Move, dest, val_reg, 0));
                            }
                        }
                    }
                    AssignTarget::Index(base_expr, index_expr) => {
                        let base_reg = self.lower_expr(base_expr, ra, consts, instrs);
                        let idx_reg = self.lower_expr(index_expr, ra, consts, instrs);
                        instrs.push(Instruction::abc(
                            OpCode::SetIndex,
                            base_reg,
                            idx_reg,
                            val_reg,
                        ));
                    }
                    AssignTarget::Field(base_expr, field_name) => {
                        let base_reg = self.lower_expr(base_expr, ra, consts, instrs);
                        // Key by constant string: a string-table index would not fit
                        // the 8-bit operand once a module has more than 255 strings.
                        self.emit_set_field(base_reg, field_name, val_reg, ra, consts, instrs);
                    }
                }
            }
            Stmt::Expr(es) => {
                let _ = self.lower_expr(&es.expr, ra, consts, instrs);
                // Expression statement result is discarded - free all temps
                // that were allocated above the named bindings high-water mark
                ra.free_statement_temps();
            }
            Stmt::While(ws) => {
                let loop_start = instrs.len();
                self.loop_stack.push(LoopContext {
                    label: ws.label.clone(),
                    result_reg: None,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                    handle_scope_depth: self.active_handle_scopes.len(),
                });

                let cond_reg = self.lower_expr(&ws.condition, ra, consts, instrs);
                let true_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::LoadBool, true_reg, 1, 0));
                let cmp_dest = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Eq, cmp_dest, cond_reg, true_reg));
                instrs.push(Instruction::abc(OpCode::Test, cmp_dest, 0, 0));
                let cond_jmp = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0));

                let saved = ra.snapshot_bindings();
                for s in &ws.body {
                    self.lower_stmt(s, ra, consts, instrs);
                }
                ra.restore_bindings(saved);

                let back_offset = loop_start as i32 - instrs.len() as i32 - 1;
                instrs.push(Instruction::sax(OpCode::Jmp, back_offset));

                let after = instrs.len();
                instrs[cond_jmp] = Instruction::sax(OpCode::Jmp, (after - cond_jmp - 1) as i32);

                // Patch all break jumps
                let ctx = self.loop_stack.pop().unwrap();
                for bj in ctx.break_jumps {
                    instrs[bj] = Instruction::sax(OpCode::Jmp, (after - bj - 1) as i32);
                }
                // Patch continue jumps back to loop start (re-evaluate condition)
                for cj in ctx.continue_jumps {
                    instrs[cj] = Instruction::sax(OpCode::Jmp, loop_start as i32 - cj as i32 - 1);
                }
                // After while loop completes, free any temps used for condition
                ra.free_statement_temps();
            }
            Stmt::Loop(ls) => {
                let loop_start = instrs.len();
                let result_reg = self.pending_loop_result.take();
                self.loop_stack.push(LoopContext {
                    label: ls.label.clone(),
                    result_reg,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                    handle_scope_depth: self.active_handle_scopes.len(),
                });

                let saved = ra.snapshot_bindings();
                for s in &ls.body {
                    self.lower_stmt(s, ra, consts, instrs);
                }
                ra.restore_bindings(saved);
                let back_offset = loop_start as i32 - instrs.len() as i32 - 1;
                instrs.push(Instruction::sax(OpCode::Jmp, back_offset));

                let after = instrs.len();
                let ctx = self.loop_stack.pop().unwrap();
                for bj in ctx.break_jumps {
                    instrs[bj] = Instruction::sax(OpCode::Jmp, (after - bj - 1) as i32);
                }
                // Patch continue jumps back to loop start
                for cj in ctx.continue_jumps {
                    instrs[cj] = Instruction::sax(OpCode::Jmp, loop_start as i32 - cj as i32 - 1);
                }
            }
            Stmt::Break(bs) => {
                // `break <value>`: evaluate it while still inside any active
                // `handle` scope, unwind any crossed `handle` boundaries, and
                // jump out of the target loop.
                let target_idx = if let Some(label) = &bs.label {
                    self.loop_stack
                        .iter()
                        .rposition(|ctx| ctx.label.as_deref() == Some(label))
                } else {
                    self.loop_stack.len().checked_sub(1)
                };
                if let Some(value) = &bs.value {
                    let v = self.lower_expr(value, ra, consts, instrs);
                    if let Some(dest) = target_idx.and_then(|i| self.loop_stack[i].result_reg) {
                        instrs.push(Instruction::abc(OpCode::Move, dest, v, 0));
                    }
                }
                if let Some(i) = target_idx {
                    let target_depth = self.loop_stack[i].handle_scope_depth;
                    self.emit_handle_pops_to_depth(target_depth, instrs);
                }
                let jmp_idx = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // patched when the loop ends
                if let Some(i) = target_idx {
                    self.loop_stack[i].break_jumps.push(jmp_idx);
                }
            }
            Stmt::Continue(cs) => {
                let target_idx = if let Some(label) = &cs.label {
                    self.loop_stack
                        .iter()
                        .rposition(|ctx| ctx.label.as_deref() == Some(label))
                } else {
                    self.loop_stack.len().checked_sub(1)
                };
                if let Some(i) = target_idx {
                    let target_depth = self.loop_stack[i].handle_scope_depth;
                    self.emit_handle_pops_to_depth(target_depth, instrs);
                }
                let jmp_idx = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder
                if let Some(i) = target_idx {
                    self.loop_stack[i].continue_jumps.push(jmp_idx);
                }
            }
            Stmt::Emit(es) => {
                let val_reg = self.lower_expr(&es.value, ra, consts, instrs);
                instrs.push(Instruction::abc(OpCode::Emit, val_reg, 0, 0));
            }
            Stmt::CompoundAssign(ca) => {
                let val_reg = self.lower_expr(&ca.value, ra, consts, instrs);
                let opcode = match ca.op {
                    CompoundOp::AddAssign => OpCode::Add,
                    CompoundOp::SubAssign => OpCode::Sub,
                    CompoundOp::MulAssign => OpCode::Mul,
                    CompoundOp::DivAssign => OpCode::Div,
                    CompoundOp::FloorDivAssign => OpCode::FloorDiv,
                    CompoundOp::ModAssign => OpCode::Mod,
                    CompoundOp::PowAssign => OpCode::Pow,
                    CompoundOp::BitAndAssign => OpCode::BitAnd,
                    CompoundOp::BitOrAssign => OpCode::BitOr,
                    CompoundOp::BitXorAssign => OpCode::BitXor,
                };
                match &ca.target {
                    AssignTarget::Variable(name) => {
                        let target_reg = if let Some(r) = ra.lookup(name) {
                            r
                        } else {
                            ra.alloc_named(name)
                        };
                        instrs.push(Instruction::abc(opcode, target_reg, target_reg, val_reg));
                    }
                    AssignTarget::Index(base_expr, index_expr) => {
                        let base_reg = self.lower_expr(base_expr, ra, consts, instrs);
                        let idx_reg = self.lower_expr(index_expr, ra, consts, instrs);
                        // Load current value, apply op, store back
                        let cur_reg = ra.alloc_temp();
                        instrs.push(Instruction::abc(
                            OpCode::GetIndex,
                            cur_reg,
                            base_reg,
                            idx_reg,
                        ));
                        instrs.push(Instruction::abc(opcode, cur_reg, cur_reg, val_reg));
                        instrs.push(Instruction::abc(
                            OpCode::SetIndex,
                            base_reg,
                            idx_reg,
                            cur_reg,
                        ));
                    }
                    AssignTarget::Field(base_expr, field_name) => {
                        let base_reg = self.lower_expr(base_expr, ra, consts, instrs);
                        // Load current value, apply op, store back
                        let cur_reg = ra.alloc_temp();
                        self.emit_get_field(cur_reg, base_reg, field_name, ra, consts, instrs);
                        instrs.push(Instruction::abc(opcode, cur_reg, cur_reg, val_reg));
                        self.emit_set_field(base_reg, field_name, cur_reg, ra, consts, instrs);
                    }
                }
            }
            Stmt::Defer(ds) => {
                // Register the block at runtime: set its flag here; every return
                // point runs the block only if the flag is set (LIFO order).
                let flag = ra.alloc_named(&format!("__defer_{}", self.defer_flags.len()));
                self.defer_flags.push(flag);
                instrs.push(Instruction::abc(OpCode::LoadBool, flag, 1, 0));
                let defer_bindings = ra.snapshot_bindings();
                self.defer_stack
                    .push((flag, ds.body.clone(), defer_bindings));
            }
            Stmt::Yield(ys) => {
                let val_reg = self.lower_expr(&ys.value, ra, consts, instrs);
                instrs.push(Instruction::abc(OpCode::Emit, val_reg, 0, 0));
            }
            // Local definitions are lifted to module level during lower();
            // nothing to emit inline.
            Stmt::LocalRecord(_) | Stmt::LocalEnum(_) | Stmt::LocalCell(_) => {}
        }
    }

    /// Lower an if/else statement as a tail expression, storing the result
    /// of whichever branch is taken into `result_reg`.
    fn lower_if_as_tail(
        &mut self,
        ifs: &IfStmt,
        result_reg: u8,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) {
        let cond_reg = self.lower_expr(&ifs.condition, ra, consts, instrs);
        let true_reg = ra.alloc_temp();
        instrs.push(Instruction::abc(OpCode::LoadBool, true_reg, 1, 0));
        let cmp_dest = ra.alloc_temp();
        instrs.push(Instruction::abc(OpCode::Eq, cmp_dest, cond_reg, true_reg));
        instrs.push(Instruction::abc(OpCode::Test, cmp_dest, 0, 0));
        let jmp_to_else = instrs.len();
        instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder

        // Snapshot lexical bindings so shadowing `let` bindings in `then`
        // cannot leak into `else` or enclosing code.
        let saved_bindings = ra.snapshot_bindings();

        // Then branch
        self.lower_branch_as_tail(&ifs.then_body, result_reg, ra, consts, instrs);
        let jmp_over_else = instrs.len();
        instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder

        // Else branch
        ra.restore_bindings(saved_bindings.clone());
        let else_start = instrs.len();
        instrs[jmp_to_else] = Instruction::sax(OpCode::Jmp, (else_start - jmp_to_else - 1) as i32);

        if let Some(ref else_body) = ifs.else_body {
            // Check if else body is a single Stmt::If (else-if chain)
            if else_body.len() == 1 {
                if let Stmt::If(nested_ifs) = &else_body[0] {
                    self.lower_if_as_tail(nested_ifs, result_reg, ra, consts, instrs);
                } else {
                    self.lower_branch_as_tail(else_body, result_reg, ra, consts, instrs);
                }
            } else {
                self.lower_branch_as_tail(else_body, result_reg, ra, consts, instrs);
            }
        } else {
            // No else: result is null
            instrs.push(Instruction::abc(OpCode::LoadNil, result_reg, 0, 0));
        }

        ra.restore_bindings(saved_bindings);
        let end = instrs.len();
        instrs[jmp_over_else] = Instruction::sax(OpCode::Jmp, (end - jmp_over_else - 1) as i32);
    }

    /// Lower a branch body (then or else), storing the last expression's value
    /// into `result_reg`.
    fn lower_branch_as_tail(
        &mut self,
        body: &[Stmt],
        result_reg: u8,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) {
        if body.is_empty() {
            instrs.push(Instruction::abc(OpCode::LoadNil, result_reg, 0, 0));
            return;
        }
        let last_idx = body.len() - 1;
        for (i, stmt) in body.iter().enumerate() {
            self.mark(instrs.len(), stmt.span().line, ra);
            if i == last_idx {
                // Last statement: try to capture its value
                match stmt {
                    Stmt::Expr(es) => {
                        let val = self.lower_expr(&es.expr, ra, consts, instrs);
                        if val != result_reg {
                            instrs.push(Instruction::abc(OpCode::Move, result_reg, val, 0));
                        }
                        return;
                    }
                    Stmt::If(nested_ifs) => {
                        self.lower_if_as_tail(nested_ifs, result_reg, ra, consts, instrs);
                        return;
                    }
                    Stmt::Match(ms) => {
                        let match_expr = Expr::MatchExpr {
                            subject: Box::new(ms.subject.clone()),
                            arms: ms.arms.clone(),
                            span: ms.span,
                        };
                        let val = self.lower_expr(&match_expr, ra, consts, instrs);
                        if val != result_reg {
                            instrs.push(Instruction::abc(OpCode::Move, result_reg, val, 0));
                        }
                        return;
                    }
                    _ => {
                        // Non-expression last statement: lower normally, result is null
                        self.lower_stmt(stmt, ra, consts, instrs);
                        instrs.push(Instruction::abc(OpCode::LoadNil, result_reg, 0, 0));
                        return;
                    }
                }
            }
            self.lower_stmt(stmt, ra, consts, instrs);
        }
    }

    /// Lower a for loop as an expression that collects each iteration's last
    /// expression value into an existing result list register.
    fn lower_for_as_expr(
        &mut self,
        fs: &ForStmt,
        result_reg: u8,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) {
        let iter_reg = self.lower_expr(&fs.iter, ra, consts, instrs);
        let idx_reg = ra.alloc_temp();
        let len_reg = ra.alloc_temp();
        let saved = ra.snapshot_bindings();
        let elem_reg = ra.alloc_named(&fs.var);

        // idx = 0
        let zero_idx = consts.len() as u16;
        consts.push(Constant::Int(0));
        instrs.push(Instruction::abx(OpCode::LoadK, idx_reg, zero_idx));
        // len = length(iter)
        instrs.push(Instruction::abc(
            OpCode::Intrinsic,
            len_reg,
            IntrinsicId::Length as u8,
            iter_reg,
        ));

        let loop_start = instrs.len();
        let lt_reg = ra.alloc_temp();
        instrs.push(Instruction::abc(OpCode::Lt, lt_reg, idx_reg, len_reg));
        instrs.push(Instruction::abc(OpCode::Test, lt_reg, 0, 0));
        let break_jmp = instrs.len();
        instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder

        // elem = iter[idx]
        instrs.push(Instruction::abc(
            OpCode::GetIndex,
            elem_reg,
            iter_reg,
            idx_reg,
        ));

        // Handle tuple destructuring pattern if present
        if let Some(ref pattern) = fs.pattern {
            self.lower_let_pattern(pattern, elem_reg, ra, consts, instrs);
        }

        self.loop_stack.push(LoopContext {
            label: fs.label.clone(),
            result_reg: None,
            break_jumps: Vec::new(),
            continue_jumps: Vec::new(),
            handle_scope_depth: self.active_handle_scopes.len(),
        });

        // Optional filter
        let mut filter_jmp = None;
        if let Some(ref filter) = fs.filter {
            let cond_reg = self.lower_expr(filter, ra, consts, instrs);
            let true_reg = ra.alloc_temp();
            instrs.push(Instruction::abc(OpCode::LoadBool, true_reg, 1, 0));
            let cmp_reg = ra.alloc_temp();
            instrs.push(Instruction::abc(OpCode::Eq, cmp_reg, cond_reg, true_reg));
            instrs.push(Instruction::abc(OpCode::Test, cmp_reg, 0, 0));
            filter_jmp = Some(instrs.len());
            instrs.push(Instruction::sax(OpCode::Jmp, 0));
        }

        // Lower body: all but last statement are lowered normally,
        // the last statement's expression value is appended to result.
        let body_len = fs.body.len();
        for (bidx, s) in fs.body.iter().enumerate() {
            self.mark(instrs.len(), s.span().line, ra);
            if bidx == body_len - 1 {
                if let Stmt::Expr(es) = s {
                    let val = self.lower_expr(&es.expr, ra, consts, instrs);
                    instrs.push(Instruction::abc(OpCode::Append, result_reg, val, 0));
                } else if let Stmt::For(inner_fs) = s {
                    // Nested for-as-expression: recursively collect into the same list
                    self.lower_for_as_expr(inner_fs, result_reg, ra, consts, instrs);
                } else {
                    self.lower_stmt(s, ra, consts, instrs);
                }
            } else {
                self.lower_stmt(s, ra, consts, instrs);
            }
        }

        ra.restore_bindings(saved);

        // Patch filter jump
        if let Some(fj) = filter_jmp {
            let body_end = instrs.len();
            instrs[fj] = Instruction::sax(OpCode::Jmp, (body_end - fj - 1) as i32);
        }

        // idx = idx + 1
        let increment_start = instrs.len();
        let one_idx = consts.len() as u16;
        consts.push(Constant::Int(1));
        let one_reg = ra.alloc_temp();
        instrs.push(Instruction::abx(OpCode::LoadK, one_reg, one_idx));
        instrs.push(Instruction::abc(OpCode::Add, idx_reg, idx_reg, one_reg));

        // Jump back to loop start
        let back_offset = loop_start as i32 - instrs.len() as i32 - 1;
        instrs.push(Instruction::sax(OpCode::Jmp, back_offset));

        // Patch break
        let after_loop = instrs.len();
        let break_offset = (after_loop - break_jmp - 1) as i32;
        instrs[break_jmp] = Instruction::sax(OpCode::Jmp, break_offset);

        let ctx = self.loop_stack.pop().unwrap();
        for bj in ctx.break_jumps {
            instrs[bj] = Instruction::sax(OpCode::Jmp, (after_loop - bj - 1) as i32);
        }
        for cj in ctx.continue_jumps {
            instrs[cj] = Instruction::sax(OpCode::Jmp, (increment_start - cj - 1) as i32);
        }
    }

    /// Emit all accumulated defer blocks in LIFO order (last defer first).
    /// This is called before every return point in a function.
    fn emit_defers(
        &mut self,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) {
        if self.defer_stack.is_empty() {
            return;
        }
        // Clone the defer stack so we can iterate in reverse without borrowing issues
        let defers = self.defer_stack.clone();
        // Pin live temps (such as a computed return value register) so per-statement
        // temp recycling inside defer bodies cannot overwrite them before `Return`.
        let saved_hw = ra.pin_live_temps();
        let saved_at_ret = ra.snapshot_bindings();
        for (flag, defer_body, defer_bindings) in defers.iter().rev() {
            // if !flag { skip body }   (Test with c = 0 skips the Jmp when truthy)
            instrs.push(Instruction::abc(OpCode::Test, *flag, 0, 0));
            let skip = instrs.len();
            instrs.push(Instruction::sax(OpCode::Jmp, 0));
            ra.restore_bindings(defer_bindings.clone());
            for s in defer_body {
                self.lower_stmt(s, ra, consts, instrs);
            }
            let end = instrs.len();
            instrs[skip] = Instruction::sax(OpCode::Jmp, (end - skip - 1) as i32);
        }
        ra.restore_bindings(saved_at_ret);
        ra.unpin_live_temps(saved_hw);
    }

    /// Insert `LoadBool flag, false` for each defer flag at the start of a
    /// function body. All jumps are relative, so shifting the body is safe.
    fn prepend_defer_flag_init(flags: &[u8], instrs: &mut Vec<Instruction>) {
        if flags.is_empty() {
            return;
        }
        let init: Vec<Instruction> = flags
            .iter()
            .map(|f| Instruction::abc(OpCode::LoadBool, *f, 0, 0))
            .collect();
        instrs.splice(0..0, init);
    }

    fn push_const_int(
        &mut self,
        n: i64,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) -> u8 {
        let reg = ra.alloc_temp();
        let kidx = consts.len() as u16;
        consts.push(Constant::Int(n));
        instrs.push(Instruction::abx(OpCode::LoadK, reg, kidx));
        reg
    }

    fn push_const_string(
        &mut self,
        s: &str,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) -> u8 {
        let reg = ra.alloc_temp();
        let kidx = consts.len() as u16;
        consts.push(Constant::String(s.to_string()));
        instrs.push(Instruction::abx(OpCode::LoadK, reg, kidx));
        reg
    }

    fn emit_jump_if_false(&mut self, cond_reg: u8, instrs: &mut Vec<Instruction>) -> usize {
        instrs.push(Instruction::abc(OpCode::Test, cond_reg, 0, 0));
        let jmp_idx = instrs.len();
        instrs.push(Instruction::sax(OpCode::Jmp, 0));
        jmp_idx
    }

    fn emit_get_field(
        &mut self,
        dest: u8,
        obj_reg: u8,
        field_name: &str,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) {
        // `t.0` / `t.1.0`: a numeric field name is a tuple (positional) index.
        let key_reg = match field_name.parse::<i64>() {
            Ok(n) => self.push_const_int(n, ra, consts, instrs),
            Err(_) => self.push_const_string(field_name, ra, consts, instrs),
        };
        instrs.push(Instruction::abc(OpCode::GetIndex, dest, obj_reg, key_reg));
    }

    /// Fill in the declared default of every field of record `type_name` that the
    /// constructor did not provide.
    fn emit_record_defaults(
        &mut self,
        type_name: &str,
        provided: &[&str],
        dest: u8,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) {
        let defaults: Vec<(String, Expr)> = match self.symbols.types.get(type_name) {
            Some(crate::compiler::resolve::TypeInfo {
                kind: crate::compiler::resolve::TypeInfoKind::Record(def),
                ..
            }) => def
                .fields
                .iter()
                .filter(|f| !provided.contains(&f.name.as_str()))
                .filter_map(|f| f.default_value.clone().map(|d| (f.name.clone(), d)))
                .collect(),
            _ => return,
        };
        for (field, default) in defaults {
            let val = self.lower_expr(&default, ra, consts, instrs);
            self.emit_set_field(dest, &field, val, ra, consts, instrs);
        }
    }

    fn emit_set_field(
        &mut self,
        obj_reg: u8,
        field_name: &str,
        value_reg: u8,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) {
        let key_reg = self.push_const_string(field_name, ra, consts, instrs);
        instrs.push(Instruction::abc(
            OpCode::SetIndex,
            obj_reg,
            key_reg,
            value_reg,
        ));
    }

    /// Resolve a possibly aliased local type name (e.g. `import leaf: Boxed as MyBox`)
    /// to its canonical runtime type name (`"Boxed"`).
    fn canonical_type_name<'b>(&'b self, name: &'b str) -> &'b str {
        if let Some(ti) = self.symbols.types.get(name) {
            match &ti.kind {
                crate::compiler::resolve::TypeInfoKind::Record(r) => return &r.name,
                crate::compiler::resolve::TypeInfoKind::Enum(e) => return &e.name,
                crate::compiler::resolve::TypeInfoKind::Builtin => {}
            }
        }
        name
    }

    /// Look up an `EnumVariant` in `self.symbols.types`.
    ///
    /// When `enum_opt` is `Some(enum_name)`, checks `self.symbols.types.get(enum_name)`
    /// first (handling imported aliases like `MyNode`), then falls back to matching
    /// canonical `EnumDef.name`. When `None`, searches all enums deterministically.
    fn find_enum_variant(
        &self,
        enum_opt: Option<&str>,
        variant_name: &str,
    ) -> Option<&EnumVariant> {
        if let Some(enum_name) = enum_opt {
            if let Some(ti) = self.symbols.types.get(enum_name) {
                if let crate::compiler::resolve::TypeInfoKind::Enum(e) = &ti.kind {
                    if let Some(v) = e.variants.iter().find(|v| v.name == variant_name) {
                        return Some(v);
                    }
                }
            }
            for ti in self.symbols.types.values() {
                if let crate::compiler::resolve::TypeInfoKind::Enum(e) = &ti.kind {
                    if e.name == enum_name {
                        if let Some(v) = e.variants.iter().find(|v| v.name == variant_name) {
                            return Some(v);
                        }
                    }
                }
            }
            return None;
        }

        let mut matches: Vec<(&String, &EnumVariant)> = self
            .symbols
            .types
            .iter()
            .filter_map(|(k, ti)| {
                if let crate::compiler::resolve::TypeInfoKind::Enum(e) = &ti.kind {
                    e.variants
                        .iter()
                        .find(|v| v.name == variant_name)
                        .map(|v| (k, v))
                } else {
                    None
                }
            })
            .collect();
        matches.sort_by_key(|(k, _)| *k);
        matches.into_iter().next().map(|(_, v)| v)
    }

    /// Look up an `EnumVariant` for a constructor call, disambiguating bare variant
    /// names by argument shape when multiple enums declare the same variant name.
    fn find_enum_variant_for_args(
        &self,
        enum_opt: Option<&str>,
        variant_name: &str,
        args: &[CallArg],
    ) -> Option<&EnumVariant> {
        if enum_opt.is_some() {
            return self.find_enum_variant(enum_opt, variant_name);
        }

        let mut matches: Vec<(&String, &EnumVariant)> = self
            .symbols
            .types
            .iter()
            .filter_map(|(k, ti)| {
                if let crate::compiler::resolve::TypeInfoKind::Enum(e) = &ti.kind {
                    e.variants
                        .iter()
                        .find(|v| v.name == variant_name)
                        .map(|v| (k, v))
                } else {
                    None
                }
            })
            .collect();
        if matches.is_empty() {
            return None;
        }
        matches.sort_by_key(|(k, _)| *k);
        if matches.len() == 1 {
            return Some(matches[0].1);
        }
        let has_explicit_named = args.iter().any(|a| match a {
            CallArg::Named(fname, expr, span) => !is_parser_shorthand_arg(fname, expr, *span),
            CallArg::Positional(_) | CallArg::Role(..) => false,
        });
        if has_explicit_named {
            if let Some(&(_, v)) = matches.iter().find(|(_, v)| {
                !v.fields.is_empty()
                    && args.iter().all(|a| match a {
                        CallArg::Named(fname, expr, span)
                            if !is_parser_shorthand_arg(fname, expr, *span) =>
                        {
                            v.fields.iter().any(|(n, _)| n == fname)
                        }
                        _ => true,
                    })
            }) {
                return Some(v);
            }
        } else if let Some(&(_, v)) = matches.iter().find(|(_, v)| {
            let expected = if !v.fields.is_empty() {
                v.fields.len()
            } else {
                match &v.payload {
                    None => 0,
                    Some(TypeExpr::Tuple(ts, _)) => ts.len(),
                    Some(_) => 1,
                }
            };
            expected == args.len()
        }) {
            return Some(v);
        }
        Some(matches[0].1)
    }

    /// Lower an enum (or built-in Result `ok`/`err`) variant constructor call.
    ///
    /// Named-field variants (`!variant.fields.is_empty()`) pack their fields into a
    /// `Value::Record` payload (`NewRecord(variant_name)` + `SetField` per field) and
    /// wrap it in `NewNamedUnion(tag = variant_name, payload = record)`.
    /// Unit and positional variants keep `NewUnion` with Nil / raw value / NewTuple payload.
    fn lower_enum_variant_ctor(
        &mut self,
        enum_name: Option<&str>,
        variant_name: &str,
        args: &[CallArg],
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) -> u8 {
        let is_builtin_result =
            enum_name.is_none() && (variant_name == "ok" || variant_name == "err");
        let named_fields: Option<Vec<String>> = if is_builtin_result {
            None
        } else {
            self.find_enum_variant_for_args(enum_name, variant_name, args)
                .and_then(|v| {
                    if v.fields.is_empty() {
                        None
                    } else {
                        Some(v.fields.iter().map(|(n, _)| n.clone()).collect())
                    }
                })
        };
        let is_named_fields = named_fields.is_some();

        let payload_reg = if let Some(field_names) = named_fields {
            let rec_reg = ra.alloc_temp();
            let type_idx = self.intern_string(variant_name);
            instrs.push(Instruction::abx(OpCode::NewRecord, rec_reg, type_idx));
            let has_positional_or_nonfield_shorthand = args.iter().any(|a| match a {
                CallArg::Positional(_) | CallArg::Role(..) => true,
                CallArg::Named(field, expr, span)
                    if is_parser_shorthand_arg(field, expr, *span) =>
                {
                    !field_names.iter().any(|n| n == field)
                }
                CallArg::Named(..) => false,
            });
            let mut pos_idx = 0usize;
            for arg in args {
                match arg {
                    CallArg::Named(field, expr, span)
                        if !is_parser_shorthand_arg(field, expr, *span)
                            || (!has_positional_or_nonfield_shorthand
                                && field_names.iter().any(|n| n == field)) =>
                    {
                        let val_reg = self.lower_expr(expr, ra, consts, instrs);
                        self.emit_set_field(rec_reg, field, val_reg, ra, consts, instrs);
                    }
                    CallArg::Named(_, expr, _)
                    | CallArg::Positional(expr)
                    | CallArg::Role(_, expr, _) => {
                        let val_reg = self.lower_expr(expr, ra, consts, instrs);
                        if let Some(field_name) = field_names.get(pos_idx) {
                            self.emit_set_field(rec_reg, field_name, val_reg, ra, consts, instrs);
                        }
                        pos_idx += 1;
                    }
                }
            }
            rec_reg
        } else if args.is_empty() {
            let r = ra.alloc_temp();
            instrs.push(Instruction::abc(OpCode::LoadNil, r, 0, 0));
            r
        } else if args.len() == 1 {
            match &args[0] {
                CallArg::Positional(e) | CallArg::Named(_, e, _) | CallArg::Role(_, e, _) => {
                    self.lower_expr(e, ra, consts, instrs)
                }
            }
        } else {
            // Multiple args: pack into a tuple
            let block_start = ra.alloc_block(1 + args.len() as u8);
            let dest = block_start;
            let mut elem_regs = Vec::new();
            for arg in args.iter() {
                match arg {
                    CallArg::Positional(e) | CallArg::Named(_, e, _) | CallArg::Role(_, e, _) => {
                        elem_regs.push(self.lower_expr(e, ra, consts, instrs));
                    }
                }
            }
            for (i, er) in elem_regs.iter().enumerate() {
                let target = dest + 1 + i as u8;
                if *er != target {
                    instrs.push(Instruction::abc(OpCode::Move, target, *er, 0));
                }
            }
            instrs.push(Instruction::abc(
                OpCode::NewTuple,
                dest,
                args.len() as u8,
                0,
            ));
            dest
        };

        let dest = ra.alloc_temp();
        let tag_reg = ra.alloc_temp();
        let kidx = consts.len() as u16;
        consts.push(Constant::String(variant_name.to_string()));
        instrs.push(Instruction::abx(OpCode::LoadK, tag_reg, kidx));

        let union_op = if is_named_fields {
            OpCode::NewNamedUnion
        } else {
            OpCode::NewUnion
        };
        instrs.push(Instruction::abc(union_op, dest, tag_reg, payload_reg));
        dest
    }

    /// Lower an irrefutable destructuring pattern in `let` position.
    ///
    /// Unlike match patterns, let-destructure patterns do not emit type
    /// checks or fail jumps — the typechecker has already verified the
    /// pattern is compatible with the RHS type.
    fn lower_let_pattern(
        &mut self,
        pattern: &Pattern,
        value_reg: u8,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) {
        match pattern {
            Pattern::Ident(name, _) => {
                let dest = ra.alloc_named(name);
                if dest != value_reg {
                    instrs.push(Instruction::abc(OpCode::Move, dest, value_reg, 0));
                }
            }
            Pattern::Wildcard(_) => {
                // Nothing to bind
            }
            Pattern::TupleDestructure { elements, .. } => {
                for (i, elem_pat) in elements.iter().enumerate() {
                    match elem_pat {
                        Pattern::Wildcard(_) => {
                            // Skip extraction for wildcard elements
                        }
                        Pattern::Ident(name, _) => {
                            // Direct extraction into named register (avoids extra Move)
                            let dest = ra.alloc_named(name);
                            instrs.push(Instruction::abc(
                                OpCode::GetTuple,
                                dest,
                                value_reg,
                                i as u8,
                            ));
                        }
                        _ => {
                            // Nested pattern — extract to temp, then recurse
                            let temp = ra.alloc_temp();
                            instrs.push(Instruction::abc(
                                OpCode::GetTuple,
                                temp,
                                value_reg,
                                i as u8,
                            ));
                            self.lower_let_pattern(elem_pat, temp, ra, consts, instrs);
                        }
                    }
                }
            }
            Pattern::RecordDestructure { fields, .. } => {
                for (field_name, field_pat) in fields {
                    let field_reg = ra.alloc_temp();
                    self.emit_get_field(field_reg, value_reg, field_name, ra, consts, instrs);
                    if let Some(pat) = field_pat {
                        // Field has a sub-pattern — recurse
                        self.lower_let_pattern(pat, field_reg, ra, consts, instrs);
                    } else {
                        // Shorthand `field_name:` — bind field value to the same name
                        let bind_reg = ra.alloc_named(field_name);
                        instrs.push(Instruction::abc(OpCode::Move, bind_reg, field_reg, 0));
                    }
                }
            }
            Pattern::ListDestructure { elements, rest, .. } => {
                for (i, elem_pat) in elements.iter().enumerate() {
                    match elem_pat {
                        Pattern::Wildcard(_) => {
                            // Skip extraction for wildcard elements
                        }
                        Pattern::Ident(name, _) => {
                            let idx_reg = self.push_const_int(i as i64, ra, consts, instrs);
                            let dest = ra.alloc_named(name);
                            instrs.push(Instruction::abc(
                                OpCode::GetIndex,
                                dest,
                                value_reg,
                                idx_reg,
                            ));
                        }
                        _ => {
                            let idx_reg = self.push_const_int(i as i64, ra, consts, instrs);
                            let temp = ra.alloc_temp();
                            instrs.push(Instruction::abc(
                                OpCode::GetIndex,
                                temp,
                                value_reg,
                                idx_reg,
                            ));
                            self.lower_let_pattern(elem_pat, temp, ra, consts, instrs);
                        }
                    }
                }
                if let Some(rest_name) = rest {
                    // rest = list.drop(elements.len())
                    let list_arg = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::Move, list_arg, value_reg, 0));
                    let n_kidx = consts.len() as u16;
                    consts.push(Constant::Int(elements.len() as i64));
                    let n_reg = ra.alloc_temp();
                    instrs.push(Instruction::abx(OpCode::LoadK, n_reg, n_kidx));
                    debug_assert_eq!(n_reg, list_arg + 1);
                    let rest_reg = ra.alloc_named(rest_name);
                    instrs.push(Instruction::abc(
                        OpCode::Intrinsic,
                        rest_reg,
                        IntrinsicId::Drop as u8,
                        list_arg,
                    ));
                }
            }
            Pattern::TypeCheck { name, .. } => {
                // In let position, the typechecker has already verified compatibility.
                // Just bind the value to the named register.
                let dest = ra.alloc_named(name);
                if dest != value_reg {
                    instrs.push(Instruction::abc(OpCode::Move, dest, value_reg, 0));
                }
            }
            _ => {
                // Unsupported patterns in let position (Guard, Or, Variant, etc.)
                // are not valid irrefutable patterns — silently ignored.
            }
        }
    }

    /// Return `true` if `type_expr` matches every runtime value (`Any`, a type
    /// alias resolving to `Any`, or a union containing any always-true member).
    fn type_expr_is_always_true(
        &self,
        type_expr: &TypeExpr,
        visited: &mut HashSet<String>,
    ) -> bool {
        match type_expr {
            TypeExpr::Named(name, _) | TypeExpr::Generic(name, _, _) => {
                if let Some(alias_target) = self.symbols.type_aliases.get(name) {
                    if visited.insert(name.clone()) {
                        let res = self.type_expr_is_always_true(alias_target, visited);
                        visited.remove(name);
                        return res;
                    }
                }
                name == "Any"
            }
            TypeExpr::Union(members, _) => members
                .iter()
                .any(|m| self.type_expr_is_always_true(m, visited)),
            _ => false,
        }
    }

    /// Emit a runtime type check for `type_expr` against `value_reg`.
    ///
    /// Returns `None` if `type_expr` always matches (`Any`, an alias to `Any`,
    /// or a union containing `Any`), or `Some(bool_reg)` holding the `Bool`
    /// result of the runtime check.
    fn emit_type_expr_check(
        &mut self,
        type_expr: &TypeExpr,
        value_reg: u8,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
        visited: &mut HashSet<String>,
    ) -> Option<u8> {
        match type_expr {
            TypeExpr::Null(_) => {
                let ty_reg = self.push_const_string("Null", ra, consts, instrs);
                let is_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Is, is_reg, value_reg, ty_reg));
                Some(is_reg)
            }
            TypeExpr::List(..) => {
                let ty_reg = self.push_const_string("List", ra, consts, instrs);
                let is_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Is, is_reg, value_reg, ty_reg));
                Some(is_reg)
            }
            TypeExpr::Map(..) => {
                let ty_reg = self.push_const_string("Map", ra, consts, instrs);
                let is_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Is, is_reg, value_reg, ty_reg));
                Some(is_reg)
            }
            TypeExpr::Set(..) => {
                let ty_reg = self.push_const_string("Set", ra, consts, instrs);
                let is_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Is, is_reg, value_reg, ty_reg));
                Some(is_reg)
            }
            TypeExpr::Tuple(..) => {
                let ty_reg = self.push_const_string("Tuple", ra, consts, instrs);
                let is_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Is, is_reg, value_reg, ty_reg));
                Some(is_reg)
            }
            TypeExpr::Fn(..) => {
                let ty_reg = self.push_const_string("Closure", ra, consts, instrs);
                let is_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Is, is_reg, value_reg, ty_reg));
                Some(is_reg)
            }
            TypeExpr::Result(..) => {
                let ty_reg = self.push_const_string("Result", ra, consts, instrs);
                let is_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Is, is_reg, value_reg, ty_reg));
                Some(is_reg)
            }
            TypeExpr::Named(name, _) | TypeExpr::Generic(name, _, _) => {
                if let Some(alias_target) = self.symbols.type_aliases.get(name).cloned() {
                    if visited.insert(name.clone()) {
                        let res = self.emit_type_expr_check(
                            &alias_target,
                            value_reg,
                            ra,
                            consts,
                            instrs,
                            visited,
                        );
                        visited.remove(name);
                        return res;
                    }
                }
                if name == "Any" {
                    return None;
                }
                let canonical = self.canonical_type_name(name).to_string();
                let ty_reg = self.push_const_string(&canonical, ra, consts, instrs);
                let is_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Is, is_reg, value_reg, ty_reg));
                Some(is_reg)
            }
            TypeExpr::Union(members, _) => {
                if members.is_empty() {
                    let res = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::LoadBool, res, 0, 0));
                    return Some(res);
                }
                if members.len() == 1 {
                    return self.emit_type_expr_check(
                        &members[0],
                        value_reg,
                        ra,
                        consts,
                        instrs,
                        visited,
                    );
                }
                if members
                    .iter()
                    .any(|m| self.type_expr_is_always_true(m, visited))
                {
                    return None;
                }
                let result_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::LoadBool, result_reg, 0, 0));
                let mut true_jumps = Vec::new();
                for (idx, member) in members.iter().enumerate() {
                    let Some(m_reg) =
                        self.emit_type_expr_check(member, value_reg, ra, consts, instrs, visited)
                    else {
                        instrs.push(Instruction::abc(OpCode::LoadBool, result_reg, 1, 0));
                        let end = instrs.len();
                        for j in true_jumps {
                            instrs[j] = Instruction::sax(OpCode::Jmp, (end - j - 1) as i32);
                        }
                        return Some(result_reg);
                    };
                    instrs.push(Instruction::abc(OpCode::Move, result_reg, m_reg, 0));
                    if idx + 1 < members.len() {
                        instrs.push(Instruction::abc(OpCode::Test, result_reg, 0, 1));
                        true_jumps.push(instrs.len());
                        instrs.push(Instruction::sax(OpCode::Jmp, 0));
                    }
                }
                let end = instrs.len();
                for j in true_jumps {
                    instrs[j] = Instruction::sax(OpCode::Jmp, (end - j - 1) as i32);
                }
                Some(result_reg)
            }
        }
    }

    fn lower_match_pattern(
        &mut self,
        pattern: &Pattern,
        value_reg: u8,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
        fail_jumps: &mut Vec<usize>,
    ) {
        match pattern {
            Pattern::Literal(lit_expr) => {
                let lit_reg = self.lower_expr(lit_expr, ra, consts, instrs);
                let cmp_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Eq, cmp_reg, value_reg, lit_reg));
                fail_jumps.push(self.emit_jump_if_false(cmp_reg, instrs));
            }
            Pattern::Variant(tag, binding, _) => {
                let (enum_opt, variant_name) = split_enum_variant(tag);
                let tag_idx = self.intern_string(variant_name);
                instrs.push(Instruction::abx(OpCode::IsVariant, value_reg, tag_idx));
                let fail_jmp = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0));
                fail_jumps.push(fail_jmp);
                if let Some(inner_pattern) = binding {
                    // Unbox variant payload and recursively match/bind it.
                    let payload_reg = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::Unbox, payload_reg, value_reg, 0));
                    let named_fields: Option<Vec<String>> =
                        if enum_opt.is_none() && (variant_name == "ok" || variant_name == "err") {
                            None
                        } else {
                            self.find_enum_variant(enum_opt, variant_name)
                                .and_then(|v| {
                                    if v.fields.is_empty() {
                                        None
                                    } else {
                                        Some(v.fields.iter().map(|(n, _)| n.clone()).collect())
                                    }
                                })
                        };
                    if let Some(field_names) = named_fields {
                        if field_names.len() == 1 {
                            let field_reg = ra.alloc_temp();
                            self.emit_get_field(
                                field_reg,
                                payload_reg,
                                &field_names[0],
                                ra,
                                consts,
                                instrs,
                            );
                            self.lower_match_pattern(
                                inner_pattern,
                                field_reg,
                                ra,
                                consts,
                                instrs,
                                fail_jumps,
                            );
                        } else if let Pattern::TupleDestructure { elements, .. } =
                            inner_pattern.as_ref()
                        {
                            for (i, ep) in elements.iter().enumerate() {
                                if let Some(fname) = field_names.get(i) {
                                    let field_reg = ra.alloc_temp();
                                    self.emit_get_field(
                                        field_reg,
                                        payload_reg,
                                        fname,
                                        ra,
                                        consts,
                                        instrs,
                                    );
                                    self.lower_match_pattern(
                                        ep, field_reg, ra, consts, instrs, fail_jumps,
                                    );
                                }
                            }
                        } else if matches!(inner_pattern.as_ref(), Pattern::Wildcard(_)) {
                            // Wildcard ignores all payload fields; no allocation needed.
                        } else {
                            // Single-binding pattern on a multi-field named variant (e.g.
                            // `Cons(pair)`): typechecker types `pair` as a tuple of fields
                            // in declaration order, so materialize that tuple from the
                            // boxed record payload.
                            let block = ra.alloc_block(1 + field_names.len() as u8);
                            let tuple_reg = block;
                            for (i, fname) in field_names.iter().enumerate() {
                                let elem_reg = ra.alloc_temp();
                                self.emit_get_field(
                                    elem_reg,
                                    payload_reg,
                                    fname,
                                    ra,
                                    consts,
                                    instrs,
                                );
                                let target = tuple_reg + 1 + i as u8;
                                if elem_reg != target {
                                    instrs.push(Instruction::abc(
                                        OpCode::Move,
                                        target,
                                        elem_reg,
                                        0,
                                    ));
                                }
                            }
                            instrs.push(Instruction::abc(
                                OpCode::NewTuple,
                                tuple_reg,
                                field_names.len() as u8,
                                0,
                            ));
                            self.lower_match_pattern(
                                inner_pattern,
                                tuple_reg,
                                ra,
                                consts,
                                instrs,
                                fail_jumps,
                            );
                        }
                    } else {
                        self.lower_match_pattern(
                            inner_pattern,
                            payload_reg,
                            ra,
                            consts,
                            instrs,
                            fail_jumps,
                        );
                    }
                }
            }
            Pattern::Wildcard(_) => {}
            Pattern::Ident(name, _) => {
                // Check if this identifier is actually an enum variant name
                // (bare `Nil` or qualified `Node.Nil`).
                // If so, emit an IsVariant check instead of binding as a variable.
                let (enum_opt, variant_name) = split_enum_variant(name);
                if self.find_enum_variant(enum_opt, variant_name).is_some() {
                    let tag_idx = self.intern_string(variant_name);
                    instrs.push(Instruction::abx(OpCode::IsVariant, value_reg, tag_idx));
                    let fail_jmp = instrs.len();
                    instrs.push(Instruction::sax(OpCode::Jmp, 0));
                    fail_jumps.push(fail_jmp);
                } else {
                    let breg = ra.alloc_named(name);
                    instrs.push(Instruction::abc(OpCode::Move, breg, value_reg, 0));
                }
            }
            Pattern::Guard {
                inner, condition, ..
            } => {
                self.lower_match_pattern(inner, value_reg, ra, consts, instrs, fail_jumps);
                let cond_reg = self.lower_expr(condition, ra, consts, instrs);
                fail_jumps.push(self.emit_jump_if_false(cond_reg, instrs));
            }
            Pattern::Or { patterns, .. } => {
                if patterns.is_empty() {
                    return;
                }
                let mut success_jumps = Vec::new();
                for (idx, p) in patterns.iter().enumerate() {
                    let mut alt_fail_jumps = Vec::new();
                    self.lower_match_pattern(p, value_reg, ra, consts, instrs, &mut alt_fail_jumps);
                    let is_last = idx + 1 == patterns.len();
                    if is_last {
                        fail_jumps.extend(alt_fail_jumps);
                    } else {
                        let success_jmp = instrs.len();
                        instrs.push(Instruction::sax(OpCode::Jmp, 0));
                        success_jumps.push(success_jmp);

                        let next_alt = instrs.len();
                        for j in alt_fail_jumps {
                            instrs[j] = Instruction::sax(OpCode::Jmp, (next_alt - j - 1) as i32);
                        }
                    }
                }
                let after_or = instrs.len();
                for j in success_jumps {
                    instrs[j] = Instruction::sax(OpCode::Jmp, (after_or - j - 1) as i32);
                }
            }
            Pattern::ListDestructure { elements, rest, .. } => {
                let list_type = self.push_const_string("List", ra, consts, instrs);
                let is_list = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Is, is_list, value_reg, list_type));
                fail_jumps.push(self.emit_jump_if_false(is_list, instrs));

                let len_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(
                    OpCode::Intrinsic,
                    len_reg,
                    IntrinsicId::Length as u8,
                    value_reg,
                ));
                let expected_reg = self.push_const_int(elements.len() as i64, ra, consts, instrs);
                let arity_ok = ra.alloc_temp();
                if rest.is_some() {
                    // expected_len <= actual_len
                    instrs.push(Instruction::abc(
                        OpCode::Le,
                        arity_ok,
                        expected_reg,
                        len_reg,
                    ));
                } else {
                    instrs.push(Instruction::abc(
                        OpCode::Eq,
                        arity_ok,
                        len_reg,
                        expected_reg,
                    ));
                }
                fail_jumps.push(self.emit_jump_if_false(arity_ok, instrs));

                for (idx, elem_pat) in elements.iter().enumerate() {
                    let idx_reg = self.push_const_int(idx as i64, ra, consts, instrs);
                    let elem_reg = ra.alloc_temp();
                    instrs.push(Instruction::abc(
                        OpCode::GetIndex,
                        elem_reg,
                        value_reg,
                        idx_reg,
                    ));
                    self.lower_match_pattern(elem_pat, elem_reg, ra, consts, instrs, fail_jumps);
                }

                if let Some(rest_name) = rest {
                    let list_arg = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::Move, list_arg, value_reg, 0));
                    let n_kidx = consts.len() as u16;
                    consts.push(Constant::Int(elements.len() as i64));
                    let n_reg = ra.alloc_temp();
                    instrs.push(Instruction::abx(OpCode::LoadK, n_reg, n_kidx));
                    debug_assert_eq!(n_reg, list_arg + 1);
                    let rest_reg = ra.alloc_named(rest_name);
                    instrs.push(Instruction::abc(
                        OpCode::Intrinsic,
                        rest_reg,
                        IntrinsicId::Drop as u8,
                        list_arg,
                    ));
                }
            }
            Pattern::TupleDestructure { elements, .. } => {
                let tuple_type = self.push_const_string("Tuple", ra, consts, instrs);
                let is_tuple = ra.alloc_temp();
                instrs.push(Instruction::abc(
                    OpCode::Is,
                    is_tuple,
                    value_reg,
                    tuple_type,
                ));
                fail_jumps.push(self.emit_jump_if_false(is_tuple, instrs));

                let len_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(
                    OpCode::Intrinsic,
                    len_reg,
                    IntrinsicId::Length as u8,
                    value_reg,
                ));
                let expected_reg = self.push_const_int(elements.len() as i64, ra, consts, instrs);
                let arity_ok = ra.alloc_temp();
                instrs.push(Instruction::abc(
                    OpCode::Eq,
                    arity_ok,
                    len_reg,
                    expected_reg,
                ));
                fail_jumps.push(self.emit_jump_if_false(arity_ok, instrs));

                for (idx, elem_pat) in elements.iter().enumerate() {
                    let idx_reg = self.push_const_int(idx as i64, ra, consts, instrs);
                    let elem_reg = ra.alloc_temp();
                    instrs.push(Instruction::abc(
                        OpCode::GetIndex,
                        elem_reg,
                        value_reg,
                        idx_reg,
                    ));
                    self.lower_match_pattern(elem_pat, elem_reg, ra, consts, instrs, fail_jumps);
                }
            }
            Pattern::RecordDestructure {
                type_name, fields, ..
            } => {
                let (enum_opt, variant_name) = split_enum_variant(type_name);
                let is_known_record = enum_opt.is_none()
                    && matches!(
                        self.symbols.types.get(type_name).map(|t| &t.kind),
                        Some(crate::compiler::resolve::TypeInfoKind::Record(_))
                    );
                if !is_known_record && self.find_enum_variant(enum_opt, variant_name).is_some() {
                    let tag_idx = self.intern_string(variant_name);
                    instrs.push(Instruction::abx(OpCode::IsVariant, value_reg, tag_idx));
                    let fail_jmp = instrs.len();
                    instrs.push(Instruction::sax(OpCode::Jmp, 0));
                    fail_jumps.push(fail_jmp);

                    let payload_reg = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::Unbox, payload_reg, value_reg, 0));
                    for (field_name, pat) in fields {
                        let field_reg = ra.alloc_temp();
                        self.emit_get_field(field_reg, payload_reg, field_name, ra, consts, instrs);
                        if let Some(field_pat) = pat {
                            self.lower_match_pattern(
                                field_pat, field_reg, ra, consts, instrs, fail_jumps,
                            );
                        } else {
                            let bind_reg = ra.alloc_named(field_name);
                            instrs.push(Instruction::abc(OpCode::Move, bind_reg, field_reg, 0));
                        }
                    }
                } else {
                    let canonical = self.canonical_type_name(type_name).to_string();
                    let ty_reg = self.push_const_string(&canonical, ra, consts, instrs);
                    let is_ty = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::Is, is_ty, value_reg, ty_reg));
                    fail_jumps.push(self.emit_jump_if_false(is_ty, instrs));

                    for (field_name, pat) in fields {
                        let field_reg = ra.alloc_temp();
                        self.emit_get_field(field_reg, value_reg, field_name, ra, consts, instrs);
                        if let Some(field_pat) = pat {
                            self.lower_match_pattern(
                                field_pat, field_reg, ra, consts, instrs, fail_jumps,
                            );
                        } else {
                            let bind_reg = ra.alloc_named(field_name);
                            instrs.push(Instruction::abc(OpCode::Move, bind_reg, field_reg, 0));
                        }
                    }
                }
            }
            Pattern::TypeCheck {
                name, type_expr, ..
            } => {
                let mut visited = HashSet::new();
                if let Some(is_reg) = self.emit_type_expr_check(
                    type_expr,
                    value_reg,
                    ra,
                    consts,
                    instrs,
                    &mut visited,
                ) {
                    fail_jumps.push(self.emit_jump_if_false(is_reg, instrs));
                }
                let bind_reg = ra.alloc_named(name);
                instrs.push(Instruction::abc(OpCode::Move, bind_reg, value_reg, 0));
            }
            Pattern::Range {
                start,
                end,
                inclusive,
                ..
            } => {
                // Emit: val >= start (using Le with swapped operands: start <= val)
                let start_reg = self.lower_expr(start, ra, consts, instrs);
                let ge_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Le, ge_reg, start_reg, value_reg));
                fail_jumps.push(self.emit_jump_if_false(ge_reg, instrs));

                // Emit: val < end (exclusive) or val <= end (inclusive)
                let end_reg = self.lower_expr(end, ra, consts, instrs);
                let cmp_reg = ra.alloc_temp();
                if *inclusive {
                    instrs.push(Instruction::abc(OpCode::Le, cmp_reg, value_reg, end_reg));
                } else {
                    instrs.push(Instruction::abc(OpCode::Lt, cmp_reg, value_reg, end_reg));
                }
                fail_jumps.push(self.emit_jump_if_false(cmp_reg, instrs));
            }
        }
    }

    fn lower_expr(
        &mut self,
        expr: &Expr,
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) -> u8 {
        match expr {
            Expr::IntLit(n, _) => {
                let dest = ra.alloc_temp();
                let kidx = consts.len() as u16;
                consts.push(Constant::Int(*n));
                instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                dest
            }
            Expr::BigIntLit(n, _) => {
                let dest = ra.alloc_temp();
                let kidx = consts.len() as u16;
                consts.push(Constant::BigInt(n.clone()));
                instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                dest
            }
            Expr::FloatLit(f, _) => {
                let dest = ra.alloc_temp();
                let kidx = consts.len() as u16;
                consts.push(Constant::Float(*f));
                instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                dest
            }
            Expr::StringLit(s, _) => {
                let dest = ra.alloc_temp();
                let kidx = consts.len() as u16;
                consts.push(Constant::String(s.clone()));
                instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                dest
            }

            Expr::StringInterp(segments, _) => {
                // Lower each segment and concat
                let dest = ra.alloc_temp();
                let mut first = true;
                for seg in segments {
                    match seg {
                        StringSegment::Literal(s) => {
                            if s.is_empty() {
                                continue;
                            }
                            let seg_reg = ra.alloc_temp();
                            let kidx = consts.len() as u16;
                            consts.push(Constant::String(s.clone()));
                            instrs.push(Instruction::abx(OpCode::LoadK, seg_reg, kidx));
                            if first {
                                instrs.push(Instruction::abc(OpCode::Move, dest, seg_reg, 0));
                                first = false;
                            } else {
                                instrs.push(Instruction::abc(OpCode::Concat, dest, dest, seg_reg));
                            }
                        }
                        StringSegment::Interpolation(expr) => {
                            let expr_reg = self.lower_expr(expr, ra, consts, instrs);
                            if first {
                                // Convert to string via a temp concat with empty
                                let empty_reg = ra.alloc_temp();
                                let kidx = consts.len() as u16;
                                consts.push(Constant::String(String::new()));
                                instrs.push(Instruction::abx(OpCode::LoadK, empty_reg, kidx));
                                instrs.push(Instruction::abc(
                                    OpCode::Concat,
                                    dest,
                                    empty_reg,
                                    expr_reg,
                                ));
                                first = false;
                            } else {
                                instrs.push(Instruction::abc(OpCode::Concat, dest, dest, expr_reg));
                            }
                        }
                        StringSegment::FormattedInterpolation(expr, spec) => {
                            // Lower the expression, then call __format_spec(value, spec_string)
                            let expr_reg = self.lower_expr(expr, ra, consts, instrs);
                            // Build format spec string from the FormatSpec
                            let spec_str = format_spec_to_string(spec);
                            let spec_reg = ra.alloc_temp();
                            let kidx = consts.len() as u16;
                            consts.push(Constant::String(spec_str));
                            instrs.push(Instruction::abx(OpCode::LoadK, spec_reg, kidx));
                            // Call __format_spec(expr_reg, spec_reg)
                            let callee_reg = ra.alloc_temp();
                            let callee_idx = consts.len() as u16;
                            consts.push(Constant::String("__format_spec".to_string()));
                            instrs.push(Instruction::abx(OpCode::LoadK, callee_reg, callee_idx));
                            let formatted_reg = self.emit_call_with_regs(
                                callee_reg,
                                &[expr_reg, spec_reg],
                                ra,
                                instrs,
                            );
                            if first {
                                instrs.push(Instruction::abc(OpCode::Move, dest, formatted_reg, 0));
                                first = false;
                            } else {
                                instrs.push(Instruction::abc(
                                    OpCode::Concat,
                                    dest,
                                    dest,
                                    formatted_reg,
                                ));
                            }
                        }
                    }
                }
                if first {
                    // Empty interpolation - load empty string
                    let kidx = consts.len() as u16;
                    consts.push(Constant::String(String::new()));
                    instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                }
                dest
            }
            Expr::BoolLit(b, _) => {
                let dest = ra.alloc_temp();
                instrs.push(Instruction::abc(
                    OpCode::LoadBool,
                    dest,
                    if *b { 1 } else { 0 },
                    0,
                ));
                dest
            }
            Expr::NullLit(_) => {
                let dest = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::LoadNil, dest, 0, 0));
                dest
            }
            Expr::Ident(name, _) => {
                if let Some(reg) = ra.lookup(name) {
                    reg
                } else if let Some(const_info) = self.symbols.consts.get(name) {
                    if let Some(ref value_expr) = const_info.value {
                        self.lower_expr(value_expr, ra, consts, instrs)
                    } else {
                        let dest = ra.alloc_temp();
                        instrs.push(Instruction::abc(OpCode::LoadNil, dest, 0, 0));
                        dest
                    }
                } else if let Some(constant) = builtin_math_constant_value(name)
                    // A user cell called `E` or `PI` shadows the builtin constant.
                    .filter(|_| !self.symbols.cells.contains_key(name))
                {
                    let dest = ra.alloc_temp();
                    let kidx = consts.len() as u16;
                    consts.push(constant);
                    instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                    dest
                } else if self.symbols.types.values().any(|t| matches!(&t.kind, crate::compiler::resolve::TypeInfoKind::Enum(e) if e.variants.iter().any(|v| v.name == *name))) {
                    // Enum Variant Constructor (Union with no payload)
                    let dest = ra.alloc_temp();
                    let tag_reg = ra.alloc_temp();
                    let kidx = consts.len() as u16;
                    consts.push(Constant::String(name.clone()));
                    instrs.push(Instruction::abx(OpCode::LoadK, tag_reg, kidx));

                    let nil_reg = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::LoadNil, nil_reg, 0, 0));

                    instrs.push(Instruction::abc(OpCode::NewUnion, dest, tag_reg, nil_reg));
                    dest
                } else {
                    let dest = ra.alloc_temp();
                    let kidx = consts.len() as u16;
                    consts.push(Constant::String(name.clone()));
                    instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                    dest
                }
            }
            Expr::ListLit(elems, _) => {
                // Spreads and big literals use append-based lowering. The compact form
                // needs 1 + N consecutive registers, which a register file of 256 cannot
                // provide (nor can the 8-bit element count) for large N.
                let has_spread = elems.iter().any(|e| matches!(e, Expr::SpreadExpr(_, _)))
                    || elems.len() > MAX_INLINE_LITERAL_ELEMS;

                let dest = if has_spread {
                    let dest = ra.alloc_temp();
                    // Create empty list and append each element (or spread elements)
                    instrs.push(Instruction::abc(OpCode::NewList, dest, 0, 0));
                    for elem in elems {
                        match elem {
                            Expr::SpreadExpr(inner, _) => {
                                // Iterate over the spread value and append each element
                                let src_reg = self.lower_expr(inner, ra, consts, instrs);
                                let idx_reg = ra.alloc_temp();
                                let len_reg = ra.alloc_temp();

                                let zero_idx = consts.len() as u16;
                                consts.push(Constant::Int(0));
                                instrs.push(Instruction::abx(OpCode::LoadK, idx_reg, zero_idx));
                                instrs.push(Instruction::abc(
                                    OpCode::Intrinsic,
                                    len_reg,
                                    IntrinsicId::Length as u8,
                                    src_reg,
                                ));

                                let loop_start = instrs.len();
                                let lt_reg = ra.alloc_temp();
                                instrs.push(Instruction::abc(OpCode::Lt, lt_reg, idx_reg, len_reg));
                                instrs.push(Instruction::abc(OpCode::Test, lt_reg, 0, 0));
                                let break_jmp = instrs.len();
                                instrs.push(Instruction::sax(OpCode::Jmp, 0));

                                let elem_reg = ra.alloc_temp();
                                instrs.push(Instruction::abc(
                                    OpCode::GetIndex,
                                    elem_reg,
                                    src_reg,
                                    idx_reg,
                                ));
                                instrs.push(Instruction::abc(OpCode::Append, dest, elem_reg, 0));

                                let one_idx = consts.len() as u16;
                                consts.push(Constant::Int(1));
                                let one_reg = ra.alloc_temp();
                                instrs.push(Instruction::abx(OpCode::LoadK, one_reg, one_idx));
                                instrs.push(Instruction::abc(
                                    OpCode::Add,
                                    idx_reg,
                                    idx_reg,
                                    one_reg,
                                ));

                                let back_offset = loop_start as i32 - instrs.len() as i32 - 1;
                                instrs.push(Instruction::sax(OpCode::Jmp, back_offset));

                                let after_loop = instrs.len();
                                instrs[break_jmp] = Instruction::sax(
                                    OpCode::Jmp,
                                    (after_loop - break_jmp - 1) as i32,
                                );
                            }
                            _ => {
                                let er = self.lower_expr(elem, ra, consts, instrs);
                                instrs.push(Instruction::abc(OpCode::Append, dest, er, 0));
                                // The element is dead once appended; recycle its temp so a
                                // thousand-element literal does not exhaust the registers.
                                ra.free_temp(er);
                            }
                        }
                    }
                    dest
                } else {
                    // No spread - use original efficient lowering
                    // Allocate dest and contiguous slots in one block
                    let block_start = ra.alloc_block(1 + elems.len() as u8);
                    let dest = block_start;

                    let mut elem_regs = Vec::new();
                    for elem in elems {
                        let er = self.lower_expr(elem, ra, consts, instrs);
                        elem_regs.push(er);
                    }
                    // Move elements into consecutive positions dest+1..dest+N
                    for (i, er) in elem_regs.iter().enumerate() {
                        let target = dest + 1 + i as u8;
                        if *er != target {
                            instrs.push(Instruction::abc(OpCode::Move, target, *er, 0));
                        }
                    }
                    instrs.push(Instruction::abc(
                        OpCode::NewList,
                        dest,
                        elems.len() as u8,
                        0,
                    ));
                    dest
                };
                dest
            }
            Expr::MapLit(pairs, _) if map_lit_needs_incremental_lowering(pairs) => {
                // `{...a, "k": v}` and large maps: build an empty map and fold the
                // entries in source order (later entries win), merging spreads.
                let dest = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::NewMap, dest, 0, 0));
                for (k, v) in pairs {
                    if matches!(k, Expr::StringLit(name, _) if name == MAP_SPREAD_KEY) {
                        let src = self.lower_expr(v, ra, consts, instrs);
                        let args = ra.alloc_block(2);
                        instrs.push(Instruction::abc(OpCode::Move, args, dest, 0));
                        instrs.push(Instruction::abc(OpCode::Move, args + 1, src, 0));
                        instrs.push(Instruction::abc(
                            OpCode::Intrinsic,
                            dest,
                            IntrinsicId::Merge as u8,
                            args,
                        ));
                        ra.free_temp(src);
                        ra.free_temp(args);
                        ra.free_temp(args + 1);
                    } else {
                        let kr = self.lower_expr(k, ra, consts, instrs);
                        let vr = self.lower_expr(v, ra, consts, instrs);
                        instrs.push(Instruction::abc(OpCode::SetIndex, dest, kr, vr));
                        ra.free_temp(kr);
                        ra.free_temp(vr);
                    }
                }
                dest
            }
            Expr::MapLit(pairs, _) => {
                let block_start = ra.alloc_block(1 + (pairs.len() * 2) as u8);
                let dest = block_start;

                let mut kv_regs = Vec::new();
                for (k, v) in pairs {
                    kv_regs.push(self.lower_expr(k, ra, consts, instrs));
                    kv_regs.push(self.lower_expr(v, ra, consts, instrs));
                }

                // Move KVs into consecutive positions dest+1..
                for (i, reg) in kv_regs.iter().enumerate() {
                    let target = dest + 1 + i as u8;
                    if *reg != target {
                        instrs.push(Instruction::abc(OpCode::Move, target, *reg, 0));
                    }
                }
                instrs.push(Instruction::abc(OpCode::NewMap, dest, pairs.len() as u8, 0));
                dest
            }
            Expr::RecordLit(name, fields, _) => {
                let canonical = self.canonical_type_name(name).to_string();
                let dest = ra.alloc_temp();
                let type_idx = self.intern_string(&canonical);
                instrs.push(Instruction::abx(OpCode::NewRecord, dest, type_idx));
                // Now set each field
                for (field_name, val) in fields {
                    let val_reg = self.lower_expr(val, ra, consts, instrs);
                    self.emit_set_field(dest, field_name, val_reg, ra, consts, instrs);
                }
                let provided: Vec<&str> = fields.iter().map(|(n, _)| n.as_str()).collect();
                self.emit_record_defaults(name, &provided, dest, ra, consts, instrs);
                dest
            }
            Expr::Pipe { left, right, span } => {
                let call_expr = desugar_pipe_application(left, right, *span);
                self.lower_expr(&call_expr, ra, consts, instrs)
            }
            Expr::BinOp(lhs, op, rhs, _) => {
                // Special case: pipe forward desugars to function call
                // a |> f(b, c) becomes f(a, b, c)
                if *op == BinOp::PipeForward {
                    let piped_val = self.lower_expr(lhs, ra, consts, instrs);

                    // If RHS is a Call, inject piped value as first argument
                    if let Expr::Call(func_expr, args, _) = rhs.as_ref() {
                        let func_reg = self.lower_expr(func_expr, ra, consts, instrs);

                        // Build arg_regs with piped value first, then existing args
                        let mut arg_regs = vec![piped_val];
                        for arg in args {
                            let arg_val = match arg {
                                CallArg::Positional(e)
                                | CallArg::Named(_, e, _)
                                | CallArg::Role(_, e, _) => self.lower_expr(e, ra, consts, instrs),
                            };
                            arg_regs.push(arg_val);
                        }

                        return self.emit_call_with_regs(func_reg, &arg_regs, ra, instrs);
                    }

                    // RHS is not a Call - treat as function value, call with piped value
                    let fn_reg = self.lower_expr(rhs, ra, consts, instrs);
                    return self.emit_call_with_regs(fn_reg, &[piped_val], ra, instrs);
                }

                // Spaceship operator <=>: emit a < b ? -1 : a == b ? 0 : 1
                if *op == BinOp::Spaceship {
                    let lr = self.lower_expr(lhs, ra, consts, instrs);
                    let rr = self.lower_expr(rhs, ra, consts, instrs);
                    let dest = ra.alloc_temp();
                    let tmp = ra.alloc_temp();

                    // tmp = (a < b)
                    instrs.push(Instruction::abc(OpCode::Lt, tmp, lr, rr));
                    // Test tmp: if truthy (a < b), skip next Jmp (fall through to load -1)
                    instrs.push(Instruction::abc(OpCode::Test, tmp, 0, 0));
                    let jmp_not_lt = instrs.len();
                    instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder
                                                                   // a < b: load -1
                    consts.push(Constant::Int(-1));
                    let neg1_idx = (consts.len() - 1) as u16;
                    instrs.push(Instruction::abx(OpCode::LoadK, dest, neg1_idx));
                    let jmp_done1 = instrs.len();
                    instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder

                    // patch jmp_not_lt to here
                    let here1 = instrs.len();
                    instrs[jmp_not_lt] =
                        Instruction::sax(OpCode::Jmp, (here1 - jmp_not_lt - 1) as i32);

                    // tmp = (a == b)
                    instrs.push(Instruction::abc(OpCode::Eq, tmp, lr, rr));
                    // Test tmp: if truthy (a == b), skip next Jmp (fall through to load 0)
                    instrs.push(Instruction::abc(OpCode::Test, tmp, 0, 0));
                    let jmp_not_eq = instrs.len();
                    instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder
                                                                   // a == b: load 0
                    consts.push(Constant::Int(0));
                    let zero_idx = (consts.len() - 1) as u16;
                    instrs.push(Instruction::abx(OpCode::LoadK, dest, zero_idx));
                    let jmp_done2 = instrs.len();
                    instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder

                    // patch jmp_not_eq to here
                    let here2 = instrs.len();
                    instrs[jmp_not_eq] =
                        Instruction::sax(OpCode::Jmp, (here2 - jmp_not_eq - 1) as i32);

                    // a > b: load 1
                    consts.push(Constant::Int(1));
                    let one_idx = (consts.len() - 1) as u16;
                    instrs.push(Instruction::abx(OpCode::LoadK, dest, one_idx));

                    // patch jmp_done1 and jmp_done2 to here
                    let end = instrs.len();
                    instrs[jmp_done1] = Instruction::sax(OpCode::Jmp, (end - jmp_done1 - 1) as i32);
                    instrs[jmp_done2] = Instruction::sax(OpCode::Jmp, (end - jmp_done2 - 1) as i32);

                    return dest;
                }

                // Compose operator f ~> g creates a closure: fn(x) => g(f(x))
                if *op == BinOp::Compose {
                    let lr = self.lower_expr(lhs, ra, consts, instrs);
                    let rr = self.lower_expr(rhs, ra, consts, instrs);

                    // Build a synthetic lambda cell: fn(x) => g(f(x))
                    // Register layout: r0 = capture f, r1 = capture g, r2 = param x
                    let lambda_name = format!("<compose/{}>", self.next_lambda_number());
                    let lparams = vec![
                        LirParam {
                            name: "__capture_f".into(),
                            ty: "Any".into(),
                            register: 0,
                            variadic: false,
                        },
                        LirParam {
                            name: "__capture_g".into(),
                            ty: "Any".into(),
                            register: 1,
                            variadic: false,
                        },
                        LirParam {
                            name: "__compose_x".into(),
                            ty: "Any".into(),
                            register: 2,
                            variadic: false,
                        },
                    ];
                    let linstrs = vec![
                        Instruction::abc(OpCode::GetUpval, 0, 0, 0), // r0 = capture f
                        Instruction::abc(OpCode::GetUpval, 1, 1, 0), // r1 = capture g
                        // Call f(x): callee at r3, arg at r4
                        Instruction::abc(OpCode::Move, 3, 0, 0), // r3 = f
                        Instruction::abc(OpCode::Move, 4, 2, 0), // r4 = x
                        Instruction::abc(OpCode::Call, 3, 1, 1), // r3 = f(x)
                        // Call g(f(x)): callee at r5, arg at r6
                        Instruction::abc(OpCode::Move, 5, 1, 0), // r5 = g
                        Instruction::abc(OpCode::Move, 6, 3, 0), // r6 = f(x) result
                        Instruction::abc(OpCode::Call, 5, 1, 1), // r5 = g(f(x))
                        Instruction::abc(OpCode::Return, 5, 1, 0), // return g(f(x))
                    ];

                    let proto_idx = self.lambda_cells.len() as u16;
                    self.lambda_cells.push(LirCell {
                        name: lambda_name,
                        params: lparams,
                        returns: None,
                        registers: 7,
                        constants: vec![],
                        instructions: linstrs,
                        effect_handler_metas: vec![],
                    });

                    // Create closure and capture f and g
                    let dest = ra.alloc_temp();
                    instrs.push(Instruction::abx(OpCode::Closure, dest, proto_idx));
                    instrs.push(Instruction::abc(OpCode::SetUpval, lr, 0, dest));
                    instrs.push(Instruction::abc(OpCode::SetUpval, rr, 1, dest));
                    return dest;
                }

                let lr = self.lower_expr(lhs, ra, consts, instrs);
                let rr = self.lower_expr(rhs, ra, consts, instrs);
                let dest = ra.alloc_temp();
                let opcode = match op {
                    BinOp::Add => OpCode::Add,
                    BinOp::Sub => OpCode::Sub,
                    BinOp::Mul => OpCode::Mul,
                    BinOp::Div => OpCode::Div,
                    BinOp::FloorDiv => OpCode::FloorDiv,
                    BinOp::Mod => OpCode::Mod,
                    BinOp::Eq => OpCode::Eq,
                    BinOp::NotEq => OpCode::Eq, // inverted in post
                    BinOp::Lt => OpCode::Lt,
                    BinOp::LtEq => OpCode::Le,
                    BinOp::Gt => OpCode::Lt,   // swap operands
                    BinOp::GtEq => OpCode::Le, // swap operands
                    BinOp::And => OpCode::And,
                    BinOp::Or => OpCode::Or,
                    BinOp::Pow => OpCode::Pow,
                    BinOp::Concat => OpCode::Concat,
                    BinOp::In => OpCode::In,
                    BinOp::BitAnd => OpCode::BitAnd,
                    BinOp::BitOr => OpCode::BitOr,
                    BinOp::BitXor => OpCode::BitXor,
                    BinOp::Shl => OpCode::Shl,
                    BinOp::Shr => OpCode::Shr,
                    BinOp::PipeForward => unreachable!(), // handled above
                    BinOp::Compose => unreachable!(),     // handled above
                    BinOp::Spaceship => unreachable!(),   // handled above
                };
                match op {
                    BinOp::Gt => instrs.push(Instruction::abc(opcode, dest, rr, lr)),
                    BinOp::GtEq => instrs.push(Instruction::abc(opcode, dest, rr, lr)),
                    _ => instrs.push(Instruction::abc(opcode, dest, lr, rr)),
                }
                if *op == BinOp::NotEq {
                    instrs.push(Instruction::abc(OpCode::Not, dest, dest, 0));
                }
                dest
            }
            Expr::UnaryOp(op, inner, _) => {
                let ir = self.lower_expr(inner, ra, consts, instrs);
                let dest = ra.alloc_temp();
                match op {
                    UnaryOp::Neg => instrs.push(Instruction::abc(OpCode::Neg, dest, ir, 0)),
                    UnaryOp::Not => instrs.push(Instruction::abc(OpCode::Not, dest, ir, 0)),
                    UnaryOp::BitNot => instrs.push(Instruction::abc(OpCode::BitNot, dest, ir, 0)),
                }
                dest
            }

            Expr::Call(callee, args, _) => {
                if let Some(effect_path) = effect_operation_name(callee.as_ref()) {
                    if let Some(handler_cell) = self.effect_handler_cells.get(&effect_path).cloned()
                    {
                        return self.lower_named_call_target(
                            &handler_cell,
                            args,
                            None,
                            ra,
                            consts,
                            instrs,
                        );
                    }
                    if let Some(tool_alias) = self
                        .resolve_effect_tool_binding(&effect_path)
                        .map(|s| s.to_string())
                    {
                        return self.lower_tool_call(Some(&tool_alias), args, ra, consts, instrs);
                    }
                }

                // Check for intrinsic call or Enum/Result constructor
                if let Expr::Ident(ref name, _) = **callee {
                    if self.tool_indices.contains_key(name)
                        && !self.symbols.cells.contains_key(name)
                    {
                        return self.lower_tool_call(Some(name.as_str()), args, ra, consts, instrs);
                    }

                    let is_local = ra.lookup(name).is_some();
                    let is_cell = self.symbols.cells.contains_key(name);
                    let is_agent_ctor = self.symbols.agents.contains_key(name);
                    let is_process_ctor = self.symbols.processes.values().any(|p| p.name == *name);
                    // Check Result/Enum/Record constructors
                    // "ok" / "err"
                    let is_result = name == "ok" || name == "err";
                    let is_enum =
                        !is_local && !is_cell && self.find_enum_variant(None, name).is_some();
                    let record_canonical_name = if !is_local && !is_agent_ctor && !is_process_ctor {
                        self.symbols.types.get(name).and_then(|t| match &t.kind {
                            crate::compiler::resolve::TypeInfoKind::Record(r) => {
                                Some(r.name.clone())
                            }
                            _ => None,
                        })
                    } else {
                        None
                    };

                    if let Some(canonical_name) = record_canonical_name {
                        let dest = ra.alloc_temp();
                        let type_idx = self.intern_string(&canonical_name);
                        instrs.push(Instruction::abx(OpCode::NewRecord, dest, type_idx));

                        for arg in args {
                            match arg {
                                CallArg::Named(field, expr, _) => {
                                    let val_reg = self.lower_expr(expr, ra, consts, instrs);

                                    // Check for 'where' constraint on this field
                                    // We need to look up the RecordDef fields
                                    let mut constraint_expr = None;
                                    if let Some(crate::compiler::resolve::TypeInfo {
                                        kind: crate::compiler::resolve::TypeInfoKind::Record(def),
                                        ..
                                    }) = self.symbols.types.get(name)
                                    {
                                        if let Some(f) =
                                            def.fields.iter().find(|fd| fd.name == *field)
                                        {
                                            constraint_expr = f.constraint.clone();
                                        }
                                    }

                                    if let Some(cexpr) = constraint_expr {
                                        // 1. Save old binding
                                        let old_bind = ra.lookup(field);
                                        // 2. Bind field name to val_reg (shadowing)
                                        ra.bind(field, val_reg);

                                        // 3. Lower constraint expression
                                        let cond_reg = self.lower_expr(&cexpr, ra, consts, instrs);

                                        // 4. Restore old binding
                                        if let Some(old) = old_bind {
                                            ra.bind(field, old);
                                        } else {
                                            ra.unbind(field);
                                        }

                                        // 5. Emit Check
                                        // 5. Emit Check
                                        // Check against false: if cond == false, skip Jmp and Halt
                                        let false_idx = consts.len() as u16;
                                        consts.push(Constant::Bool(false));
                                        let false_reg = ra.alloc_temp();
                                        instrs.push(Instruction::abx(
                                            OpCode::LoadK,
                                            false_reg,
                                            false_idx,
                                        ));

                                        // Eq(cond, false)
                                        // result = (cond == false)
                                        let cmp_reg = ra.alloc_temp();
                                        instrs.push(Instruction::abc(
                                            OpCode::Eq,
                                            cmp_reg,
                                            cond_reg,
                                            false_reg,
                                        ));

                                        // If cmp_reg is True (Constraint Failed), we want to Halt.
                                        // If cmp_reg is False (Constraint OK), we want to Jmp over Halt.

                                        // Test(cmp_reg, 0, 0) skips next instruction if cmp_reg is Truthy.
                                        // So if Failed (True), Skip Next (Jmp) -> Execute Halt.
                                        // If OK (False), Don't Skip -> Execute Next (Jmp) -> Skip Halt.
                                        instrs.push(Instruction::abc(OpCode::Test, cmp_reg, 0, 0));

                                        // If OK, jump over Halt
                                        let jmp_idx = instrs.len();
                                        instrs.push(Instruction::sax(OpCode::Jmp, 0));

                                        // Halt(msg)
                                        let msg =
                                            format!("Constraint failed for field '{}'", field);
                                        let msg_idx = consts.len() as u16;
                                        consts.push(Constant::String(msg));
                                        let msg_reg = ra.alloc_temp();
                                        instrs.push(Instruction::abx(
                                            OpCode::LoadK,
                                            msg_reg,
                                            msg_idx,
                                        ));
                                        instrs.push(Instruction::abc(OpCode::Halt, msg_reg, 0, 0));

                                        // Patch Jmp
                                        let after_halt = instrs.len();
                                        let offset = (after_halt - jmp_idx - 1) as i32;
                                        instrs[jmp_idx] = Instruction::sax(OpCode::Jmp, offset);
                                    }

                                    self.emit_set_field(dest, field, val_reg, ra, consts, instrs);
                                }
                                CallArg::Positional(expr) => {
                                    // Positional not supported for records yet? Or map by index?
                                    // Typecheck didn't validate positional args for records.
                                    // Assume named args for now or ignore.
                                    let _ = self.lower_expr(expr, ra, consts, instrs);
                                    // consume
                                }
                                CallArg::Role(_, expr, _) => {
                                    // Role args not meaningful for record construction;
                                    // lower the expression for side effects but don't assign to a field.
                                    let _ = self.lower_expr(expr, ra, consts, instrs);
                                }
                            }
                        }
                        let provided: Vec<&str> = args
                            .iter()
                            .filter_map(|a| match a {
                                CallArg::Named(field, _, _) => Some(field.as_str()),
                                _ => None,
                            })
                            .collect();
                        self.emit_record_defaults(name, &provided, dest, ra, consts, instrs);
                        return dest;
                    }

                    if is_result || is_enum {
                        return self.lower_enum_variant_ctor(None, name, args, ra, consts, instrs);
                    }

                    // Only treat as intrinsic if it's not a defined cell
                    // `pad_left`/`pad_right` with a pad character go through the by-name
                    // builtin; the id form only carries (string, width).
                    let takes_pad_char =
                        matches!(name.as_str(), "pad_left" | "pad_right") && args.len() > 2;
                    let intrinsic = if !self.symbols.cells.contains_key(name) && !takes_pad_char {
                        get_intrinsic_id(name)
                    } else {
                        None
                    };

                    if let Some(id) = intrinsic {
                        // Evaluate args
                        let mut arg_regs = Vec::new();
                        for arg in args {
                            match arg {
                                CallArg::Positional(e) | CallArg::Named(_, e, _) => {
                                    arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                                }
                                CallArg::Role(_, e, _) => {
                                    // Role args in intrinsics: lower the expression as a positional arg
                                    // rather than silently dropping it (which would cause wrong arg counts)
                                    arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                                }
                            }
                        }

                        // Move args to contiguous block
                        let start_reg = ra.alloc_block(arg_regs.len() as u8);

                        for (i, &reg) in arg_regs.iter().enumerate() {
                            let target = start_reg + i as u8;
                            if reg != target {
                                instrs.push(Instruction::abc(OpCode::Move, target, reg, 0));
                            }
                        }

                        let dest = ra.alloc_temp();
                        instrs.push(Instruction::abc(
                            OpCode::Intrinsic,
                            dest,
                            id as u8,
                            start_reg,
                        ));
                        return dest;
                    }
                }

                // Normal call (including agent-style method calls via dot access).
                let mut implicit_self_arg: Option<u8> = None;
                let mut qualified_callee_name: Option<String> = None;
                let callee_reg = if let Expr::DotAccess(obj, field, _) = callee.as_ref() {
                    if let Expr::Ident(agent_name, _) = obj.as_ref() {
                        // Check if this is a local variable (not a process/agent type constructor)
                        let is_local_var = ra.lookup(agent_name).is_some();

                        // Check if this is an Enum.Variant(payload) constructor call
                        let is_enum_dot_variant = !is_local_var
                            && self.find_enum_variant(Some(agent_name), field).is_some();

                        if is_enum_dot_variant {
                            return self.lower_enum_variant_ctor(
                                Some(agent_name),
                                field,
                                args,
                                ra,
                                consts,
                                instrs,
                            );
                        }

                        let is_ctor_target = !is_local_var
                            && (self.symbols.agents.contains_key(agent_name)
                                || self
                                    .symbols
                                    .processes
                                    .values()
                                    .any(|p| p.name == *agent_name));

                        if is_ctor_target {
                            // Constructor-style call: Pipeline.run(args) -> construct then call
                            let ctor_reg = ra.alloc_temp();
                            let ctor_idx = consts.len() as u16;
                            consts.push(Constant::String(agent_name.clone()));
                            instrs.push(Instruction::abx(OpCode::LoadK, ctor_reg, ctor_idx));
                            instrs.push(Instruction::abc(OpCode::Call, ctor_reg, 0, 1));
                            implicit_self_arg = Some(ctor_reg);

                            let dest = ra.alloc_temp();
                            let kidx = consts.len() as u16;
                            consts.push(Constant::String(format!("{}.{}", agent_name, field)));
                            instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                            dest
                        } else if !is_local_var
                            && !self.symbols.effects.contains_key(agent_name)
                            && self
                                .symbols
                                .cells
                                .contains_key(&format!("{}.{}", agent_name, field))
                        {
                            // Qualified impl/type method call: Card.tag(c) -> call cell "Card.tag"
                            let fq = format!("{}.{}", agent_name, field);
                            qualified_callee_name = Some(fq.clone());
                            let dest = ra.alloc_temp();
                            let kidx = consts.len() as u16;
                            consts.push(Constant::String(fq));
                            instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                            dest
                        } else if is_local_var {
                            // Local variable method call: m.append(args) where m is a local
                            // Skip intrinsic check for local variables (fixes process method calls)
                            let obj_reg = self.lower_expr(obj, ra, consts, instrs);
                            let dest = ra.alloc_temp();
                            self.emit_get_field(dest, obj_reg, field, ra, consts, instrs);

                            let mut arg_regs = vec![obj_reg];
                            for arg in args {
                                match arg {
                                    CallArg::Positional(e) | CallArg::Named(_, e, _) => {
                                        arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                                    }
                                    CallArg::Role(_, e, _) => {
                                        arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                                    }
                                }
                            }
                            return self.emit_call_with_regs(dest, &arg_regs, ra, instrs);
                        } else if let Some(id) = get_intrinsic_id(field) {
                            // Intrinsic method call on non-local: list.len()
                            let obj_reg = self.lower_expr(obj, ra, consts, instrs);
                            let mut arg_regs = vec![obj_reg];
                            for arg in args {
                                match arg {
                                    CallArg::Positional(e) | CallArg::Named(_, e, _) => {
                                        arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                                    }
                                    CallArg::Role(_, e, _) => {
                                        arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                                    }
                                }
                            }
                            let start_reg = ra.alloc_block(arg_regs.len() as u8);
                            for (i, &reg) in arg_regs.iter().enumerate() {
                                let target = start_reg + i as u8;
                                if reg != target {
                                    instrs.push(Instruction::abc(OpCode::Move, target, reg, 0));
                                }
                            }
                            let dest = ra.alloc_temp();
                            instrs.push(Instruction::abc(
                                OpCode::Intrinsic,
                                dest,
                                id as u8,
                                start_reg,
                            ));
                            return dest;
                        } else {
                            // Process method call on non-local, non-intrinsic
                            let obj_reg = self.lower_expr(obj, ra, consts, instrs);
                            let dest = ra.alloc_temp();
                            self.emit_get_field(dest, obj_reg, field, ra, consts, instrs);
                            let mut arg_regs = vec![obj_reg];
                            for arg in args {
                                match arg {
                                    CallArg::Positional(e) | CallArg::Named(_, e, _) => {
                                        arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                                    }
                                    CallArg::Role(_, e, _) => {
                                        arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                                    }
                                }
                            }
                            return self.emit_call_with_regs(dest, &arg_regs, ra, instrs);
                        }
                    } else if let Some(id) = get_intrinsic_id(field) {
                        // Non-ident object with intrinsic method: (get_obj()).len()
                        let obj_reg = self.lower_expr(obj, ra, consts, instrs);
                        let mut arg_regs = vec![obj_reg];
                        for arg in args {
                            match arg {
                                CallArg::Positional(e) | CallArg::Named(_, e, _) => {
                                    arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                                }
                                CallArg::Role(_, e, _) => {
                                    arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                                }
                            }
                        }
                        let start_reg = ra.alloc_block(arg_regs.len() as u8);
                        for (i, &reg) in arg_regs.iter().enumerate() {
                            let target = start_reg + i as u8;
                            if reg != target {
                                instrs.push(Instruction::abc(OpCode::Move, target, reg, 0));
                            }
                        }
                        let dest = ra.alloc_temp();
                        instrs.push(Instruction::abc(
                            OpCode::Intrinsic,
                            dest,
                            id as u8,
                            start_reg,
                        ));
                        return dest;
                    } else {
                        // Non-ident object with non-intrinsic method
                        let obj_reg = self.lower_expr(obj, ra, consts, instrs);
                        let dest = ra.alloc_temp();
                        self.emit_get_field(dest, obj_reg, field, ra, consts, instrs);
                        let mut arg_regs = vec![obj_reg];
                        for arg in args {
                            match arg {
                                CallArg::Positional(e) | CallArg::Named(_, e, _) => {
                                    arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                                }
                                CallArg::Role(_, e, _) => {
                                    arg_regs.push(self.lower_expr(e, ra, consts, instrs));
                                }
                            }
                        }
                        return self.emit_call_with_regs(dest, &arg_regs, ra, instrs);
                    }
                } else {
                    self.lower_expr(callee, ra, consts, instrs)
                };

                let callee_name = if let Expr::Ident(ref name, _) = **callee {
                    Some(name.as_str())
                } else {
                    qualified_callee_name.as_deref()
                };
                // Bind named arguments by name and fill in defaults for calls to
                // known top-level cells (a local variable of the same name wins).
                let normalized = match callee_name {
                    Some(n) if implicit_self_arg.is_none() && ra.lookup(n).is_none() => {
                        self.normalize_call_args(n, args)
                    }
                    _ => None,
                };
                let args: &[CallArg] = normalized.as_deref().unwrap_or(args);
                let arg_regs =
                    self.lower_call_arg_regs(args, implicit_self_arg, ra, consts, instrs);
                // Pack variadic args if the callee is a known cell with variadic params
                let arg_regs = if let Some(name) = callee_name {
                    self.pack_variadic_args(name, arg_regs, ra, consts, instrs)
                } else {
                    arg_regs
                };
                self.emit_call_with_regs(callee_reg, &arg_regs, ra, instrs)
            }
            Expr::ToolCall(callee, args, _) => {
                let alias = match callee.as_ref() {
                    Expr::Ident(name, _) => Some(name.as_str()),
                    _ => None,
                };
                self.lower_tool_call(alias, args, ra, consts, instrs)
            }
            Expr::DotAccess(obj, field, _) => {
                // Check for Enum.Variant access (bare, no call)
                if let Expr::Ident(enum_name, _) = obj.as_ref() {
                    let is_enum_dot_variant = ra.lookup(enum_name).is_none()
                        && self.find_enum_variant(Some(enum_name), field).is_some();
                    if is_enum_dot_variant {
                        // Emit NewUnion with nil payload (no-payload variant)
                        let dest = ra.alloc_temp();
                        let tag_reg = ra.alloc_temp();
                        let kidx = consts.len() as u16;
                        consts.push(Constant::String(field.clone()));
                        instrs.push(Instruction::abx(OpCode::LoadK, tag_reg, kidx));

                        let nil_reg = ra.alloc_temp();
                        instrs.push(Instruction::abc(OpCode::LoadNil, nil_reg, 0, 0));

                        instrs.push(Instruction::abc(OpCode::NewUnion, dest, tag_reg, nil_reg));
                        return dest;
                    }
                }
                let or = self.lower_expr(obj, ra, consts, instrs);
                let dest = ra.alloc_temp();
                self.emit_get_field(dest, or, field, ra, consts, instrs);
                dest
            }
            Expr::IndexAccess(obj, idx, _) => {
                let or = self.lower_expr(obj, ra, consts, instrs);
                let ir = self.lower_expr(idx, ra, consts, instrs);
                let dest = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::GetIndex, dest, or, ir));
                dest
            }
            Expr::RoleBlock(name, content, _) => {
                let content_reg = self.lower_expr(content, ra, consts, instrs);

                // Prefix: "name: "
                let prefix_reg = ra.alloc_temp();
                let kidx = consts.len() as u16;
                consts.push(Constant::String(format!("{}: ", name)));
                instrs.push(Instruction::abx(OpCode::LoadK, prefix_reg, kidx));

                // Concat
                let dest = ra.alloc_temp();
                instrs.push(Instruction::abc(
                    OpCode::Concat,
                    dest,
                    prefix_reg,
                    content_reg,
                ));
                dest
            }
            Expr::ExpectSchema(inner, schema_name, _) => {
                let ir = self.lower_expr(inner, ra, consts, instrs);
                let schema_idx = self.intern_string(schema_name);
                instrs.push(Instruction::abx(OpCode::Schema, ir, schema_idx));
                ir
            }
            Expr::RawStringLit(s, _) => {
                let dest = ra.alloc_temp();
                let kidx = consts.len() as u16;
                consts.push(Constant::String(s.clone()));
                instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                dest
            }
            Expr::BytesLit(bytes, _) => {
                let dest = ra.alloc_temp();
                let kidx = consts.len() as u16;
                consts.push(Constant::Bytes(bytes.clone()));
                instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                dest
            }
            Expr::Lambda {
                params,
                return_type,
                body,
                ..
            } => {
                // Collect free identifiers referenced in the lambda body,
                // excluding parameters and local bindings introduced inside it.
                let mut referenced = Vec::new();
                let mut bound: HashSet<String> = params.iter().map(|p| p.name.clone()).collect();
                match body {
                    LambdaBody::Expr(e) => collect_free_idents_expr(e, &bound, &mut referenced),
                    LambdaBody::Block(stmts) => {
                        for s in stmts {
                            collect_free_idents_stmt(s, &mut bound, &mut referenced);
                        }
                    }
                }

                // Determine which referenced names are captures from the enclosing scope
                let mut captures: Vec<(String, u8)> = Vec::new(); // (name, outer_reg)
                let mut seen = HashSet::new();
                for name in &referenced {
                    if !seen.insert(name.clone()) {
                        continue;
                    }
                    if let Some(outer_reg) = ra.lookup(name) {
                        captures.push((name.clone(), outer_reg));
                    }
                }

                // Lower lambda body as a separate LirCell
                let lambda_name = format!("<lambda/{}>", self.next_lambda_number());
                let mut lra = RegAlloc::new(&lambda_name);
                let mut lconsts: Vec<Constant> = Vec::new();
                let mut linstrs: Vec<Instruction> = Vec::new();

                // VM convention: captures occupy registers 0..captures.len(),
                // then parameters follow. The params list in LirCell must include
                // placeholder entries for captures so the VM can index correctly.
                let mut lparams: Vec<LirParam> = Vec::new();

                // 1. Allocate registers for captures first (r0, r1, ...)
                for (idx, (name, _)) in captures.iter().enumerate() {
                    let reg = lra.alloc_named(name);
                    lparams.push(LirParam {
                        name: format!("__capture_{}", name),
                        ty: "Any".to_string(),
                        register: reg,
                        variadic: false,
                    });
                    // GetUpval loads the capture from the closure's capture list.
                    // The VM already copies captures to regs 0..cap_count on call,
                    // but GetUpval is still emitted for correctness when the frame
                    // is entered via non-closure dispatch paths.
                    linstrs.push(Instruction::abc(OpCode::GetUpval, reg, idx as u8, 0));
                }

                // 2. Allocate registers for actual parameters after captures
                for p in params.iter() {
                    let reg = lra.alloc_named(&p.name);
                    lparams.push(LirParam {
                        name: p.name.clone(),
                        ty: format_type_expr(&p.ty),
                        register: reg,
                        variadic: p.variadic,
                    });
                }

                // Save and reset defer stack and effect handler state for lambda scope
                let saved_defers = std::mem::take(&mut self.defer_stack);
                let saved_defer_flags = std::mem::take(&mut self.defer_flags);
                let saved_metas = std::mem::take(&mut self.effect_handler_metas);
                let saved_handle_depth = std::mem::take(&mut self.handle_depth);
                let saved_active_handle_scopes = std::mem::take(&mut self.active_handle_scopes);

                let saved_marks = std::mem::take(&mut self.marks);
                match body {
                    LambdaBody::Expr(e) => {
                        // A one-line lambda on its own source line is a stop.
                        let line = e.span().line;
                        if saved_marks.last().is_none_or(|m| m.line != line) {
                            self.mark(linstrs.len(), line, &lra);
                        }
                        let val = self.lower_expr(e, &mut lra, &mut lconsts, &mut linstrs);
                        linstrs.push(Instruction::abc(OpCode::Return, val, 1, 0));
                    }
                    LambdaBody::Block(stmts) => {
                        for s in stmts {
                            self.lower_stmt(s, &mut lra, &mut lconsts, &mut linstrs);
                        }
                        if linstrs.is_empty()
                            || !matches!(
                                linstrs.last().map(|i| i.op),
                                Some(OpCode::Return) | Some(OpCode::Halt)
                            )
                        {
                            // Emit defers before implicit return in lambda
                            self.emit_defers(&mut lra, &mut lconsts, &mut linstrs);
                            let r = lra.alloc_temp();
                            linstrs.push(Instruction::abc(OpCode::LoadNil, r, 0, 0));
                            linstrs.push(Instruction::abc(OpCode::Return, r, 1, 0));
                        }
                    }
                }

                // Zero this lambda's defer flags on entry, then restore the outer scope
                let body_start = linstrs.len();
                Self::prepend_defer_flag_init(&self.defer_flags, &mut linstrs);
                self.finish_marks(&lambda_name, linstrs.len() - body_start);
                self.marks = saved_marks;
                self.defer_stack = saved_defers;
                self.defer_flags = saved_defer_flags;
                let lambda_effect_handler_metas =
                    std::mem::replace(&mut self.effect_handler_metas, saved_metas);
                self.handle_depth = saved_handle_depth;
                self.active_handle_scopes = saved_active_handle_scopes;

                let proto_idx = self.lambda_cells.len() as u16;
                self.lambda_cells.push(LirCell {
                    name: lambda_name,
                    params: lparams,
                    returns: return_type.as_ref().map(|t| format_type_expr(t)),
                    registers: lra.max_regs(),
                    constants: lconsts,
                    instructions: linstrs,
                    effect_handler_metas: lambda_effect_handler_metas,
                });

                let dest = ra.alloc_temp();
                instrs.push(Instruction::abx(OpCode::Closure, dest, proto_idx));

                // Emit SetUpval for each captured variable to populate the closure
                for (idx, (_, outer_reg)) in captures.iter().enumerate() {
                    instrs.push(Instruction::abc(
                        OpCode::SetUpval,
                        *outer_reg,
                        idx as u8,
                        dest,
                    ));
                }

                dest
            }
            Expr::TupleLit(elems, _) => {
                let block_start = ra.alloc_block(1 + elems.len() as u8);
                let dest = block_start;

                let mut elem_regs = Vec::new();
                for elem in elems {
                    let er = self.lower_expr(elem, ra, consts, instrs);
                    elem_regs.push(er);
                }
                for (i, er) in elem_regs.iter().enumerate() {
                    let target = dest + 1 + i as u8;
                    if *er != target {
                        instrs.push(Instruction::abc(OpCode::Move, target, *er, 0));
                    }
                }
                instrs.push(Instruction::abc(
                    OpCode::NewTuple,
                    dest,
                    elems.len() as u8,
                    0,
                ));
                dest
            }
            Expr::SetLit(elems, _) => {
                let block_start = ra.alloc_block(1 + elems.len() as u8);
                let dest = block_start;

                let mut elem_regs = Vec::new();
                for elem in elems {
                    let er = self.lower_expr(elem, ra, consts, instrs);
                    elem_regs.push(er);
                }
                for (i, er) in elem_regs.iter().enumerate() {
                    let target = dest + 1 + i as u8;
                    if *er != target {
                        instrs.push(Instruction::abc(OpCode::Move, target, *er, 0));
                    }
                }
                instrs.push(Instruction::abc(OpCode::NewSet, dest, elems.len() as u8, 0));
                dest
            }
            Expr::RangeExpr {
                start,
                end,
                inclusive,
                ..
            } => {
                // Lower as range(start, end) intrinsic call
                let sr = if let Some(s) = start {
                    self.lower_expr(s, ra, consts, instrs)
                } else {
                    let r = ra.alloc_temp();
                    let kidx = consts.len() as u16;
                    consts.push(Constant::Int(0));
                    instrs.push(Instruction::abx(OpCode::LoadK, r, kidx));
                    r
                };
                let er = if let Some(e) = end {
                    let base = self.lower_expr(e, ra, consts, instrs);
                    if *inclusive {
                        // For inclusive ranges (..=), emit end + 1 so the Range
                        // intrinsic (which uses exclusive upper bound) includes
                        // the endpoint.
                        let one_reg = ra.alloc_temp();
                        let one_kidx = consts.len() as u16;
                        consts.push(Constant::Int(1));
                        instrs.push(Instruction::abx(OpCode::LoadK, one_reg, one_kidx));
                        let inc_reg = ra.alloc_temp();
                        instrs.push(Instruction::abc(OpCode::Add, inc_reg, base, one_reg));
                        inc_reg
                    } else {
                        base
                    }
                } else {
                    let r = ra.alloc_temp();
                    let kidx = consts.len() as u16;
                    consts.push(Constant::Int(0));
                    instrs.push(Instruction::abx(OpCode::LoadK, r, kidx));
                    r
                };
                let dest = ra.alloc_temp();
                // Allocate a contiguous block of 2 for [start, end] args to avoid
                // clobbering live registers when temps are recycled (T193).
                let arg_block = ra.alloc_block(2);
                let start_reg = arg_block;
                let end_reg = arg_block + 1;
                if sr != start_reg {
                    instrs.push(Instruction::abc(OpCode::Move, start_reg, sr, 0));
                }
                if er != end_reg {
                    instrs.push(Instruction::abc(OpCode::Move, end_reg, er, 0));
                }
                instrs.push(Instruction::abc(
                    OpCode::Intrinsic,
                    dest,
                    IntrinsicId::Range as u8,
                    start_reg,
                ));
                dest
            }
            Expr::TryExpr(inner, _) => {
                let ir = self.lower_expr(inner, ra, consts, instrs);
                let dest = ra.alloc_temp();
                // Check if result is err variant
                let err_idx = self.intern_string("err");
                instrs.push(Instruction::abx(OpCode::IsVariant, ir, err_idx));
                // IsVariant: if matched (is err), skip next instruction
                // If err: skip Jmp -> go to Return(err)
                // If ok: execute Jmp -> jump over return
                let jmp_ok = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // jump past return-err
                                                               // Return the error as-is
                instrs.push(Instruction::abc(OpCode::Return, ir, 1, 0));
                // Patch jump
                let after = instrs.len();
                instrs[jmp_ok] = Instruction::sax(OpCode::Jmp, (after - jmp_ok - 1) as i32);
                // Unbox ok value
                instrs.push(Instruction::abc(OpCode::Unbox, dest, ir, 0));
                dest
            }
            Expr::TryElse {
                expr,
                error_binding,
                handler,
                ..
            } => {
                let ir = self.lower_expr(expr, ra, consts, instrs);
                let dest = ra.alloc_temp();
                // Check if result is err variant
                let err_idx = self.intern_string("err");
                instrs.push(Instruction::abx(OpCode::IsVariant, ir, err_idx));
                // IsVariant: if matched (is err), skip next instruction
                // If err: skip Jmp -> go to handler
                // If ok: execute Jmp -> jump to unbox ok
                let jmp_ok = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder: jump to ok path
                                                               // Err path: unbox err value, bind to error_binding, eval handler
                let err_val = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Unbox, err_val, ir, 0));
                // Bind the error value to the error_binding name
                let saved = ra.snapshot_bindings();
                let binding_reg = ra.alloc_named(error_binding);
                instrs.push(Instruction::abc(OpCode::Move, binding_reg, err_val, 0));
                let hr = self.lower_expr(handler, ra, consts, instrs);
                instrs.push(Instruction::abc(OpCode::Move, dest, hr, 0));
                ra.restore_bindings(saved);
                let jmp_end = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder: jump past ok path
                                                               // Patch jmp_ok to here (ok path)
                let ok_start = instrs.len();
                instrs[jmp_ok] = Instruction::sax(OpCode::Jmp, (ok_start - jmp_ok - 1) as i32);
                // Ok path: unbox ok value
                instrs.push(Instruction::abc(OpCode::Unbox, dest, ir, 0));
                // Patch jmp_end to here
                let after = instrs.len();
                instrs[jmp_end] = Instruction::sax(OpCode::Jmp, (after - jmp_end - 1) as i32);
                dest
            }
            Expr::NullCoalesce(lhs, rhs, _) => {
                let lr = self.lower_expr(lhs, ra, consts, instrs);
                let rr = self.lower_expr(rhs, ra, consts, instrs);
                let dest = ra.alloc_temp();

                // T209: Check if lhs is a result err variant → use rhs
                let err_idx = self.intern_string("err");
                instrs.push(Instruction::abx(OpCode::IsVariant, lr, err_idx));
                // IsVariant: if matched (is err), skip next instruction
                let jmp_not_err = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder

                // Err path: use default (rhs)
                instrs.push(Instruction::abc(OpCode::Move, dest, rr, 0));
                let jmp_end_err = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder: jump to end

                // Not-err path:
                let not_err_start = instrs.len();
                instrs[jmp_not_err] =
                    Instruction::sax(OpCode::Jmp, (not_err_start - jmp_not_err - 1) as i32);

                // Check if lhs is ok variant → unbox payload
                let ok_idx = self.intern_string("ok");
                instrs.push(Instruction::abx(OpCode::IsVariant, lr, ok_idx));
                // IsVariant: if matched (is ok), skip next instruction
                let jmp_not_ok = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder

                // Ok path: unbox payload
                instrs.push(Instruction::abc(OpCode::Unbox, dest, lr, 0));
                let jmp_end_ok = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder: jump to end

                // Neither ok nor err: fall through to original NullCo behavior
                let neither_start = instrs.len();
                instrs[jmp_not_ok] =
                    Instruction::sax(OpCode::Jmp, (neither_start - jmp_not_ok - 1) as i32);
                instrs.push(Instruction::abc(OpCode::NullCo, dest, lr, rr));

                // End: patch all jumps
                let end = instrs.len();
                instrs[jmp_end_err] = Instruction::sax(OpCode::Jmp, (end - jmp_end_err - 1) as i32);
                instrs[jmp_end_ok] = Instruction::sax(OpCode::Jmp, (end - jmp_end_ok - 1) as i32);

                dest
            }
            Expr::NullSafeAccess(obj, field, _) => {
                let or = self.lower_expr(obj, ra, consts, instrs);
                let dest = ra.alloc_temp();
                // Test if obj is null: skip Jmp (to null case) when NOT null
                let nil_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::LoadNil, nil_reg, 0, 0));
                let cmp = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Eq, cmp, or, nil_reg));
                instrs.push(Instruction::abc(OpCode::Test, cmp, 0, 1));
                let jmp_null = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0));
                // Not null: get field
                self.emit_get_field(dest, or, field, ra, consts, instrs);
                let jmp_end = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0));
                // Null case: load nil
                let null_start = instrs.len();
                instrs[jmp_null] =
                    Instruction::sax(OpCode::Jmp, (null_start - jmp_null - 1) as i32);
                instrs.push(Instruction::abc(OpCode::LoadNil, dest, 0, 0));
                let after = instrs.len();
                instrs[jmp_end] = Instruction::sax(OpCode::Jmp, (after - jmp_end - 1) as i32);
                dest
            }
            Expr::NullSafeIndex(obj, index, _) => {
                let or = self.lower_expr(obj, ra, consts, instrs);
                let dest = ra.alloc_temp();
                // Test if obj is null: skip Jmp (to null case) when NOT null
                let nil_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::LoadNil, nil_reg, 0, 0));
                let cmp = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Eq, cmp, or, nil_reg));
                instrs.push(Instruction::abc(OpCode::Test, cmp, 0, 1));
                let jmp_null = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0));
                // Not null: get index
                let idx_reg = self.lower_expr(index, ra, consts, instrs);
                instrs.push(Instruction::abc(OpCode::GetIndex, dest, or, idx_reg));
                let jmp_end = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0));
                // Null case: load nil
                let null_start = instrs.len();
                instrs[jmp_null] =
                    Instruction::sax(OpCode::Jmp, (null_start - jmp_null - 1) as i32);
                instrs.push(Instruction::abc(OpCode::LoadNil, dest, 0, 0));
                let after = instrs.len();
                instrs[jmp_end] = Instruction::sax(OpCode::Jmp, (after - jmp_end - 1) as i32);
                dest
            }
            Expr::NullAssert(inner, _) => {
                let ir = self.lower_expr(inner, ra, consts, instrs);
                let dest = ra.alloc_temp();

                // T209: Check if value is a result err variant first
                let err_idx = self.intern_string("err");
                instrs.push(Instruction::abx(OpCode::IsVariant, ir, err_idx));
                // IsVariant: if matched (is err), skip next instruction
                // If err: skip Jmp -> go to halt
                // If ok-or-other: execute Jmp -> jump past err halt
                let jmp_not_err = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder

                // Err path: halt with error
                let err_msg_idx = consts.len() as u16;
                consts.push(Constant::String(
                    "result unwrap failed: value is err".to_string(),
                ));
                let err_msg_reg = ra.alloc_temp();
                instrs.push(Instruction::abx(OpCode::LoadK, err_msg_reg, err_msg_idx));
                instrs.push(Instruction::abc(OpCode::Halt, err_msg_reg, 0, 0));

                // Patch jump past err halt
                let after_err = instrs.len();
                instrs[jmp_not_err] =
                    Instruction::sax(OpCode::Jmp, (after_err - jmp_not_err - 1) as i32);

                // Check if value is ok variant → unbox it
                let ok_idx = self.intern_string("ok");
                instrs.push(Instruction::abx(OpCode::IsVariant, ir, ok_idx));
                // IsVariant: if matched (is ok), skip next instruction
                let jmp_not_ok = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder

                // Ok path: unbox payload
                instrs.push(Instruction::abc(OpCode::Unbox, dest, ir, 0));
                let jmp_done = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // placeholder: jump to end

                // Not-ok path: check for null (original NullAssert behavior)
                let not_ok_start = instrs.len();
                instrs[jmp_not_ok] =
                    Instruction::sax(OpCode::Jmp, (not_ok_start - jmp_not_ok - 1) as i32);

                // If null, halt with error
                let nil_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::LoadNil, nil_reg, 0, 0));
                let cmp = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Eq, cmp, ir, nil_reg));
                instrs.push(Instruction::abc(OpCode::Test, cmp, 0, 0));
                let jmp_ok2 = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0));
                // Null case: halt
                let msg_idx = consts.len() as u16;
                consts.push(Constant::String("null assertion failed".to_string()));
                let msg_reg = ra.alloc_temp();
                instrs.push(Instruction::abx(OpCode::LoadK, msg_reg, msg_idx));
                instrs.push(Instruction::abc(OpCode::Halt, msg_reg, 0, 0));
                // Not null: just use the value as-is
                let after_null = instrs.len();
                instrs[jmp_ok2] = Instruction::sax(OpCode::Jmp, (after_null - jmp_ok2 - 1) as i32);
                instrs.push(Instruction::abc(OpCode::Move, dest, ir, 0));

                // Patch jmp_done
                let end = instrs.len();
                instrs[jmp_done] = Instruction::sax(OpCode::Jmp, (end - jmp_done - 1) as i32);

                dest
            }
            Expr::SpreadExpr(inner, _) => {
                // Spread produces a list by iterating the inner value.
                // Emit: result = []; for i in 0..len(inner) { append(result, inner[i]) }
                let src_reg = self.lower_expr(inner, ra, consts, instrs);
                let dest = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::NewList, dest, 0, 0));

                let idx_reg = ra.alloc_temp();
                let len_reg = ra.alloc_temp();

                let zero_idx = consts.len() as u16;
                consts.push(Constant::Int(0));
                instrs.push(Instruction::abx(OpCode::LoadK, idx_reg, zero_idx));
                instrs.push(Instruction::abc(
                    OpCode::Intrinsic,
                    len_reg,
                    IntrinsicId::Length as u8,
                    src_reg,
                ));

                let loop_start = instrs.len();
                let lt_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Lt, lt_reg, idx_reg, len_reg));
                instrs.push(Instruction::abc(OpCode::Test, lt_reg, 0, 0));
                let break_jmp = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0));

                let elem_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(
                    OpCode::GetIndex,
                    elem_reg,
                    src_reg,
                    idx_reg,
                ));
                instrs.push(Instruction::abc(OpCode::Append, dest, elem_reg, 0));

                let one_idx = consts.len() as u16;
                consts.push(Constant::Int(1));
                let one_reg = ra.alloc_temp();
                instrs.push(Instruction::abx(OpCode::LoadK, one_reg, one_idx));
                instrs.push(Instruction::abc(OpCode::Add, idx_reg, idx_reg, one_reg));

                let back_offset = loop_start as i32 - instrs.len() as i32 - 1;
                instrs.push(Instruction::sax(OpCode::Jmp, back_offset));

                let after_loop = instrs.len();
                instrs[break_jmp] =
                    Instruction::sax(OpCode::Jmp, (after_loop - break_jmp - 1) as i32);
                dest
            }
            Expr::IfExpr {
                cond,
                then_val,
                else_val,
                ..
            } => {
                let cond_reg = self.lower_expr(cond, ra, consts, instrs);
                let dest = ra.alloc_temp();
                let true_reg = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::LoadBool, true_reg, 1, 0));
                let cmp = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Eq, cmp, cond_reg, true_reg));
                instrs.push(Instruction::abc(OpCode::Test, cmp, 0, 0));
                let jmp_idx = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0));

                let saved = ra.snapshot_bindings();
                let then_reg = self.lower_expr(then_val, ra, consts, instrs);
                instrs.push(Instruction::abc(OpCode::Move, dest, then_reg, 0));
                let else_jmp = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0));

                ra.restore_bindings(saved.clone());
                let else_start = instrs.len();
                instrs[jmp_idx] = Instruction::sax(OpCode::Jmp, (else_start - jmp_idx - 1) as i32);
                let else_reg = self.lower_expr(else_val, ra, consts, instrs);
                instrs.push(Instruction::abc(OpCode::Move, dest, else_reg, 0));
                ra.restore_bindings(saved);

                let after = instrs.len();
                instrs[else_jmp] = Instruction::sax(OpCode::Jmp, (after - else_jmp - 1) as i32);
                dest
            }
            Expr::AwaitExpr(inner, _) => {
                let ir = self.lower_expr(inner, ra, consts, instrs);
                let dest = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Await, dest, ir, 0));
                dest
            }
            Expr::Comprehension {
                body,
                var,
                iter,
                extra_clauses,
                condition,
                kind,
                span: _,
            } => {
                // Lower as nested loops:
                //   result = new_collection
                //   for var in iter {
                //     for var2 in iter2 {
                //       ... (for each extra clause)
                //       if cond { add(result, body) }
                //     }
                //   }
                // For sets, build as list first (Append only works on lists), then convert using ToSet intrinsic
                let temp_reg = ra.alloc_temp();
                let build_as_list = matches!(kind, ComprehensionKind::Set);

                match kind {
                    ComprehensionKind::List | ComprehensionKind::Set => {
                        instrs.push(Instruction::abc(OpCode::NewList, temp_reg, 0, 0));
                    }
                    ComprehensionKind::Map => {
                        instrs.push(Instruction::abc(OpCode::NewMap, temp_reg, 0, 0));
                    }
                }

                // Collect all for-clauses: the primary one plus any extras
                struct ForClause<'a> {
                    var: &'a str,
                    iter: &'a Expr,
                }
                let mut all_clauses: Vec<ForClause<'_>> = Vec::new();
                all_clauses.push(ForClause { var, iter });
                for clause in extra_clauses {
                    all_clauses.push(ForClause {
                        var: &clause.var,
                        iter: &clause.iter,
                    });
                }

                // For each clause, emit: lower iter, init idx, compute len, loop header
                // Track (loop_start, break_jmp, idx_reg) for each clause to patch later
                let saved = ra.snapshot_bindings();
                let mut loop_info: Vec<(usize, usize, u8)> = Vec::new();
                for clause in &all_clauses {
                    let iter_reg = self.lower_expr(clause.iter, ra, consts, instrs);
                    let idx_reg = ra.alloc_temp();
                    let len_reg = ra.alloc_temp();
                    let elem_reg = ra.alloc_named(clause.var);

                    let zero_idx = consts.len() as u16;
                    consts.push(Constant::Int(0));
                    instrs.push(Instruction::abx(OpCode::LoadK, idx_reg, zero_idx));
                    instrs.push(Instruction::abc(
                        OpCode::Intrinsic,
                        len_reg,
                        IntrinsicId::Length as u8,
                        iter_reg,
                    ));

                    let loop_start = instrs.len();
                    let lt_reg = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::Lt, lt_reg, idx_reg, len_reg));
                    instrs.push(Instruction::abc(OpCode::Test, lt_reg, 0, 0));
                    let break_jmp = instrs.len();
                    instrs.push(Instruction::sax(OpCode::Jmp, 0));

                    instrs.push(Instruction::abc(
                        OpCode::GetIndex,
                        elem_reg,
                        iter_reg,
                        idx_reg,
                    ));

                    loop_info.push((loop_start, break_jmp, idx_reg));
                }

                // Optional condition
                let mut cond_jmp = None;
                if let Some(ref cond) = condition {
                    let cr = self.lower_expr(cond, ra, consts, instrs);
                    let tr = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::LoadBool, tr, 1, 0));
                    let cmp = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::Eq, cmp, cr, tr));
                    instrs.push(Instruction::abc(OpCode::Test, cmp, 0, 0));
                    cond_jmp = Some(instrs.len());
                    instrs.push(Instruction::sax(OpCode::Jmp, 0));
                }

                let body_reg = self.lower_expr(body, ra, consts, instrs);
                match kind {
                    ComprehensionKind::List | ComprehensionKind::Set => {
                        // Append to list (for both list and set)
                        instrs.push(Instruction::abc(OpCode::Append, temp_reg, body_reg, 0));
                    }
                    ComprehensionKind::Map => {
                        // For map comprehension, body should be a tuple (key, value).
                        // Extract key at index 0 and value at index 1.
                        let zero_reg = ra.alloc_temp();
                        let kidx = consts.len() as u16;
                        consts.push(Constant::Int(0));
                        instrs.push(Instruction::abx(OpCode::LoadK, zero_reg, kidx));
                        let key_reg = ra.alloc_temp();
                        instrs.push(Instruction::abc(
                            OpCode::GetIndex,
                            key_reg,
                            body_reg,
                            zero_reg,
                        ));

                        let one_k = ra.alloc_temp();
                        let kidx2 = consts.len() as u16;
                        consts.push(Constant::Int(1));
                        instrs.push(Instruction::abx(OpCode::LoadK, one_k, kidx2));
                        let val_reg = ra.alloc_temp();
                        instrs.push(Instruction::abc(OpCode::GetIndex, val_reg, body_reg, one_k));

                        instrs.push(Instruction::abc(
                            OpCode::SetIndex,
                            temp_reg,
                            key_reg,
                            val_reg,
                        ));
                    }
                }

                if let Some(cj) = cond_jmp {
                    let after_body = instrs.len();
                    instrs[cj] = Instruction::sax(OpCode::Jmp, (after_body - cj - 1) as i32);
                }

                // Close all loops in reverse order (innermost first)
                for &(loop_start, break_jmp, idx_reg) in loop_info.iter().rev() {
                    let one_idx = consts.len() as u16;
                    consts.push(Constant::Int(1));
                    let one_reg = ra.alloc_temp();
                    instrs.push(Instruction::abx(OpCode::LoadK, one_reg, one_idx));
                    instrs.push(Instruction::abc(OpCode::Add, idx_reg, idx_reg, one_reg));

                    let back_offset = loop_start as i32 - instrs.len() as i32 - 1;
                    instrs.push(Instruction::sax(OpCode::Jmp, back_offset));

                    let after_loop = instrs.len();
                    instrs[break_jmp] =
                        Instruction::sax(OpCode::Jmp, (after_loop - break_jmp - 1) as i32);
                }

                ra.restore_bindings(saved);

                // For set comprehensions, convert the list to a set using ToSet intrinsic
                if build_as_list {
                    let dest = ra.alloc_temp();
                    instrs.push(Instruction::abc(
                        OpCode::Intrinsic,
                        dest,
                        IntrinsicId::ToSet as u8,
                        temp_reg,
                    ));
                    dest
                } else {
                    temp_reg
                }
            }
            Expr::MatchExpr { subject, arms, .. } => {
                let subj_reg = self.lower_expr(subject, ra, consts, instrs);
                let dest = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::LoadNil, dest, 0, 0));
                let mut end_jumps = Vec::new();

                for arm in arms {
                    let saved_bindings = ra.snapshot_bindings();
                    let mut fail_jumps = Vec::new();
                    self.lower_match_pattern(
                        &arm.pattern,
                        subj_reg,
                        ra,
                        consts,
                        instrs,
                        &mut fail_jumps,
                    );

                    // Lower arm body; last statement's value goes into dest
                    self.lower_branch_as_tail(&arm.body, dest, ra, consts, instrs);
                    ra.restore_bindings(saved_bindings);

                    end_jumps.push(instrs.len());
                    instrs.push(Instruction::sax(OpCode::Jmp, 0));

                    let next_arm = instrs.len();
                    for j in fail_jumps {
                        instrs[j] = Instruction::sax(OpCode::Jmp, (next_arm - j - 1) as i32);
                    }
                }

                let end = instrs.len();
                for jmp_idx in end_jumps {
                    instrs[jmp_idx] = Instruction::sax(OpCode::Jmp, (end - jmp_idx - 1) as i32);
                }
                dest
            }
            Expr::IsType {
                expr: inner,
                type_name,
                span,
            } => {
                let val_reg = self.lower_expr(inner, ra, consts, instrs);
                let mut visited = HashSet::new();
                if let Some(res_reg) = self.emit_type_expr_check(
                    &TypeExpr::Named(type_name.clone(), *span),
                    val_reg,
                    ra,
                    consts,
                    instrs,
                    &mut visited,
                ) {
                    res_reg
                } else {
                    let dest = ra.alloc_temp();
                    instrs.push(Instruction::abc(OpCode::LoadBool, dest, 1, 0));
                    dest
                }
            }
            Expr::TypeCast {
                expr: inner,
                target_type,
                ..
            } => {
                let val_reg = self.lower_expr(inner, ra, consts, instrs);
                match target_type.as_str() {
                    "Bool" => {
                        // Truthiness check: not(not(val))
                        let dest = ra.alloc_temp();
                        instrs.push(Instruction::abc(OpCode::Not, dest, val_reg, 0));
                        instrs.push(Instruction::abc(OpCode::Not, dest, dest, 0));
                        dest
                    }
                    "Int" | "Float" | "String" => {
                        let intrinsic = match target_type.as_str() {
                            "Int" => IntrinsicId::ToInt,
                            "Float" => IntrinsicId::ToFloat,
                            _ => IntrinsicId::ToString,
                        };
                        // Allocate a contiguous block of 2 registers [dest, arg_start]
                        // to avoid clobbering a live register when a recycled temp
                        // is adjacent to an unrelated named binding (T193).
                        let block = ra.alloc_block(2);
                        let dest = block;
                        let arg_start = block + 1;
                        if val_reg != arg_start {
                            instrs.push(Instruction::abc(OpCode::Move, arg_start, val_reg, 0));
                        }
                        instrs.push(Instruction::abc(
                            OpCode::Intrinsic,
                            dest,
                            intrinsic as u8,
                            arg_start,
                        ));
                        dest
                    }
                    _ => {
                        // Unknown cast: just move the value through
                        let dest = ra.alloc_temp();
                        instrs.push(Instruction::abc(OpCode::Move, dest, val_reg, 0));
                        dest
                    }
                }
            }
            Expr::BlockExpr(stmts, _) => {
                let saved = ra.snapshot_bindings();
                let dest = ra.alloc_temp();
                for (idx, s) in stmts.iter().enumerate() {
                    self.mark(instrs.len(), s.span().line, ra);
                    if idx == stmts.len() - 1 {
                        if let Stmt::Expr(es) = s {
                            let val = self.lower_expr(&es.expr, ra, consts, instrs);
                            instrs.push(Instruction::abc(OpCode::Move, dest, val, 0));
                        } else if let Stmt::Return(rs) = s {
                            let val = self.lower_expr(&rs.value, ra, consts, instrs);
                            instrs.push(Instruction::abc(OpCode::Return, val, 1, 0));
                        } else if let Stmt::Match(ms) = s {
                            // Match as expression: convert to MatchExpr
                            let match_expr = Expr::MatchExpr {
                                subject: Box::new(ms.subject.clone()),
                                arms: ms.arms.clone(),
                                span: ms.span,
                            };
                            let val = self.lower_expr(&match_expr, ra, consts, instrs);
                            instrs.push(Instruction::abc(OpCode::Move, dest, val, 0));
                        } else if let Stmt::For(fs) = s {
                            // For-as-expression: collect body results into a list
                            instrs.push(Instruction::abc(OpCode::NewList, dest, 0, 0));
                            self.lower_for_as_expr(fs, dest, ra, consts, instrs);
                        } else if let Stmt::Loop(_) = s {
                            // `loop` as an expression yields the value of `break <expr>`
                            // (null if it exits otherwise). The result lives in a named
                            // register so per-statement temp recycling cannot reuse it.
                            let result = ra.alloc_named(&format!("__loop_result_{}", dest));
                            instrs.push(Instruction::abc(OpCode::LoadNil, result, 0, 0));
                            self.pending_loop_result = Some(result);
                            self.lower_stmt(s, ra, consts, instrs);
                            self.pending_loop_result = None;
                            instrs.push(Instruction::abc(OpCode::Move, dest, result, 0));
                        } else {
                            self.lower_stmt(s, ra, consts, instrs);
                            instrs.push(Instruction::abc(OpCode::LoadNil, dest, 0, 0));
                        }
                    } else {
                        self.lower_stmt(s, ra, consts, instrs);
                    }
                }
                if stmts.is_empty() {
                    instrs.push(Instruction::abc(OpCode::LoadNil, dest, 0, 0));
                }
                ra.restore_bindings(saved);
                dest
            }
            Expr::WhenExpr {
                arms, else_body, ..
            } => {
                let dest = ra.alloc_temp();
                let mut end_jumps = Vec::new();
                let saved = ra.snapshot_bindings();
                for arm in arms {
                    let cond_reg = self.lower_expr(&arm.condition, ra, consts, instrs);
                    instrs.push(Instruction::abc(OpCode::Test, cond_reg, 0, 0));
                    let jmp_idx = instrs.len();
                    instrs.push(Instruction::sax(OpCode::Jmp, 0));
                    let val = self.lower_expr(&arm.body, ra, consts, instrs);
                    instrs.push(Instruction::abc(OpCode::Move, dest, val, 0));
                    ra.restore_bindings(saved.clone());
                    end_jumps.push(instrs.len());
                    instrs.push(Instruction::sax(OpCode::Jmp, 0));
                    let target = instrs.len() as i32 - jmp_idx as i32 - 1;
                    instrs[jmp_idx] = Instruction::sax(OpCode::Jmp, target);
                }
                if let Some(eb) = else_body {
                    let val = self.lower_expr(eb, ra, consts, instrs);
                    instrs.push(Instruction::abc(OpCode::Move, dest, val, 0));
                } else {
                    instrs.push(Instruction::abc(OpCode::LoadNil, dest, 0, 0));
                }
                ra.restore_bindings(saved);
                for idx in end_jumps {
                    let target = instrs.len() as i32 - idx as i32 - 1;
                    instrs[idx] = Instruction::sax(OpCode::Jmp, target);
                }
                dest
            }
            Expr::ComptimeExpr(inner, span) => {
                if let Some(val) = try_const_eval(inner) {
                    let dest = ra.alloc_temp();
                    match val {
                        ConstValue::Int(n) => {
                            let kidx = consts.len() as u16;
                            consts.push(Constant::Int(n));
                            instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                        }
                        ConstValue::BigInt(n) => {
                            let kidx = consts.len() as u16;
                            consts.push(Constant::BigInt(n));
                            instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                        }
                        ConstValue::Float(f) => {
                            let kidx = consts.len() as u16;
                            consts.push(Constant::Float(f));
                            instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                        }
                        ConstValue::String(s) => {
                            let kidx = consts.len() as u16;
                            consts.push(Constant::String(s));
                            instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                        }
                        ConstValue::Bytes(b) => {
                            let kidx = consts.len() as u16;
                            consts.push(Constant::Bytes(b));
                            instrs.push(Instruction::abx(OpCode::LoadK, dest, kidx));
                        }
                        ConstValue::Bool(b) => {
                            instrs.push(Instruction::abc(
                                OpCode::LoadBool,
                                dest,
                                if b { 1 } else { 0 },
                                0,
                            ));
                        }
                        ConstValue::Null => {
                            instrs.push(Instruction::abc(OpCode::LoadNil, dest, 0, 0));
                        }
                    }
                    dest
                } else {
                    eprintln!(
                        "warning: comptime expression at {}:{} could not be evaluated at compile time, falling back to runtime",
                        span.line, span.col
                    );
                    self.lower_expr(inner, ra, consts, instrs)
                }
            }
            Expr::Perform {
                effect_name,
                operation,
                args,
                ..
            } => {
                assert!(
                    args.len() < u8::MAX as usize,
                    "perform '{}.{}' exceeds maximum of {} arguments",
                    effect_name,
                    operation,
                    u8::MAX - 1
                );
                // First, lower all args to get their register locations
                let mut arg_regs = Vec::new();
                for arg in args {
                    let ar = self.lower_expr(arg, ra, consts, instrs);
                    arg_regs.push(ar);
                }
                // Allocate a contiguous block [dest, arg1, arg2, ...] to avoid
                // clobbering live registers when dest comes from the free list (T193).
                let block = ra.alloc_block(1 + args.len() as u8);
                let dest = block;
                // Move args into consecutive registers starting at dest+1
                for (i, ar) in arg_regs.iter().enumerate() {
                    let target = dest + 1 + i as u8;
                    if *ar != target {
                        instrs.push(Instruction::abc(OpCode::Move, target, *ar, 0));
                    }
                }
                // Resolve canonical runtime effect name so aliased imported effects
                // match cross-module `perform` / `handle` sites at runtime.
                let runtime_effect_name = self
                    .symbols
                    .effects
                    .get(effect_name)
                    .map(|e| e.name.as_str())
                    .unwrap_or(effect_name.as_str());
                // Load effect_name and operation as constants, deduplicating
                // within the 8-bit constant index range (0..=255) so repeated
                // `perform` sites do not exhaust the 8-bit operand space.
                let eff_kidx = consts
                    .iter()
                    .take(usize::from(u8::MAX) + 1)
                    .position(|c| matches!(c, Constant::String(s) if s == runtime_effect_name))
                    .unwrap_or_else(|| {
                        let idx = consts.len();
                        consts.push(Constant::String(runtime_effect_name.to_string()));
                        idx
                    });
                let op_kidx = consts
                    .iter()
                    .take(usize::from(u8::MAX) + 1)
                    .position(|c| matches!(c, Constant::String(s) if s == operation))
                    .unwrap_or_else(|| {
                        let idx = consts.len();
                        consts.push(Constant::String(operation.clone()));
                        idx
                    });
                assert!(
                    eff_kidx <= u8::MAX as usize && op_kidx <= u8::MAX as usize,
                    "perform '{}.{}' constant index exceeds 8-bit opcode encoding limit",
                    effect_name,
                    operation
                );
                // Place supplied argument count in `dest` before Perform so the VM
                // verifies exact arity against the matched handler clause (no
                // silent Null fallback or adjacent register reads).
                let argc_kidx = consts.len();
                assert!(
                    argc_kidx <= u16::MAX as usize,
                    "constant pool overflow while lowering perform '{}.{}'",
                    effect_name,
                    operation
                );
                consts.push(Constant::Int(args.len() as i64));
                instrs.push(Instruction::abx(OpCode::LoadK, dest, argc_kidx as u16));
                // Perform opcode: A=dest, B=effect_name const, C=operation const
                instrs.push(Instruction::abc(
                    OpCode::Perform,
                    dest,
                    eff_kidx as u8,
                    op_kidx as u8,
                ));
                dest
            }
            Expr::HandleExpr { body, handlers, .. } => {
                let dest = ra.alloc_temp();
                let saved_hw = ra.pin_live_temps();

                // Emit one HandlePush per handler clause (each with its own metadata).
                // HandlePush uses abx encoding: a = meta_index, bx = offset to handler code.
                // Offsets and param_base are patched after handler code is emitted.
                assert!(
                    handlers.len() <= u8::MAX as usize,
                    "handle expression exceeds maximum of {} handler clauses",
                    u8::MAX
                );
                let mut handle_push_indices: Vec<(usize, usize)> = Vec::new();
                for (clause_idx, handler) in handlers.iter().enumerate() {
                    let meta_idx = self.effect_handler_metas.len();
                    assert!(
                        meta_idx <= u8::MAX as usize,
                        "cell exceeds maximum of {} inline effect handler clauses",
                        u8::MAX
                    );
                    let param_count = u8::try_from(handler.params.len()).unwrap_or_else(|_| {
                        panic!(
                            "effect handler '{}.{}' exceeds maximum of {} parameters",
                            handler.effect_name,
                            handler.operation,
                            u8::MAX
                        )
                    });
                    let runtime_effect_name = self
                        .symbols
                        .effects
                        .get(&handler.effect_name)
                        .map(|e| e.name.as_str())
                        .unwrap_or(handler.effect_name.as_str())
                        .to_string();
                    self.effect_handler_metas.push(LirEffectHandlerMeta {
                        effect_name: runtime_effect_name,
                        operation: handler.operation.clone(),
                        param_count,
                        handler_ip: 0, // patched later
                        param_base: None,
                        group_offset: clause_idx as u8,
                    });
                    let push_idx = instrs.len();
                    // Placeholder: a=meta_idx, bx=0 (patched later)
                    instrs.push(Instruction::abx(OpCode::HandlePush, meta_idx as u8, 0));
                    handle_push_indices.push((push_idx, meta_idx));
                }

                // Emit body code in its own lexical binding snapshot so `let` bindings
                // inside `handle` body cannot shadow outer variables seen by handler clauses.
                let saved_outer_bindings = ra.snapshot_bindings();
                self.handle_depth += 1;
                self.active_handle_scopes.push(ActiveHandleScope::Body {
                    clause_count: handlers.len(),
                });
                self.lower_branch_as_tail(body, dest, ra, consts, instrs);
                self.active_handle_scopes.pop();
                self.handle_depth -= 1;
                ra.restore_bindings(saved_outer_bindings.clone());

                // Emit HandlePop for each handler (in reverse order — LIFO)
                for _ in handlers {
                    instrs.push(Instruction::ax(OpCode::HandlePop, 0));
                }

                // Jump past all handler code
                let jmp_past_handlers_idx = instrs.len();
                instrs.push(Instruction::sax(OpCode::Jmp, 0)); // patched later

                // Pin live body temporaries so `free_statement_temps()` inside
                // handler clauses cannot clobber registers live across an
                // in-frame perform/resume (e.g. `100 + perform Ask.get()`).
                let _ = ra.pin_live_temps();

                // Emit handler code blocks, one per handler clause.
                // Record the start IP and parameter register base, then patch HandlePush.
                let mut handler_end_jmps: Vec<usize> = Vec::new();
                for (i, handler) in handlers.iter().enumerate() {
                    let handler_code_start = instrs.len();
                    let (push_idx, meta_idx) = handle_push_indices[i];
                    let offset = handler_code_start - push_idx;
                    assert!(
                        offset <= u16::MAX as usize,
                        "effect handler jump offset exceeds 16-bit encoding limit"
                    );

                    let param_count = self.effect_handler_metas[meta_idx].param_count;
                    // Always record `Some(base)` for compiled handlers (including 0-arg clauses)
                    // so the VM enforces exact arity against the `perform` site.
                    let param_base = Some(if param_count > 0 {
                        ra.alloc_block(param_count)
                    } else {
                        0
                    });

                    // Patch the HandlePush instruction with the correct offset
                    instrs[push_idx] =
                        Instruction::abx(OpCode::HandlePush, meta_idx as u8, offset as u16);

                    // Update handler_ip and param_base in metadata
                    self.effect_handler_metas[meta_idx].handler_ip = handler_code_start;
                    self.effect_handler_metas[meta_idx].param_base = param_base;

                    // Bind handler parameters inside a fresh snapshot of outer bindings
                    // so clause locals/params cannot leak into sibling clauses or enclosing code.
                    ra.restore_bindings(saved_outer_bindings.clone());
                    if let Some(base_reg) = param_base {
                        for (p_idx, param) in handler.params.iter().enumerate() {
                            let param_reg = base_reg + p_idx as u8;
                            ra.bind(&param.name, param_reg);
                            ra.mark_permanent(param_reg);
                        }
                    }

                    // Emit handler body; if the handler aborts without calling `resume`,
                    // capture the tail value (including `if`/`match` branches) into `dest`
                    // (or `Null` if the clause does not end in a value).
                    self.handle_depth += 1;
                    self.active_handle_scopes.push(ActiveHandleScope::Clause);
                    self.lower_branch_as_tail(&handler.body, dest, ra, consts, instrs);
                    self.active_handle_scopes.pop();
                    self.handle_depth -= 1;

                    // Restore outer lexical bindings
                    ra.restore_bindings(saved_outer_bindings.clone());

                    // Reached only when the handler aborts instead of calling `resume`:
                    // discard the abandoned continuation and skip remaining handler clauses.
                    instrs.push(Instruction::ax(OpCode::HandlePop, 1));
                    let end_jmp_idx = instrs.len();
                    instrs.push(Instruction::sax(OpCode::Jmp, 0)); // patched later
                    handler_end_jmps.push(end_jmp_idx);
                }

                // Patch jumps past handlers
                let after_handlers = instrs.len();
                let jmp_offset = after_handlers as i32 - jmp_past_handlers_idx as i32 - 1;
                instrs[jmp_past_handlers_idx] = Instruction::sax(OpCode::Jmp, jmp_offset);
                for end_jmp_idx in handler_end_jmps {
                    let end_offset = after_handlers as i32 - end_jmp_idx as i32 - 1;
                    instrs[end_jmp_idx] = Instruction::sax(OpCode::Jmp, end_offset);
                }

                ra.unpin_live_temps(saved_hw);
                dest
            }
            Expr::ResumeExpr(inner, _) => {
                let val_reg = self.lower_expr(inner, ra, consts, instrs);
                let dest = ra.alloc_temp();
                instrs.push(Instruction::abc(OpCode::Resume, dest, val_reg, 0));
                dest
            }
        }
    }

    fn lower_tool_call(
        &mut self,
        alias: Option<&str>,
        args: &[CallArg],
        ra: &mut RegAlloc,
        consts: &mut Vec<Constant>,
        instrs: &mut Vec<Instruction>,
    ) -> u8 {
        let mut kv_regs = Vec::new();
        for (idx, arg) in args.iter().enumerate() {
            let (key, value_reg) = match arg {
                CallArg::Named(name, e, _) => {
                    (name.clone(), self.lower_expr(e, ra, consts, instrs))
                }
                CallArg::Positional(e) => (
                    format!("arg{}", idx),
                    self.lower_expr(e, ra, consts, instrs),
                ),
                CallArg::Role(name, content, _) => {
                    let content_reg = self.lower_expr(content, ra, consts, instrs);
                    let prefix_reg = ra.alloc_temp();
                    let kidx = consts.len() as u16;
                    consts.push(Constant::String(format!("{}: ", name)));
                    instrs.push(Instruction::abx(OpCode::LoadK, prefix_reg, kidx));
                    let rendered_reg = ra.alloc_temp();
                    instrs.push(Instruction::abc(
                        OpCode::Concat,
                        rendered_reg,
                        prefix_reg,
                        content_reg,
                    ));
                    (name.clone(), rendered_reg)
                }
            };

            let key_reg = ra.alloc_temp();
            let key_idx = consts.len() as u16;
            consts.push(Constant::String(key));
            instrs.push(Instruction::abx(OpCode::LoadK, key_reg, key_idx));

            let value_copy_reg = ra.alloc_temp();
            if value_reg != value_copy_reg {
                instrs.push(Instruction::abc(OpCode::Move, value_copy_reg, value_reg, 0));
            }
            kv_regs.push((key_reg, value_copy_reg));
        }

        let block_start = ra.alloc_block(1 + (kv_regs.len() * 2) as u8);
        let dest = block_start;

        for (i, (key_reg, value_reg)) in kv_regs.iter().enumerate() {
            let key_target = dest + 1 + (i as u8) * 2;
            let value_target = key_target + 1;
            if *key_reg != key_target {
                instrs.push(Instruction::abc(OpCode::Move, key_target, *key_reg, 0));
            }
            if *value_reg != value_target {
                instrs.push(Instruction::abc(OpCode::Move, value_target, *value_reg, 0));
            }
        }

        instrs.push(Instruction::abc(
            OpCode::NewMap,
            dest,
            kv_regs.len() as u8,
            0,
        ));
        let tool_index = alias
            .and_then(|name| self.tool_indices.get(name).copied())
            .unwrap_or(0);
        instrs.push(Instruction::abx(OpCode::ToolCall, dest, tool_index));
        dest
    }
}

/// Collect pattern-bound variable names into `bound`, while also scanning any
/// expressions embedded in the pattern (guards, ranges, literals) for free idents.
fn collect_pattern_bound_idents(
    pattern: &Pattern,
    bound: &mut HashSet<String>,
    out: &mut Vec<String>,
) {
    match pattern {
        Pattern::Literal(e) => collect_free_idents_expr(e, bound, out),
        Pattern::Variant(_, inner, _) => {
            if let Some(pat) = inner {
                collect_pattern_bound_idents(pat, bound, out);
            }
        }
        Pattern::Wildcard(_) => {}
        Pattern::Ident(name, _) => {
            bound.insert(name.clone());
        }
        Pattern::Guard {
            inner, condition, ..
        } => {
            collect_pattern_bound_idents(inner, bound, out);
            collect_free_idents_expr(condition, bound, out);
        }
        Pattern::Or { patterns, .. } => {
            for p in patterns {
                collect_pattern_bound_idents(p, bound, out);
            }
        }
        Pattern::ListDestructure { elements, rest, .. } => {
            for e in elements {
                collect_pattern_bound_idents(e, bound, out);
            }
            if let Some(r) = rest {
                bound.insert(r.clone());
            }
        }
        Pattern::TupleDestructure { elements, .. } => {
            for e in elements {
                collect_pattern_bound_idents(e, bound, out);
            }
        }
        Pattern::RecordDestructure { fields, .. } => {
            for (field_name, pat) in fields {
                if let Some(p) = pat {
                    collect_pattern_bound_idents(p, bound, out);
                } else {
                    bound.insert(field_name.clone());
                }
            }
        }
        Pattern::TypeCheck { name, .. } => {
            bound.insert(name.clone());
        }
        Pattern::Range { start, end, .. } => {
            collect_free_idents_expr(start, bound, out);
            collect_free_idents_expr(end, bound, out);
        }
    }
}

/// Collect free identifiers referenced in an expression, excluding names in `bound`.
fn collect_free_idents_expr(expr: &Expr, bound: &HashSet<String>, out: &mut Vec<String>) {
    match expr {
        Expr::Ident(name, _) => {
            if !bound.contains(name) {
                out.push(name.clone());
            }
        }
        Expr::BinOp(lhs, _, rhs, _) => {
            collect_free_idents_expr(lhs, bound, out);
            collect_free_idents_expr(rhs, bound, out);
        }
        Expr::Pipe { left, right, .. } => {
            collect_free_idents_expr(left, bound, out);
            collect_free_idents_expr(right, bound, out);
        }
        Expr::UnaryOp(_, inner, _) => collect_free_idents_expr(inner, bound, out),
        Expr::Call(callee, args, _) | Expr::ToolCall(callee, args, _) => {
            collect_free_idents_expr(callee, bound, out);
            for arg in args {
                match arg {
                    CallArg::Positional(e) | CallArg::Named(_, e, _) | CallArg::Role(_, e, _) => {
                        collect_free_idents_expr(e, bound, out);
                    }
                }
            }
        }
        Expr::DotAccess(obj, _, _) => collect_free_idents_expr(obj, bound, out),
        Expr::IndexAccess(obj, idx, _) => {
            collect_free_idents_expr(obj, bound, out);
            collect_free_idents_expr(idx, bound, out);
        }
        Expr::ListLit(elems, _) | Expr::TupleLit(elems, _) | Expr::SetLit(elems, _) => {
            for e in elems {
                collect_free_idents_expr(e, bound, out);
            }
        }
        Expr::MapLit(pairs, _) => {
            for (k, v) in pairs {
                collect_free_idents_expr(k, bound, out);
                collect_free_idents_expr(v, bound, out);
            }
        }
        Expr::RecordLit(_, fields, _) => {
            for (_, v) in fields {
                collect_free_idents_expr(v, bound, out);
            }
        }
        Expr::StringInterp(segs, _) => {
            for seg in segs {
                match seg {
                    StringSegment::Interpolation(e) => {
                        collect_free_idents_expr(e, bound, out);
                    }
                    StringSegment::FormattedInterpolation(e, _) => {
                        collect_free_idents_expr(e, bound, out);
                    }
                    StringSegment::Literal(_) => {}
                }
            }
        }
        Expr::IfExpr {
            cond,
            then_val,
            else_val,
            ..
        } => {
            collect_free_idents_expr(cond, bound, out);
            collect_free_idents_expr(then_val, bound, out);
            collect_free_idents_expr(else_val, bound, out);
        }
        Expr::NullCoalesce(l, r, _) => {
            collect_free_idents_expr(l, bound, out);
            collect_free_idents_expr(r, bound, out);
        }
        Expr::NullSafeAccess(obj, _, _) => collect_free_idents_expr(obj, bound, out),
        Expr::NullSafeIndex(obj, idx, _) => {
            collect_free_idents_expr(obj, bound, out);
            collect_free_idents_expr(idx, bound, out);
        }
        Expr::NullAssert(inner, _)
        | Expr::SpreadExpr(inner, _)
        | Expr::TryExpr(inner, _)
        | Expr::AwaitExpr(inner, _)
        | Expr::ResumeExpr(inner, _) => {
            collect_free_idents_expr(inner, bound, out);
        }
        Expr::TryElse {
            expr: inner,
            error_binding,
            handler,
            ..
        } => {
            collect_free_idents_expr(inner, bound, out);
            let mut handler_bound = bound.clone();
            handler_bound.insert(error_binding.clone());
            collect_free_idents_expr(handler, &handler_bound, out);
        }
        Expr::ExpectSchema(inner, _, _) => collect_free_idents_expr(inner, bound, out),
        Expr::IsType { expr: inner, .. } | Expr::TypeCast { expr: inner, .. } => {
            collect_free_idents_expr(inner, bound, out);
        }
        Expr::RoleBlock(_, content, _) => collect_free_idents_expr(content, bound, out),
        Expr::RangeExpr { start, end, .. } => {
            if let Some(s) = start {
                collect_free_idents_expr(s, bound, out);
            }
            if let Some(e) = end {
                collect_free_idents_expr(e, bound, out);
            }
        }
        Expr::Comprehension {
            body,
            var,
            iter,
            extra_clauses,
            condition,
            ..
        } => {
            collect_free_idents_expr(iter, bound, out);
            let mut comp_bound = bound.clone();
            comp_bound.insert(var.clone());
            for clause in extra_clauses {
                collect_free_idents_expr(&clause.iter, &comp_bound, out);
                comp_bound.insert(clause.var.clone());
            }
            if let Some(c) = condition {
                collect_free_idents_expr(c, &comp_bound, out);
            }
            collect_free_idents_expr(body, &comp_bound, out);
        }
        Expr::Lambda { params, body, .. } => {
            // Nested lambdas still need outer captures forwarded through enclosing
            // lambdas, excluding the nested lambda's own parameters.
            let mut inner_bound = bound.clone();
            for p in params {
                inner_bound.insert(p.name.clone());
            }
            match body {
                LambdaBody::Expr(e) => collect_free_idents_expr(e, &inner_bound, out),
                LambdaBody::Block(stmts) => {
                    for s in stmts {
                        collect_free_idents_stmt(s, &mut inner_bound, out);
                    }
                }
            }
        }
        Expr::MatchExpr { subject, arms, .. } => {
            collect_free_idents_expr(subject, bound, out);
            for arm in arms {
                let mut arm_bound = bound.clone();
                collect_pattern_bound_idents(&arm.pattern, &mut arm_bound, out);
                for s in &arm.body {
                    collect_free_idents_stmt(s, &mut arm_bound, out);
                }
            }
        }
        Expr::BlockExpr(stmts, _) => {
            let mut block_bound = bound.clone();
            for s in stmts {
                collect_free_idents_stmt(s, &mut block_bound, out);
            }
        }
        Expr::WhenExpr {
            arms, else_body, ..
        } => {
            for arm in arms {
                collect_free_idents_expr(&arm.condition, bound, out);
                collect_free_idents_expr(&arm.body, bound, out);
            }
            if let Some(eb) = else_body {
                collect_free_idents_expr(eb, bound, out);
            }
        }
        Expr::ComptimeExpr(inner, _) => {
            collect_free_idents_expr(inner, bound, out);
        }
        Expr::Perform { args, .. } => {
            for arg in args {
                collect_free_idents_expr(arg, bound, out);
            }
        }
        Expr::HandleExpr { body, handlers, .. } => {
            let mut body_bound = bound.clone();
            for s in body {
                collect_free_idents_stmt(s, &mut body_bound, out);
            }
            for handler in handlers {
                let mut handler_bound = bound.clone();
                for p in &handler.params {
                    handler_bound.insert(p.name.clone());
                }
                for s in &handler.body {
                    collect_free_idents_stmt(s, &mut handler_bound, out);
                }
            }
        }
        _ => {
            // Leaf expressions (literals, etc.) contain no free identifiers.
        }
    }
}

fn collect_free_idents_stmt(stmt: &Stmt, bound: &mut HashSet<String>, out: &mut Vec<String>) {
    match stmt {
        Stmt::Let(ls) => {
            collect_free_idents_expr(&ls.value, bound, out);
            if let Some(ref pattern) = ls.pattern {
                collect_pattern_bound_idents(pattern, bound, out);
            } else {
                bound.insert(ls.name.clone());
            }
        }
        Stmt::Assign(a) => {
            collect_free_idents_expr(&a.value, bound, out);
            // Also collect free idents from Index/Field target base expressions
            match &a.target {
                AssignTarget::Index(base, idx) => {
                    collect_free_idents_expr(base, bound, out);
                    collect_free_idents_expr(idx, bound, out);
                }
                AssignTarget::Field(base, _) => {
                    collect_free_idents_expr(base, bound, out);
                }
                AssignTarget::Variable(_) => {}
            }
        }
        Stmt::Return(r) => collect_free_idents_expr(&r.value, bound, out),
        Stmt::Halt(h) => collect_free_idents_expr(&h.message, bound, out),
        Stmt::Expr(e) => collect_free_idents_expr(&e.expr, bound, out),
        Stmt::Emit(e) => collect_free_idents_expr(&e.value, bound, out),
        Stmt::If(ifs) => {
            collect_free_idents_expr(&ifs.condition, bound, out);
            let mut then_bound = bound.clone();
            for s in &ifs.then_body {
                collect_free_idents_stmt(s, &mut then_bound, out);
            }
            if let Some(ref eb) = ifs.else_body {
                let mut else_bound = bound.clone();
                for s in eb {
                    collect_free_idents_stmt(s, &mut else_bound, out);
                }
            }
        }
        Stmt::While(ws) => {
            collect_free_idents_expr(&ws.condition, bound, out);
            let mut body_bound = bound.clone();
            for s in &ws.body {
                collect_free_idents_stmt(s, &mut body_bound, out);
            }
        }
        Stmt::For(fs) => {
            collect_free_idents_expr(&fs.iter, bound, out);
            let mut body_bound = bound.clone();
            body_bound.insert(fs.var.clone());
            if let Some(ref pat) = fs.pattern {
                collect_pattern_bound_idents(pat, &mut body_bound, out);
            }
            if let Some(filter) = &fs.filter {
                collect_free_idents_expr(filter, &body_bound, out);
            }
            for s in &fs.body {
                collect_free_idents_stmt(s, &mut body_bound, out);
            }
        }
        Stmt::Loop(ls) => {
            let mut body_bound = bound.clone();
            for s in &ls.body {
                collect_free_idents_stmt(s, &mut body_bound, out);
            }
        }
        Stmt::Match(ms) => {
            collect_free_idents_expr(&ms.subject, bound, out);
            for arm in &ms.arms {
                let mut arm_bound = bound.clone();
                collect_pattern_bound_idents(&arm.pattern, &mut arm_bound, out);
                for s in &arm.body {
                    collect_free_idents_stmt(s, &mut arm_bound, out);
                }
            }
        }
        Stmt::CompoundAssign(ca) => {
            collect_free_idents_expr(&ca.value, bound, out);
            match &ca.target {
                AssignTarget::Index(base, idx) => {
                    collect_free_idents_expr(base, bound, out);
                    collect_free_idents_expr(idx, bound, out);
                }
                AssignTarget::Field(base, _) => {
                    collect_free_idents_expr(base, bound, out);
                }
                AssignTarget::Variable(_) => {}
            }
        }
        Stmt::Defer(ds) => {
            let mut defer_bound = bound.clone();
            for s in &ds.body {
                collect_free_idents_stmt(s, &mut defer_bound, out);
            }
        }
        Stmt::Yield(ys) => collect_free_idents_expr(&ys.value, bound, out),
        Stmt::Break(bs) => {
            if let Some(ref v) = bs.value {
                collect_free_idents_expr(v, bound, out);
            }
        }
        Stmt::Continue(_) => {}
        // Local definitions contain no free identifiers to capture.
        Stmt::LocalRecord(_) | Stmt::LocalEnum(_) | Stmt::LocalCell(_) => {}
    }
}

/// Convert a FormatSpec AST node back into the string representation
/// that the VM __format_spec builtin expects.
fn format_spec_to_string(spec: &FormatSpec) -> String {
    let mut s = String::new();
    if let Some(fill) = spec.fill {
        s.push(fill);
    }
    if let Some(ref align) = spec.align {
        match align {
            FormatAlign::Left => s.push('<'),
            FormatAlign::Right => s.push('>'),
            FormatAlign::Center => s.push('^'),
        }
    }
    if let Some(sign) = spec.sign {
        s.push(sign);
    }
    if spec.alternate {
        s.push('#');
    }
    if spec.zero_pad {
        s.push('0');
    }
    if let Some(w) = spec.width {
        s.push_str(&format!("{}", w));
    }
    if let Some(p) = spec.precision {
        s.push('.');
        s.push_str(&format!("{}", p));
    }
    if let Some(ref ft) = spec.fmt_type {
        match ft {
            FormatType::Decimal => s.push('d'),
            FormatType::Hex => s.push('x'),
            FormatType::HexUpper => s.push('X'),
            FormatType::Octal => s.push('o'),
            FormatType::Binary => s.push('b'),
            FormatType::Fixed => s.push('f'),
            FormatType::Scientific => s.push('e'),
            FormatType::ScientificUpper => s.push('E'),
            FormatType::Str => s.push('s'),
        }
    }
    s
}

fn format_type_expr(ty: &TypeExpr) -> String {
    match ty {
        TypeExpr::Named(n, _) => n.clone(),
        TypeExpr::List(inner, _) => format!("list[{}]", format_type_expr(inner)),
        TypeExpr::Map(k, v, _) => format!("map[{}, {}]", format_type_expr(k), format_type_expr(v)),
        TypeExpr::Result(ok, err, _) => format!(
            "result[{}, {}]",
            format_type_expr(ok),
            format_type_expr(err)
        ),
        TypeExpr::Union(types, _) => types
            .iter()
            .map(format_type_expr)
            .collect::<Vec<_>>()
            .join(" | "),
        TypeExpr::Null(_) => "Null".to_string(),
        TypeExpr::Tuple(types, _) => {
            let inner: Vec<_> = types.iter().map(format_type_expr).collect();
            format!("({})", inner.join(", "))
        }
        TypeExpr::Set(inner, _) => format!("set[{}]", format_type_expr(inner)),
        TypeExpr::Fn(params, ret, _, _) => {
            let ps: Vec<_> = params.iter().map(format_type_expr).collect();
            format!("fn({}) -> {}", ps.join(", "), format_type_expr(ret))
        }
        TypeExpr::Generic(name, args, _) => {
            let as_: Vec<_> = args.iter().map(format_type_expr).collect();
            format!("{}[{}]", name, as_.join(", "))
        }
    }
}

fn patch_lambda_closure_indices(cell: &mut LirCell, lambda_base: u16) {
    for instr in &mut cell.instructions {
        if instr.op == OpCode::Closure {
            let patched = instr.bx().saturating_add(lambda_base);
            *instr = Instruction::abx(OpCode::Closure, instr.a, patched);
        }
    }
}

fn encode_machine_expr(expr: &Expr) -> Option<serde_json::Value> {
    match expr {
        Expr::IntLit(n, _) => Some(serde_json::json!({"kind": "int", "value": n})),
        Expr::FloatLit(f, _) => Some(serde_json::json!({"kind": "float", "value": f})),
        Expr::StringLit(s, _) => Some(serde_json::json!({"kind": "string", "value": s})),
        Expr::BoolLit(b, _) => Some(serde_json::json!({"kind": "bool", "value": b})),
        Expr::NullLit(_) => Some(serde_json::json!({"kind": "null"})),
        Expr::Ident(name, _) => Some(serde_json::json!({"kind": "ident", "value": name})),
        Expr::UnaryOp(op, inner, _) => {
            let inner = encode_machine_expr(inner)?;
            let op = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "not",
                UnaryOp::BitNot => "~",
            };
            Some(serde_json::json!({"kind": "unary", "op": op, "expr": inner}))
        }
        Expr::BinOp(lhs, op, rhs, _) => {
            let left = encode_machine_expr(lhs)?;
            let right = encode_machine_expr(rhs)?;
            let op = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::FloorDiv => "//",
                BinOp::Mod => "%",
                BinOp::Eq => "==",
                BinOp::NotEq => "!=",
                BinOp::Lt => "<",
                BinOp::LtEq => "<=",
                BinOp::Gt => ">",
                BinOp::GtEq => ">=",
                BinOp::And => "and",
                BinOp::Or => "or",
                BinOp::Pow => "**",
                BinOp::In => "in",
                BinOp::Concat => "++",
                BinOp::BitAnd => "&",
                BinOp::BitOr => "|",
                BinOp::BitXor => "^",
                BinOp::Shl => "<<",
                BinOp::Shr => ">>",
                BinOp::PipeForward => "|>",
                BinOp::Compose => "~>",
                BinOp::Spaceship => "<=>",
            };
            Some(serde_json::json!({
                "kind": "bin",
                "op": op,
                "lhs": left,
                "rhs": right
            }))
        }
        _ => None,
    }
}

fn pipeline_stage_callee_expr(stage: &str, span: Span) -> Expr {
    let mut parts = stage.split('.');
    let first = parts
        .next()
        .map(|s| s.to_string())
        .unwrap_or_else(|| stage.to_string());
    let mut expr = Expr::Ident(first, span);
    for part in parts {
        expr = Expr::DotAccess(Box::new(expr), part.to_string(), span);
    }
    expr
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::lexer::Lexer;
    use crate::compiler::parser::Parser;
    use crate::compiler::resolve;

    fn lower_src(src: &str) -> LirModule {
        let mut lexer = Lexer::new(src, 1, 0);
        let tokens = lexer.tokenize().unwrap();
        let mut parser = Parser::new(tokens);
        let prog = parser.parse_program(vec![]).unwrap();
        let symbols = resolve::resolve(&prog).unwrap();
        lower(&prog, &symbols, src)
    }

    #[test]
    fn test_lower_simple_cell() {
        let module = lower_src("cell main() -> Int\n  return 42\nend");
        assert_eq!(module.cells.len(), 1);
        assert_eq!(module.cells[0].name, "main");
        assert!(!module.cells[0].instructions.is_empty());
    }

    #[test]
    fn test_lower_arithmetic() {
        let module = lower_src("cell add(a: Int, b: Int) -> Int\n  return a + b\nend");
        assert_eq!(module.cells[0].params.len(), 2);
        // Should have: ADD, RETURN instructions
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        assert!(ops.contains(&OpCode::Add));
        assert!(ops.contains(&OpCode::Return));
    }

    #[test]
    fn test_noteq_emits_eq_then_not() {
        let module = lower_src("cell neq(a: Int, b: Int) -> Bool\n  return a != b\nend");
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        // Should have Eq followed by Not
        let eq_idx = ops
            .iter()
            .position(|o| *o == OpCode::Eq)
            .expect("expected Eq opcode");
        assert_eq!(
            ops[eq_idx + 1],
            OpCode::Not,
            "Not should follow Eq for NotEq"
        );
        assert!(ops.contains(&OpCode::Return));
    }

    #[test]
    fn test_if_else_emits_jmp_test() {
        let src =
            "cell check(x: Bool) -> Int\n  if x\n    return 1\n  else\n    return 0\n  end\nend";
        let module = lower_src(src);
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        // Should have: Eq, Test, Jmp sequence for condition check
        assert!(ops.contains(&OpCode::Eq), "if should emit Eq");
        assert!(ops.contains(&OpCode::Test), "if should emit Test");
        assert!(ops.contains(&OpCode::Jmp), "if should emit Jmp");
        // Should have two Returns (one for each branch)
        let ret_count = ops.iter().filter(|o| **o == OpCode::Return).count();
        assert!(
            ret_count >= 2,
            "if/else should have returns in both branches"
        );
    }

    #[test]
    fn test_while_loop_emits_signed_backward_jump() {
        let src = "cell loop_test(n: Int) -> Int\n  let x = 0\n  while x < n\n    x = x + 1\n  end\n  return x\nend";
        let module = lower_src(src);
        let instrs = &module.cells[0].instructions;
        // Find all Jmp instructions
        let jmps: Vec<(usize, i32)> = instrs
            .iter()
            .enumerate()
            .filter(|(_, i)| i.op == OpCode::Jmp)
            .map(|(idx, i)| (idx, i.sax_val()))
            .collect();
        // At least one backward jump (negative offset)
        assert!(
            jmps.iter().any(|(_, offset)| *offset < 0),
            "while loop should have a backward jump, got: {:?}",
            jmps
        );
    }

    #[test]
    fn test_match_literal_emits_eq_test_jmp() {
        let src = "cell check(x: Int) -> String\n  match x\n    1 -> return \"one\"\n    2 -> return \"two\"\n    _ -> return \"other\"\n  end\nend";
        let module = lower_src(src);
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        // Match literal should emit Eq for comparison
        assert!(ops.contains(&OpCode::Eq), "match literal should emit Eq");
        // Should have Test+Jmp for conditional branching
        assert!(
            ops.contains(&OpCode::Test),
            "match literal should emit Test"
        );
        assert!(ops.contains(&OpCode::Jmp), "match literal should emit Jmp");
    }

    #[test]
    fn test_string_interpolation_emits_concat_chain() {
        let src = "cell greet(name: String) -> String\n  return \"hello #{name}!\"\nend";
        let module = lower_src(src);
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        // String interpolation should produce Concat instructions
        let concat_count = ops.iter().filter(|o| **o == OpCode::Concat).count();
        assert!(
            concat_count >= 1,
            "string interpolation should emit at least one Concat, got {}",
            concat_count
        );
    }

    #[test]
    fn test_record_construction_emits_newrecord_setindex() {
        let src = "record Point\n  x: Int\n  y: Int\nend\n\ncell make() -> Point\n  return Point(x: 1, y: 2)\nend";
        let module = lower_src(src);
        let make_cell = module.cells.iter().find(|c| c.name == "make").unwrap();
        let ops: Vec<_> = make_cell.instructions.iter().map(|i| i.op).collect();
        assert!(
            ops.contains(&OpCode::NewRecord),
            "record construction should emit NewRecord"
        );
        // SetIndex is used for setting fields (via emit_set_field)
        let setindex_count = ops.iter().filter(|o| **o == OpCode::SetIndex).count();
        assert!(
            setindex_count >= 2,
            "record with 2 fields should emit at least 2 SetIndex, got {}",
            setindex_count
        );
    }

    #[test]
    fn test_set_comprehension_emits_newset() {
        let src =
            "cell make_set() -> set[Int]\n  let xs = [1, 2, 3]\n  return {x for x in xs}\nend";
        let module = lower_src(src);
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        // Set comprehension now builds as list then converts using ToSet intrinsic
        assert!(
            ops.contains(&OpCode::Append),
            "set comprehension should emit Append"
        );
        let intrinsics: Vec<u8> = module.cells[0]
            .instructions
            .iter()
            .filter(|i| i.op == OpCode::Intrinsic)
            .map(|i| i.b)
            .collect();
        assert!(
            intrinsics.contains(&(IntrinsicId::ToSet as u8)),
            "set comprehension should use ToSet intrinsic"
        );
    }

    #[test]
    fn test_lambda_with_capture_emits_getupval() {
        let src = "cell make_adder(x: Int) -> fn(Int) -> Int\n  return fn(y: Int) => x + y\nend";
        let module = lower_src(src);
        // The lambda should be emitted as a separate cell
        let lambda_cell = module
            .cells
            .iter()
            .find(|c| c.name.starts_with("<lambda/"))
            .unwrap();
        let ops: Vec<_> = lambda_cell.instructions.iter().map(|i| i.op).collect();
        assert!(
            ops.contains(&OpCode::GetUpval),
            "lambda capturing outer variable should emit GetUpval"
        );
        // The outer cell should have Closure and SetUpval
        let outer_cell = module
            .cells
            .iter()
            .find(|c| c.name == "make_adder")
            .unwrap();
        let outer_ops: Vec<_> = outer_cell.instructions.iter().map(|i| i.op).collect();
        assert!(
            outer_ops.contains(&OpCode::Closure),
            "should emit Closure for lambda"
        );
        assert!(
            outer_ops.contains(&OpCode::SetUpval),
            "should emit SetUpval for captured variable"
        );
    }

    #[test]
    fn test_for_loop_emits_iteration() {
        let src = "cell sum_list(xs: list[Int]) -> Int\n  let total = 0\n  for x in xs\n    total = total + x\n  end\n  return total\nend";
        let module = lower_src(src);
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        assert!(
            ops.contains(&OpCode::Lt),
            "for loop should emit Lt for bound check"
        );
        assert!(
            ops.contains(&OpCode::GetIndex),
            "for loop should emit GetIndex for element access"
        );
        assert!(ops.contains(&OpCode::Add), "for loop body should emit Add");
        // Should have backward jump
        let instrs = &module.cells[0].instructions;
        let has_backward_jmp = instrs
            .iter()
            .any(|i| i.op == OpCode::Jmp && i.sax_val() < 0);
        assert!(has_backward_jmp, "for loop should have backward jump");
    }

    #[test]
    fn test_intrinsic_sort_maps_correctly() {
        let src = "cell test_sort(xs: list[Int]) -> list[Int]\n  return sort(xs)\nend";
        let module = lower_src(src);
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        assert!(
            ops.contains(&OpCode::Intrinsic),
            "sort should emit Intrinsic opcode"
        );
        // Check the intrinsic ID
        let intr = module.cells[0]
            .instructions
            .iter()
            .find(|i| i.op == OpCode::Intrinsic)
            .unwrap();
        assert_eq!(
            intr.b,
            IntrinsicId::Sort as u8,
            "sort should use Sort intrinsic ID"
        );
    }

    #[test]
    fn test_intrinsic_filter_maps_correctly() {
        let src = "cell test_filter(xs: list[Int], f: fn(Int) -> Bool) -> list[Int]\n  return filter(xs, f)\nend";
        let module = lower_src(src);
        let intr = module.cells[0]
            .instructions
            .iter()
            .find(|i| i.op == OpCode::Intrinsic)
            .unwrap();
        assert_eq!(
            intr.b,
            IntrinsicId::Filter as u8,
            "filter should use Filter intrinsic ID"
        );
    }

    #[test]
    fn test_break_continue_in_while() {
        let src = "cell test() -> Int\n  let i = 0\n  while true\n    i = i + 1\n    if i > 10\n      break\n    end\n  end\n  return i\nend";
        let module = lower_src(src);
        let instrs = &module.cells[0].instructions;
        // Should have both forward jumps (break) and backward jumps (while loop back)
        let jmps: Vec<i32> = instrs
            .iter()
            .filter(|i| i.op == OpCode::Jmp)
            .map(|i| i.sax_val())
            .collect();
        assert!(
            jmps.iter().any(|o| *o < 0),
            "while should have backward jump"
        );
        assert!(
            jmps.iter().any(|o| *o > 0),
            "break should have forward jump"
        );
    }

    #[test]
    fn test_list_literal() {
        let module = lower_src("cell make() -> list[Int]\n  return [1, 2, 3]\nend");
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        assert!(
            ops.contains(&OpCode::NewList),
            "list literal should emit NewList"
        );
    }

    #[test]
    fn test_intrinsic_matches_maps_correctly() {
        let src =
            "cell test_matches(s: String, pat: String) -> Bool\n  return matches(s, pat)\nend";
        let module = lower_src(src);
        let intr = module.cells[0]
            .instructions
            .iter()
            .find(|i| i.op == OpCode::Intrinsic)
            .unwrap();
        assert_eq!(
            intr.b,
            IntrinsicId::Matches as u8,
            "matches should use Matches intrinsic ID"
        );
    }

    #[test]
    fn test_intrinsic_trace_ref_maps_correctly() {
        let src = "cell test_trace() -> String\n  return trace_ref()\nend";
        let module = lower_src(src);
        let intr = module.cells[0]
            .instructions
            .iter()
            .find(|i| i.op == OpCode::Intrinsic)
            .unwrap();
        assert_eq!(
            intr.b,
            IntrinsicId::TraceRef as u8,
            "trace_ref should use TraceRef intrinsic ID"
        );
    }

    #[test]
    fn test_noteq_result_register_distinct_from_operands() {
        // Verify that NotEq emits Eq into a fresh dest, then Not into the same dest,
        // and neither clobbers the operand registers.
        let module = lower_src("cell neq2(a: Int, b: Int) -> Bool\n  return a != b\nend");
        let instrs = &module.cells[0].instructions;
        let eq_instr = instrs.iter().find(|i| i.op == OpCode::Eq).unwrap();
        let not_instr = instrs.iter().find(|i| i.op == OpCode::Not).unwrap();
        // Eq writes to dest (a field), Not reads from and writes to the same register
        assert_eq!(
            eq_instr.a, not_instr.b,
            "Not should read from Eq's dest register"
        );
        assert_eq!(
            eq_instr.a, not_instr.a,
            "Not should write to the same register as Eq's dest"
        );
        // dest should not be the same as operand registers
        assert_ne!(
            eq_instr.a, eq_instr.b,
            "Eq dest should not clobber lhs operand"
        );
        assert_ne!(
            eq_instr.a, eq_instr.c,
            "Eq dest should not clobber rhs operand"
        );
    }

    #[test]
    fn test_noteq_in_if_condition_emits_inversion_before_test() {
        let src = "cell pick(a: Int, b: Int) -> Int\n  if a != b\n    return 1\n  else\n    return 0\n  end\nend";
        let module = lower_src(src);
        let instrs = &module.cells[0].instructions;

        let found_noteq_inversion_pair = instrs.windows(2).any(|window| {
            let eq = &window[0];
            let not = &window[1];
            eq.op == OpCode::Eq
                && not.op == OpCode::Not
                && eq.a == not.a
                && eq.a == not.b
                && eq.a != eq.b
                && eq.a != eq.c
        });
        assert!(
            found_noteq_inversion_pair,
            "expected NotEq condition to lower as Eq(dest, lhs, rhs) then Not(dest, dest)"
        );

        assert!(
            instrs.iter().any(|i| i.op == OpCode::Test),
            "if condition should emit Test"
        );
    }

    #[test]
    fn test_closure_capture_count_matches_setupval() {
        // Verify that the number of SetUpval instructions matches the number of captures
        let src = "cell make_adder(x: Int) -> fn(Int) -> Int\n  return fn(y: Int) => x + y\nend";
        let module = lower_src(src);
        let outer_cell = module
            .cells
            .iter()
            .find(|c| c.name == "make_adder")
            .unwrap();
        let setupval_count = outer_cell
            .instructions
            .iter()
            .filter(|i| i.op == OpCode::SetUpval)
            .count();
        let lambda_cell = module
            .cells
            .iter()
            .find(|c| c.name.starts_with("<lambda/"))
            .unwrap();
        let getupval_count = lambda_cell
            .instructions
            .iter()
            .filter(|i| i.op == OpCode::GetUpval)
            .count();
        assert_eq!(
            setupval_count, getupval_count,
            "SetUpval count ({}) should match GetUpval count ({})",
            setupval_count, getupval_count
        );
        assert_eq!(setupval_count, 1, "should have exactly 1 capture (x)");
    }

    #[test]
    fn test_closure_multiple_captures() {
        let src = "cell make_fn(a: Int, b: String) -> fn() -> String\n  return fn() => \"#{a} #{b}\"\nend";
        let module = lower_src(src);
        let outer_cell = module.cells.iter().find(|c| c.name == "make_fn").unwrap();
        let setupval_count = outer_cell
            .instructions
            .iter()
            .filter(|i| i.op == OpCode::SetUpval)
            .count();
        let lambda_cell = module
            .cells
            .iter()
            .find(|c| c.name.starts_with("<lambda/"))
            .unwrap();
        let getupval_count = lambda_cell
            .instructions
            .iter()
            .filter(|i| i.op == OpCode::GetUpval)
            .count();
        assert_eq!(setupval_count, 2, "should capture both a and b");
        assert_eq!(getupval_count, 2, "lambda should load both captures");
    }

    #[test]
    fn test_closure_no_capture_of_own_params() {
        // Lambda params should not be captured as upvalues
        let src = "cell identity() -> fn(Int) -> Int\n  return fn(x: Int) => x\nend";
        let module = lower_src(src);
        let outer_cell = module.cells.iter().find(|c| c.name == "identity").unwrap();
        let setupval_count = outer_cell
            .instructions
            .iter()
            .filter(|i| i.op == OpCode::SetUpval)
            .count();
        assert_eq!(
            setupval_count, 0,
            "lambda using only its own params should have no captures"
        );
    }

    #[test]
    fn test_spread_expr_emits_iteration_loop() {
        let src = "cell test_spread(xs: list[Int]) -> list[Int]\n  return [...xs]\nend";
        let module = lower_src(src);
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        assert!(
            ops.contains(&OpCode::NewList),
            "spread in list should create initial list"
        );
        assert!(
            ops.contains(&OpCode::Append),
            "spread should emit Append for each element"
        );
        assert!(
            ops.contains(&OpCode::GetIndex),
            "spread loop should emit GetIndex"
        );
        // Should have a backward jump for the loop
        let instrs = &module.cells[0].instructions;
        let has_backward_jmp = instrs
            .iter()
            .any(|i| i.op == OpCode::Jmp && i.sax_val() < 0);
        assert!(
            has_backward_jmp,
            "spread should have iteration loop with backward jump"
        );
    }

    #[test]
    fn test_gt_swaps_operands() {
        // a > b should lower as Lt(dest, b, a) — swapped operands
        let module = lower_src("cell gt(a: Int, b: Int) -> Bool\n  return a > b\nend");
        let instrs = &module.cells[0].instructions;
        let lt_instr = instrs.iter().find(|i| i.op == OpCode::Lt).unwrap();
        // params: a=r0, b=r1; Lt should be Lt(dest, r1, r0) i.e. b < a
        assert_eq!(
            lt_instr.b, 1,
            "Gt should swap: Lt first operand should be b (r1)"
        );
        assert_eq!(
            lt_instr.c, 0,
            "Gt should swap: Lt second operand should be a (r0)"
        );
    }

    #[test]
    fn test_gte_swaps_operands() {
        // a >= b should lower as Le(dest, b, a) — swapped operands
        let module = lower_src("cell gte(a: Int, b: Int) -> Bool\n  return a >= b\nend");
        let instrs = &module.cells[0].instructions;
        let le_instr = instrs.iter().find(|i| i.op == OpCode::Le).unwrap();
        assert_eq!(
            le_instr.b, 1,
            "GtEq should swap: Le first operand should be b (r1)"
        );
        assert_eq!(
            le_instr.c, 0,
            "GtEq should swap: Le second operand should be a (r0)"
        );
    }

    #[test]
    fn test_set_comprehension_uses_toset_intrinsic() {
        let src =
            "cell make_set() -> set[Int]\n  let xs = [1, 2, 3]\n  return {x for x in xs}\nend";
        let module = lower_src(src);
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        // Set comprehension should build as list then convert using ToSet intrinsic
        assert!(
            ops.contains(&OpCode::Append),
            "set comprehension should use Append during iteration"
        );
        let intrinsics: Vec<u8> = module.cells[0]
            .instructions
            .iter()
            .filter(|i| i.op == OpCode::Intrinsic)
            .map(|i| i.b)
            .collect();
        assert!(
            intrinsics.contains(&(IntrinsicId::ToSet as u8)),
            "set comprehension should use ToSet intrinsic to convert list to set"
        );
    }

    #[test]
    fn test_list_with_spread_uses_append() {
        let src = "cell merge() -> list[Int]\n  let a = [1, 2]\n  let b = [3, 4]\n  return [0, ...a, ...b, 5]\nend";
        let module = lower_src(src);
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        // List with spread should use Append-based construction
        assert!(
            ops.contains(&OpCode::Append),
            "list with spread should use Append"
        );
        // Should iterate over spread values
        assert!(
            ops.contains(&OpCode::GetIndex),
            "should iterate over spread values"
        );
        assert!(
            ops.contains(&OpCode::Lt),
            "should check bounds during spread iteration"
        );
    }

    // ---- comptime constant evaluation tests ----

    #[test]
    fn test_comptime_int_arithmetic() {
        let src = "cell main() -> Int\n  return comptime 2 + 3 end\nend";
        let module = lower_src(src);
        let cell = &module.cells[0];
        assert!(
            cell.constants.iter().any(|c| matches!(c, Constant::Int(5))),
            "comptime 2 + 3 should fold to constant Int(5), got constants: {:?}",
            cell.constants
        );
        assert!(
            !cell.instructions.iter().any(|i| i.op == OpCode::Add),
            "comptime should eliminate runtime Add instruction"
        );
    }

    #[test]
    fn test_comptime_nested_arithmetic() {
        let src = "cell main() -> Int\n  return comptime (2 + 3) * 4 end\nend";
        let module = lower_src(src);
        let cell = &module.cells[0];
        assert!(
            cell.constants
                .iter()
                .any(|c| matches!(c, Constant::Int(20))),
            "comptime (2 + 3) * 4 should fold to constant Int(20), got constants: {:?}",
            cell.constants
        );
    }

    #[test]
    fn test_comptime_string_concat() {
        let src = r#"cell main() -> String
  return comptime "hello" + " world" end
end"#;
        let module = lower_src(src);
        let cell = &module.cells[0];
        assert!(
            cell.constants
                .iter()
                .any(|c| matches!(c, Constant::String(s) if s == "hello world")),
            "comptime string concat should fold to 'hello world', got constants: {:?}",
            cell.constants
        );
        assert!(
            !cell.instructions.iter().any(|i| i.op == OpCode::Concat),
            "comptime should eliminate runtime Concat instruction"
        );
    }

    #[test]
    fn test_comptime_bool_literal() {
        let src = "cell main() -> Bool\n  return comptime true end\nend";
        let module = lower_src(src);
        let cell = &module.cells[0];
        assert!(
            cell.instructions
                .iter()
                .any(|i| i.op == OpCode::LoadBool && i.b == 1),
            "comptime true should emit LoadBool with b=1"
        );
    }

    #[test]
    #[allow(clippy::approx_constant)] // test asserts literal 3.14 from source, not π
    fn test_comptime_float_literal() {
        let src = "cell main() -> Float\n  return comptime 3.14 end\nend";
        let module = lower_src(src);
        let cell = &module.cells[0];
        assert!(
            cell.constants
                .iter()
                .any(|c| matches!(c, Constant::Float(f) if (*f - 3.14).abs() < 1e-10)),
            "comptime 3.14 should produce Float constant, got: {:?}",
            cell.constants
        );
    }

    #[test]
    fn test_comptime_negation() {
        let src = "cell main() -> Int\n  return comptime -42 end\nend";
        let module = lower_src(src);
        let cell = &module.cells[0];
        assert!(
            cell.constants
                .iter()
                .any(|c| matches!(c, Constant::Int(-42))),
            "comptime -42 should fold to constant Int(-42), got: {:?}",
            cell.constants
        );
    }

    #[test]
    fn test_comptime_variable_fallback() {
        let src = "cell main(x: Int) -> Int\n  return comptime x end\nend";
        let module = lower_src(src);
        let cell = &module.cells[0];
        assert!(
            !cell.constants.is_empty() || !cell.instructions.is_empty(),
            "comptime with variable should fall back to runtime lowering"
        );
    }

    #[test]
    fn test_try_const_eval_unit() {
        use crate::compiler::tokens::Span;

        let s = Span {
            start: 0,
            end: 0,
            line: 0,
            col: 0,
        };

        assert!(matches!(
            try_const_eval(&Expr::IntLit(42, s)),
            Some(ConstValue::Int(42))
        ));
        assert!(matches!(
            try_const_eval(&Expr::BoolLit(false, s)),
            Some(ConstValue::Bool(false))
        ));
        assert!(matches!(
            try_const_eval(&Expr::NullLit(s)),
            Some(ConstValue::Null)
        ));

        let mul_expr = Expr::BinOp(
            Box::new(Expr::IntLit(10, s)),
            BinOp::Mul,
            Box::new(Expr::IntLit(5, s)),
            s,
        );
        assert!(matches!(
            try_const_eval(&mul_expr),
            Some(ConstValue::Int(50))
        ));

        let str_expr = Expr::BinOp(
            Box::new(Expr::StringLit("a".into(), s)),
            BinOp::Add,
            Box::new(Expr::StringLit("b".into(), s)),
            s,
        );
        match try_const_eval(&str_expr) {
            Some(ConstValue::String(ref v)) => assert_eq!(v, "ab"),
            other => panic!("expected String(\"ab\"), got {:?}", other),
        }

        assert!(
            try_const_eval(&Expr::Ident("x".into(), s)).is_none(),
            "variable references should not const-eval"
        );
    }

    #[test]
    fn test_builtin_math_constants_lower_to_loadk() {
        let src = "cell main() -> Float\n  return PI\nend";
        let module = lower_src(src);
        let ops: Vec<_> = module.cells[0].instructions.iter().map(|i| i.op).collect();
        assert!(
            ops.contains(&OpCode::LoadK),
            "PI should emit LoadK, got ops: {:?}",
            ops
        );
        // The constant pool should contain PI's float value
        assert!(
            module.cells[0].constants.iter().any(
                |c| matches!(c, Constant::Float(f) if (*f - std::f64::consts::PI).abs() < 1e-15)
            ),
            "constant pool should contain PI value"
        );
    }

    #[test]
    fn test_all_math_constants_produce_correct_values() {
        let float_cases = [
            ("PI", Constant::Float(std::f64::consts::PI)),
            ("E", Constant::Float(std::f64::consts::E)),
            ("TAU", Constant::Float(std::f64::consts::TAU)),
        ];
        for (name, expected) in &float_cases {
            let src = format!("cell main() -> Float\n  return {}\nend", name);
            let module = lower_src(&src);
            let found = module.cells[0]
                .constants
                .iter()
                .any(|c| match (c, expected) {
                    (Constant::Float(a), Constant::Float(b)) => a.to_bits() == b.to_bits(),
                    _ => false,
                });
            assert!(
                found,
                "constant pool should contain {} value, got: {:?}",
                name, module.cells[0].constants
            );
        }
        let int_cases = [
            ("MAX_INT", Constant::Int(i64::MAX)),
            ("MIN_INT", Constant::Int(i64::MIN)),
        ];
        for (name, expected) in &int_cases {
            let src = format!("cell main() -> Int\n  return {}\nend", name);
            let module = lower_src(&src);
            let found = module.cells[0]
                .constants
                .iter()
                .any(|c| match (c, expected) {
                    (Constant::Int(a), Constant::Int(b)) => a == b,
                    _ => false,
                });
            assert!(
                found,
                "constant pool should contain {} value, got: {:?}",
                name, module.cells[0].constants
            );
        }
    }

    #[test]
    fn test_infinity_and_nan_constants() {
        let src = "cell main() -> Float\n  let a = INFINITY\n  let b = NAN\n  return a\nend";
        let module = lower_src(src);
        let has_inf = module.cells[0]
            .constants
            .iter()
            .any(|c| matches!(c, Constant::Float(f) if f.is_infinite() && f.is_sign_positive()));
        let has_nan = module.cells[0]
            .constants
            .iter()
            .any(|c| matches!(c, Constant::Float(f) if f.is_nan()));
        assert!(has_inf, "constant pool should contain INFINITY");
        assert!(has_nan, "constant pool should contain NAN");
    }

    #[test]
    fn test_bytes_literal_lowers_to_constant_bytes() {
        let src = "cell main() -> Bytes\n  return b\"4869\"\nend";
        let module = lower_src(src);
        let cell = &module.cells[0];
        assert!(
            cell.constants
                .iter()
                .any(|c| matches!(c, Constant::Bytes(b) if b == &[0x48, 0x69])),
            "BytesLit should emit Constant::Bytes([0x48, 0x69]), got: {:?}",
            cell.constants
        );
        assert!(
            !cell
                .constants
                .iter()
                .any(|c| matches!(c, Constant::String(s) if s == "4869")),
            "BytesLit must not lower to hex Constant::String"
        );
    }

    #[test]
    fn test_comptime_bytes_literal_folds_to_constant_bytes() {
        let src = "cell main() -> Bytes\n  return comptime b\"DEADBEEF\" end\nend";
        let module = lower_src(src);
        let cell = &module.cells[0];
        assert!(
            cell.constants
                .iter()
                .any(|c| matches!(c, Constant::Bytes(b) if b == &[0xDE, 0xAD, 0xBE, 0xEF])),
            "comptime BytesLit should fold to Constant::Bytes, got: {:?}",
            cell.constants
        );
    }

    #[test]
    fn test_type_check_pattern_lowers_complex_and_alias_types() {
        let src = r#"type Num = Int | Float

cell classify(v: Any) -> Int
  match v
    xs: list[Int] -> return 1
    f: fn(Int) -> Int -> return 2
    n: Num -> return 3
    u: Null -> return 4
    a: Any -> return 5
  end
end"#;
        let module = lower_src(src);
        let cell = &module.cells[0];
        let str_consts: Vec<&str> = cell
            .constants
            .iter()
            .filter_map(|c| match c {
                Constant::String(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            str_consts.contains(&"List"),
            "missing List check: {:?}",
            str_consts
        );
        assert!(
            str_consts.contains(&"Closure"),
            "missing Closure check: {:?}",
            str_consts
        );
        assert!(
            str_consts.contains(&"Int"),
            "missing Int check from Num alias: {:?}",
            str_consts
        );
        assert!(
            str_consts.contains(&"Float"),
            "missing Float check from Num alias: {:?}",
            str_consts
        );
        assert!(
            str_consts.contains(&"Null"),
            "missing Null check: {:?}",
            str_consts
        );
        assert!(
            !str_consts.contains(&"Any"),
            "Any check should be elided, got: {:?}",
            str_consts
        );
    }
}
