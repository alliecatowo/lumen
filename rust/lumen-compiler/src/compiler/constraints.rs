//! Constraint validation for `where` clauses on record fields.

use crate::compiler::ast::*;

use thiserror::Error;

/// Error reported when a record field `where` constraint is malformed.
#[derive(Debug, Error)]
pub enum ConstraintError {
    #[error("invalid constraint on field '{field}' at line {line}: {message}")]
    Invalid {
        field: String,
        line: usize,
        message: String,
    },
}

/// Validate that all `where` constraints are well-formed.
/// Constraints can use: length(), count(), matches(), contains(), starts_with(),
/// ends_with(), comparisons, arithmetic/bitwise ops, and/or/not.
pub fn validate_constraints(program: &Program) -> Result<(), Vec<ConstraintError>> {
    let mut errors = Vec::new();

    for item in &program.items {
        match item {
            Item::Record(r) => validate_record_constraints(r, &mut errors),
            Item::Enum(e) => {
                for m in &e.methods {
                    validate_stmts_for_local_records(&m.body, &mut errors);
                }
            }
            Item::Cell(c) => validate_stmts_for_local_records(&c.body, &mut errors),
            Item::Agent(a) => {
                for c in &a.cells {
                    validate_stmts_for_local_records(&c.body, &mut errors);
                }
            }
            Item::Process(p) => {
                for c in &p.cells {
                    validate_stmts_for_local_records(&c.body, &mut errors);
                }
            }
            Item::Effect(e) => {
                for op in &e.operations {
                    validate_stmts_for_local_records(&op.body, &mut errors);
                }
            }
            Item::Handler(h) => {
                for handle in &h.handles {
                    validate_stmts_for_local_records(&handle.body, &mut errors);
                }
            }
            Item::Trait(t) => {
                for m in &t.methods {
                    validate_stmts_for_local_records(&m.body, &mut errors);
                }
            }
            Item::Impl(i) => {
                for c in &i.cells {
                    validate_stmts_for_local_records(&c.body, &mut errors);
                }
            }
            Item::ConstDecl(c) => validate_expr_for_local_records(&c.value, &mut errors),
            Item::EffectBind(_)
            | Item::Addon(_)
            | Item::UseTool(_)
            | Item::Grant(_)
            | Item::TypeAlias(_)
            | Item::Import(_)
            | Item::MacroDecl(_) => {}
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn validate_record_constraints(record: &RecordDef, errors: &mut Vec<ConstraintError>) {
    for field in &record.fields {
        if let Some(ref constraint) = field.constraint {
            validate_constraint_expr(constraint, &field.name, errors);
        }
        if let Some(ref default_value) = field.default_value {
            validate_expr_for_local_records(default_value, errors);
        }
    }
}

fn validate_stmts_for_local_records(stmts: &[Stmt], errors: &mut Vec<ConstraintError>) {
    for stmt in stmts {
        match stmt {
            Stmt::LocalRecord(rec) => validate_record_constraints(rec, errors),
            Stmt::LocalEnum(e) => {
                for m in &e.methods {
                    validate_stmts_for_local_records(&m.body, errors);
                }
            }
            Stmt::LocalCell(c) => validate_stmts_for_local_records(&c.body, errors),
            Stmt::Let(s) => {
                if let Some(ref pat) = s.pattern {
                    validate_pattern_for_local_records(pat, errors);
                }
                validate_expr_for_local_records(&s.value, errors);
            }
            Stmt::If(s) => {
                validate_expr_for_local_records(&s.condition, errors);
                validate_stmts_for_local_records(&s.then_body, errors);
                if let Some(ref else_body) = s.else_body {
                    validate_stmts_for_local_records(else_body, errors);
                }
            }
            Stmt::For(s) => {
                if let Some(ref pat) = s.pattern {
                    validate_pattern_for_local_records(pat, errors);
                }
                validate_expr_for_local_records(&s.iter, errors);
                if let Some(ref filter) = s.filter {
                    validate_expr_for_local_records(filter, errors);
                }
                validate_stmts_for_local_records(&s.body, errors);
            }
            Stmt::Match(s) => {
                validate_expr_for_local_records(&s.subject, errors);
                for arm in &s.arms {
                    validate_pattern_for_local_records(&arm.pattern, errors);
                    validate_stmts_for_local_records(&arm.body, errors);
                }
            }
            Stmt::Return(s) => validate_expr_for_local_records(&s.value, errors),
            Stmt::Halt(s) => validate_expr_for_local_records(&s.message, errors),
            Stmt::Assign(s) => {
                validate_assign_target_for_local_records(&s.target, errors);
                validate_expr_for_local_records(&s.value, errors);
            }
            Stmt::CompoundAssign(s) => {
                validate_assign_target_for_local_records(&s.target, errors);
                validate_expr_for_local_records(&s.value, errors);
            }
            Stmt::Expr(s) => validate_expr_for_local_records(&s.expr, errors),
            Stmt::While(s) => {
                validate_expr_for_local_records(&s.condition, errors);
                validate_stmts_for_local_records(&s.body, errors);
            }
            Stmt::Loop(s) => validate_stmts_for_local_records(&s.body, errors),
            Stmt::Break(s) => {
                if let Some(ref val) = s.value {
                    validate_expr_for_local_records(val, errors);
                }
            }
            Stmt::Continue(_) => {}
            Stmt::Emit(s) => validate_expr_for_local_records(&s.value, errors),
            Stmt::Yield(s) => validate_expr_for_local_records(&s.value, errors),
            Stmt::Defer(s) => validate_stmts_for_local_records(&s.body, errors),
        }
    }
}

fn validate_assign_target_for_local_records(
    target: &AssignTarget,
    errors: &mut Vec<ConstraintError>,
) {
    match target {
        AssignTarget::Variable(_) => {}
        AssignTarget::Index(obj, idx) => {
            validate_expr_for_local_records(obj, errors);
            validate_expr_for_local_records(idx, errors);
        }
        AssignTarget::Field(obj, _) => {
            validate_expr_for_local_records(obj, errors);
        }
    }
}

fn validate_pattern_for_local_records(pat: &Pattern, errors: &mut Vec<ConstraintError>) {
    match pat {
        Pattern::Literal(e) => validate_expr_for_local_records(e, errors),
        Pattern::Variant(_, Some(inner), _) => validate_pattern_for_local_records(inner, errors),
        Pattern::Guard {
            inner, condition, ..
        } => {
            validate_pattern_for_local_records(inner, errors);
            validate_expr_for_local_records(condition, errors);
        }
        Pattern::Or { patterns, .. } => {
            for p in patterns {
                validate_pattern_for_local_records(p, errors);
            }
        }
        Pattern::ListDestructure { elements, .. } | Pattern::TupleDestructure { elements, .. } => {
            for p in elements {
                validate_pattern_for_local_records(p, errors);
            }
        }
        Pattern::RecordDestructure { fields, .. } => {
            for (_, p) in fields {
                if let Some(p) = p {
                    validate_pattern_for_local_records(p, errors);
                }
            }
        }
        Pattern::Range { start, end, .. } => {
            validate_expr_for_local_records(start, errors);
            validate_expr_for_local_records(end, errors);
        }
        Pattern::Variant(_, None, _)
        | Pattern::Wildcard(_)
        | Pattern::Ident(_, _)
        | Pattern::TypeCheck { .. } => {}
    }
}

fn validate_expr_for_local_records(expr: &Expr, errors: &mut Vec<ConstraintError>) {
    match expr {
        Expr::BlockExpr(stmts, _) => validate_stmts_for_local_records(stmts, errors),
        Expr::HandleExpr { body, handlers, .. } => {
            validate_stmts_for_local_records(body, errors);
            for handler in handlers {
                validate_stmts_for_local_records(&handler.body, errors);
            }
        }
        Expr::Lambda { params, body, .. } => {
            for p in params {
                if let Some(ref def) = p.default_value {
                    validate_expr_for_local_records(def, errors);
                }
            }
            match body {
                LambdaBody::Expr(e) => validate_expr_for_local_records(e, errors),
                LambdaBody::Block(stmts) => validate_stmts_for_local_records(stmts, errors),
            }
        }
        Expr::MatchExpr { subject, arms, .. } => {
            validate_expr_for_local_records(subject, errors);
            for arm in arms {
                validate_pattern_for_local_records(&arm.pattern, errors);
                validate_stmts_for_local_records(&arm.body, errors);
            }
        }
        Expr::WhenExpr {
            arms, else_body, ..
        } => {
            for arm in arms {
                validate_expr_for_local_records(&arm.condition, errors);
                validate_expr_for_local_records(&arm.body, errors);
            }
            if let Some(eb) = else_body {
                validate_expr_for_local_records(eb, errors);
            }
        }
        Expr::IfExpr {
            cond,
            then_val,
            else_val,
            ..
        } => {
            validate_expr_for_local_records(cond, errors);
            validate_expr_for_local_records(then_val, errors);
            validate_expr_for_local_records(else_val, errors);
        }
        Expr::BinOp(lhs, _, rhs, _)
        | Expr::NullCoalesce(lhs, rhs, _)
        | Expr::Pipe {
            left: lhs,
            right: rhs,
            ..
        }
        | Expr::IndexAccess(lhs, rhs, _)
        | Expr::NullSafeIndex(lhs, rhs, _) => {
            validate_expr_for_local_records(lhs, errors);
            validate_expr_for_local_records(rhs, errors);
        }
        Expr::TryElse {
            expr: inner,
            handler,
            ..
        } => {
            validate_expr_for_local_records(inner, errors);
            validate_expr_for_local_records(handler, errors);
        }
        Expr::UnaryOp(_, inner, _)
        | Expr::DotAccess(inner, _, _)
        | Expr::NullSafeAccess(inner, _, _)
        | Expr::RoleBlock(_, inner, _)
        | Expr::ExpectSchema(inner, _, _)
        | Expr::TryExpr(inner, _)
        | Expr::NullAssert(inner, _)
        | Expr::SpreadExpr(inner, _)
        | Expr::AwaitExpr(inner, _)
        | Expr::IsType { expr: inner, .. }
        | Expr::TypeCast { expr: inner, .. }
        | Expr::ComptimeExpr(inner, _)
        | Expr::ResumeExpr(inner, _) => {
            validate_expr_for_local_records(inner, errors);
        }
        Expr::Call(callee, args, _) | Expr::ToolCall(callee, args, _) => {
            validate_expr_for_local_records(callee, errors);
            for arg in args {
                match arg {
                    CallArg::Positional(e) | CallArg::Named(_, e, _) | CallArg::Role(_, e, _) => {
                        validate_expr_for_local_records(e, errors);
                    }
                }
            }
        }
        Expr::Perform { args, .. } => {
            for arg in args {
                validate_expr_for_local_records(arg, errors);
            }
        }
        Expr::ListLit(items, _) | Expr::TupleLit(items, _) | Expr::SetLit(items, _) => {
            for item in items {
                validate_expr_for_local_records(item, errors);
            }
        }
        Expr::MapLit(entries, _) => {
            for (k, v) in entries {
                validate_expr_for_local_records(k, errors);
                validate_expr_for_local_records(v, errors);
            }
        }
        Expr::RecordLit(_, fields, _) => {
            for (_, val) in fields {
                validate_expr_for_local_records(val, errors);
            }
        }
        Expr::StringInterp(segments, _) => {
            for seg in segments {
                match seg {
                    StringSegment::Literal(_) => {}
                    StringSegment::Interpolation(e)
                    | StringSegment::FormattedInterpolation(e, _) => {
                        validate_expr_for_local_records(e, errors);
                    }
                }
            }
        }
        Expr::RangeExpr {
            start, end, step, ..
        } => {
            if let Some(s) = start {
                validate_expr_for_local_records(s, errors);
            }
            if let Some(e) = end {
                validate_expr_for_local_records(e, errors);
            }
            if let Some(st) = step {
                validate_expr_for_local_records(st, errors);
            }
        }
        Expr::Comprehension {
            body,
            iter,
            extra_clauses,
            condition,
            ..
        } => {
            validate_expr_for_local_records(iter, errors);
            for clause in extra_clauses {
                validate_expr_for_local_records(&clause.iter, errors);
            }
            if let Some(cond) = condition {
                validate_expr_for_local_records(cond, errors);
            }
            validate_expr_for_local_records(body, errors);
        }
        Expr::IntLit(_, _)
        | Expr::BigIntLit(_, _)
        | Expr::FloatLit(_, _)
        | Expr::StringLit(_, _)
        | Expr::BoolLit(_, _)
        | Expr::NullLit(_)
        | Expr::RawStringLit(_, _)
        | Expr::BytesLit(_, _)
        | Expr::Ident(_, _) => {}
    }
}

fn validate_constraint_expr(expr: &Expr, field: &str, errors: &mut Vec<ConstraintError>) {
    match expr {
        Expr::BinOp(lhs, op, rhs, _) => match op {
            BinOp::And
            | BinOp::Or
            | BinOp::Eq
            | BinOp::NotEq
            | BinOp::Lt
            | BinOp::LtEq
            | BinOp::Gt
            | BinOp::GtEq
            | BinOp::Add
            | BinOp::Sub
            | BinOp::Mul
            | BinOp::Div
            | BinOp::FloorDiv
            | BinOp::Mod
            | BinOp::Pow
            | BinOp::Concat
            | BinOp::In
            | BinOp::BitAnd
            | BinOp::BitOr
            | BinOp::BitXor
            | BinOp::Shl
            | BinOp::Shr => {
                validate_constraint_expr(lhs, field, errors);
                validate_constraint_expr(rhs, field, errors);
            }
            _ => {
                errors.push(ConstraintError::Invalid {
                    field: field.to_string(),
                    line: expr.span().line,
                    message: format!("unsupported operator '{}' in constraint", op),
                });
            }
        },
        Expr::UnaryOp(UnaryOp::Not | UnaryOp::Neg, inner, _) => {
            validate_constraint_expr(inner, field, errors);
        }
        Expr::Call(callee, args, span) => {
            // Only allow known constraint functions by identifier (no method calls or
            // arbitrary dynamic callees, which would fail lowering/runtime dispatch).
            if let Expr::Ident(name, _) = callee.as_ref() {
                let expected_arity = match name.as_str() {
                    "length" | "count" => Some(1),
                    "matches" | "contains" | "starts_with" | "ends_with" => Some(2),
                    _ => None,
                };
                match expected_arity {
                    Some(expected) => {
                        if args.len() != expected {
                            errors.push(ConstraintError::Invalid {
                                field: field.to_string(),
                                line: span.line,
                                message: format!(
                                    "constraint function '{}' expects {} argument(s), got {}",
                                    name,
                                    expected,
                                    args.len()
                                ),
                            });
                        }
                    }
                    None => {
                        errors.push(ConstraintError::Invalid {
                            field: field.to_string(),
                            line: span.line,
                            message: format!("unknown constraint function '{}'", name),
                        });
                    }
                }
            } else {
                errors.push(ConstraintError::Invalid {
                    field: field.to_string(),
                    line: span.line,
                    message: "unsupported call target in constraint; use function syntax (e.g. contains(field, ...))".to_string(),
                });
            }
            for arg in args {
                match arg {
                    CallArg::Positional(e) | CallArg::Named(_, e, _) | CallArg::Role(_, e, _) => {
                        validate_constraint_expr(e, field, errors);
                    }
                }
            }
        }
        Expr::ListLit(items, _) => {
            for item in items {
                validate_constraint_expr(item, field, errors);
            }
        }
        Expr::Ident(_, _)
        | Expr::IntLit(_, _)
        | Expr::FloatLit(_, _)
        | Expr::StringLit(_, _)
        | Expr::BoolLit(_, _) => {}
        _ => {
            errors.push(ConstraintError::Invalid {
                field: field.to_string(),
                line: expr.span().line,
                message: "unsupported expression in constraint".to_string(),
            });
        }
    }
}
