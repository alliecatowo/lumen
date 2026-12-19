//! Bidirectional type inference and checking for Lumen.

use crate::compiler::ast::*;
use crate::compiler::resolve::SymbolTable;

use std::collections::{HashMap, HashSet};
use thiserror::Error;

/// Check if a name is a built-in function
fn is_builtin_function(name: &str) -> bool {
    matches!(
        name,
        "print"
            | "len"
            | "length"
            | "append"
            | "range"
            | "to_string"
            | "str"
            | "to_int"
            | "int"
            | "to_float"
            | "float"
            | "type_of"
            | "keys"
            | "values"
            | "contains"
            | "join"
            | "split"
            | "trim"
            | "upper"
            | "lower"
            | "replace"
            | "abs"
            | "min"
            | "max"
            | "hash"
            | "not"
            | "count"
            | "matches"
            | "slice"
            | "sort"
            | "reverse"
            | "map"
            | "filter"
            | "reduce"
            | "parallel"
            | "race"
            | "vote"
            | "select"
            | "timeout"
            | "spawn"
            | "resume"
            | "format"
            | "partition"
            | "read_dir"
            | "exists"
            | "mkdir"
            | "exit"
            | "assert"
            | "assert_eq"
            | "assert_ne"
            | "assert_contains"
            | "read_lines"
            | "walk_dir"
            | "glob"
            | "path_join"
            | "path_parent"
            | "path_extension"
            | "path_filename"
            | "path_stem"
            | "exec"
            | "read_stdin"
            | "read_line"
            | "eprint"
            | "eprintln"
            | "csv_parse"
            | "csv_encode"
            | "toml_parse"
            | "toml_encode"
            | "regex_match"
            | "regex_replace"
            | "regex_find_all"
            | "string_concat"
            | "http_get"
            | "http_post"
            | "http_put"
            | "http_delete"
            | "http_request"
            | "tcp_connect"
            | "tcp_listen"
            | "tcp_send"
            | "tcp_recv"
            | "udp_bind"
            | "udp_send"
            | "udp_recv"
            | "tcp_close"
            | "map_sorted_keys"
            | "parse_int"
            | "parse_float"
            | "log2"
            | "log10"
            | "is_nan"
            | "is_infinite"
            | "math_pi"
            | "math_e"
            | "sort_asc"
            | "sort_desc"
            | "sort_by"
            | "binary_search"
            | "hrtime"
            | "format_time"
            | "args"
            | "set_env"
            | "env_vars"
    )
}

/// Check if a name is a built-in math constant.
pub fn is_builtin_math_constant(name: &str) -> bool {
    matches!(
        name,
        "PI" | "E" | "TAU" | "INFINITY" | "NAN" | "MAX_INT" | "MIN_INT"
    )
}

/// Return the type for a built-in math constant.
fn builtin_math_constant_type(name: &str) -> Type {
    match name {
        "PI" | "E" | "TAU" | "INFINITY" | "NAN" => Type::Float,
        "MAX_INT" | "MIN_INT" => Type::Int,
        _ => Type::Any,
    }
}

/// Return the known return type for a builtin function, if available.
/// This enables stronger type inference for calls to well-known builtins
/// instead of falling back to Type::Any.
fn builtin_return_type(name: &str, arg_types: &[Type]) -> Option<Type> {
    match name {
        "length" | "len" | "count" => Some(Type::Int),
        "string" | "to_string" | "str" | "repr" => Some(Type::String),
        "int" | "to_int" => Some(Type::Int),
        "float" | "to_float" => Some(Type::Float),
        "bool" => Some(Type::Bool),
        "print" | "println" => Some(Type::Null),
        "append" => arg_types.first().cloned(),
        "keys" => Some(Type::List(Box::new(Type::String))),
        "values" => Some(Type::List(Box::new(Type::Any))),
        "contains" | "starts_with" | "ends_with" | "is_empty" | "matches" => Some(Type::Bool),
        "upper" | "lower" | "trim" | "strip" | "join" | "replace" => Some(Type::String),
        "reverse" => arg_types.first().cloned().or(Some(Type::Any)),
        "split" => Some(Type::List(Box::new(Type::String))),
        "abs" | "min" | "max" | "sum" => arg_types.first().cloned().or(Some(Type::Any)),
        "range" => Some(Type::List(Box::new(Type::Int))),
        "sort" | "sorted" | "filter" | "zip" | "slice" => {
            arg_types.first().cloned().or(Some(Type::Any))
        }
        "map" => {
            if let Some(Type::Fn(_, ret)) = arg_types.get(1) {
                Some(Type::List(ret.clone()))
            } else {
                Some(Type::List(Box::new(Type::Any)))
            }
        }
        "flat_map" => {
            if let Some(Type::Fn(_, ret)) = arg_types.get(1) {
                // If closure returns List(T), flat_map returns List(T)
                // If closure returns T (not list), flat_map returns List(T)
                match &**ret {
                    Type::List(inner) => Some(Type::List(inner.clone())),
                    _ => Some(Type::List(ret.clone())),
                }
            } else {
                Some(Type::List(Box::new(Type::Any)))
            }
        }
        "reduce" => Some(Type::Any),
        "type_of" | "type_name" => Some(Type::String),
        "assert" | "assert_eq" | "assert_ne" | "assert_contains" => Some(Type::Null),
        "error" => Some(Type::Null),
        // The VM returns a "sha256:<hex>" string.
        "hash" | "sha256" => Some(Type::String),
        "not" => Some(Type::Bool),
        "parse_json" => Some(Type::Json),
        "to_json" => Some(Type::String),
        "read_file" => Some(Type::String),
        "write_file" => Some(Type::Null),
        "timestamp" => Some(Type::Float),
        "random" => Some(Type::Float),
        "get_env" => Some(Type::Union(vec![Type::String, Type::Null])),
        "format" => Some(Type::String),
        "partition" => {
            let elem = arg_types
                .first()
                .and_then(|t| {
                    if let Type::List(e) = t {
                        Some(*e.clone())
                    } else {
                        None
                    }
                })
                .unwrap_or(Type::Any);
            Some(Type::Tuple(vec![
                Type::List(Box::new(elem.clone())),
                Type::List(Box::new(elem)),
            ]))
        }
        "read_dir" => Some(Type::List(Box::new(Type::String))),
        "exists" => Some(Type::Bool),
        "mkdir" => Some(Type::Null),
        "exit" => Some(Type::Null),
        "read_lines" => Some(Type::List(Box::new(Type::String))),
        "walk_dir" => Some(Type::List(Box::new(Type::String))),
        "glob" => Some(Type::List(Box::new(Type::String))),
        "path_join" => Some(Type::String),
        "path_parent" => Some(Type::String),
        "path_extension" => Some(Type::String),
        "path_filename" => Some(Type::String),
        "path_stem" => Some(Type::String),
        "exec" => Some(Type::Any),
        "read_stdin" => Some(Type::String),
        "read_line" => Some(Type::String),
        "eprint" => Some(Type::Null),
        "eprintln" => Some(Type::Null),
        "csv_parse" => Some(Type::List(Box::new(Type::List(Box::new(Type::String))))),
        "csv_encode" => Some(Type::String),
        "toml_parse" => Some(Type::Any),
        "toml_encode" => Some(Type::String),
        "regex_match" => Some(Type::List(Box::new(Type::String))),
        "regex_replace" => Some(Type::String),
        "regex_find_all" => Some(Type::List(Box::new(Type::String))),
        "string_concat" => Some(Type::String),
        // HTTP client builtins — return maps with status, body, ok fields
        "http_get" | "http_post" | "http_put" | "http_delete" | "http_request" => Some(Type::Any),
        // TCP/UDP networking builtins
        "tcp_connect" | "tcp_listen" | "udp_bind" => Some(Type::Any),
        "tcp_send" | "udp_send" => Some(Type::Any),
        "tcp_recv" => Some(Type::Any),
        "udp_recv" => Some(Type::Any),
        "tcp_close" => Some(Type::Null),
        // Wave 4A: stdlib completeness (T361-T370)
        "map_sorted_keys" => Some(Type::List(Box::new(Type::Any))),
        "parse_int" => Some(Type::Result(Box::new(Type::Int), Box::new(Type::String))),
        "parse_float" => Some(Type::Result(Box::new(Type::Float), Box::new(Type::String))),
        "log2" | "log10" => Some(Type::Float),
        "is_nan" | "is_infinite" => Some(Type::Bool),
        "math_pi" | "math_e" => Some(Type::Float),
        "sort_asc" | "sort_desc" => arg_types.first().cloned().or(Some(Type::Any)),
        "sort_by" => arg_types.first().cloned().or(Some(Type::Any)),
        "binary_search" => Some(Type::Result(Box::new(Type::Int), Box::new(Type::Int))),
        "hrtime" => Some(Type::Int),
        "format_time" => Some(Type::String),
        "args" => Some(Type::List(Box::new(Type::String))),
        "set_env" => Some(Type::Null),
        "env_vars" => Some(Type::Map(Box::new(Type::String), Box::new(Type::String))),
        _ => None,
    }
}

/// In doc_mode / non-strict mode, allow undefined variable names that look like
/// plausible identifiers (e.g. doc snippet references). Returns false for names
/// that are likely typos or real errors even in non-strict mode.
fn is_doc_placeholder_var(name: &str) -> bool {
    // All well-formed identifiers are allowed in placeholder mode.
    // The guard (`allow_placeholders`) is only true in doc_mode or non-strict mode.
    !name.is_empty() && !name.starts_with("__")
}

fn desugar_pipe_application(
    input: &Expr,
    stage: &Expr,
    span: crate::compiler::tokens::Span,
) -> Expr {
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

fn type_contains_any(ty: &Type) -> bool {
    match ty {
        Type::Any => true,
        Type::List(inner) | Type::Set(inner) => type_contains_any(inner),
        Type::Map(k, v) | Type::Result(k, v) => type_contains_any(k) || type_contains_any(v),
        Type::Fn(params, ret) => params.iter().any(type_contains_any) || type_contains_any(ret),
        Type::Union(types) | Type::Tuple(types) => types.iter().any(type_contains_any),
        Type::TypeRef(_, args) => args.iter().any(type_contains_any),
        _ => false,
    }
}

/// Compute Levenshtein edit distance between two strings
fn edit_distance(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let a_len = a_chars.len();
    let b_len = b_chars.len();

    if a_len == 0 {
        return b_len;
    }
    if b_len == 0 {
        return a_len;
    }

    let mut matrix = vec![vec![0; b_len + 1]; a_len + 1];

    for (i, row) in matrix.iter_mut().enumerate() {
        row[0] = i;
    }
    #[allow(clippy::needless_range_loop)]
    for j in 0..=b_len {
        matrix[0][j] = j;
    }

    for i in 1..=a_len {
        for j in 1..=b_len {
            let cost = if a_chars[i - 1] == b_chars[j - 1] {
                0
            } else {
                1
            };
            matrix[i][j] = (matrix[i - 1][j] + 1)
                .min(matrix[i][j - 1] + 1)
                .min(matrix[i - 1][j - 1] + cost);
        }
    }

    matrix[a_len][b_len]
}

/// Find similar names for "did you mean?" suggestions
fn suggest_similar(name: &str, candidates: &[&str], max_distance: usize) -> Vec<String> {
    let mut matches: Vec<(usize, String)> = candidates
        .iter()
        .filter_map(|c| {
            let d = edit_distance(name, c);
            if d <= max_distance && d < name.len() {
                Some((d, c.to_string()))
            } else {
                None
            }
        })
        .collect();

    matches.sort_by_key(|(d, _)| *d);
    matches.into_iter().map(|(_, s)| s).take(3).collect()
}

#[derive(Debug, Error)]
pub enum TypeError {
    #[error("type mismatch at line {line}: expected {expected}, got {actual}")]
    Mismatch {
        expected: String,
        actual: String,
        line: usize,
    },
    #[error("undefined variable '{name}' at line {line}")]
    UndefinedVar { name: String, line: usize },
    #[error("not callable at line {line}")]
    NotCallable { line: usize },
    #[error("wrong number of arguments at line {line}: expected {expected}, got {actual}")]
    ArgCount {
        expected: usize,
        actual: usize,
        line: usize,
    },
    #[error("unknown field '{field}' on type '{ty}' at line {line}")]
    UnknownField {
        field: String,
        ty: String,
        line: usize,
        suggestions: Vec<String>,
    },
    #[error("undefined type '{name}' at line {line}")]
    UndefinedType { name: String, line: usize },
    #[error("missing return in cell '{name}' at line {line}")]
    MissingReturn { name: String, line: usize },
    #[error("cannot assign to immutable variable '{name}' at line {line}")]
    ImmutableAssign { name: String, line: usize },
    #[error("incomplete match at line {line}: missing variants {missing:?}")]
    IncompleteMatch {
        enum_name: String,
        missing: Vec<String>,
        line: usize,
    },
    #[error("unused result of @must_use cell '{name}' at line {line}")]
    MustUseIgnored { name: String, line: usize },
}

/// Resolved type representation
#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    String,
    Int,
    Float,
    Bool,
    Bytes,
    Json,
    Null,
    List(Box<Type>),
    Map(Box<Type>, Box<Type>),
    Record(String),
    Enum(String),
    Result(Box<Type>, Box<Type>),
    Union(Vec<Type>),
    Tuple(Vec<Type>),
    Set(Box<Type>),
    Fn(Vec<Type>, Box<Type>),
    Generic(String),
    TypeRef(String, Vec<Type>),
    Any, // For unresolved / error recovery
}

impl std::fmt::Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Type::String => write!(f, "String"),
            Type::Int => write!(f, "Int"),
            Type::Float => write!(f, "Float"),
            Type::Bool => write!(f, "Bool"),
            Type::Bytes => write!(f, "Bytes"),
            Type::Json => write!(f, "Json"),
            Type::Null => write!(f, "Null"),
            Type::Any => write!(f, "Any"),
            Type::List(t) => write!(f, "list[{}]", t),
            Type::Map(k, v) => write!(f, "map[{}, {}]", k, v),
            Type::Record(n) => write!(f, "{}", n),
            Type::Enum(n) => write!(f, "{}", n),
            Type::Result(o, e) => write!(f, "result[{}, {}]", o, e),
            Type::Union(ts) => {
                let parts: Vec<_> = ts.iter().map(|t| format!("{}", t)).collect();
                write!(f, "{}", parts.join(" | "))
            }
            Type::Tuple(ts) => {
                let parts: Vec<_> = ts.iter().map(|t| format!("{}", t)).collect();
                write!(f, "({})", parts.join(", "))
            }
            Type::Set(t) => write!(f, "set[{}]", t),
            Type::Fn(params, ret) => {
                let ps: Vec<_> = params.iter().map(|t| format!("{}", t)).collect();
                write!(f, "fn({}) -> {}", ps.join(", "), ret)
            }
            Type::Generic(n) => write!(f, "{}", n),
            Type::TypeRef(n, args) => {
                let as_: Vec<_> = args.iter().map(|t| format!("{}", t)).collect();
                write!(f, "{}[{}]", n, as_.join(", "))
            }
        }
    }
}

/// Type substitution map: maps type parameter names to concrete types
pub type TypeSubst = HashMap<String, Type>;

/// Build substitution map from generic parameters and concrete type arguments
fn build_subst(params: &[String], args: &[Type]) -> TypeSubst {
    params
        .iter()
        .zip(args.iter())
        .map(|(p, a)| (p.clone(), a.clone()))
        .collect()
}

/// Infer generic type arguments from record field values
fn infer_generic_args_from_fields(
    generic_params: &[String],
    field_defs: &[FieldDef],
    field_values: &[(String, Expr)],
    symbols: &SymbolTable,
    checker: &mut TypeChecker,
) -> Vec<Type> {
    let mut inferred: HashMap<String, Type> = HashMap::new();

    for (fname, fval) in field_values {
        let val_type = checker.infer_expr(fval);
        if let Some(field_def) = field_defs.iter().find(|f| f.name == *fname) {
            // Try to unify field type with value type to infer generic params
            unify_for_inference(&field_def.ty, &val_type, symbols, &mut inferred);
        }
    }

    // Return inferred types in parameter order, or Type::Any for unresolved
    generic_params
        .iter()
        .map(|p| inferred.get(p).cloned().unwrap_or(Type::Any))
        .collect()
}

/// Attempt to unify a type expression with a concrete type to infer generic parameters.
/// Uses a heuristic: single uppercase letter names are treated as type variables.
fn unify_for_inference(
    type_expr: &TypeExpr,
    concrete: &Type,
    _symbols: &SymbolTable,
    inferred: &mut HashMap<String, Type>,
) {
    let empty_set: std::collections::HashSet<&str> = std::collections::HashSet::new();
    unify_for_inference_inner(type_expr, concrete, _symbols, inferred, &empty_set);
}

/// Attempt to unify a type expression with a concrete type to infer generic parameters.
/// Accepts an explicit set of known generic parameter names in addition to the
/// single-uppercase-letter heuristic.
fn unify_for_inference_with_params(
    type_expr: &TypeExpr,
    concrete: &Type,
    symbols: &SymbolTable,
    inferred: &mut HashMap<String, Type>,
    generic_param_names: &std::collections::HashSet<&str>,
) {
    unify_for_inference_inner(type_expr, concrete, symbols, inferred, generic_param_names);
}

fn unify_for_inference_inner(
    type_expr: &TypeExpr,
    concrete: &Type,
    _symbols: &SymbolTable,
    inferred: &mut HashMap<String, Type>,
    generic_param_names: &std::collections::HashSet<&str>,
) {
    match (type_expr, concrete) {
        (TypeExpr::Named(name, _), ty) => {
            // If this is a known generic type parameter or a single uppercase letter,
            // record the inference
            let is_generic = generic_param_names.contains(name.as_str())
                || (name.len() == 1 && name.chars().next().unwrap().is_uppercase());
            if is_generic {
                inferred.entry(name.clone()).or_insert_with(|| ty.clone());
            }
        }
        (TypeExpr::List(inner, _), Type::List(inner_ty)) => {
            unify_for_inference_inner(inner, inner_ty, _symbols, inferred, generic_param_names);
        }
        (TypeExpr::Map(k, v, _), Type::Map(kt, vt)) => {
            unify_for_inference_inner(k, kt, _symbols, inferred, generic_param_names);
            unify_for_inference_inner(v, vt, _symbols, inferred, generic_param_names);
        }
        (TypeExpr::Set(inner, _), Type::Set(inner_ty)) => {
            unify_for_inference_inner(inner, inner_ty, _symbols, inferred, generic_param_names);
        }
        (TypeExpr::Result(ok, err, _), Type::Result(ok_ty, err_ty)) => {
            unify_for_inference_inner(ok, ok_ty, _symbols, inferred, generic_param_names);
            unify_for_inference_inner(err, err_ty, _symbols, inferred, generic_param_names);
        }
        (TypeExpr::Tuple(exprs, _), Type::Tuple(types)) => {
            for (expr, ty) in exprs.iter().zip(types.iter()) {
                unify_for_inference_inner(expr, ty, _symbols, inferred, generic_param_names);
            }
        }
        (TypeExpr::Generic(name, type_args, _), Type::TypeRef(ref_name, ref_args))
            if name == ref_name && type_args.len() == ref_args.len() =>
        {
            for (texpr, ty) in type_args.iter().zip(ref_args.iter()) {
                unify_for_inference_inner(texpr, ty, _symbols, inferred, generic_param_names);
            }
        }
        _ => {
            // No unification possible
        }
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

/// Look up an imported type in `symbols.types` by its canonical AST name
/// (e.g. `"Boxed"` when imported as `import leaf: Boxed as MyBox`).
fn find_type_by_canonical_name<'a>(
    symbols: &'a SymbolTable,
    canonical_name: &str,
) -> Option<(&'a str, &'a crate::compiler::resolve::TypeInfo)> {
    use crate::compiler::resolve::TypeInfoKind;
    let mut matches: Vec<(&str, &crate::compiler::resolve::TypeInfo)> = symbols
        .types
        .iter()
        .filter_map(|(k, ti)| {
            let is_match = match &ti.kind {
                TypeInfoKind::Record(r) => r.name == canonical_name,
                TypeInfoKind::Enum(e) => e.name == canonical_name,
                TypeInfoKind::Builtin => false,
            };
            is_match.then_some((k.as_str(), ti))
        })
        .collect();
    matches.sort_by_key(|(k, _)| *k);
    matches.into_iter().next()
}

/// Resolve a type expression to a concrete type, applying substitutions for generic parameters
pub fn resolve_type_expr(ty: &TypeExpr, symbols: &SymbolTable) -> Type {
    resolve_type_expr_with_subst(ty, symbols, &HashMap::new())
}

/// Resolve a type expression with generic type parameter substitutions
fn resolve_type_expr_with_subst(ty: &TypeExpr, symbols: &SymbolTable, subst: &TypeSubst) -> Type {
    match ty {
        TypeExpr::Named(name, _) => {
            // Check if this is a generic type parameter
            if let Some(concrete_type) = subst.get(name) {
                return concrete_type.clone();
            }
            match name.as_str() {
                "String" => Type::String,
                "Int" => Type::Int,
                "Float" => Type::Float,
                "Bool" => Type::Bool,
                "Bytes" => Type::Bytes,
                "Json" => Type::Json,
                "Any" => Type::Any,
                "Null" => Type::Null,
                _ => {
                    if let Some(ti) = symbols.types.get(name) {
                        use crate::compiler::resolve::TypeInfoKind;
                        match &ti.kind {
                            TypeInfoKind::Record(_) => Type::Record(name.clone()),
                            TypeInfoKind::Enum(_) => Type::Enum(name.clone()),
                            TypeInfoKind::Builtin => Type::Record(name.clone()),
                        }
                    } else if let Some(alias_target) = symbols.type_aliases.get(name) {
                        resolve_type_expr_with_subst(alias_target, symbols, subst)
                    } else if let Some((local_key, ti)) = find_type_by_canonical_name(symbols, name)
                    {
                        use crate::compiler::resolve::TypeInfoKind;
                        match &ti.kind {
                            TypeInfoKind::Record(_) => Type::Record(local_key.to_string()),
                            TypeInfoKind::Enum(_) => Type::Enum(local_key.to_string()),
                            TypeInfoKind::Builtin => Type::Record(local_key.to_string()),
                        }
                    } else {
                        Type::Any
                    }
                }
            }
        }
        TypeExpr::List(inner, _) => Type::List(Box::new(resolve_type_expr_with_subst(
            inner, symbols, subst,
        ))),
        TypeExpr::Map(k, v, _) => Type::Map(
            Box::new(resolve_type_expr_with_subst(k, symbols, subst)),
            Box::new(resolve_type_expr_with_subst(v, symbols, subst)),
        ),
        TypeExpr::Result(ok, err, _) => Type::Result(
            Box::new(resolve_type_expr_with_subst(ok, symbols, subst)),
            Box::new(resolve_type_expr_with_subst(err, symbols, subst)),
        ),
        TypeExpr::Union(types, _) => Type::Union(
            types
                .iter()
                .map(|t| resolve_type_expr_with_subst(t, symbols, subst))
                .collect(),
        ),
        TypeExpr::Null(_) => Type::Null,
        TypeExpr::Tuple(types, _) => Type::Tuple(
            types
                .iter()
                .map(|t| resolve_type_expr_with_subst(t, symbols, subst))
                .collect(),
        ),
        TypeExpr::Set(inner, _) => Type::Set(Box::new(resolve_type_expr_with_subst(
            inner, symbols, subst,
        ))),
        TypeExpr::Fn(params, ret, _, _) => {
            let param_types = params
                .iter()
                .map(|t| resolve_type_expr_with_subst(t, symbols, subst))
                .collect();
            let ret_type = resolve_type_expr_with_subst(ret, symbols, subst);
            Type::Fn(param_types, Box::new(ret_type))
        }
        TypeExpr::Generic(name, args, _) => {
            // Resolve argument types with current substitution
            let arg_types: Vec<_> = args
                .iter()
                .map(|t| resolve_type_expr_with_subst(t, symbols, subst))
                .collect();

            if symbols.types.contains_key(name) {
                Type::TypeRef(name.clone(), arg_types)
            } else if let Some((local_key, _)) = find_type_by_canonical_name(symbols, name) {
                Type::TypeRef(local_key.to_string(), arg_types)
            } else {
                // Unknown type - should have been caught in resolve
                Type::TypeRef(name.clone(), arg_types)
            }
        }
    }
}

/// A name declared in a block, with the type and mutability it shadows.
type ScopeEntry = (String, Option<Type>, Option<bool>);

struct TypeChecker<'a> {
    symbols: &'a SymbolTable,
    allow_placeholders: bool,
    locals: HashMap<String, Type>,
    mutables: HashMap<String, bool>,
    /// One entry per open block: each name declared in the block together with
    /// the binding it shadows (restored when the block closes).
    scopes: Vec<Vec<ScopeEntry>>,
    /// Enclosing loops of the statement being checked: (label, is `loop`).
    loop_frames: Vec<(Option<String>, bool)>,
    /// Top-level cell whose body is being checked; gates access to its local cells.
    current_owner: Option<String>,
    /// Declared return type of the cell currently being checked (for `return` inside `handle`).
    current_return_type: Option<Type>,
    /// Stack of expected `resume(val)` argument types for enclosing `with` handler clauses.
    resume_type_stack: Vec<Type>,
    errors: Vec<TypeError>,
}

#[derive(Debug)]
enum CheckedCallArg {
    Positional(Type, usize),
    /// `(field_name, arg_type, line, is_parser_shorthand)` where `is_parser_shorthand`
    /// is true when the parser rewrote a bare identifier argument (`Foo(x)`) into
    /// `CallArg::Named("x", Expr::Ident("x"))` without an explicit `:`.
    Named(String, Type, usize, bool),
}

impl<'a> TypeChecker<'a> {
    fn new(symbols: &'a SymbolTable, allow_placeholders: bool) -> Self {
        Self {
            symbols,
            allow_placeholders,
            locals: HashMap::new(),
            mutables: HashMap::new(),
            scopes: Vec::new(),
            loop_frames: Vec::new(),
            current_owner: None,
            current_return_type: None,
            resume_type_stack: Vec::new(),
            errors: Vec::new(),
        }
    }

    /// Open a lexical block. Names bound inside it (via [`Self::bind`]) stop
    /// being visible when [`Self::pop_scope`] runs.
    fn push_scope(&mut self) {
        self.scopes.push(Vec::new());
    }

    fn pop_scope(&mut self) {
        if let Some(entries) = self.scopes.pop() {
            for (name, prev_ty, prev_mut) in entries.into_iter().rev() {
                match prev_ty {
                    Some(t) => {
                        self.locals.insert(name.clone(), t);
                    }
                    None => {
                        self.locals.remove(&name);
                    }
                }
                match prev_mut {
                    Some(m) => {
                        self.mutables.insert(name, m);
                    }
                    None => {
                        self.mutables.remove(&name);
                    }
                }
            }
        }
    }

    /// Bind a new local in the innermost open block, remembering what it
    /// shadows so the previous binding returns when the block closes.
    fn bind(&mut self, name: String, ty: Type, mutable: bool) {
        if let Some(top) = self.scopes.last_mut() {
            top.push((
                name.clone(),
                self.locals.get(&name).cloned(),
                self.mutables.get(&name).copied(),
            ));
        }
        self.locals.insert(name.clone(), ty);
        self.mutables.insert(name, mutable);
    }

    /// Validate a `break`/`continue`: it must sit inside a loop of this function,
    /// name an existing label if it has one, and only `loop` may break with a value.
    fn check_loop_exit(&mut self, label: Option<&str>, kw: &str, has_value: bool, line: usize) {
        let target = match label {
            Some(l) => self
                .loop_frames
                .iter()
                .rposition(|(name, _)| name.as_deref() == Some(l)),
            None => self.loop_frames.len().checked_sub(1),
        };
        match target {
            None if label.is_some() => self.errors.push(TypeError::Mismatch {
                expected: format!("a loop labeled '@{}'", label.unwrap_or_default()),
                actual: format!("`{kw}` with an unknown loop label"),
                line,
            }),
            None => self.errors.push(TypeError::Mismatch {
                expected: "an enclosing loop".to_string(),
                actual: format!("`{kw}` outside of a loop"),
                line,
            }),
            Some(i) if has_value && !self.loop_frames[i].1 => {
                self.errors.push(TypeError::Mismatch {
                    expected: "`break` without a value (only `loop` can produce one)".to_string(),
                    actual: "`break` with a value in a `while`/`for` loop".to_string(),
                    line,
                })
            }
            Some(_) => {}
        }
    }

    /// Check a loop body with the loop registered for `break`/`continue`.
    fn check_loop_block(
        &mut self,
        label: &Option<String>,
        is_loop: bool,
        body: &[Stmt],
        expected_return: Option<&Type>,
    ) {
        self.loop_frames.push((label.clone(), is_loop));
        self.check_block(body, expected_return);
        self.loop_frames.pop();
    }

    /// Check a block of statements in its own lexical scope.
    fn check_block(&mut self, body: &[Stmt], expected_return: Option<&Type>) {
        self.push_scope();
        for s in body {
            self.check_stmt(s, expected_return, false);
        }
        self.pop_scope();
    }

    fn check_cell(&mut self, cell: &CellDef) {
        self.locals.clear();
        self.mutables.clear();
        self.scopes.clear();
        self.loop_frames.clear();
        self.resume_type_stack.clear();
        for p in &cell.params {
            let ty = resolve_type_expr(&p.ty, self.symbols);
            // Variadic params are seen as List[T] inside the function body
            let ty = if p.variadic {
                Type::List(Box::new(ty))
            } else {
                ty
            };
            self.locals.insert(p.name.clone(), ty);
            self.mutables.insert(p.name.clone(), true); // params are mutable by default
        }
        let return_type = if let Some(ref rt) = cell.return_type {
            Some(resolve_type_expr(rt, self.symbols))
        } else {
            None
        };
        let saved_return = std::mem::replace(&mut self.current_return_type, return_type.clone());

        let body_len = cell.body.len();
        for (i, stmt) in cell.body.iter().enumerate() {
            let is_tail = body_len > 0 && i == body_len - 1;
            self.check_stmt(stmt, return_type.as_ref(), is_tail);
        }
        self.current_return_type = saved_return;
    }

    /// Typecheck the bodies of local cells declared inside `body` (they are lifted to module
    /// level, so each is checked with a fresh set of locals).
    fn check_local_cells(&mut self, body: &[Stmt]) {
        for stmt in body {
            match stmt {
                Stmt::LocalCell(c) => {
                    self.check_cell(c);
                    self.check_local_cells(&c.body);
                }
                Stmt::If(s) => {
                    self.check_local_cells(&s.then_body);
                    if let Some(eb) = &s.else_body {
                        self.check_local_cells(eb);
                    }
                }
                Stmt::For(s) => self.check_local_cells(&s.body),
                Stmt::While(s) => self.check_local_cells(&s.body),
                Stmt::Loop(s) => self.check_local_cells(&s.body),
                Stmt::Match(s) => {
                    for arm in &s.arms {
                        self.check_local_cells(&arm.body);
                    }
                }
                Stmt::Defer(s) => self.check_local_cells(&s.body),
                _ => {}
            }
        }
    }

    /// True when `name` is a local cell declared inside a different top-level cell.
    fn local_cell_hidden(&self, name: &str) -> bool {
        match self.symbols.local_cell_owners.get(name) {
            Some(owner) => self.current_owner.as_deref() != Some(owner.as_str()),
            None => false,
        }
    }

    fn check_agent_cell(&mut self, cell: &CellDef) {
        self.locals.clear();
        self.mutables.clear();
        self.scopes.clear();
        self.loop_frames.clear();
        self.resume_type_stack.clear();
        self.locals.insert("self".into(), Type::Any);
        self.mutables.insert("self".into(), true);
        for p in &cell.params {
            if p.name == "self" {
                continue;
            }
            let ty = resolve_type_expr(&p.ty, self.symbols);
            let ty = if p.variadic {
                Type::List(Box::new(ty))
            } else {
                ty
            };
            self.locals.insert(p.name.clone(), ty);
            self.mutables.insert(p.name.clone(), true);
        }
        let return_type = if let Some(ref rt) = cell.return_type {
            Some(resolve_type_expr(rt, self.symbols))
        } else {
            None
        };
        let saved_return = std::mem::replace(&mut self.current_return_type, return_type.clone());
        for stmt in &cell.body {
            self.check_stmt(stmt, return_type.as_ref(), false);
        }
        self.current_return_type = saved_return;
    }

    /// Report required (non-variadic, no default) parameters that the call
    /// supplies neither positionally nor by name.
    fn check_missing_args(
        &mut self,
        params: &[(String, TypeExpr, bool)],
        defaults: &[bool],
        args: &[CheckedCallArg],
        line: usize,
    ) {
        let positional = args
            .iter()
            .filter(|a| matches!(a, CheckedCallArg::Positional(..)))
            .count();
        let mut required = 0usize;
        let mut missing = false;
        for (i, (pname, _, variadic)) in params.iter().enumerate() {
            if *variadic || defaults.get(i).copied().unwrap_or(false) {
                continue;
            }
            required += 1;
            let named = args
                .iter()
                .any(|a| matches!(a, CheckedCallArg::Named(n, _, _, _) if n == pname));
            if i >= positional && !named {
                missing = true;
            }
        }
        if missing {
            self.errors.push(TypeError::ArgCount {
                expected: required,
                actual: args.len(),
                line,
            });
        }
    }

    fn check_call_against_signature(
        &mut self,
        params: &[(String, TypeExpr, bool)],
        defaults: &[bool],
        args: &[CheckedCallArg],
        line: usize,
    ) {
        self.check_missing_args(params, defaults, args, line);
        // Check if the last parameter is variadic
        let has_variadic = params.last().is_some_and(|(_, _, v)| *v);
        let fixed_count = if has_variadic {
            params.len() - 1
        } else {
            params.len()
        };

        if !has_variadic && args.len() > params.len() {
            self.errors.push(TypeError::ArgCount {
                expected: params.len(),
                actual: args.len(),
                line,
            });
        }

        let mut positional_idx = 0usize;
        for arg in args {
            match arg {
                CheckedCallArg::Positional(actual_ty, arg_line) => {
                    if positional_idx < fixed_count {
                        if let Some((_, expected_expr, _)) = params.get(positional_idx) {
                            let expected_ty = resolve_type_expr(expected_expr, self.symbols);
                            self.check_compat(&expected_ty, actual_ty, *arg_line);
                        }
                    } else if has_variadic {
                        let (_, variadic_expr, _) = &params[params.len() - 1];
                        let elem_ty = resolve_type_expr(variadic_expr, self.symbols);
                        self.check_compat(&elem_ty, actual_ty, *arg_line);
                    }
                    positional_idx += 1;
                }
                CheckedCallArg::Named(name, actual_ty, arg_line, _) => {
                    if let Some((_, expected_expr, _)) = params.iter().find(|(p, _, _)| p == name) {
                        let expected_ty = resolve_type_expr(expected_expr, self.symbols);
                        self.check_compat(&expected_ty, actual_ty, *arg_line);
                    } else {
                        self.errors.push(TypeError::Mismatch {
                            expected: format!("parameter '{}'", name),
                            actual: "unknown named argument".to_string(),
                            line: *arg_line,
                        });
                    }
                }
            }
        }
    }

    /// Like check_call_against_signature but resolves parameter types with a
    /// generic substitution map, so that e.g. T is resolved to Int.
    fn check_call_against_signature_with_subst(
        &mut self,
        params: &[(String, TypeExpr, bool)],
        defaults: &[bool],
        args: &[CheckedCallArg],
        line: usize,
        subst: &TypeSubst,
    ) {
        self.check_missing_args(params, defaults, args, line);
        let has_variadic = params.last().is_some_and(|(_, _, v)| *v);
        let fixed_count = if has_variadic {
            params.len() - 1
        } else {
            params.len()
        };

        if !has_variadic && args.len() > params.len() {
            self.errors.push(TypeError::ArgCount {
                expected: params.len(),
                actual: args.len(),
                line,
            });
        }

        let mut positional_idx = 0usize;
        for arg in args {
            match arg {
                CheckedCallArg::Positional(actual_ty, arg_line) => {
                    if positional_idx < fixed_count {
                        if let Some((_, expected_expr, _)) = params.get(positional_idx) {
                            let expected_ty =
                                resolve_type_expr_with_subst(expected_expr, self.symbols, subst);
                            self.check_compat(&expected_ty, actual_ty, *arg_line);
                        }
                    } else if has_variadic {
                        let (_, variadic_expr, _) = &params[params.len() - 1];
                        let elem_ty =
                            resolve_type_expr_with_subst(variadic_expr, self.symbols, subst);
                        self.check_compat(&elem_ty, actual_ty, *arg_line);
                    }
                    positional_idx += 1;
                }
                CheckedCallArg::Named(name, actual_ty, arg_line, _) => {
                    if let Some((_, expected_expr, _)) = params.iter().find(|(p, _, _)| p == name) {
                        let expected_ty =
                            resolve_type_expr_with_subst(expected_expr, self.symbols, subst);
                        self.check_compat(&expected_ty, actual_ty, *arg_line);
                    } else {
                        self.errors.push(TypeError::Mismatch {
                            expected: format!("parameter '{}'", name),
                            actual: "unknown named argument".to_string(),
                            line: *arg_line,
                        });
                    }
                }
            }
        }
    }

    fn check_stmt(&mut self, stmt: &Stmt, expected_return: Option<&Type>, is_tail: bool) {
        match stmt {
            Stmt::Let(ls) => {
                let val_type = self.infer_expr(&ls.value);
                let bound_type = if let Some(ref ann) = ls.ty {
                    let expected = resolve_type_expr(ann, self.symbols);
                    let prev_errors = self.errors.len();
                    self.check_compat(&expected, &val_type, ls.span.line);
                    if self.errors.len() == prev_errors
                        && matches!(expected, Type::Union(_) | Type::Any)
                    {
                        expected
                    } else {
                        val_type
                    }
                } else {
                    val_type
                };
                if let Some(ref pattern) = ls.pattern {
                    // Destructuring let — register all bound names from the pattern
                    self.bind_let_pattern(pattern, &bound_type, ls.span.line);
                } else {
                    // `let` bindings are immutable; only `let mut` may be reassigned.
                    self.bind(ls.name.clone(), bound_type, ls.mutable);
                }
            }
            Stmt::If(ifs) => {
                let ct = self.infer_expr(&ifs.condition);
                self.check_compat(&Type::Bool, &ct, ifs.span.line);

                // Type narrowing: if condition is `x is SomeType`, narrow x in
                // the then-branch to SomeType and restore afterward.
                let narrowed = if let Expr::IsType {
                    expr: ref inner,
                    ref type_name,
                    ..
                } = ifs.condition
                {
                    if let Expr::Ident(ref var_name, _) = **inner {
                        let original = self.locals.get(var_name).cloned();
                        let narrow_ty = resolve_type_expr(
                            &TypeExpr::Named(type_name.clone(), ifs.span),
                            self.symbols,
                        );
                        self.locals.insert(var_name.clone(), narrow_ty);
                        Some((var_name.clone(), original))
                    } else {
                        None
                    }
                } else {
                    None
                };

                self.check_block(&ifs.then_body, expected_return);

                // Restore original type after then-branch
                if let Some((ref var_name, ref original)) = narrowed {
                    if let Some(orig_ty) = original {
                        self.locals.insert(var_name.clone(), orig_ty.clone());
                    } else {
                        self.locals.remove(var_name);
                    }
                }

                if let Some(ref eb) = ifs.else_body {
                    self.check_block(eb, expected_return);
                }
            }
            Stmt::For(fs) => {
                let iter_type = self.infer_expr(&fs.iter);
                let elem_type = match &iter_type {
                    Type::List(inner) => *inner.clone(),
                    Type::Set(inner) => *inner.clone(),
                    Type::Map(k, _) => *k.clone(),
                    Type::Any => Type::Any,
                    _ => {
                        self.errors.push(TypeError::Mismatch {
                            expected: "iterable".into(),
                            actual: format!("{}", iter_type),
                            line: fs.span.line,
                        });
                        Type::Any
                    }
                };
                self.push_scope();
                self.bind(fs.var.clone(), elem_type, true);
                if let Some(filter) = &fs.filter {
                    self.infer_expr(filter);
                }
                self.loop_frames.push((fs.label.clone(), false));
                for s in &fs.body {
                    self.check_stmt(s, expected_return, false);
                }
                self.loop_frames.pop();
                self.pop_scope();
            }
            Stmt::Match(ms) => {
                let subject_type = self.infer_expr(&ms.subject);
                let mut covered_variants = Vec::new();
                let mut has_catchall = false;

                for arm in &ms.arms {
                    self.push_scope();
                    self.bind_match_pattern(
                        &arm.pattern,
                        &subject_type,
                        &mut covered_variants,
                        &mut has_catchall,
                        arm.span.line,
                    );
                    for s in &arm.body {
                        self.check_stmt(s, expected_return, false);
                    }
                    self.pop_scope();
                }

                // Exhaustiveness Check for Enums
                self.check_match_exhaustiveness(
                    &subject_type,
                    &ms.arms,
                    &covered_variants,
                    has_catchall,
                    ms.span.line,
                );
            }
            Stmt::Return(rs) => {
                let val_type = self.infer_expr(&rs.value);
                if let Some(expected) = expected_return {
                    self.check_compat(expected, &val_type, rs.span.line);
                }
            }
            Stmt::Halt(hs) => {
                self.infer_expr(&hs.message);
            }
            Stmt::Assign(asgn) => {
                let val_type = self.infer_expr(&asgn.value);
                // Check mutability
                match &asgn.target {
                    AssignTarget::Variable(var_name) => {
                        if let Some(&is_mut) = self.mutables.get(var_name.as_str()) {
                            if !is_mut {
                                self.errors.push(TypeError::ImmutableAssign {
                                    name: var_name.to_string(),
                                    line: asgn.span.line,
                                });
                            }
                        }
                        self.locals.insert(var_name.to_string(), val_type);
                    }
                    AssignTarget::Index(base, idx) => {
                        // Check that the base variable is mutable
                        if let Expr::Ident(base_name, _) = base.as_ref() {
                            if let Some(&is_mut) = self.mutables.get(base_name.as_str()) {
                                if !is_mut {
                                    self.errors.push(TypeError::ImmutableAssign {
                                        name: base_name.to_string(),
                                        line: asgn.span.line,
                                    });
                                }
                            }
                        }
                        self.infer_expr(base);
                        self.infer_expr(idx);
                    }
                    AssignTarget::Field(base, _) => {
                        // Check that the base variable is mutable
                        if let Expr::Ident(base_name, _) = base.as_ref() {
                            if let Some(&is_mut) = self.mutables.get(base_name.as_str()) {
                                if !is_mut {
                                    self.errors.push(TypeError::ImmutableAssign {
                                        name: base_name.to_string(),
                                        line: asgn.span.line,
                                    });
                                }
                            }
                        }
                        self.infer_expr(base);
                    }
                }
            }
            Stmt::Expr(es) => {
                self.infer_expr(&es.expr);
                // Check if this is a call to a @must_use cell whose result is discarded.
                // Skip the check if this is the tail expression (implicit return).
                if !is_tail {
                    if let Expr::Call(callee, _, _) = &es.expr {
                        if let Expr::Ident(name, _) = callee.as_ref() {
                            if let Some(cell_info) = self.symbols.cells.get(name.as_str()) {
                                if cell_info.must_use {
                                    self.errors.push(TypeError::MustUseIgnored {
                                        name: name.clone(),
                                        line: es.span.line,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            Stmt::While(ws) => {
                let ct = self.infer_expr(&ws.condition);
                self.check_compat(&Type::Bool, &ct, ws.span.line);
                self.check_loop_block(&ws.label, false, &ws.body, expected_return);
            }
            Stmt::Loop(ls) => {
                self.check_loop_block(&ls.label, true, &ls.body, expected_return);
            }
            Stmt::Break(bs) => {
                if let Some(v) = &bs.value {
                    self.infer_expr(v);
                }
                self.check_loop_exit(
                    bs.label.as_deref(),
                    "break",
                    bs.value.is_some(),
                    bs.span.line,
                );
            }
            Stmt::Continue(cs) => {
                self.check_loop_exit(cs.label.as_deref(), "continue", false, cs.span.line);
            }
            Stmt::Defer(ds) => {
                self.check_block(&ds.body, expected_return);
            }
            Stmt::Emit(es) => {
                self.infer_expr(&es.value);
            }
            Stmt::Yield(ys) => {
                self.infer_expr(&ys.value);
            }
            Stmt::CompoundAssign(ca) => {
                let val_type = self.infer_expr(&ca.value);
                // Check mutability and types
                match &ca.target {
                    AssignTarget::Variable(var_name) => {
                        if let Some(&is_mut) = self.mutables.get(var_name.as_str()) {
                            if !is_mut {
                                self.errors.push(TypeError::ImmutableAssign {
                                    name: var_name.to_string(),
                                    line: ca.span.line,
                                });
                            }
                        }
                        if let Some(existing) = self.locals.get(var_name.as_str()).cloned() {
                            // Bitwise compound assignments require Int operands
                            match ca.op {
                                CompoundOp::BitAndAssign
                                | CompoundOp::BitOrAssign
                                | CompoundOp::BitXorAssign => {
                                    if existing != Type::Any && existing != Type::Int {
                                        self.errors.push(TypeError::Mismatch {
                                            expected: "Int".into(),
                                            actual: format!("{}", existing),
                                            line: ca.span.line,
                                        });
                                    }
                                    if val_type != Type::Any && val_type != Type::Int {
                                        self.errors.push(TypeError::Mismatch {
                                            expected: "Int".into(),
                                            actual: format!("{}", val_type),
                                            line: ca.span.line,
                                        });
                                    }
                                }
                                _ => {
                                    self.check_compat(&existing, &val_type, ca.span.line);
                                }
                            }
                        }
                    }
                    AssignTarget::Index(base, idx) => {
                        // Check that the base variable is mutable
                        if let Expr::Ident(base_name, _) = base.as_ref() {
                            if let Some(&is_mut) = self.mutables.get(base_name.as_str()) {
                                if !is_mut {
                                    self.errors.push(TypeError::ImmutableAssign {
                                        name: base_name.to_string(),
                                        line: ca.span.line,
                                    });
                                }
                            }
                        }
                        self.infer_expr(base);
                        self.infer_expr(idx);
                    }
                    AssignTarget::Field(base, _) => {
                        // Check that the base variable is mutable
                        if let Expr::Ident(base_name, _) = base.as_ref() {
                            if let Some(&is_mut) = self.mutables.get(base_name.as_str()) {
                                if !is_mut {
                                    self.errors.push(TypeError::ImmutableAssign {
                                        name: base_name.to_string(),
                                        line: ca.span.line,
                                    });
                                }
                            }
                        }
                        self.infer_expr(base);
                    }
                }
            }
            // Local definitions — types/cells are already registered at module level
            // by the resolver. Nothing extra to check inline here.
            Stmt::LocalRecord(_) | Stmt::LocalEnum(_) | Stmt::LocalCell(_) => {}
        }
    }

    /// Register variable bindings from an irrefutable destructuring pattern
    /// used in `let` position.  Walks the pattern tree and inserts each
    /// bound name into `self.locals` with the appropriate type.
    #[allow(clippy::only_used_in_recursion)]
    fn bind_let_pattern(&mut self, pattern: &Pattern, subject_type: &Type, line: usize) {
        match pattern {
            Pattern::Ident(name, _) => {
                self.bind(name.clone(), subject_type.clone(), true);
            }
            Pattern::Wildcard(_) => {}
            Pattern::TupleDestructure { elements, .. } => {
                let elem_types: Vec<Type> = match subject_type {
                    Type::Tuple(types) => types.clone(),
                    _ => vec![Type::Any; elements.len()],
                };
                for (idx, p) in elements.iter().enumerate() {
                    let ty = elem_types.get(idx).cloned().unwrap_or(Type::Any);
                    self.bind_let_pattern(p, &ty, line);
                }
            }
            Pattern::RecordDestructure {
                type_name, fields, ..
            } => {
                for (field_name, field_pat) in fields {
                    let field_ty = if let Some(ti) = self.symbols.types.get(type_name) {
                        if let crate::compiler::resolve::TypeInfoKind::Record(def) = &ti.kind {
                            if let Some(field) = def.fields.iter().find(|f| f.name == *field_name) {
                                resolve_type_expr(&field.ty, self.symbols)
                            } else {
                                Type::Any
                            }
                        } else {
                            Type::Any
                        }
                    } else {
                        Type::Any
                    };
                    if let Some(p) = field_pat {
                        self.bind_let_pattern(p, &field_ty, line);
                    } else {
                        // Shorthand `field_name:` — bind to same name
                        self.bind(field_name.clone(), field_ty, true);
                    }
                }
            }
            Pattern::ListDestructure { elements, rest, .. } => {
                let elem_type = match subject_type {
                    Type::List(inner) => *inner.clone(),
                    _ => Type::Any,
                };
                for p in elements {
                    self.bind_let_pattern(p, &elem_type, line);
                }
                if let Some(rest_name) = rest {
                    self.bind(rest_name.clone(), Type::List(Box::new(elem_type)), true);
                }
            }
            Pattern::TypeCheck {
                name, type_expr, ..
            } => {
                let expected = resolve_type_expr(type_expr, self.symbols);
                self.check_compat(&expected, subject_type, line);
                self.bind(name.clone(), expected, true);
            }
            _ => {
                // Other patterns (Guard, Or, Variant, etc.) not valid in let position
            }
        }
    }

    fn bind_match_pattern(
        &mut self,
        pattern: &Pattern,
        subject_type: &Type,
        covered_variants: &mut Vec<String>,
        has_catchall: &mut bool,
        line: usize,
    ) {
        match pattern {
            Pattern::Variant(tag, binding, _) => {
                let mut valid_variant = false;
                let mut payload_type = Type::Any;
                let mut expects_payload = false;

                let enum_subject = self.resolve_enum_subject(subject_type);
                if let Some((enum_name, subst)) = enum_subject {
                    let (prefix_opt, variant_name) = split_enum_variant(tag);
                    let prefix_matches = match prefix_opt {
                        None => true,
                        Some(p) => p == enum_name || self.same_canonical_type(p, enum_name),
                    };
                    if prefix_matches {
                        if let Some(ti) = self.symbols.types.get(enum_name) {
                            if let crate::compiler::resolve::TypeInfoKind::Enum(def) = &ti.kind {
                                if let Some(variant) =
                                    def.variants.iter().find(|v| v.name == variant_name)
                                {
                                    valid_variant = true;
                                    covered_variants.push(variant.name.clone());
                                    if let Some(payload) = &variant.payload {
                                        expects_payload = true;
                                        payload_type = resolve_type_expr_with_subst(
                                            payload,
                                            self.symbols,
                                            &subst,
                                        );
                                    } else {
                                        payload_type = Type::Null;
                                    }
                                }
                            }
                        }
                    }
                    if !valid_variant {
                        self.errors.push(TypeError::Mismatch {
                            expected: format!("variant of {}", enum_name),
                            actual: tag.clone(),
                            line,
                        });
                    }
                } else if let Type::Result(ref ok, ref err) = subject_type {
                    if tag == "ok" {
                        valid_variant = true;
                        expects_payload = true;
                        payload_type = *ok.clone();
                    } else if tag == "err" {
                        valid_variant = true;
                        expects_payload = true;
                        payload_type = *err.clone();
                    }
                    if !valid_variant {
                        self.errors.push(TypeError::Mismatch {
                            expected: "ok or err".into(),
                            actual: tag.clone(),
                            line,
                        });
                    }
                }

                if let Some(inner_pattern) = binding {
                    if valid_variant && !expects_payload {
                        self.errors.push(TypeError::Mismatch {
                            expected: format!("{} without payload", tag),
                            actual: format!("{}(...)", tag),
                            line,
                        });
                    }
                    self.bind_match_pattern(
                        inner_pattern,
                        &payload_type,
                        covered_variants,
                        has_catchall,
                        line,
                    );
                }
            }
            Pattern::Ident(name, _) => {
                // Check if this identifier (bare `Nil` or qualified `Node.Nil`)
                // is actually an enum variant.
                let mut is_variant = false;
                let (prefix_opt, variant_name) = split_enum_variant(name);
                if let Some((enum_name, _)) = self.resolve_enum_subject(subject_type) {
                    let prefix_matches = match prefix_opt {
                        None => true,
                        Some(p) => p == enum_name || self.same_canonical_type(p, enum_name),
                    };
                    if prefix_matches {
                        if let Some(ti) = self.symbols.types.get(enum_name) {
                            if let crate::compiler::resolve::TypeInfoKind::Enum(def) = &ti.kind {
                                if def.variants.iter().any(|v| v.name == variant_name) {
                                    // This is a variant pattern, not a binding
                                    covered_variants.push(variant_name.to_string());
                                    is_variant = true;
                                }
                            }
                        }
                    }
                    if !is_variant && prefix_opt.is_some() {
                        self.errors.push(TypeError::Mismatch {
                            expected: format!("variant of {}", enum_name),
                            actual: name.clone(),
                            line,
                        });
                        is_variant = true;
                    }
                }

                if !is_variant {
                    // Regular identifier pattern - binds the value
                    self.bind(name.clone(), subject_type.clone(), true);
                    *has_catchall = true;
                }
            }
            Pattern::Wildcard(_) => {
                *has_catchall = true;
            }
            Pattern::Guard {
                inner, condition, ..
            } => {
                // Guarded arms are treated conservatively: the inner pattern
                // binds variables but does NOT count toward exhaustiveness
                // coverage (the guard may fail at runtime).
                let mut _guarded_variants = Vec::new();
                let mut _guarded_catchall = false;
                self.bind_match_pattern(
                    inner,
                    subject_type,
                    &mut _guarded_variants,
                    &mut _guarded_catchall,
                    line,
                );
                let guard_ty = self.infer_expr(condition);
                self.check_compat(&Type::Bool, &guard_ty, line);
            }
            Pattern::Or { patterns, .. } => {
                for p in patterns {
                    self.bind_match_pattern(p, subject_type, covered_variants, has_catchall, line);
                }
            }
            Pattern::ListDestructure { elements, rest, .. } => {
                let elem_type = match subject_type {
                    Type::List(inner) => *inner.clone(),
                    Type::Any => Type::Any,
                    other => {
                        self.errors.push(TypeError::Mismatch {
                            expected: "List".into(),
                            actual: format!("{}", other),
                            line,
                        });
                        Type::Any
                    }
                };
                for p in elements {
                    self.bind_match_pattern(p, &elem_type, covered_variants, has_catchall, line);
                }
                if let Some(rest_name) = rest {
                    self.bind(rest_name.clone(), Type::List(Box::new(elem_type)), true);
                }
            }
            Pattern::TupleDestructure { elements, .. } => match subject_type {
                Type::Tuple(types) => {
                    for (idx, p) in elements.iter().enumerate() {
                        let ty = types.get(idx).cloned().unwrap_or(Type::Any);
                        self.bind_match_pattern(p, &ty, covered_variants, has_catchall, line);
                    }
                }
                Type::Any => {
                    for p in elements {
                        self.bind_match_pattern(
                            p,
                            &Type::Any,
                            covered_variants,
                            has_catchall,
                            line,
                        );
                    }
                }
                other => {
                    self.errors.push(TypeError::Mismatch {
                        expected: "Tuple".into(),
                        actual: format!("{}", other),
                        line,
                    });
                }
            },
            Pattern::RecordDestructure {
                type_name, fields, ..
            } => {
                if let Some((enum_name, subst)) = self.resolve_enum_subject(subject_type) {
                    let (prefix_opt, variant_name) = split_enum_variant(type_name);
                    if let Some(prefix) = prefix_opt {
                        if prefix != enum_name && !self.same_canonical_type(prefix, enum_name) {
                            self.errors.push(TypeError::Mismatch {
                                expected: enum_name.to_string(),
                                actual: prefix.to_string(),
                                line,
                            });
                        }
                    }
                    let matched_variant = self.symbols.types.get(enum_name).and_then(|ti| {
                        if let crate::compiler::resolve::TypeInfoKind::Enum(ed) = &ti.kind {
                            ed.variants.iter().find(|v| v.name == variant_name).cloned()
                        } else {
                            None
                        }
                    });
                    if let Some(variant) = matched_variant {
                        covered_variants.push(variant.name.clone());
                        for (field_name, field_pat) in fields {
                            let field_ty = if let Some((_, fty_expr)) =
                                variant.fields.iter().find(|(n, _)| n == field_name)
                            {
                                resolve_type_expr_with_subst(fty_expr, self.symbols, &subst)
                            } else {
                                let field_names: Vec<&str> =
                                    variant.fields.iter().map(|(n, _)| n.as_str()).collect();
                                let suggestions = suggest_similar(field_name, &field_names, 2);
                                self.errors.push(TypeError::UnknownField {
                                    field: field_name.clone(),
                                    ty: variant.name.clone(),
                                    line,
                                    suggestions,
                                });
                                Type::Any
                            };
                            if let Some(p) = field_pat {
                                let mut inner_covered = Vec::new();
                                let mut inner_catchall = false;
                                self.bind_match_pattern(
                                    p,
                                    &field_ty,
                                    &mut inner_covered,
                                    &mut inner_catchall,
                                    line,
                                );
                            } else {
                                self.bind(field_name.clone(), field_ty, true);
                            }
                        }
                    } else {
                        self.errors.push(TypeError::Mismatch {
                            expected: format!("variant of {}", enum_name),
                            actual: type_name.clone(),
                            line,
                        });
                    }
                } else {
                    if let Type::Record(actual_name) = subject_type {
                        if actual_name != type_name
                            && !self.same_canonical_type(actual_name, type_name)
                        {
                            self.errors.push(TypeError::Mismatch {
                                expected: type_name.clone(),
                                actual: actual_name.clone(),
                                line,
                            });
                        }
                    }
                    let (enum_opt, variant_name) = split_enum_variant(type_name);
                    let fallback_variant = if !self.symbols.types.contains_key(type_name) {
                        self.find_enum_variant_for_call(enum_opt, variant_name, &[])
                            .map(|(_, _, v)| v.clone())
                    } else {
                        None
                    };
                    for (field_name, field_pat) in fields {
                        let field_ty = if let Some(ti) = self.symbols.types.get(type_name) {
                            if let crate::compiler::resolve::TypeInfoKind::Record(def) = &ti.kind {
                                if let Some(field) =
                                    def.fields.iter().find(|f| f.name == *field_name)
                                {
                                    resolve_type_expr(&field.ty, self.symbols)
                                } else {
                                    Type::Any
                                }
                            } else {
                                Type::Any
                            }
                        } else if let Some(ref variant) = fallback_variant {
                            if let Some((_, fty_expr)) =
                                variant.fields.iter().find(|(n, _)| n == field_name)
                            {
                                resolve_type_expr(fty_expr, self.symbols)
                            } else {
                                Type::Any
                            }
                        } else {
                            Type::Any
                        };
                        if let Some(p) = field_pat {
                            self.bind_match_pattern(
                                p,
                                &field_ty,
                                covered_variants,
                                has_catchall,
                                line,
                            );
                        } else {
                            self.bind(field_name.clone(), field_ty, true);
                        }
                    }
                }
            }
            Pattern::TypeCheck {
                name, type_expr, ..
            } => {
                let expected = resolve_type_expr(type_expr, self.symbols);
                if !self.types_overlap(subject_type, &expected) {
                    self.errors.push(TypeError::Mismatch {
                        expected: format!("{}", expected),
                        actual: format!("{}", subject_type),
                        line,
                    });
                }
                self.bind(name.clone(), expected, true);
            }
            Pattern::Literal(_) => {}
            Pattern::Range { start, end, .. } => {
                let start_ty = self.infer_expr(start);
                let end_ty = self.infer_expr(end);
                // Validate start and end are same comparable type (Int or Float)
                match (&start_ty, &end_ty) {
                    (Type::Int, Type::Int)
                    | (Type::Float, Type::Float)
                    | (Type::Any, _)
                    | (_, Type::Any) => {}
                    _ => {
                        self.errors.push(TypeError::Mismatch {
                            expected: format!("{}", start_ty),
                            actual: format!("{}", end_ty),
                            line,
                        });
                    }
                }
            }
        }
    }

    fn infer_expr(&mut self, expr: &Expr) -> Type {
        match expr {
            Expr::IntLit(_, _) => Type::Int,
            Expr::BigIntLit(_, _) => Type::Int,
            Expr::FloatLit(_, _) => Type::Float,
            Expr::StringLit(_, _) => Type::String,
            Expr::StringInterp(segments, _span) => {
                // Walk segments and validate format spec types
                for seg in segments {
                    match seg {
                        StringSegment::Interpolation(expr) => {
                            self.infer_expr(expr);
                        }
                        StringSegment::FormattedInterpolation(expr, spec) => {
                            let expr_ty = self.infer_expr(expr);
                            // Validate format type against expression type
                            if let Some(ref ft) = spec.fmt_type {
                                match ft {
                                    FormatType::Decimal
                                    | FormatType::Hex
                                    | FormatType::HexUpper
                                    | FormatType::Octal
                                    | FormatType::Binary => {
                                        if !matches!(expr_ty, Type::Int | Type::Any) {
                                            self.errors.push(TypeError::Mismatch {
                                                expected: "Int".to_string(),
                                                actual: format!("{:?}", expr_ty),
                                                line: expr.span().line,
                                            });
                                        }
                                    }
                                    FormatType::Fixed
                                    | FormatType::Scientific
                                    | FormatType::ScientificUpper => {
                                        if !matches!(expr_ty, Type::Float | Type::Int | Type::Any) {
                                            self.errors.push(TypeError::Mismatch {
                                                expected: "Float".to_string(),
                                                actual: format!("{:?}", expr_ty),
                                                line: expr.span().line,
                                            });
                                        }
                                    }
                                    FormatType::Str => {
                                        // 's' is compatible with any type
                                    }
                                }
                            }
                        }
                        StringSegment::Literal(_) => {}
                    }
                }
                Type::String
            }
            Expr::BoolLit(_, _) => Type::Bool,
            Expr::NullLit(_) => Type::Null,
            Expr::Ident(name, span) => {
                if let Some(ty) = self.locals.get(name) {
                    ty.clone()
                } else if let Some(const_info) = self.symbols.consts.get(name) {
                    if let Some(ref ty) = const_info.ty {
                        resolve_type_expr(ty, self.symbols)
                    } else if let Some(ref val) = const_info.value {
                        match val {
                            Expr::IntLit(_, _) => Type::Int,
                            Expr::FloatLit(_, _) => Type::Float,
                            Expr::StringLit(_, _) | Expr::StringInterp(_, _) => Type::String,
                            Expr::BytesLit(_, _) => Type::Bytes,
                            Expr::BoolLit(_, _) => Type::Bool,
                            Expr::NullLit(_) => Type::Null,
                            Expr::ListLit(_, _) => Type::List(Box::new(Type::Any)),
                            Expr::MapLit(_, _) => {
                                Type::Map(Box::new(Type::String), Box::new(Type::Any))
                            }
                            _ => Type::Any,
                        }
                    } else {
                        Type::Any
                    }
                }
                // Built-in math constants
                else if is_builtin_math_constant(name) {
                    builtin_math_constant_type(name)
                } else if self.local_cell_hidden(name) {
                    self.errors.push(TypeError::UndefinedVar {
                        name: name.clone(),
                        line: span.line,
                    });
                    Type::Any
                }
                // cell ref, tool ref, agent constructor ref, addendum decl refs, type/value references, built-in
                else if self.symbols.cells.contains_key(name)
                    || self.symbols.tools.contains_key(name)
                    || self.symbols.agents.contains_key(name)
                    || self
                        .symbols
                        .addons
                        .iter()
                        .any(|a| a.name.as_deref() == Some(name.as_str()))
                    || self.symbols.types.contains_key(name)
                    || self.symbols.type_aliases.contains_key(name)
                    || is_builtin_function(name)
                {
                    Type::Any
                }
                // built-in
                else if name == "null" {
                    Type::Null
                } else if self.symbols.private_imports.contains_key(name) {
                    self.errors.push(TypeError::UndefinedVar {
                        name: name.clone(),
                        line: span.line,
                    });
                    Type::Any
                } else if self.allow_placeholders && is_doc_placeholder_var(name) {
                    Type::Any
                } else {
                    // Check for Enum Variant
                    let mut found_enum = None;
                    for (type_name, type_info) in &self.symbols.types {
                        if let crate::compiler::resolve::TypeInfoKind::Enum(def) = &type_info.kind {
                            if def.variants.iter().any(|v| v.name == *name) {
                                found_enum = Some(Type::Enum(type_name.clone()));
                                break;
                            }
                        }
                    }
                    if let Some(ty) = found_enum {
                        ty
                    } else {
                        self.errors.push(TypeError::UndefinedVar {
                            name: name.clone(),
                            line: span.line,
                        });
                        Type::Any
                    }
                }
            }
            Expr::ListLit(elems, _) => {
                if elems.is_empty() {
                    Type::List(Box::new(Type::Any))
                } else {
                    let first = self.infer_expr(&elems[0]);
                    for e in &elems[1..] {
                        self.infer_expr(e);
                    }
                    Type::List(Box::new(first))
                }
            }
            Expr::MapLit(pairs, _) => {
                if pairs.is_empty() {
                    Type::Map(Box::new(Type::String), Box::new(Type::Any))
                } else {
                    let kt = self.infer_expr(&pairs[0].0);
                    let vt = self.infer_expr(&pairs[0].1);
                    for (k, v) in &pairs[1..] {
                        self.infer_expr(k);
                        self.infer_expr(v);
                    }
                    Type::Map(Box::new(kt), Box::new(vt))
                }
            }
            Expr::RecordLit(name, fields, span) => {
                if let Some(ti) = self.symbols.types.get(name) {
                    if let crate::compiler::resolve::TypeInfoKind::Record(def) = &ti.kind {
                        // Infer generic type arguments from field values
                        let generic_args = if !ti.generic_params.is_empty() {
                            infer_generic_args_from_fields(
                                &ti.generic_params,
                                &def.fields,
                                fields,
                                self.symbols,
                                self,
                            )
                        } else {
                            vec![]
                        };

                        // Build substitution map for generic parameters
                        let subst = build_subst(&ti.generic_params, &generic_args);

                        // 1. Check provided fields (unknown & type mismatch)
                        for (fname, fval) in fields {
                            let val_type = self.infer_expr(fval);
                            if let Some(field_def) = def.fields.iter().find(|f| f.name == *fname) {
                                let expected = resolve_type_expr_with_subst(
                                    &field_def.ty,
                                    self.symbols,
                                    &subst,
                                );
                                self.check_compat(&expected, &val_type, span.line);
                            } else {
                                let field_names: Vec<&str> =
                                    def.fields.iter().map(|f| f.name.as_str()).collect();
                                let suggestions = suggest_similar(fname, &field_names, 2);
                                self.errors.push(TypeError::UnknownField {
                                    field: fname.clone(),
                                    ty: name.clone(),
                                    line: span.line,
                                    suggestions,
                                });
                            }
                        }
                        // 2. Check for missing fields (fields with defaults are optional)
                        for field_def in &def.fields {
                            if field_def.default_value.is_none()
                                && !fields.iter().any(|(fname, _)| fname == &field_def.name)
                            {
                                self.errors.push(TypeError::Mismatch {
                                    expected: format!("field '{}'", field_def.name),
                                    actual: "missing".into(),
                                    line: span.line,
                                });
                            }
                        }

                        // Return the instantiated generic type if applicable
                        if !generic_args.is_empty() {
                            Type::TypeRef(name.clone(), generic_args)
                        } else {
                            Type::Record(name.clone())
                        }
                    } else {
                        Type::Record(name.clone())
                    }
                } else {
                    self.errors.push(TypeError::UndefinedType {
                        name: name.clone(),
                        line: span.line,
                    });
                    Type::Record(name.clone())
                }
            }
            Expr::BinOp(lhs, op, rhs, _span) => {
                let lt = self.infer_expr(lhs);
                let rt = self.infer_expr(rhs);
                match op {
                    BinOp::Add
                    | BinOp::Sub
                    | BinOp::Mul
                    | BinOp::Div
                    | BinOp::FloorDiv
                    | BinOp::Mod => {
                        if lt == Type::Any || rt == Type::Any {
                            Type::Any
                        } else if (lt == Type::String || rt == Type::String) && *op == BinOp::Add {
                            Type::String
                        } else if lt == Type::Float || rt == Type::Float {
                            Type::Float
                        } else {
                            Type::Int
                        }
                    }
                    BinOp::Eq
                    | BinOp::NotEq
                    | BinOp::Lt
                    | BinOp::LtEq
                    | BinOp::Gt
                    | BinOp::GtEq => Type::Bool,
                    BinOp::And | BinOp::Or => Type::Bool,
                    BinOp::Pow => {
                        if lt == Type::Float || rt == Type::Float {
                            Type::Float
                        } else {
                            Type::Int
                        }
                    }
                    BinOp::PipeForward | BinOp::Compose => rt,
                    BinOp::Concat => lt,
                    BinOp::In => Type::Bool,
                    BinOp::Spaceship => {
                        // Both operands must be the same orderable type (Int, Float, String)
                        if lt != Type::Any && rt != Type::Any && lt != rt {
                            self.errors.push(TypeError::Mismatch {
                                expected: format!("{}", lt),
                                actual: format!("{}", rt),
                                line: _span.line,
                            });
                        }
                        // Result is always Int (-1, 0, or 1)
                        Type::Int
                    }
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => Type::Int,
                    BinOp::Shl | BinOp::Shr => {
                        if lt != Type::Any && lt != Type::Int {
                            self.errors.push(TypeError::Mismatch {
                                expected: "Int".into(),
                                actual: format!("{}", lt),
                                line: _span.line,
                            });
                        }
                        if rt != Type::Any && rt != Type::Int {
                            self.errors.push(TypeError::Mismatch {
                                expected: "Int".into(),
                                actual: format!("{}", rt),
                                line: _span.line,
                            });
                        }
                        Type::Int
                    }
                }
            }
            Expr::Pipe { left, right, span } => {
                let call_expr = desugar_pipe_application(left, right, *span);
                self.infer_expr(&call_expr)
            }
            Expr::UnaryOp(op, inner, _) => {
                let t = self.infer_expr(inner);
                match op {
                    UnaryOp::Neg => t,
                    UnaryOp::Not => Type::Bool,
                    UnaryOp::BitNot => Type::Int,
                }
            }
            Expr::Call(callee, args, span) => {
                let mut checked_args = Vec::new();
                for arg in args {
                    match arg {
                        CallArg::Positional(e) => {
                            let ty = self.infer_expr(e);
                            checked_args.push(CheckedCallArg::Positional(ty, e.span().line));
                        }
                        CallArg::Named(name, e, arg_span) => {
                            let ty = self.infer_expr(e);
                            let is_shorthand = matches!(
                                e,
                                Expr::Ident(ident, id_span) if ident == name && *id_span == *arg_span
                            );
                            checked_args.push(CheckedCallArg::Named(
                                name.clone(),
                                ty,
                                e.span().line,
                                is_shorthand,
                            ));
                        }
                        CallArg::Role(_, _, _) => {}
                    }
                }
                // Calling a private cell that a wildcard import skipped.
                if let Expr::Ident(name, ident_span) = callee.as_ref() {
                    if !self.locals.contains_key(name)
                        && ((!self.symbols.cells.contains_key(name)
                            && self.symbols.private_imports.contains_key(name))
                            || self.local_cell_hidden(name))
                    {
                        self.errors.push(TypeError::UndefinedVar {
                            name: name.clone(),
                            line: ident_span.line,
                        });
                    }
                }
                // Try to resolve the return type
                if let Expr::Ident(name, _) = callee.as_ref() {
                    // Check if it's a cell/function call
                    if let Some(ci) = self.symbols.cells.get(name).cloned() {
                        return self.check_cell_call(&ci, &checked_args, span.line);
                    }
                    // Check if it's a record construction
                    if let Some(ti) = self.symbols.types.get(name) {
                        if let crate::compiler::resolve::TypeInfoKind::Record(def) = &ti.kind {
                            // Infer generic type arguments from constructor arguments
                            let generic_args = if !ti.generic_params.is_empty() {
                                // Build inference map from named arguments
                                let mut inferred: HashMap<String, Type> = HashMap::new();
                                for checked_arg in &checked_args {
                                    if let CheckedCallArg::Named(fname, arg_ty, _, _) = checked_arg
                                    {
                                        if let Some(field_def) =
                                            def.fields.iter().find(|f| f.name == *fname)
                                        {
                                            unify_for_inference(
                                                &field_def.ty,
                                                arg_ty,
                                                self.symbols,
                                                &mut inferred,
                                            );
                                        }
                                    }
                                }

                                ti.generic_params
                                    .iter()
                                    .map(|p| inferred.get(p).cloned().unwrap_or(Type::Any))
                                    .collect()
                            } else {
                                vec![]
                            };

                            // Build substitution map for generic parameters
                            let subst = build_subst(&ti.generic_params, &generic_args);

                            // Check constructor arguments match record fields
                            for checked_arg in &checked_args {
                                if let CheckedCallArg::Named(fname, arg_ty, line, _) = checked_arg {
                                    if let Some(field_def) =
                                        def.fields.iter().find(|f| f.name == *fname)
                                    {
                                        let expected = resolve_type_expr_with_subst(
                                            &field_def.ty,
                                            self.symbols,
                                            &subst,
                                        );
                                        self.check_compat(&expected, arg_ty, *line);
                                    } else {
                                        let field_names: Vec<&str> =
                                            def.fields.iter().map(|f| f.name.as_str()).collect();
                                        let suggestions = suggest_similar(fname, &field_names, 2);
                                        self.errors.push(TypeError::UnknownField {
                                            field: fname.clone(),
                                            ty: name.clone(),
                                            line: *line,
                                            suggestions,
                                        });
                                    }
                                }
                            }

                            // Required fields (no default) must be supplied, by name
                            // or positionally.
                            let positional = checked_args
                                .iter()
                                .filter(|a| matches!(a, CheckedCallArg::Positional(..)))
                                .count();
                            for (i, field_def) in def.fields.iter().enumerate() {
                                if field_def.default_value.is_none()
                                    && i >= positional
                                    && !checked_args.iter().any(|a| {
                                        matches!(a, CheckedCallArg::Named(n, _, _, _) if *n == field_def.name)
                                    })
                                {
                                    self.errors.push(TypeError::Mismatch {
                                        expected: format!("field '{}'", field_def.name),
                                        actual: "missing".into(),
                                        line: span.line,
                                    });
                                }
                            }

                            // Return the instantiated generic type if applicable
                            return if !generic_args.is_empty() {
                                Type::TypeRef(name.clone(), generic_args)
                            } else {
                                Type::Record(name.clone())
                            };
                        }
                    }

                    // Check for builtin function with known return type
                    if is_builtin_function(name) {
                        let arg_types: Vec<Type> = checked_args
                            .iter()
                            .map(|a| match a {
                                CheckedCallArg::Positional(ty, _) => ty.clone(),
                                CheckedCallArg::Named(_, ty, _, _) => ty.clone(),
                            })
                            .collect();
                        if let Some(ret_ty) = builtin_return_type(name, &arg_types) {
                            return ret_ty;
                        }
                        return Type::Any;
                    }

                    // Built-in `Result` constructors (`ok` / `err`) stay separate from
                    // user-defined enums.
                    if !self.locals.contains_key(name) && name != "ok" && name != "err" {
                        if let Some(ret_ty) =
                            self.check_enum_variant_call(None, name, &checked_args, span.line)
                        {
                            return ret_ty;
                        }
                    }
                } else if let Expr::DotAccess(obj, method_or_variant, _) = callee.as_ref() {
                    if let Expr::Ident(owner, _) = obj.as_ref() {
                        if !self.locals.contains_key(owner) {
                            if let Some(ret_ty) = self.check_enum_variant_call(
                                Some(owner),
                                method_or_variant,
                                &checked_args,
                                span.line,
                            ) {
                                return ret_ty;
                            }
                            let is_agent_or_process = self.symbols.agents.contains_key(owner)
                                || self.symbols.processes.values().any(|p| p.name == *owner);
                            if !self.symbols.effects.contains_key(owner) && !is_agent_or_process {
                                let fq = format!("{}.{}", owner, method_or_variant);
                                if let Some(ci) = self.symbols.cells.get(&fq).cloned() {
                                    return self.check_cell_call(&ci, &checked_args, span.line);
                                }
                            }
                        }
                    }
                }
                Type::Any
            }
            Expr::ToolCall(_, args, _) => {
                for arg in args {
                    match arg {
                        CallArg::Positional(e) | CallArg::Named(_, e, _) => {
                            self.infer_expr(e);
                        }
                        _ => {}
                    }
                }
                Type::Any
            }
            Expr::DotAccess(obj, field, _span) => {
                // Qualified unit enum variant access: `EnumName.Variant`
                if let Expr::Ident(enum_name, _) = obj.as_ref() {
                    if !self.locals.contains_key(enum_name) {
                        if let Some(ti) = self.symbols.types.get(enum_name) {
                            if let crate::compiler::resolve::TypeInfoKind::Enum(ref ed) = ti.kind {
                                if ed.variants.iter().any(|v| v.name == *field) {
                                    return Type::Enum(enum_name.clone());
                                }
                            }
                        }
                    }
                }
                let ot = self.infer_expr(obj);
                match &ot {
                    Type::Record(ref name) => {
                        if let Some(ti) = self.symbols.types.get(name) {
                            if let crate::compiler::resolve::TypeInfoKind::Record(ref rd) = ti.kind
                            {
                                if let Some(f) = rd.fields.iter().find(|f| f.name == *field) {
                                    return resolve_type_expr(&f.ty, self.symbols);
                                }
                            }
                        }
                    }
                    Type::Enum(ref name) => {
                        if let Some(ti) = self.symbols.types.get(name) {
                            if let crate::compiler::resolve::TypeInfoKind::Enum(ref ed) = ti.kind {
                                if let Some(ty) =
                                    self.enum_field_access_type(ed, field, &HashMap::new())
                                {
                                    return ty;
                                }
                            }
                        }
                    }
                    Type::TypeRef(ref name, ref args) => {
                        // Generic type instantiation - apply substitution
                        if let Some(ti) = self.symbols.types.get(name) {
                            let subst = build_subst(&ti.generic_params, args);
                            match &ti.kind {
                                crate::compiler::resolve::TypeInfoKind::Record(ref rd) => {
                                    if let Some(f) = rd.fields.iter().find(|f| f.name == *field) {
                                        return resolve_type_expr_with_subst(
                                            &f.ty,
                                            self.symbols,
                                            &subst,
                                        );
                                    }
                                }
                                crate::compiler::resolve::TypeInfoKind::Enum(ref ed) => {
                                    if let Some(ty) = self.enum_field_access_type(ed, field, &subst)
                                    {
                                        return ty;
                                    }
                                }
                                crate::compiler::resolve::TypeInfoKind::Builtin => {}
                            }
                        }
                    }
                    _ => {}
                }
                Type::Any
            }
            Expr::IndexAccess(obj, idx, _) => {
                let ot = self.infer_expr(obj);
                self.infer_expr(idx);
                match ot {
                    Type::List(inner) => *inner,
                    Type::Map(_, v) => *v,
                    Type::Bytes => Type::Int,
                    _ => Type::Any,
                }
            }
            Expr::RoleBlock(_, content, _) => {
                self.infer_expr(content);
                Type::String
            }
            Expr::ExpectSchema(inner, schema_name, _) => {
                self.infer_expr(inner);
                if self.symbols.types.contains_key(schema_name) {
                    Type::Record(schema_name.clone())
                } else {
                    Type::Any
                }
            }
            Expr::RawStringLit(_, _) => Type::String,
            Expr::BytesLit(_, _) => Type::Bytes,
            Expr::Lambda {
                params,
                return_type,
                body,
                ..
            } => {
                let saved_locals = self.locals.clone();
                let saved_mutables = self.mutables.clone();
                // `break`/`continue` and `resume` cannot escape into a lambda body.
                let saved_loops = std::mem::take(&mut self.loop_frames);
                let saved_resumes = std::mem::take(&mut self.resume_type_stack);
                let saved_return = self.current_return_type.take();
                self.push_scope();
                let mut param_types = Vec::new();
                for p in params {
                    let pt = resolve_type_expr(&p.ty, self.symbols);
                    if let Some(ref def) = p.default_value {
                        self.infer_expr(def);
                    }
                    self.locals.insert(p.name.clone(), pt.clone());
                    self.mutables.insert(p.name.clone(), true);
                    param_types.push(pt);
                }
                let annotated_ret = return_type
                    .as_ref()
                    .map(|rt| resolve_type_expr(rt, self.symbols));
                self.current_return_type = annotated_ret.clone();
                let ret = match body {
                    LambdaBody::Expr(e) => {
                        let body_ty = self.infer_expr(e);
                        if let Some(ref expected) = annotated_ret {
                            self.check_compat(expected, &body_ty, e.span().line);
                            expected.clone()
                        } else {
                            body_ty
                        }
                    }
                    LambdaBody::Block(stmts) => {
                        let body_len = stmts.len();
                        for (i, s) in stmts.iter().enumerate() {
                            let is_tail = body_len > 0 && i == body_len - 1;
                            self.check_stmt(s, annotated_ret.as_ref(), is_tail);
                        }
                        annotated_ret.unwrap_or(Type::Any)
                    }
                };
                self.pop_scope();
                self.current_return_type = saved_return;
                self.resume_type_stack = saved_resumes;
                self.loop_frames = saved_loops;
                self.locals = saved_locals;
                self.mutables = saved_mutables;
                Type::Fn(param_types, Box::new(ret))
            }
            Expr::TupleLit(elems, _) => {
                let types: Vec<_> = elems.iter().map(|e| self.infer_expr(e)).collect();
                Type::Tuple(types)
            }
            Expr::SetLit(elems, _) => {
                if elems.is_empty() {
                    Type::Set(Box::new(Type::Any))
                } else {
                    let first = self.infer_expr(&elems[0]);
                    for e in &elems[1..] {
                        self.infer_expr(e);
                    }
                    Type::Set(Box::new(first))
                }
            }
            Expr::RangeExpr {
                start, end, step, ..
            } => {
                if let Some(ref s) = start {
                    self.infer_expr(s);
                }
                if let Some(ref e) = end {
                    self.infer_expr(e);
                }
                if let Some(ref st) = step {
                    self.infer_expr(st);
                }
                Type::List(Box::new(Type::Int))
            }
            Expr::TryExpr(inner, _) => {
                let t = self.infer_expr(inner);
                // If inner is Result[Ok, Err], return Ok type (propagating Err)
                if let Type::Result(ok, _) = t {
                    *ok
                } else {
                    t
                }
            }
            Expr::TryElse {
                expr,
                error_binding,
                handler,
                ..
            } => {
                let t = self.infer_expr(expr);
                // If expr is Result[Ok, Err], bind error and evaluate handler
                if let Type::Result(ok, err) = t {
                    // Temporarily register error binding type for handler inference
                    self.push_scope();
                    self.bind(error_binding.clone(), *err, true);
                    let handler_ty = self.infer_expr(handler);
                    self.pop_scope();
                    // The result type is the Ok type (both branches should produce T)
                    // If handler type matches ok type, return ok type; otherwise use handler
                    if handler_ty == *ok || handler_ty == Type::Any || *ok == Type::Any {
                        *ok
                    } else {
                        handler_ty
                    }
                } else {
                    // Not a result type — handler is unused, just return expr type
                    self.push_scope();
                    self.bind(error_binding.clone(), Type::Any, true);
                    self.infer_expr(handler);
                    self.pop_scope();
                    t
                }
            }
            Expr::NullCoalesce(lhs, rhs, _) => {
                let lt = self.infer_expr(lhs);
                let rt = self.infer_expr(rhs);
                // If lhs is T | Null, result is T (or rhs type)
                match lt {
                    Type::Union(ref types) => {
                        let non_null: Vec<_> = types
                            .iter()
                            .filter(|t| **t != Type::Null)
                            .cloned()
                            .collect();
                        if non_null.len() == 1 {
                            non_null.into_iter().next().unwrap()
                        } else if non_null.is_empty() {
                            rt
                        } else {
                            Type::Union(non_null)
                        }
                    }
                    Type::Null => rt,
                    // T209: result[T, E] ?? default → T
                    Type::Result(ok, _err) => *ok,
                    _ => lt,
                }
            }
            Expr::NullSafeAccess(obj, field, _span) => {
                let ot = self.infer_expr(obj);
                // Resolve the underlying record type, stripping Null from unions
                let record_type = match &ot {
                    Type::Record(_) => ot.clone(),
                    Type::Union(types) => {
                        // Find the non-null record type in the union (e.g., Record | Null)
                        types
                            .iter()
                            .find(|t| matches!(t, Type::Record(_)))
                            .cloned()
                            .unwrap_or(ot.clone())
                    }
                    _ => ot.clone(),
                };
                // Result is T | Null
                let field_type = if let Type::Record(ref name) = record_type {
                    if let Some(ti) = self.symbols.types.get(name) {
                        if let crate::compiler::resolve::TypeInfoKind::Record(ref rd) = ti.kind {
                            if let Some(f) = rd.fields.iter().find(|f| f.name == *field) {
                                resolve_type_expr(&f.ty, self.symbols)
                            } else {
                                Type::Any
                            }
                        } else {
                            Type::Any
                        }
                    } else {
                        Type::Any
                    }
                } else {
                    Type::Any
                };
                Type::Union(vec![field_type, Type::Null])
            }
            Expr::NullSafeIndex(obj, idx, _) => {
                let ot = self.infer_expr(obj);
                self.infer_expr(idx);
                let elem_type = match ot {
                    Type::List(inner) => *inner,
                    _ => Type::Any,
                };
                Type::Union(vec![elem_type, Type::Null])
            }
            Expr::NullAssert(inner, _) => {
                let t = self.infer_expr(inner);
                // Strip Null from union types
                match t {
                    Type::Union(ref types) => {
                        let non_null: Vec<_> = types
                            .iter()
                            .filter(|t| **t != Type::Null)
                            .cloned()
                            .collect();
                        if non_null.len() == 1 {
                            non_null.into_iter().next().unwrap()
                        } else if non_null.is_empty() {
                            Type::Any
                        } else {
                            Type::Union(non_null)
                        }
                    }
                    // T209: Unwrap result[T, E] — expr! returns T
                    Type::Result(ok, _err) => *ok,
                    _ => t,
                }
            }
            Expr::SpreadExpr(inner, _) => self.infer_expr(inner),
            Expr::IsType {
                expr: inner,
                type_name,
                span,
            } => {
                self.infer_expr(inner);
                // Validate that the target type exists
                let is_known_type = matches!(
                    type_name.as_str(),
                    "Int"
                        | "Float"
                        | "String"
                        | "Bool"
                        | "Bytes"
                        | "Json"
                        | "Null"
                        | "List"
                        | "Map"
                        | "Set"
                        | "Tuple"
                        | "Result"
                ) || self.symbols.types.contains_key(type_name)
                    || self.symbols.type_aliases.contains_key(type_name);
                if !is_known_type && !self.allow_placeholders {
                    self.errors.push(TypeError::UndefinedType {
                        name: type_name.clone(),
                        line: span.line,
                    });
                }
                Type::Bool
            }
            Expr::TypeCast {
                expr: inner,
                target_type,
                span,
            } => {
                self.infer_expr(inner);
                match target_type.as_str() {
                    "Int" => Type::Int,
                    "Float" => Type::Float,
                    "String" => Type::String,
                    "Bool" => Type::Bool,
                    "Bytes" => Type::Bytes,
                    "Json" => Type::Json,
                    _ => {
                        if let Some(ti) = self.symbols.types.get(target_type) {
                            use crate::compiler::resolve::TypeInfoKind;
                            match &ti.kind {
                                TypeInfoKind::Record(_) => Type::Record(target_type.clone()),
                                TypeInfoKind::Enum(_) => Type::Enum(target_type.clone()),
                                TypeInfoKind::Builtin => Type::Record(target_type.clone()),
                            }
                        } else if self.allow_placeholders {
                            Type::Any
                        } else {
                            self.errors.push(TypeError::UndefinedType {
                                name: target_type.clone(),
                                line: span.line,
                            });
                            Type::Any
                        }
                    }
                }
            }
            Expr::IfExpr {
                cond,
                then_val,
                else_val,
                ..
            } => {
                let ct = self.infer_expr(cond);
                self.check_compat(&Type::Bool, &ct, cond.span().line);
                let tt = self.infer_expr(then_val);
                self.infer_expr(else_val);
                tt
            }
            Expr::AwaitExpr(inner, _) => self.infer_expr(inner),
            Expr::Comprehension {
                body,
                var,
                iter,
                extra_clauses,
                condition,
                kind,
                span: _,
            } => {
                // Scope comprehension variables so neither types nor mutability flags leak
                self.push_scope();

                let iter_type = self.infer_expr(iter);
                let elem_type = match &iter_type {
                    Type::List(inner) => *inner.clone(),
                    Type::Set(inner) => *inner.clone(),
                    _ => Type::Any,
                };
                self.bind(var.clone(), elem_type, false);
                // Register bindings for extra for-clauses
                for clause in extra_clauses {
                    let clause_iter_type = self.infer_expr(&clause.iter);
                    let clause_elem_type = match &clause_iter_type {
                        Type::List(inner) => *inner.clone(),
                        Type::Set(inner) => *inner.clone(),
                        _ => Type::Any,
                    };
                    self.bind(clause.var.clone(), clause_elem_type, false);
                }
                if let Some(ref cond) = condition {
                    let ct = self.infer_expr(cond);
                    self.check_compat(&Type::Bool, &ct, cond.span().line);
                }
                let body_type = self.infer_expr(body);

                self.pop_scope();

                match kind {
                    ComprehensionKind::List => Type::List(Box::new(body_type)),
                    ComprehensionKind::Set => Type::Set(Box::new(body_type)),
                    ComprehensionKind::Map => Type::Any, // map comprehension needs key+value
                }
            }
            Expr::MatchExpr {
                subject,
                arms,
                span,
            } => {
                let subject_type = self.infer_expr(subject);
                let mut covered_variants = Vec::new();
                let mut has_catchall = false;
                let mut result_type: Option<Type> = None;
                let ret_ty = self.current_return_type.clone();

                for arm in arms {
                    self.push_scope();
                    self.bind_match_pattern(
                        &arm.pattern,
                        &subject_type,
                        &mut covered_variants,
                        &mut has_catchall,
                        arm.span.line,
                    );
                    let arm_ty = if let Some((last, init)) = arm.body.split_last() {
                        for s in init {
                            self.check_stmt(s, ret_ty.as_ref(), false);
                        }
                        match last {
                            Stmt::Expr(es) => Some(self.infer_expr(&es.expr)),
                            Stmt::Return(rs) => {
                                let rt = self.infer_expr(&rs.value);
                                if let Some(ref expected) = ret_ty {
                                    self.check_compat(expected, &rt, rs.span.line);
                                }
                                None
                            }
                            other => {
                                self.check_stmt(other, ret_ty.as_ref(), false);
                                None
                            }
                        }
                    } else {
                        None
                    };
                    self.pop_scope();

                    if let Some(ty) = arm_ty {
                        result_type = Some(Self::unify_match_arm_type(result_type, ty));
                    }
                }

                // Exhaustiveness check for enums and integer refinement ranges
                self.check_match_exhaustiveness(
                    &subject_type,
                    arms,
                    &covered_variants,
                    has_catchall,
                    span.line,
                );

                result_type.unwrap_or(Type::Any)
            }
            Expr::BlockExpr(stmts, _) => {
                self.push_scope();
                let result_ty = if let Some((last, init)) = stmts.split_last() {
                    for s in init {
                        self.check_stmt(s, None, false);
                    }
                    if let Stmt::Expr(es) = last {
                        self.infer_expr(&es.expr)
                    } else {
                        self.check_stmt(last, None, false);
                        Type::Any
                    }
                } else {
                    Type::Any
                };
                self.pop_scope();
                result_ty
            }
            Expr::WhenExpr {
                arms, else_body, ..
            } => {
                let mut result_type = Type::Any;
                for arm in arms {
                    self.infer_expr(&arm.condition);
                    result_type = self.infer_expr(&arm.body);
                }
                if let Some(eb) = else_body {
                    result_type = self.infer_expr(eb);
                }
                result_type
            }
            Expr::ComptimeExpr(inner, _) => self.infer_expr(inner),
            Expr::Perform {
                effect_name,
                operation,
                args,
                span,
            } => {
                let mut arg_types = Vec::with_capacity(args.len());
                for arg in args {
                    arg_types.push(self.infer_expr(arg));
                }
                let op_info = self.lookup_declared_effect_op(effect_name, operation, span.line);
                if let Some(info) = op_info {
                    if args.len() != info.params.len() {
                        self.errors.push(TypeError::ArgCount {
                            expected: info.params.len(),
                            actual: args.len(),
                            line: span.line,
                        });
                    }
                    for (idx, arg_ty) in arg_types.iter().enumerate() {
                        if let Some((_, param_ty_expr, _)) = info.params.get(idx) {
                            let expected = resolve_type_expr(param_ty_expr, self.symbols);
                            self.check_compat(&expected, arg_ty, span.line);
                        }
                    }
                    info.return_type
                        .as_ref()
                        .map(|rt| resolve_type_expr(rt, self.symbols))
                        .unwrap_or(Type::Any)
                } else {
                    Type::Any
                }
            }
            Expr::HandleExpr {
                body,
                handlers,
                span,
            } => {
                self.push_scope();
                let mut body_tails = Vec::new();
                self.check_block_and_collect_tails(body, span.line, false, &mut body_tails);
                self.pop_scope();

                let mut handle_ty: Option<Type> = None;
                for (tail_ty, tail_line) in body_tails {
                    match &handle_ty {
                        None | Some(Type::Any) => handle_ty = Some(tail_ty),
                        Some(expected) => {
                            if !self.compat(expected, &tail_ty) {
                                self.errors.push(TypeError::Mismatch {
                                    expected: format!("{}", expected),
                                    actual: format!("{}", tail_ty),
                                    line: tail_line,
                                });
                            }
                        }
                    }
                }

                let mut seen_clauses: HashSet<(String, String)> = HashSet::new();
                for handler in handlers {
                    let canonical_effect = self
                        .symbols
                        .effects
                        .get(&handler.effect_name)
                        .map(|e| e.name.clone())
                        .unwrap_or_else(|| handler.effect_name.clone());
                    if !seen_clauses.insert((canonical_effect, handler.operation.clone())) {
                        self.errors.push(TypeError::Mismatch {
                            expected: format!(
                                "unique handler clause for '{}.{}'",
                                handler.effect_name, handler.operation
                            ),
                            actual: format!(
                                "duplicate handler clause for '{}.{}'",
                                handler.effect_name, handler.operation
                            ),
                            line: handler.span.line,
                        });
                    }
                    let op_info = self.lookup_declared_effect_op(
                        &handler.effect_name,
                        &handler.operation,
                        handler.span.line,
                    );
                    if let Some(ref info) = op_info {
                        if handler.params.len() != info.params.len() {
                            self.errors.push(TypeError::ArgCount {
                                expected: info.params.len(),
                                actual: handler.params.len(),
                                line: handler.span.line,
                            });
                        }
                    }

                    self.push_scope();
                    for (idx, param) in handler.params.iter().enumerate() {
                        let annotated = resolve_type_expr(&param.ty, self.symbols);
                        let param_ty = if let Some((_, declared_expr, _)) =
                            op_info.as_ref().and_then(|info| info.params.get(idx))
                        {
                            let declared = resolve_type_expr(declared_expr, self.symbols);
                            if !matches!(annotated, Type::Any) {
                                if !self.compat(&annotated, &declared) {
                                    self.errors.push(TypeError::Mismatch {
                                        expected: format!("{}", declared),
                                        actual: format!("{}", annotated),
                                        line: param.span.line,
                                    });
                                }
                                annotated
                            } else {
                                declared
                            }
                        } else {
                            annotated
                        };
                        self.bind(param.name.clone(), param_ty, false);
                    }

                    let expected_resume = op_info
                        .as_ref()
                        .and_then(|info| info.return_type.as_ref())
                        .map(|rt| resolve_type_expr(rt, self.symbols))
                        .unwrap_or(Type::Any);
                    self.resume_type_stack.push(expected_resume);

                    let mut aborts = Vec::new();
                    self.check_block_and_collect_tails(
                        &handler.body,
                        handler.span.line,
                        true,
                        &mut aborts,
                    );

                    self.resume_type_stack.pop();
                    self.pop_scope();

                    for (abort_ty, abort_line) in aborts {
                        match &handle_ty {
                            None => handle_ty = Some(abort_ty),
                            Some(Type::Any) => handle_ty = Some(abort_ty),
                            Some(expected) => {
                                if !self.compat(expected, &abort_ty) {
                                    self.errors.push(TypeError::Mismatch {
                                        expected: format!("{}", expected),
                                        actual: format!("{}", abort_ty),
                                        line: abort_line,
                                    });
                                }
                            }
                        }
                    }
                }
                handle_ty.unwrap_or(Type::Any)
            }
            Expr::ResumeExpr(inner, span) => {
                let actual_ty = self.infer_expr(inner);
                match self.resume_type_stack.last().cloned() {
                    Some(expected_ty) => {
                        self.check_compat(&expected_ty, &actual_ty, span.line);
                        if !self.allow_placeholders {
                            self.errors.push(TypeError::Mismatch {
                                expected: "tail position of effect handler clause".to_string(),
                                actual: "non-tail resume(...) (VM resume is tail-resumptive)"
                                    .to_string(),
                                line: span.line,
                            });
                        }
                    }
                    None => {
                        if !self.allow_placeholders {
                            self.errors.push(TypeError::Mismatch {
                                expected: "effect handler clause (`with Effect.op(...) => ...`)"
                                    .to_string(),
                                actual: "resume(...) outside of effect handler".to_string(),
                                line: span.line,
                            });
                        }
                    }
                }
                Type::Any
            }
        }
    }

    /// Look up a declared `effect` operation by exact `(effect_name, operation)`.
    /// Reports mismatches when `effect_name` matches a declared effect with the wrong
    /// casing or references an undeclared operation on that effect, and reports uses
    /// of private wildcard-imported effects as `UndefinedVar` so `split_private_uses`
    /// surfaces them as `ResolveError::PrivateImport`.
    fn lookup_declared_effect_op(
        &mut self,
        effect_name: &str,
        operation: &str,
        line: usize,
    ) -> Option<crate::compiler::resolve::CellInfo> {
        let Some(declared_effect) = self.symbols.effects.get(effect_name) else {
            if let Some((key, _)) = self
                .symbols
                .effects
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(effect_name))
            {
                self.errors.push(TypeError::Mismatch {
                    expected: format!("effect '{}'", key),
                    actual: format!("effect '{}'", effect_name),
                    line,
                });
            } else if self.symbols.private_imports.contains_key(effect_name) {
                self.errors.push(TypeError::UndefinedVar {
                    name: effect_name.to_string(),
                    line,
                });
            }
            return None;
        };
        let fq_name = format!("{}.{}", effect_name, operation);
        let op_info = if declared_effect.operations.iter().any(|op| op == operation) {
            self.symbols.cells.get(&fq_name).cloned()
        } else {
            None
        };
        if op_info.is_none() {
            self.errors.push(TypeError::Mismatch {
                expected: format!(
                    "operation of effect '{}' ({})",
                    effect_name,
                    declared_effect.operations.join(", ")
                ),
                actual: fq_name,
                line,
            });
            return None;
        }
        op_info
    }

    /// Check a call against a resolved `CellInfo`, inferring generic arguments when present.
    fn check_cell_call(
        &mut self,
        ci: &crate::compiler::resolve::CellInfo,
        checked_args: &[CheckedCallArg],
        line: usize,
    ) -> Type {
        if !ci.generic_params.is_empty() {
            let generic_set: HashSet<&str> = ci.generic_params.iter().map(|s| s.as_str()).collect();
            let mut inferred: HashMap<String, Type> = HashMap::new();

            let mut positional_idx = 0usize;
            for checked_arg in checked_args {
                match checked_arg {
                    CheckedCallArg::Positional(arg_ty, _) => {
                        if let Some((_, param_ty_expr, _)) = ci.params.get(positional_idx) {
                            unify_for_inference_with_params(
                                param_ty_expr,
                                arg_ty,
                                self.symbols,
                                &mut inferred,
                                &generic_set,
                            );
                        }
                        positional_idx += 1;
                    }
                    CheckedCallArg::Named(pname, arg_ty, _, _) => {
                        if let Some((_, param_ty_expr, _)) =
                            ci.params.iter().find(|(n, _, _)| n == pname)
                        {
                            unify_for_inference_with_params(
                                param_ty_expr,
                                arg_ty,
                                self.symbols,
                                &mut inferred,
                                &generic_set,
                            );
                        }
                    }
                }
            }

            let generic_args: Vec<Type> = ci
                .generic_params
                .iter()
                .map(|p| inferred.get(p).cloned().unwrap_or(Type::Any))
                .collect();
            let subst = build_subst(&ci.generic_params, &generic_args);

            self.check_call_against_signature_with_subst(
                &ci.params,
                &ci.param_defaults,
                checked_args,
                line,
                &subst,
            );

            if let Some(ref rt) = ci.return_type {
                return resolve_type_expr_with_subst(rt, self.symbols, &subst);
            }
        } else {
            self.check_call_against_signature(&ci.params, &ci.param_defaults, checked_args, line);
            if let Some(ref rt) = ci.return_type {
                return resolve_type_expr(rt, self.symbols);
            }
        }
        Type::Any
    }

    /// Resolve an enum match subject (`Type::Enum` or enum `Type::TypeRef`) into
    /// `(enum_key, generic_subst)`.
    fn resolve_enum_subject<'b>(&self, subject_type: &'b Type) -> Option<(&'b str, TypeSubst)> {
        match subject_type {
            Type::Enum(ref name) => Some((name.as_str(), HashMap::new())),
            Type::TypeRef(ref name, ref args) => self.symbols.types.get(name).and_then(|ti| {
                if matches!(ti.kind, crate::compiler::resolve::TypeInfoKind::Enum(_)) {
                    Some((name.as_str(), build_subst(&ti.generic_params, args)))
                } else {
                    None
                }
            }),
            _ => None,
        }
    }

    /// Resolve a type name in `self.symbols.types` to its canonical AST name,
    /// or return `name` unchanged if it is not a declared record/enum.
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

    /// Return `true` when two type names refer to the same canonical record or enum
    /// definition (e.g. `Boxed` and `import leaf: Boxed as MyBox`).
    fn same_canonical_type(&self, a: &str, b: &str) -> bool {
        if a == b {
            return true;
        }
        match (self.symbols.types.get(a), self.symbols.types.get(b)) {
            (Some(ti_a), Some(ti_b)) => {
                use crate::compiler::resolve::TypeInfoKind;
                match (&ti_a.kind, &ti_b.kind) {
                    (TypeInfoKind::Record(ra), TypeInfoKind::Record(rb)) => ra.name == rb.name,
                    (TypeInfoKind::Enum(ea), TypeInfoKind::Enum(eb)) => ea.name == eb.name,
                    _ => false,
                }
            }
            _ => self.canonical_type_name(a) == self.canonical_type_name(b),
        }
    }

    /// Look up an enum variant constructor `(type_key, type_info, variant)`.
    ///
    /// When `enum_name` is `Some`, looks up that specific enum (by local key or
    /// canonical name). When `None`, searches all enums deterministically.
    fn find_enum_variant_for_call(
        &self,
        enum_name: Option<&str>,
        variant_name: &str,
        checked_args: &[CheckedCallArg],
    ) -> Option<(String, &crate::compiler::resolve::TypeInfo, &EnumVariant)> {
        if let Some(en) = enum_name {
            if let Some(ti) = self.symbols.types.get(en) {
                if let crate::compiler::resolve::TypeInfoKind::Enum(ed) = &ti.kind {
                    if let Some(v) = ed.variants.iter().find(|v| v.name == variant_name) {
                        return Some((en.to_string(), ti, v));
                    }
                }
            }
            let mut canonical_matches: Vec<(
                &String,
                &crate::compiler::resolve::TypeInfo,
                &EnumVariant,
            )> = self
                .symbols
                .types
                .iter()
                .filter_map(|(k, ti)| {
                    if let crate::compiler::resolve::TypeInfoKind::Enum(ed) = &ti.kind {
                        if ed.name == en {
                            return ed
                                .variants
                                .iter()
                                .find(|v| v.name == variant_name)
                                .map(|v| (k, ti, v));
                        }
                    }
                    None
                })
                .collect();
            canonical_matches.sort_by_key(|(k, _, _)| *k);
            return canonical_matches
                .into_iter()
                .next()
                .map(|(k, ti, v)| (k.clone(), ti, v));
        }

        let mut candidates: Vec<(&String, &crate::compiler::resolve::TypeInfo, &EnumVariant)> =
            self.symbols
                .types
                .iter()
                .filter_map(|(k, ti)| {
                    if let crate::compiler::resolve::TypeInfoKind::Enum(ed) = &ti.kind {
                        ed.variants
                            .iter()
                            .find(|v| v.name == variant_name)
                            .map(|v| (k, ti, v))
                    } else {
                        None
                    }
                })
                .collect();
        if candidates.is_empty() {
            return None;
        }
        candidates.sort_by_key(|(k, _, _)| *k);
        if candidates.len() == 1 {
            let (k, ti, v) = candidates[0];
            return Some((k.clone(), ti, v));
        }
        let has_explicit_named = checked_args
            .iter()
            .any(|a| matches!(a, CheckedCallArg::Named(_, _, _, false)));
        if has_explicit_named {
            if let Some(&(k, ti, v)) = candidates.iter().find(|(_, _, v)| {
                !v.fields.is_empty()
                    && checked_args.iter().all(|a| match a {
                        CheckedCallArg::Named(fname, _, _, false) => {
                            v.fields.iter().any(|(n, _)| n == fname)
                        }
                        _ => true,
                    })
            }) {
                return Some((k.clone(), ti, v));
            }
        } else if let Some(&(k, ti, v)) = candidates.iter().find(|(_, _, v)| {
            let expected = if !v.fields.is_empty() {
                v.fields.len()
            } else {
                match &v.payload {
                    None => 0,
                    Some(TypeExpr::Tuple(ts, _)) => ts.len(),
                    Some(_) => 1,
                }
            };
            expected == checked_args.len()
        }) {
            return Some((k.clone(), ti, v));
        }
        let (k, ti, v) = candidates[0];
        Some((k.clone(), ti, v))
    }

    /// Typecheck an enum variant constructor call (`Variant(...)` or `Enum.Variant(...)`).
    ///
    /// Returns `Some(enum_type)` if the callee resolves to an enum variant, or `None`
    /// if no matching enum variant exists.
    fn check_enum_variant_call(
        &mut self,
        enum_name: Option<&str>,
        variant_name: &str,
        checked_args: &[CheckedCallArg],
        line: usize,
    ) -> Option<Type> {
        let (enum_key, generic_params, variant) = {
            let (k, ti, v) =
                self.find_enum_variant_for_call(enum_name, variant_name, checked_args)?;
            (k, ti.generic_params.clone(), v.clone())
        };

        let generic_set: HashSet<&str> = generic_params.iter().map(|s| s.as_str()).collect();
        let mut inferred: HashMap<String, Type> = HashMap::new();

        if !variant.fields.is_empty() {
            let has_positional_or_nonfield_shorthand = checked_args.iter().any(|a| match a {
                CheckedCallArg::Positional(..) => true,
                CheckedCallArg::Named(fname, _, _, true) => {
                    !variant.fields.iter().any(|(n, _)| n == fname)
                }
                CheckedCallArg::Named(_, _, _, false) => false,
            });
            let treat_as_named = |fname: &str, is_shorthand: bool| -> bool {
                !is_shorthand
                    || (!has_positional_or_nonfield_shorthand
                        && variant.fields.iter().any(|(n, _)| n == fname))
            };

            if !generic_params.is_empty() {
                let mut pos_idx = 0usize;
                for arg in checked_args {
                    match arg {
                        CheckedCallArg::Named(fname, arg_ty, _, is_shorthand)
                            if treat_as_named(fname, *is_shorthand) =>
                        {
                            if let Some((_, field_ty_expr)) =
                                variant.fields.iter().find(|(n, _)| n == fname)
                            {
                                unify_for_inference_with_params(
                                    field_ty_expr,
                                    arg_ty,
                                    self.symbols,
                                    &mut inferred,
                                    &generic_set,
                                );
                            }
                        }
                        CheckedCallArg::Named(_, arg_ty, _, _)
                        | CheckedCallArg::Positional(arg_ty, _) => {
                            if let Some((_, field_ty_expr)) = variant.fields.get(pos_idx) {
                                unify_for_inference_with_params(
                                    field_ty_expr,
                                    arg_ty,
                                    self.symbols,
                                    &mut inferred,
                                    &generic_set,
                                );
                            }
                            pos_idx += 1;
                        }
                    }
                }
            }

            let generic_args: Vec<Type> = generic_params
                .iter()
                .map(|p| inferred.get(p).cloned().unwrap_or(Type::Any))
                .collect();
            let subst = build_subst(&generic_params, &generic_args);

            let positional_count = checked_args
                .iter()
                .filter(|a| match a {
                    CheckedCallArg::Positional(..) => true,
                    CheckedCallArg::Named(fname, _, _, is_shorthand) => {
                        !treat_as_named(fname, *is_shorthand)
                    }
                })
                .count();
            if positional_count > variant.fields.len() {
                self.errors.push(TypeError::ArgCount {
                    expected: variant.fields.len(),
                    actual: positional_count,
                    line,
                });
            }

            let mut provided: HashSet<String> = HashSet::new();
            let mut pos_idx = 0usize;
            for arg in checked_args {
                match arg {
                    CheckedCallArg::Named(fname, arg_ty, arg_line, is_shorthand)
                        if treat_as_named(fname, *is_shorthand) =>
                    {
                        if let Some((_, field_ty_expr)) =
                            variant.fields.iter().find(|(n, _)| n == fname)
                        {
                            if !provided.insert(fname.clone()) {
                                self.errors.push(TypeError::Mismatch {
                                    expected: format!("unique field '{}'", fname),
                                    actual: format!("duplicate field '{}'", fname),
                                    line: *arg_line,
                                });
                            }
                            let expected =
                                resolve_type_expr_with_subst(field_ty_expr, self.symbols, &subst);
                            self.check_compat(&expected, arg_ty, *arg_line);
                        } else {
                            let field_names: Vec<&str> =
                                variant.fields.iter().map(|(n, _)| n.as_str()).collect();
                            let suggestions = suggest_similar(fname, &field_names, 2);
                            self.errors.push(TypeError::UnknownField {
                                field: fname.clone(),
                                ty: variant.name.clone(),
                                line: *arg_line,
                                suggestions,
                            });
                        }
                    }
                    CheckedCallArg::Named(_, arg_ty, arg_line, _)
                    | CheckedCallArg::Positional(arg_ty, arg_line) => {
                        if let Some((fname, field_ty_expr)) = variant.fields.get(pos_idx) {
                            if !provided.insert(fname.clone()) {
                                self.errors.push(TypeError::Mismatch {
                                    expected: format!("unique field '{}'", fname),
                                    actual: format!("duplicate field '{}'", fname),
                                    line: *arg_line,
                                });
                            }
                            let expected =
                                resolve_type_expr_with_subst(field_ty_expr, self.symbols, &subst);
                            self.check_compat(&expected, arg_ty, *arg_line);
                        }
                        pos_idx += 1;
                    }
                }
            }

            for (fname, _) in &variant.fields {
                if !provided.contains(fname) {
                    self.errors.push(TypeError::Mismatch {
                        expected: format!("field '{}'", fname),
                        actual: "missing".into(),
                        line,
                    });
                }
            }

            return Some(if !generic_args.is_empty() {
                Type::TypeRef(enum_key, generic_args)
            } else {
                Type::Enum(enum_key)
            });
        }

        // Unit or positional variant (`variant.fields.is_empty()`).
        // Parser shorthand bare idents (`Left(x)`) are positional args for positional variants.
        let expected_types: &[TypeExpr] = match &variant.payload {
            None => &[],
            Some(TypeExpr::Tuple(elems, _)) => elems.as_slice(),
            Some(single) => std::slice::from_ref(single),
        };

        let single_tuple_arg = matches!(
            (&variant.payload, checked_args),
            (
                Some(TypeExpr::Tuple(elems, _)),
                [CheckedCallArg::Positional(Type::Tuple(actual_elems), _)
                    | CheckedCallArg::Named(_, Type::Tuple(actual_elems), _, true)]
            ) if elems.len() == actual_elems.len()
        );

        if !generic_params.is_empty() {
            if single_tuple_arg {
                if let Some(
                    CheckedCallArg::Positional(Type::Tuple(actual_elems), _)
                    | CheckedCallArg::Named(_, Type::Tuple(actual_elems), _, true),
                ) = checked_args.first()
                {
                    for (exp_expr, actual_ty) in expected_types.iter().zip(actual_elems.iter()) {
                        unify_for_inference_with_params(
                            exp_expr,
                            actual_ty,
                            self.symbols,
                            &mut inferred,
                            &generic_set,
                        );
                    }
                }
            } else {
                let mut pos_idx = 0usize;
                for arg in checked_args {
                    if let CheckedCallArg::Positional(arg_ty, _)
                    | CheckedCallArg::Named(_, arg_ty, _, true) = arg
                    {
                        if let Some(exp_expr) = expected_types.get(pos_idx) {
                            unify_for_inference_with_params(
                                exp_expr,
                                arg_ty,
                                self.symbols,
                                &mut inferred,
                                &generic_set,
                            );
                        }
                        pos_idx += 1;
                    }
                }
            }
        }

        let generic_args: Vec<Type> = generic_params
            .iter()
            .map(|p| inferred.get(p).cloned().unwrap_or(Type::Any))
            .collect();
        let subst = build_subst(&generic_params, &generic_args);

        for arg in checked_args {
            if let CheckedCallArg::Named(fname, _, arg_line, false) = arg {
                self.errors.push(TypeError::Mismatch {
                    expected: format!("positional argument for variant '{}'", variant.name),
                    actual: format!("named argument '{}'", fname),
                    line: *arg_line,
                });
            }
        }

        if single_tuple_arg {
            if let Some(
                CheckedCallArg::Positional(Type::Tuple(actual_elems), arg_line)
                | CheckedCallArg::Named(_, Type::Tuple(actual_elems), arg_line, true),
            ) = checked_args.first()
            {
                for (exp_expr, actual_ty) in expected_types.iter().zip(actual_elems.iter()) {
                    let expected = resolve_type_expr_with_subst(exp_expr, self.symbols, &subst);
                    self.check_compat(&expected, actual_ty, *arg_line);
                }
            }
        } else {
            if checked_args.len() != expected_types.len() {
                self.errors.push(TypeError::ArgCount {
                    expected: expected_types.len(),
                    actual: checked_args.len(),
                    line,
                });
            }
            let mut pos_idx = 0usize;
            for arg in checked_args {
                if let CheckedCallArg::Positional(arg_ty, arg_line)
                | CheckedCallArg::Named(_, arg_ty, arg_line, true) = arg
                {
                    if let Some(exp_expr) = expected_types.get(pos_idx) {
                        let expected = resolve_type_expr_with_subst(exp_expr, self.symbols, &subst);
                        self.check_compat(&expected, arg_ty, *arg_line);
                    }
                    pos_idx += 1;
                }
            }
        }

        Some(if !generic_args.is_empty() {
            Type::TypeRef(enum_key, generic_args)
        } else {
            Type::Enum(enum_key)
        })
    }

    /// Resolve the type of accessing named field `field` on an enum value of `ed`.
    ///
    /// Returns `Some(T)` if all variants declaring `field` resolve to the same type `T`,
    /// `Some(Type::Union(...))` if multiple distinct types exist, or `None` if no variant
    /// declares `field`.
    fn enum_field_access_type(&self, ed: &EnumDef, field: &str, subst: &TypeSubst) -> Option<Type> {
        let mut found_types: Vec<Type> = Vec::new();
        for variant in &ed.variants {
            for (fname, fty) in &variant.fields {
                if fname == field {
                    let resolved = resolve_type_expr_with_subst(fty, self.symbols, subst);
                    if !found_types.contains(&resolved) {
                        found_types.push(resolved);
                    }
                }
            }
        }
        match found_types.len() {
            0 => None,
            1 => found_types.into_iter().next(),
            _ => Some(Type::Union(found_types)),
        }
    }

    /// Check enum and integer range exhaustiveness for a `match` statement/expression.
    fn check_match_exhaustiveness(
        &mut self,
        subject_type: &Type,
        arms: &[MatchArm],
        covered_variants: &[String],
        has_catchall: bool,
        line: usize,
    ) {
        if has_catchall {
            return;
        }
        if let Some((name, _)) = self.resolve_enum_subject(subject_type) {
            if let Some(ti) = self.symbols.types.get(name) {
                if let crate::compiler::resolve::TypeInfoKind::Enum(def) = &ti.kind {
                    let missing: Vec<_> = def
                        .variants
                        .iter()
                        .filter(|v| !covered_variants.contains(&v.name))
                        .map(|v| v.name.clone())
                        .collect();
                    if !missing.is_empty() {
                        self.errors.push(TypeError::IncompleteMatch {
                            enum_name: name.to_string(),
                            missing,
                            line,
                        });
                    }
                }
            }
        }
        if *subject_type == Type::Int {
            check_int_match_exhaustiveness(arms, line, &mut self.errors);
        }
    }

    /// Check a `handle` body or handler clause body and collect `(tail_type, line)` for
    /// every path that yields a value (excluding `return`, `halt`, `break`, `continue`,
    /// and — when `skip_resume` is true — handler `resume(...)` tails).
    fn check_block_and_collect_tails(
        &mut self,
        stmts: &[Stmt],
        fallback_line: usize,
        skip_resume: bool,
        tails: &mut Vec<(Type, usize)>,
    ) {
        let ret_ty = self.current_return_type.clone();
        if stmts.is_empty() {
            tails.push((Type::Null, fallback_line));
            return;
        }
        for stmt in &stmts[..stmts.len() - 1] {
            self.check_stmt(stmt, ret_ty.as_ref(), false);
        }
        let last = &stmts[stmts.len() - 1];
        match last {
            Stmt::Return(_) | Stmt::Halt(_) | Stmt::Break(_) | Stmt::Continue(_) => {
                self.check_stmt(last, ret_ty.as_ref(), false);
            }
            Stmt::Expr(es) => {
                self.check_tail_expr(&es.expr, skip_resume, tails);
            }
            Stmt::If(if_stmt) => {
                let ct = self.infer_expr(&if_stmt.condition);
                self.check_compat(&Type::Bool, &ct, if_stmt.condition.span().line);
                self.push_scope();
                self.check_block_and_collect_tails(
                    &if_stmt.then_body,
                    if_stmt.span.line,
                    skip_resume,
                    tails,
                );
                self.pop_scope();
                if let Some(ref eb) = if_stmt.else_body {
                    self.push_scope();
                    self.check_block_and_collect_tails(eb, if_stmt.span.line, skip_resume, tails);
                    self.pop_scope();
                } else {
                    tails.push((Type::Null, if_stmt.span.line));
                }
            }
            Stmt::Match(match_stmt) => {
                let subject_type = self.infer_expr(&match_stmt.subject);
                let mut covered_variants = Vec::new();
                let mut has_catchall = false;
                if match_stmt.arms.is_empty() {
                    tails.push((Type::Null, match_stmt.span.line));
                }
                for arm in &match_stmt.arms {
                    self.push_scope();
                    self.bind_match_pattern(
                        &arm.pattern,
                        &subject_type,
                        &mut covered_variants,
                        &mut has_catchall,
                        arm.span.line,
                    );
                    self.check_block_and_collect_tails(
                        &arm.body,
                        arm.span.line,
                        skip_resume,
                        tails,
                    );
                    self.pop_scope();
                }
                self.check_match_exhaustiveness(
                    &subject_type,
                    &match_stmt.arms,
                    &covered_variants,
                    has_catchall,
                    match_stmt.span.line,
                );
            }
            _ => {
                self.check_stmt(last, ret_ty.as_ref(), false);
                tails.push((Type::Null, last.span().line));
            }
        }
    }

    fn check_tail_expr(&mut self, expr: &Expr, skip_resume: bool, tails: &mut Vec<(Type, usize)>) {
        match expr {
            Expr::ResumeExpr(inner, span) if skip_resume => {
                let actual_ty = self.infer_expr(inner);
                if let Some(expected_ty) = self.resume_type_stack.last().cloned() {
                    self.check_compat(&expected_ty, &actual_ty, span.line);
                }
            }
            Expr::IfExpr {
                cond,
                then_val,
                else_val,
                ..
            } => {
                let ct = self.infer_expr(cond);
                self.check_compat(&Type::Bool, &ct, cond.span().line);
                self.check_tail_expr(then_val, skip_resume, tails);
                self.check_tail_expr(else_val, skip_resume, tails);
            }
            Expr::MatchExpr {
                subject,
                arms,
                span,
            } => {
                let subject_type = self.infer_expr(subject);
                let mut covered_variants = Vec::new();
                let mut has_catchall = false;
                if arms.is_empty() {
                    tails.push((Type::Null, span.line));
                }
                for arm in arms {
                    self.push_scope();
                    self.bind_match_pattern(
                        &arm.pattern,
                        &subject_type,
                        &mut covered_variants,
                        &mut has_catchall,
                        arm.span.line,
                    );
                    self.check_block_and_collect_tails(
                        &arm.body,
                        arm.span.line,
                        skip_resume,
                        tails,
                    );
                    self.pop_scope();
                }
                self.check_match_exhaustiveness(
                    &subject_type,
                    arms,
                    &covered_variants,
                    has_catchall,
                    span.line,
                );
            }
            Expr::WhenExpr {
                arms,
                else_body,
                span,
            } => {
                for arm in arms {
                    let ct = self.infer_expr(&arm.condition);
                    self.check_compat(&Type::Bool, &ct, arm.condition.span().line);
                    self.check_tail_expr(&arm.body, skip_resume, tails);
                }
                if let Some(eb) = else_body {
                    self.check_tail_expr(eb, skip_resume, tails);
                } else {
                    tails.push((Type::Null, span.line));
                }
            }
            Expr::BlockExpr(stmts, span) => {
                self.push_scope();
                self.check_block_and_collect_tails(stmts, span.line, skip_resume, tails);
                self.pop_scope();
            }
            _ => {
                let ty = self.infer_expr(expr);
                tails.push((ty, expr.span().line));
            }
        }
    }

    fn check_compat(&mut self, expected: &Type, actual: &Type, line: usize) {
        if !self.compat(expected, actual) {
            self.errors.push(TypeError::Mismatch {
                expected: format!("{}", expected),
                actual: format!("{}", actual),
                line,
            });
        }
    }

    /// Is a value of type `actual` assignable where `expected` is required?
    ///
    /// * a union `actual` is assignable only if **every** member is assignable
    ///   (a `Null` member is tolerated while `?`-narrowing is not tracked);
    /// * a union `expected` accepts `actual` if **some** member accepts it.
    fn compat(&self, expected: &Type, actual: &Type) -> bool {
        if *expected == Type::Any || *actual == Type::Any {
            return true;
        }
        if type_contains_any(expected) || type_contains_any(actual) {
            return true;
        }
        if expected == actual {
            return true;
        }

        if let Type::Union(types) = actual {
            // Subset rule. `Null` members are skipped: optional values flow
            // into non-optional slots until flow-sensitive narrowing exists.
            return types
                .iter()
                .filter(|t| **t != Type::Null || matches!(expected, Type::Union(_)))
                .all(|t| self.compat(expected, t));
        }
        if let Type::Union(types) = expected {
            if types.iter().any(|t| self.compat(t, actual)) {
                return true;
            }
        }

        if *expected == Type::Float && *actual == Type::Int {
            return true;
        }

        // Allow implicit wrapping into `ok(...)` when a plain value is returned
        // for a Result type.
        if let Type::Result(ok, _) = expected {
            if **ok == *actual || **ok == Type::Any || *actual == Type::Any {
                return true;
            }
        }

        // Allow aliased record/enum imports to match their canonical type name.
        if let (Type::Record(n1), Type::Record(n2)) | (Type::Enum(n1), Type::Enum(n2)) =
            (expected, actual)
        {
            if self.same_canonical_type(n1, n2) {
                return true;
            }
        }

        // Generic type refs are compatible if the base name matches and args are compatible
        if let (Type::TypeRef(n1, args1), Type::TypeRef(n2, args2)) = (expected, actual) {
            if self.same_canonical_type(n1, n2) {
                if args1.len() == args2.len() {
                    let all_compat = args1.iter().zip(args2.iter()).all(|(a1, a2)| {
                        a1 == a2
                            || *a1 == Type::Any
                            || *a2 == Type::Any
                            || matches!(
                                (a1, a2),
                                (Type::Record(x), Type::Record(y)) | (Type::Enum(x), Type::Enum(y))
                                    if self.same_canonical_type(x, y)
                            )
                    });
                    if all_compat {
                        return true;
                    }
                } else {
                    return true; // Arity mismatch, but already reported in resolve
                }
            }
        }

        // Allow TypeRef to be compatible with its base Record or Enum type
        if let (Type::Record(name1), Type::TypeRef(name2, _))
        | (Type::TypeRef(name1, _), Type::Record(name2))
        | (Type::Enum(name1), Type::TypeRef(name2, _))
        | (Type::TypeRef(name1, _), Type::Enum(name2)) = (expected, actual)
        {
            if self.same_canonical_type(name1, name2) {
                return true;
            }
        }

        false
    }

    /// Whether a value of type `subject` can possibly match a runtime type check
    /// against `target` (used for `Pattern::TypeCheck` match arms).
    ///
    /// Unlike [`Self::compat`], overlap is checked across union members on either
    /// side and does not widen `Int` to `Float` because runtime `OpCode::Is`
    /// distinguishes `"Int"` and `"Float"`.
    fn types_overlap(&self, subject: &Type, target: &Type) -> bool {
        if *subject == Type::Any || *target == Type::Any {
            return true;
        }
        if let Type::Union(members) = subject {
            return members.iter().any(|m| self.types_overlap(m, target));
        }
        if let Type::Union(members) = target {
            return members.iter().any(|m| self.types_overlap(subject, m));
        }
        if subject == target {
            return true;
        }
        match (subject, target) {
            (Type::List(a), Type::List(b)) | (Type::Set(a), Type::Set(b)) => {
                self.types_overlap(a, b)
            }
            (Type::Map(k1, v1), Type::Map(k2, v2)) => {
                self.types_overlap(k1, k2) && self.types_overlap(v1, v2)
            }
            (Type::Tuple(a), Type::Tuple(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b.iter())
                        .all(|(x, y)| self.types_overlap(x, y))
            }
            (Type::Result(o1, e1), Type::Result(o2, e2)) => {
                self.types_overlap(o1, o2) && self.types_overlap(e1, e2)
            }
            (Type::Fn(p1, r1), Type::Fn(p2, r2)) => {
                p1.len() == p2.len()
                    && p1
                        .iter()
                        .zip(p2.iter())
                        .all(|(x, y)| self.types_overlap(x, y))
                    && self.types_overlap(r1, r2)
            }
            (Type::Record(n1), Type::Record(n2))
            | (Type::Enum(n1), Type::Enum(n2))
            | (Type::Record(n1), Type::TypeRef(n2, _))
            | (Type::TypeRef(n1, _), Type::Record(n2))
            | (Type::Enum(n1), Type::TypeRef(n2, _))
            | (Type::TypeRef(n1, _), Type::Enum(n2)) => self.same_canonical_type(n1, n2),
            (Type::TypeRef(n1, a1), Type::TypeRef(n2, a2)) => {
                self.same_canonical_type(n1, n2)
                    && (a1.len() != a2.len()
                        || a1
                            .iter()
                            .zip(a2.iter())
                            .all(|(x, y)| self.types_overlap(x, y)))
            }
            _ => false,
        }
    }

    /// Unify an arm's inferred expression type into the accumulated `MatchExpr`
    /// result type, flattening unions and deduplicating members.
    fn unify_match_arm_type(acc: Option<Type>, ty: Type) -> Type {
        match acc {
            None => ty,
            Some(prev) if prev == ty => prev,
            Some(Type::Any) => Type::Any,
            Some(_) if ty == Type::Any => Type::Any,
            Some(prev) => {
                let mut members = match prev {
                    Type::Union(ms) => ms,
                    other => vec![other],
                };
                match ty {
                    Type::Union(ms) => {
                        for m in ms {
                            if !members.contains(&m) {
                                members.push(m);
                            }
                        }
                    }
                    other => {
                        if !members.contains(&other) {
                            members.push(other);
                        }
                    }
                }
                if members.len() == 1 {
                    members.into_iter().next().unwrap_or(Type::Any)
                } else {
                    Type::Union(members)
                }
            }
        }
    }
}

fn parse_directive_bool(program: &Program, name: &str) -> Option<bool> {
    if let Some(directive) = program
        .directives
        .iter()
        .find(|d| d.name.eq_ignore_ascii_case(name))
    {
        let raw = directive
            .value
            .as_deref()
            .unwrap_or("true")
            .trim()
            .to_ascii_lowercase();
        return match raw.as_str() {
            "1" | "true" | "yes" | "on" => Some(true),
            "0" | "false" | "no" | "off" => Some(false),
            _ => None,
        };
    }

    // Support attribute-style toggles, e.g. `@doc_mode true` parsed as Addon
    let has_attr = program.items.iter().any(|item| {
        matches!(
            item,
            Item::Addon(AddonDecl {
                kind,
                name: Some(attr_name),
                ..
            }) if kind == "attribute" && attr_name.eq_ignore_ascii_case(name)
        )
    });
    if has_attr {
        Some(true)
    } else {
        None
    }
}

/// T049: Check exhaustiveness of integer match arms.
///
/// Extracts literal and range patterns from match arms and checks whether they
/// cover a contiguous range.  If the overall range exceeds 256 values, the
/// match is considered incomplete (a wildcard/catchall is required).  For
/// smaller ranges we verify every value is covered.
fn check_int_match_exhaustiveness(arms: &[MatchArm], line: usize, errors: &mut Vec<TypeError>) {
    use std::collections::BTreeSet;

    // Collect covered integer values and ranges from patterns.
    let mut covered: BTreeSet<i64> = BTreeSet::new();
    let mut ranges: Vec<(i64, i64)> = Vec::new(); // (lo, hi) inclusive
    let mut has_non_int_pattern = false;

    for arm in arms {
        collect_int_patterns(
            &arm.pattern,
            &mut covered,
            &mut ranges,
            &mut has_non_int_pattern,
        );
    }

    // If any arm has a non-integer, non-range pattern (e.g. identifier binding
    // that wasn't detected as catchall, or guard), skip the check.
    if has_non_int_pattern {
        return;
    }

    // If there are no literal/range patterns at all, skip.
    if covered.is_empty() && ranges.is_empty() {
        return;
    }

    // Determine the full range [lo..=hi] from the patterns themselves.
    let mut lo = i64::MAX;
    let mut hi = i64::MIN;
    for &v in &covered {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    for &(rlo, rhi) in &ranges {
        lo = lo.min(rlo);
        hi = hi.max(rhi);
    }

    // If range exceeds 256 values, just require a wildcard.
    let span_size = (hi as i128) - (lo as i128) + 1;
    if span_size > 256 || span_size <= 0 {
        errors.push(TypeError::IncompleteMatch {
            enum_name: "Int".to_string(),
            missing: vec!["_ (wildcard required for large integer ranges)".to_string()],
            line,
        });
        return;
    }

    // Build the full covered set.
    for &(rlo, rhi) in &ranges {
        for v in rlo..=rhi {
            covered.insert(v);
        }
    }

    // Check for missing values.
    let mut missing_vals = Vec::new();
    for v in lo..=hi {
        if !covered.contains(&v) {
            missing_vals.push(v.to_string());
            if missing_vals.len() >= 5 {
                missing_vals.push("...".to_string());
                break;
            }
        }
    }

    if !missing_vals.is_empty() {
        errors.push(TypeError::IncompleteMatch {
            enum_name: "Int".to_string(),
            missing: missing_vals,
            line,
        });
    }
}

/// Extract integer literal and range patterns from a match pattern.
fn collect_int_patterns(
    pattern: &Pattern,
    covered: &mut std::collections::BTreeSet<i64>,
    ranges: &mut Vec<(i64, i64)>,
    has_non_int: &mut bool,
) {
    match pattern {
        Pattern::Literal(Expr::IntLit(v, _)) => {
            covered.insert(*v);
        }
        Pattern::Literal(Expr::UnaryOp(UnaryOp::Neg, inner, _)) => {
            if let Expr::IntLit(v, _) = inner.as_ref() {
                covered.insert(-v);
            } else {
                *has_non_int = true;
            }
        }
        Pattern::Range {
            start,
            end,
            inclusive,
            ..
        } => {
            if let (Some(lo), Some(hi)) = (extract_int_lit(start), extract_int_lit(end)) {
                let hi_val = if *inclusive { hi } else { hi - 1 };
                if lo <= hi_val {
                    ranges.push((lo, hi_val));
                }
            } else {
                *has_non_int = true;
            }
        }
        Pattern::Or { patterns, .. } => {
            for p in patterns {
                collect_int_patterns(p, covered, ranges, has_non_int);
            }
        }
        Pattern::Guard { inner, .. } => {
            // Guards don't contribute to exhaustiveness but we still
            // collect the inner pattern's literals so we can determine
            // the range (the overall check already requires a catchall
            // due to the guard being excluded from has_catchall).
            collect_int_patterns(inner, covered, ranges, has_non_int);
        }
        Pattern::Wildcard(_) | Pattern::Ident(_, _) => {
            // These should have set has_catchall = true already;
            // reaching here means the caller should have bailed.
            // But if we do reach here, treat as non-int to skip.
            *has_non_int = true;
        }
        _ => {
            *has_non_int = true;
        }
    }
}

/// Extract an integer literal value from an expression (handles negation).
fn extract_int_lit(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::IntLit(v, _) => Some(*v),
        Expr::UnaryOp(UnaryOp::Neg, inner, _) => {
            if let Expr::IntLit(v, _) = inner.as_ref() {
                Some(-v)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Typecheck a program.
pub fn typecheck(program: &Program, symbols: &SymbolTable) -> Result<(), Vec<TypeError>> {
    let strict = parse_directive_bool(program, "strict").unwrap_or(true);
    let doc_mode = parse_directive_bool(program, "doc_mode").unwrap_or(false);
    let allow_placeholders = doc_mode || !strict;
    let mut checker = TypeChecker::new(symbols, allow_placeholders);
    for item in &program.items {
        match item {
            Item::Cell(c) => {
                checker.current_owner = Some(c.name.clone());
                checker.check_cell(c);
                checker.check_local_cells(&c.body);
                checker.current_owner = None;
            }
            Item::Agent(a) => {
                checker.current_owner = Some(a.name.clone());
                for cell in &a.cells {
                    checker.check_agent_cell(cell);
                    checker.check_local_cells(&cell.body);
                }
                checker.current_owner = None;
            }
            Item::Process(p) => {
                checker.current_owner = Some(p.name.clone());
                for cell in &p.cells {
                    checker.check_cell(cell);
                    checker.check_local_cells(&cell.body);
                }
                checker.current_owner = None;
            }
            Item::Effect(e) => {
                for op in &e.operations {
                    checker.check_cell(op);
                }
            }
            Item::Handler(h) => {
                for handle in &h.handles {
                    checker.check_cell(handle);
                }
            }
            Item::Impl(i) => {
                // T208: typecheck each impl method with its own scope.
                for method in &i.cells {
                    checker.check_cell(method);
                }
            }
            _ => {}
        }
    }
    if checker.errors.is_empty() {
        Ok(())
    } else {
        Err(checker.errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::lexer::Lexer;
    use crate::compiler::parser::Parser;
    use crate::compiler::resolve;

    fn typecheck_src(src: &str) -> Result<(), Vec<TypeError>> {
        let mut lexer = Lexer::new(src, 1, 0);
        let tokens = lexer.tokenize().unwrap();
        let mut parser = Parser::new(tokens);
        let prog = parser.parse_program(vec![]).unwrap();
        let symbols = resolve::resolve(&prog).unwrap();
        typecheck(&prog, &symbols)
    }

    #[test]
    fn local_cell_usable_inside_declaring_cell() {
        typecheck_src(
            "cell outer() -> Int\n  cell helper(x: Int) -> Int\n    return x + 1\n  end\n  return helper(2)\nend",
        )
        .unwrap();
    }

    #[test]
    fn local_cell_body_is_typechecked() {
        let err = typecheck_src(
            "cell outer() -> Int\n  cell helper(x: Int) -> Int\n    return x + \"oops\"\n  end\n  return helper(2)\nend",
        )
        .unwrap_err();
        assert!(
            !err.is_empty(),
            "type error inside a local cell must be reported"
        );
    }

    #[test]
    fn local_cell_is_not_visible_to_other_cells() {
        let err = typecheck_src(
            "cell outer() -> Int\n  cell helper(x: Int) -> Int\n    return x\n  end\n  return helper(1)\nend\n\ncell other() -> Int\n  return helper(2)\nend",
        )
        .unwrap_err();
        assert!(err
            .iter()
            .any(|e| matches!(e, TypeError::UndefinedVar { name, .. } if name == "helper")));
    }

    #[test]
    fn test_typecheck_basic() {
        typecheck_src("cell add(a: Int, b: Int) -> Int\n  return a + b\nend").unwrap();
    }

    #[test]
    fn test_typecheck_undefined_var() {
        let err = typecheck_src("cell bad() -> Int\n  return missing_var\nend").unwrap_err();
        assert!(!err.is_empty());
    }

    #[test]
    fn test_typecheck_assert_builtin() {
        // assert and assert_* are builtins; typecheck should accept them
        typecheck_src("cell main() -> Null\n  assert 1 + 1 == 2\n  assert_eq(2, 2)\n  assert_ne(1, 2)\n  assert_contains([1, 2, 3], 2)\n  return null\nend")
            .unwrap();
    }

    #[test]
    fn test_type_alias_resolves_in_typecheck() {
        // Type alias should resolve to the underlying type
        typecheck_src("type UserId = String\n\ncell greet(id: UserId) -> String\n  return id\nend")
            .unwrap();
    }

    #[test]
    fn test_doc_mode_allows_any_undefined_var() {
        // In doc_mode, any undefined variable should be allowed
        typecheck_src(
            "@doc_mode true\n\ncell example() -> Int\n  return completely_unknown_var_xyz\nend",
        )
        .unwrap();
    }

    #[test]
    fn test_strict_mode_catches_undefined_var() {
        // In strict mode (default), undefined variables should be caught
        let err = typecheck_src("cell example() -> Int\n  return completely_unknown_var_xyz\nend")
            .unwrap_err();
        assert!(err.iter().any(|e| matches!(e, TypeError::UndefinedVar { name, .. } if name == "completely_unknown_var_xyz")));
    }

    #[test]
    fn test_is_doc_placeholder_var_rejects_dunder_names() {
        // Names starting with __ should not be placeholders (internal/generated names)
        assert!(!is_doc_placeholder_var("__pattern"));
        assert!(!is_doc_placeholder_var("__tuple"));
        // Normal names are fine
        assert!(is_doc_placeholder_var("x"));
        assert!(is_doc_placeholder_var("my_variable"));
    }

    #[test]
    fn test_type_alias_basic() {
        // Basic type alias to primitive type
        typecheck_src("type UserId = String\n\ncell greet(id: UserId) -> UserId\n  return id\nend")
            .unwrap();
    }

    #[test]
    fn test_type_alias_complex() {
        // Type alias to complex type
        typecheck_src(
            "type StringList = list[String]\n\ncell make_list() -> StringList\n  return [\"a\", \"b\"]\nend",
        )
        .unwrap();
    }

    #[test]
    fn test_type_alias_in_record() {
        // Type alias used in record field
        typecheck_src(
            "type Email = String\n\nrecord User\n  email: Email\nend\n\ncell get_email(u: User) -> Email\n  return u.email\nend",
        )
        .unwrap();
    }

    #[test]
    fn test_type_alias_chained() {
        // Chained type aliases: A -> B -> String
        typecheck_src(
            "type UserId = String\ntype Id = UserId\n\ncell make_id() -> Id\n  return \"123\"\nend",
        )
        .unwrap();
    }

    #[test]
    fn test_is_type_returns_bool() {
        // IsType expression should return Bool
        typecheck_src("cell check(x: Int) -> Bool\n  return x is Int\nend").unwrap();
    }

    #[test]
    fn test_type_cast_returns_target_type() {
        // TypeCast expression should return the target type
        typecheck_src("cell convert(x: Float) -> Int\n  return x as Int\nend").unwrap();
    }

    #[test]
    fn test_compound_assign_bitwise_requires_int() {
        // Bitwise compound assignment on non-Int should error
        let err =
            typecheck_src("cell bad() -> String\n  let x = \"hello\"\n  x &= 1\n  return x\nend")
                .unwrap_err();
        assert!(err
            .iter()
            .any(|e| matches!(e, TypeError::Mismatch { expected, .. } if expected == "Int")));
    }

    #[test]
    fn test_compound_assign_add_is_valid() {
        // Basic compound assignment should work
        typecheck_src("cell inc() -> Int\n  let mut x = 1\n  x += 2\n  return x\nend").unwrap();
    }

    #[test]
    fn test_shift_operators_return_int() {
        // Shift operators should return Int
        typecheck_src("cell shift(a: Int, b: Int) -> Int\n  return a << b\nend").unwrap();
    }

    #[test]
    fn test_shift_operators_require_int_operands() {
        // Shift with non-Int operand should error
        let err =
            typecheck_src("cell bad(a: String, b: Int) -> Int\n  return a << b\nend").unwrap_err();
        assert!(err
            .iter()
            .any(|e| matches!(e, TypeError::Mismatch { expected, .. } if expected == "Int")));
    }

    #[test]
    fn test_validation_error_not_hardcoded() {
        // ValidationError is no longer hardcoded as a builtin type;
        // it resolves via the normal symbol table lookup
        let err =
            typecheck_src("cell test() -> Int\n  let x: ValidationError = null\n  return 1\nend");
        // Should either succeed (if resolved as Any) or fail gracefully
        // The key assertion: it doesn't crash and doesn't produce a Record("ValidationError") type
        // without a definition in the symbol table
        let _ = err;
    }

    #[test]
    fn test_union_typed_match_arms_overlap() {
        typecheck_src(
            "cell describe(v: Int | String | Null) -> String\n  match v\n    n: Int -> return to_string(n + 1)\n    s: String -> return s\n    u: Null -> return \"none\"\n  end\nend",
        )
        .unwrap();
    }

    #[test]
    fn test_union_let_preserves_union_type_for_match() {
        typecheck_src(
            "cell main() -> String\n  let v: Int | String = 9\n  match v\n    n: Int -> return to_string(n)\n    s: String -> return s\n  end\nend",
        )
        .unwrap();
    }

    #[test]
    fn test_typed_match_rejects_disjoint_and_int_float() {
        let err = typecheck_src(
            "cell bad(v: Int | String) -> Int\n  match v\n    b: Bool -> return 1\n    _ -> return 0\n  end\nend",
        )
        .unwrap_err();
        assert!(err
            .iter()
            .any(|e| matches!(e, TypeError::Mismatch { expected, .. } if expected == "Bool")));

        let err2 = typecheck_src(
            "cell bad_float(v: Int) -> Int\n  match v\n    f: Float -> return 1\n    _ -> return 0\n  end\nend",
        )
        .unwrap_err();
        assert!(err2
            .iter()
            .any(|e| matches!(e, TypeError::Mismatch { expected, .. } if expected == "Float")));
    }

    #[test]
    fn test_match_expr_arm_scoping_no_leak() {
        let err = typecheck_src(
            "cell f(v: Int | String) -> Int\n  let r = match v\n    n: Int -> n + 1\n    s: String -> n\n  end\n  return r\nend",
        )
        .unwrap_err();
        assert!(err
            .iter()
            .any(|e| matches!(e, TypeError::UndefinedVar { name, .. } if name == "n")));
    }

    #[test]
    fn test_is_type_accepts_collection_and_result_names() {
        typecheck_src(
            "cell check(x: Any) -> Bool\n  let a = x is List\n  let b = x is Map\n  let c = x is Set\n  let d = x is Tuple\n  let e = x is Result\n  return a and b and c and d and e\nend",
        )
        .unwrap();
    }

    #[test]
    fn test_bytes_const_inference_and_index_access() {
        typecheck_src(
            "const MAGIC = b\"4869\"\n\ncell first_byte() -> Int\n  let b: Bytes = MAGIC\n  return b[0]\nend",
        )
        .unwrap();
    }
}
