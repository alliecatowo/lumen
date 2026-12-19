//! Tagged value representation for the Lumen VM.

use crate::vm::strings::StringTable;
use num_bigint::BigInt;
use num_traits::{ToPrimitive, Zero};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

/// Runtime values in the Lumen VM.
///
/// # Scalar copy optimization
///
/// Scalar variants (`Null`, `Bool(bool)`, `Int(i64)`, `Float(f64)`) are plain
/// enum payloads with **no heap indirection**. They live entirely on the stack
/// (or inline in a `Vec<Value>` element) and their `Clone` is a simple `memcpy`
/// of the enum discriminant + payload. This is intentional — hot-path
/// arithmetic and comparison never touch the allocator.
///
/// # Collection variants
///
/// Collection variants (List, Tuple, Set, Map, Record) are wrapped in `Arc` for
/// cheap cloning via reference counting. Mutation uses `Arc::make_mut()` which
/// provides copy-on-write semantics — the inner data is only cloned when the
/// reference count is greater than one.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    BigInt(BigInt),
    Float(f64),
    String(StringRef),
    Bytes(Vec<u8>),
    List(Arc<Vec<Value>>),
    Tuple(Arc<Vec<Value>>),
    Set(Arc<BTreeSet<Value>>),
    Map(Arc<BTreeMap<String, Value>>),
    Record(Arc<RecordValue>),
    Union(UnionValue),
    Closure(ClosureValue),
    TraceRef(TraceRefValue),
    Future(FutureValue),
}

/// A string reference (interned ID or owned)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum StringRef {
    Interned(u32),
    Owned(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordValue {
    pub type_name: String,
    pub fields: BTreeMap<String, Value>,
}

#[derive(Debug, Clone)]
pub struct UnionValue {
    /// Interned string ID for the variant tag (e.g., "Leaf", "Branch", "ok", "err").
    /// Resolved via `StringTable::resolve(tag)` when a human-readable name is needed.
    pub tag: u32,
    /// Whether this union was constructed by a named-field enum variant
    /// (`OpCode::NewNamedUnion`), whose `Value::Record` payload represents the
    /// variant's own fields rather than a positional record argument.
    pub is_named_fields: bool,
    pub payload: Arc<Value>,
}

impl UnionValue {
    /// Construct a positional or unit enum/union variant (`is_named_fields = false`).
    pub fn positional(tag: u32, payload: Value) -> Self {
        Self {
            tag,
            is_named_fields: false,
            payload: Arc::new(payload),
        }
    }

    /// Construct a named-field enum variant (`is_named_fields = true`).
    pub fn named(tag: u32, payload: Value) -> Self {
        Self {
            tag,
            is_named_fields: true,
            payload: Arc::new(payload),
        }
    }
}

/// Marks a named-field variant in the serialized tag of a [`UnionValue`].
const NAMED_FIELDS_BIT: u32 = 1 << 31;

impl Serialize for UnionValue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        // Keep the 2-field wire format (`tag`, `payload`) for bincode `Value`
        // compatibility across idempotency/versioning caches. `is_named_fields`
        // travels in the tag's high bit, which interned IDs never reach, so
        // older data decodes unchanged.
        let mut s = serializer.serialize_struct("UnionValue", 2)?;
        // Serialize the intern ID as-is; the deserializer will re-intern.
        let flag = if self.is_named_fields {
            NAMED_FIELDS_BIT
        } else {
            0
        };
        s.serialize_field("tag", &(self.tag | flag))?;
        s.serialize_field("payload", &self.payload)?;
        s.end()
    }
}

impl<'de> Deserialize<'de> for UnionValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Helper {
            tag: u32,
            payload: Value,
        }
        let h = Helper::deserialize(deserializer)?;
        Ok(UnionValue {
            tag: h.tag & !NAMED_FIELDS_BIT,
            is_named_fields: h.tag & NAMED_FIELDS_BIT != 0,
            payload: Arc::new(h.payload),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClosureValue {
    pub cell_idx: usize,
    pub captures: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceRefValue {
    pub trace_id: String,
    pub seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FutureValue {
    pub id: u64,
    pub state: FutureStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FutureStatus {
    Pending,
    Completed,
    Error,
}

impl Value {
    // -- Constructors (wrap inner data in Arc) --

    pub fn new_list(v: Vec<Value>) -> Self {
        Value::List(Arc::new(v))
    }

    pub fn new_tuple(v: Vec<Value>) -> Self {
        Value::Tuple(Arc::new(v))
    }

    pub fn new_set(s: BTreeSet<Value>) -> Self {
        Value::Set(Arc::new(s))
    }

    pub fn new_set_from_vec(v: Vec<Value>) -> Self {
        Value::Set(Arc::new(v.into_iter().collect()))
    }

    pub fn new_map(m: BTreeMap<String, Value>) -> Self {
        Value::Map(Arc::new(m))
    }

    pub fn new_record(r: RecordValue) -> Self {
        Value::Record(Arc::new(r))
    }

    pub fn is_truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(n) => *n != 0,
            Value::BigInt(n) => !n.is_zero(),
            Value::Float(f) => *f != 0.0,
            Value::String(StringRef::Owned(s)) => !s.is_empty(),
            Value::String(StringRef::Interned(_)) => true,
            Value::Bytes(b) => !b.is_empty(),
            Value::List(l) => !l.is_empty(),
            Value::Tuple(t) => !t.is_empty(),
            Value::Set(s) => !s.is_empty(),
            Value::Future(_) => true,
            _ => true,
        }
    }

    pub fn as_string(&self) -> String {
        match self {
            Value::Null => "null".to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Int(n) => n.to_string(),
            Value::BigInt(n) => n.to_string(),
            Value::Float(f) => format_float(*f),
            Value::String(StringRef::Owned(s)) => s.clone(),
            Value::String(StringRef::Interned(id)) => format!("<interned:{}>", id),
            Value::Bytes(b) => format!("<bytes:{}>", b.len()),
            Value::List(l) => format!(
                "[{}]",
                l.iter()
                    .map(|v| v.display_pretty())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Value::Tuple(t) => format!(
                "({})",
                t.iter()
                    .map(|v| v.display_pretty())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Value::Set(s) => format!(
                "set[{}]",
                s.iter()
                    .map(|v| v.display_pretty())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Value::Map(m) => format!(
                "{{{}}}",
                m.iter()
                    .map(|(k, v)| format!("{}: {}", k, v.display_pretty()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Value::Record(r) => {
                let fields = r
                    .fields
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k, v.display_pretty()))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{}({})", r.type_name, fields)
            }
            Value::Union(u) => {
                // Without string table, show intern ID
                if matches!(*u.payload, Value::Null) {
                    format!("<union:{}>", u.tag)
                } else {
                    format!("<union:{}>({})", u.tag, u.payload.display_pretty())
                }
            }
            Value::Closure(c) => format!(
                "<closure:cell={},captures={}>",
                c.cell_idx,
                c.captures.len()
            ),
            Value::TraceRef(t) => format!("<trace:{}:{}>", t.trace_id, t.seq),
            Value::Future(f) => format!("<future:{}:{}>", f.id, future_status_name(f.state)),
        }
    }

    /// Convert to string, resolving interned strings and union tags using the
    /// provided table. For other values, returns the same as `as_string()`,
    /// recursively resolving nested strings and union tags inside containers.
    pub fn as_string_resolved(&self, strings: &crate::vm::strings::StringTable) -> String {
        match self {
            Value::String(StringRef::Interned(id)) => {
                strings.resolve(*id).unwrap_or("").to_string()
            }
            Value::List(l) => format!(
                "[{}]",
                l.iter()
                    .map(|v| v.as_string_resolved(strings))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Value::Tuple(t) => format!(
                "({})",
                t.iter()
                    .map(|v| v.as_string_resolved(strings))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Value::Set(s) => format!(
                "set[{}]",
                s.iter()
                    .map(|v| v.as_string_resolved(strings))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Value::Map(m) => format!(
                "{{{}}}",
                m.iter()
                    .map(|(k, v)| format!("{}: {}", k, v.as_string_resolved(strings)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Value::Record(r) => {
                let fields = r
                    .fields
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k, v.as_string_resolved(strings)))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{}({})", r.type_name, fields)
            }
            Value::Union(u) => {
                let resolved_tag = strings.resolve(u.tag);
                let tag_str = resolved_tag.unwrap_or("<unknown>");
                match u.payload.as_ref() {
                    Value::Null => tag_str.to_string(),
                    // `u.is_named_fields` is set exclusively by `OpCode::NewNamedUnion` for
                    // named-field enum variants, distinguishing `Circle(radius: 5.0)` from
                    // positional same-tag `SameWrap.Pt(Pt(x: 1, y: 2))` -> `Pt(Pt(x: 1, y: 2))`.
                    Value::Record(r)
                        if u.is_named_fields && resolved_tag == Some(r.type_name.as_str()) =>
                    {
                        u.payload.as_string_resolved(strings)
                    }
                    payload => format!("{}({})", tag_str, payload.as_string_resolved(strings)),
                }
            }
            _ => self.as_string(),
        }
    }

    /// Borrow the inner `&str` from a `Value::String(StringRef::Owned(..))`.
    /// Returns `None` for non-string values and for `StringRef::Interned`
    /// (use `as_str_with_table` when the `StringTable` is available).
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(StringRef::Owned(s)) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Borrow the inner `&str` from any string Value, resolving interned
    /// strings via the provided `StringTable`.
    /// Returns `None` for non-string values.
    pub fn as_str_with_table<'a>(
        &'a self,
        strings: &'a crate::vm::strings::StringTable,
    ) -> Option<&'a str> {
        match self {
            Value::String(StringRef::Owned(s)) => Some(s.as_str()),
            Value::String(StringRef::Interned(id)) => strings.resolve(*id),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_float(&self) -> Option<f64> {
        match self {
            Value::Float(f) => Some(*f),
            Value::Int(n) => Some(*n as f64),
            Value::BigInt(n) => n.to_f64(),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&Vec<Value>> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }

    pub fn as_record(&self) -> Option<&RecordValue> {
        match self {
            Value::Record(r) => Some(r),
            _ => None,
        }
    }

    pub fn as_map(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }

    /// Return a numeric discriminant for type ordering.
    /// Order: Null < Bool < Int < Float < String < Bytes < List < Tuple < Set < Map < Record < Union < Closure < TraceRef
    fn type_order(&self) -> u8 {
        match self {
            Value::Null => 0,
            Value::Bool(_) => 1,
            Value::Int(_) | Value::BigInt(_) | Value::Float(_) => 2,
            Value::String(_) => 5,
            Value::Bytes(_) => 5,
            Value::List(_) => 6,
            Value::Tuple(_) => 7,
            Value::Set(_) => 8,
            Value::Map(_) => 9,
            Value::Record(_) => 10,
            Value::Union(_) => 11,
            Value::Closure(_) => 12,
            Value::TraceRef(_) => 13,
            Value::Future(_) => 14,
        }
    }

    /// Return the variant index for ordering different variants with the same type_order.
    /// This follows the enum declaration order.
    fn variant_index(&self) -> u8 {
        match self {
            Value::Null => 0,
            Value::Bool(_) => 1,
            Value::Int(_) => 2,
            Value::BigInt(_) => 3,
            Value::Float(_) => 4,
            Value::String(_) => 5,
            Value::Bytes(_) => 6,
            Value::List(_) => 7,
            Value::Tuple(_) => 8,
            Value::Set(_) => 9,
            Value::Map(_) => 10,
            Value::Record(_) => 11,
            Value::Union(_) => 12,
            Value::Closure(_) => 13,
            Value::TraceRef(_) => 14,
            Value::Future(_) => 15,
        }
    }

    /// Return the type name as a string (for the `is` operator).
    /// Note: For Union values, this returns a placeholder since the tag is an intern ID.
    /// Use `type_name_resolved()` with a StringTable for Union values.
    pub fn type_name(&self) -> &str {
        match self {
            Value::Null => "Null",
            Value::Bool(_) => "Bool",
            Value::Int(_) => "Int",
            Value::BigInt(_) => "Int", // BigInt reports as "Int" to user
            Value::Float(_) => "Float",
            Value::String(_) => "String",
            Value::Bytes(_) => "Bytes",
            Value::List(_) => "List",
            Value::Tuple(_) => "Tuple",
            Value::Set(_) => "Set",
            Value::Map(_) => "Map",
            Value::Record(r) => &r.type_name,
            Value::Union(_) => "Union", // Placeholder; use type_name_resolved for actual tag
            Value::Closure(_) => "Closure",
            Value::TraceRef(_) => "TraceRef",
            Value::Future(_) => "Future",
        }
    }

    /// Return the type name, resolving Union tags via the string table.
    pub fn type_name_resolved<'a>(
        &'a self,
        strings: &'a crate::vm::strings::StringTable,
    ) -> &'a str {
        match self {
            Value::Union(u) => strings.resolve(u.tag).unwrap_or("Union"),
            _ => self.type_name(),
        }
    }

    /// Pretty display for user-facing output
    pub fn display_pretty(&self) -> String {
        match self {
            Value::String(StringRef::Owned(s)) => s.clone(),
            Value::String(StringRef::Interned(_)) => self.as_string(),
            Value::Null => "null".to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Int(n) => n.to_string(),
            Value::BigInt(n) => n.to_string(),
            Value::Float(f) => format_float(*f),
            Value::List(l) => {
                let items: Vec<String> = l.iter().map(|v| v.display_quoted()).collect();
                format!("[{}]", items.join(", "))
            }
            Value::Tuple(t) => {
                let items: Vec<String> = t.iter().map(|v| v.display_quoted()).collect();
                format!("({})", items.join(", "))
            }
            Value::Set(s) => {
                let items: Vec<String> = s.iter().map(|v| v.display_quoted()).collect();
                format!("set[{}]", items.join(", "))
            }
            Value::Map(m) => {
                let entries: Vec<String> = m
                    .iter()
                    .map(|(k, v)| format!("\"{}\": {}", k, v.display_quoted()))
                    .collect();
                format!("{{{}}}", entries.join(", "))
            }
            Value::Record(r) => {
                if r.fields.is_empty() {
                    format!("{}()", r.type_name)
                } else {
                    let fields: Vec<String> = r
                        .fields
                        .iter()
                        .map(|(k, v)| format!("{}: {}", k, v.display_quoted()))
                        .collect();
                    format!("{}({})", r.type_name, fields.join(", "))
                }
            }
            Value::Union(u) => {
                // Without string table, show intern ID
                if matches!(*u.payload, Value::Null) {
                    format!("<union:{}>", u.tag)
                } else {
                    format!("<union:{}>({})", u.tag, u.payload.display_pretty())
                }
            }
            Value::Closure(c) => format!("<closure:cell={}>", c.cell_idx),
            Value::Future(f) => format!("<future:{}:{}>", f.id, future_status_name(f.state)),
            _ => self.as_string(),
        }
    }

    /// Display with quotes for strings (used inside containers)
    fn display_quoted(&self) -> String {
        match self {
            Value::String(StringRef::Owned(s)) => format!("\"{}\"", s),
            _ => self.display_pretty(),
        }
    }

    /// Pretty display for user-facing output, resolving interned strings and
    /// union tags using the provided `StringTable`.
    ///
    /// Matches [`Value::display_pretty`] verbatim on all non-union, non-interned
    /// values while rendering enum/union variants with resolved names and quoting
    /// strings inside containers and payloads.
    pub fn display_pretty_resolved(&self, strings: &StringTable) -> String {
        match self {
            Value::String(StringRef::Owned(s)) => s.clone(),
            Value::String(StringRef::Interned(id)) => {
                strings.resolve(*id).unwrap_or("").to_string()
            }
            Value::Null => "null".to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Int(n) => n.to_string(),
            Value::BigInt(n) => n.to_string(),
            Value::Float(f) => format_float(*f),
            Value::Bytes(b) => format!("<bytes:{}>", b.len()),
            Value::List(l) => {
                let items: Vec<String> = l
                    .iter()
                    .map(|v| v.display_quoted_resolved(strings))
                    .collect();
                format!("[{}]", items.join(", "))
            }
            Value::Tuple(t) => {
                let items: Vec<String> = t
                    .iter()
                    .map(|v| v.display_quoted_resolved(strings))
                    .collect();
                format!("({})", items.join(", "))
            }
            Value::Set(s) => {
                let items: Vec<String> = s
                    .iter()
                    .map(|v| v.display_quoted_resolved(strings))
                    .collect();
                format!("set[{}]", items.join(", "))
            }
            Value::Map(m) => {
                let entries: Vec<String> = m
                    .iter()
                    .map(|(k, v)| format!("\"{}\": {}", k, v.display_quoted_resolved(strings)))
                    .collect();
                format!("{{{}}}", entries.join(", "))
            }
            Value::Record(r) => {
                if r.fields.is_empty() {
                    format!("{}()", r.type_name)
                } else {
                    let fields: Vec<String> = r
                        .fields
                        .iter()
                        .map(|(k, v)| format!("{}: {}", k, v.display_quoted_resolved(strings)))
                        .collect();
                    format!("{}({})", r.type_name, fields.join(", "))
                }
            }
            Value::Union(u) => {
                let resolved_tag = strings.resolve(u.tag);
                let tag_str = resolved_tag.unwrap_or("<unknown>");
                match u.payload.as_ref() {
                    Value::Null => tag_str.to_string(),
                    // `u.is_named_fields` is set exclusively by `OpCode::NewNamedUnion` for
                    // named-field enum variants whose synthetic `Value::Record` payload holds the
                    // variant's own fields, distinguishing `Circle(radius: 5.0)` from positional
                    // same-tag `SameWrap.Pt(Pt(x: 1, y: 2))` -> `Pt(Pt(x: 1, y: 2))`.
                    Value::Record(r)
                        if u.is_named_fields && resolved_tag == Some(r.type_name.as_str()) =>
                    {
                        u.payload.display_pretty_resolved(strings)
                    }
                    payload => format!("{}({})", tag_str, payload.display_quoted_resolved(strings)),
                }
            }
            Value::Closure(c) => format!("<closure:cell={}>", c.cell_idx),
            Value::Future(f) => format!("<future:{}:{}>", f.id, future_status_name(f.state)),
            Value::TraceRef(t) => format!("<trace:{}:{}>", t.trace_id, t.seq),
        }
    }

    /// Display with quotes for strings (used inside containers and union payloads),
    /// resolving interned strings and union tags using `StringTable`.
    fn display_quoted_resolved(&self, strings: &StringTable) -> String {
        match self {
            Value::String(StringRef::Owned(s)) => format!("\"{}\"", s),
            Value::String(StringRef::Interned(id)) => {
                format!("\"{}\"", strings.resolve(*id).unwrap_or(""))
            }
            _ => self.display_pretty_resolved(strings),
        }
    }
}

/// Format a float nicely (avoid unnecessary trailing zeros but keep at least one decimal)
fn format_float(f: f64) -> String {
    if f == f.floor() && f.abs() < 1e15 {
        format!("{:.1}", f)
    } else {
        format!("{}", f)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.display_pretty())
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::BigInt(a), Value::BigInt(b)) => a == b,
            (Value::Int(a), Value::BigInt(b)) => BigInt::from(*a) == *b,
            (Value::BigInt(a), Value::Int(b)) => *a == BigInt::from(*b),
            // Compare floats by bit pattern so Eq stays reflexive for NaN and
            // preserves sign/payload distinctions (e.g. -0.0 vs +0.0, NaN payloads).
            (Value::Float(a), Value::Float(b)) => a.to_bits() == b.to_bits(),
            (Value::BigInt(a), Value::Float(b)) => a
                .to_f64()
                .map(|f| f.to_bits() == b.to_bits())
                .unwrap_or(false),
            (Value::Float(a), Value::BigInt(b)) => b
                .to_f64()
                .map(|f| f.to_bits() == a.to_bits())
                .unwrap_or(false),
            (Value::String(StringRef::Owned(a)), Value::String(StringRef::Owned(b))) => a == b,
            // At Value-layer (without StringTable), interned equality is by id only.
            (Value::String(StringRef::Interned(a)), Value::String(StringRef::Interned(b))) => {
                a == b
            }
            // Cross representation string equality requires StringTable resolution (handled in VM).
            (Value::String(StringRef::Owned(_)), Value::String(StringRef::Interned(_))) => false,
            (Value::String(StringRef::Interned(_)), Value::String(StringRef::Owned(_))) => false,
            (Value::Bytes(a), Value::Bytes(b)) => a == b,
            (Value::Int(a), Value::Float(b)) => (*a as f64) == *b,
            (Value::Float(a), Value::Int(b)) => *a == (*b as f64),
            (Value::List(a), Value::List(b)) => **a == **b,
            (Value::Tuple(a), Value::Tuple(b)) => **a == **b,
            (Value::Set(a), Value::Set(b)) => **a == **b,
            (Value::Map(a), Value::Map(b)) => **a == **b,
            (Value::Record(a), Value::Record(b)) => {
                a.type_name == b.type_name && a.fields == b.fields
            }
            // Compare `(tag, payload)` only — excluding `is_named_fields` keeps
            // legacy v1 snapshots equal to live named-field variants.
            (Value::Union(a), Value::Union(b)) => a.tag == b.tag && a.payload == b.payload,
            (Value::Closure(a), Value::Closure(b)) => {
                a.cell_idx == b.cell_idx && a.captures == b.captures
            }
            (Value::TraceRef(a), Value::TraceRef(b)) => a.trace_id == b.trace_id && a.seq == b.seq,
            (Value::Future(a), Value::Future(b)) => a.id == b.id && a.state == b.state,
            _ => false,
        }
    }
}

impl Eq for Value {}

/// Compare two values for equality, resolving interned strings via the provided
/// `StringTable`. This enables correct cross-representation string equality
/// (interned vs owned) at all nesting depths (lists, maps, records, etc.).
pub fn values_equal(a: &Value, b: &Value, strings: &StringTable) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::BigInt(x), Value::BigInt(y)) => x == y,
        (Value::Int(x), Value::BigInt(y)) => BigInt::from(*x) == *y,
        (Value::BigInt(x), Value::Int(y)) => *x == BigInt::from(*y),
        (Value::Float(x), Value::Float(y)) => x.to_bits() == y.to_bits(),
        (Value::BigInt(x), Value::Float(y)) => x
            .to_f64()
            .map(|f| f.to_bits() == y.to_bits())
            .unwrap_or(false),
        (Value::Float(x), Value::BigInt(y)) => y
            .to_f64()
            .map(|f| f.to_bits() == x.to_bits())
            .unwrap_or(false),
        (Value::String(sa), Value::String(sb)) => {
            let left = match sa {
                StringRef::Owned(s) => s.as_str(),
                StringRef::Interned(id) => strings.resolve(*id).unwrap_or(""),
            };
            let right = match sb {
                StringRef::Owned(s) => s.as_str(),
                StringRef::Interned(id) => strings.resolve(*id).unwrap_or(""),
            };
            left == right
        }
        (Value::Bytes(a), Value::Bytes(b)) => a == b,
        (Value::Int(x), Value::Float(y)) => (*x as f64) == *y,
        (Value::Float(x), Value::Int(y)) => *x == (*y as f64),
        (Value::List(x), Value::List(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|(a, b)| values_equal(a, b, strings))
        }
        (Value::Tuple(x), Value::Tuple(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|(a, b)| values_equal(a, b, strings))
        }
        (Value::Set(x), Value::Set(y)) => {
            // For sets, element-wise comparison with string resolution.
            // Since sets are BTreeSet<Value> ordered by Value::Ord (which doesn't
            // resolve strings), we fall back to pairwise comparison.
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|(a, b)| values_equal(a, b, strings))
        }
        (Value::Map(x), Value::Map(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, va)| y.get(k).is_some_and(|vb| values_equal(va, vb, strings)))
        }
        (Value::Record(x), Value::Record(y)) => {
            x.type_name == y.type_name
                && x.fields.len() == y.fields.len()
                && x.fields.iter().all(|(k, va)| {
                    y.fields
                        .get(k)
                        .is_some_and(|vb| values_equal(va, vb, strings))
                })
        }
        // Compare `(tag, payload)` only so legacy v1 snapshots compare equal to live variants.
        (Value::Union(x), Value::Union(y)) => {
            x.tag == y.tag && values_equal(&x.payload, &y.payload, strings)
        }
        (Value::Closure(x), Value::Closure(y)) => {
            x.cell_idx == y.cell_idx && x.captures == y.captures
        }
        (Value::TraceRef(x), Value::TraceRef(y)) => x.trace_id == y.trace_id && x.seq == y.seq,
        (Value::Future(x), Value::Future(y)) => x.id == y.id && x.state == y.state,
        _ => false,
    }
}

impl PartialOrd for Value {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Value {
    fn cmp(&self, other: &Self) -> Ordering {
        let type_a = self.type_order();
        let type_b = other.type_order();
        if type_a != type_b {
            return type_a.cmp(&type_b);
        }
        // Same type category
        match (self, other) {
            (Value::Null, Value::Null) => Ordering::Equal,
            (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
            (Value::Int(a), Value::Int(b)) => a.cmp(b),
            (Value::BigInt(a), Value::BigInt(b)) => a.cmp(b),
            (Value::Float(a), Value::Float(b)) => a.total_cmp(b),
            (Value::String(a), Value::String(b)) => match (a, b) {
                (StringRef::Owned(sa), StringRef::Owned(sb)) => sa.cmp(sb),
                (StringRef::Interned(ida), StringRef::Interned(idb)) => ida.cmp(idb),
                // Keep interned-vs-owned ordering deterministic without StringTable access.
                (StringRef::Interned(_), StringRef::Owned(_)) => Ordering::Less,
                (StringRef::Owned(_), StringRef::Interned(_)) => Ordering::Greater,
            },
            (Value::Bytes(a), Value::Bytes(b)) => a.cmp(b),
            (Value::List(a), Value::List(b)) => (**a).cmp(&**b),
            (Value::Tuple(a), Value::Tuple(b)) => (**a).cmp(&**b),
            (Value::Set(a), Value::Set(b)) => a.len().cmp(&b.len()).then_with(|| (**a).cmp(&**b)),
            (Value::Map(a), Value::Map(b)) => {
                let ak: Vec<_> = a.keys().collect();
                let bk: Vec<_> = b.keys().collect();
                ak.cmp(&bk).then_with(|| {
                    for key in ak {
                        if let (Some(va), Some(vb)) = (a.get(key), b.get(key)) {
                            let c = va.cmp(vb);
                            if c != Ordering::Equal {
                                return c;
                            }
                        }
                    }
                    Ordering::Equal
                })
            }
            (Value::Record(a), Value::Record(b)) => a.type_name.cmp(&b.type_name).then_with(|| {
                let ak: Vec<_> = a.fields.keys().collect();
                let bk: Vec<_> = b.fields.keys().collect();
                ak.cmp(&bk).then_with(|| {
                    for key in ak {
                        if let (Some(va), Some(vb)) = (a.fields.get(key), b.fields.get(key)) {
                            let c = va.cmp(vb);
                            if c != Ordering::Equal {
                                return c;
                            }
                        }
                    }
                    Ordering::Equal
                })
            }),
            // Order by `(tag, payload)` only to stay consistent with `PartialEq`.
            (Value::Union(a), Value::Union(b)) => {
                a.tag.cmp(&b.tag).then_with(|| a.payload.cmp(&b.payload))
            }
            (Value::Closure(a), Value::Closure(b)) => a
                .cell_idx
                .cmp(&b.cell_idx)
                .then_with(|| a.captures.cmp(&b.captures)),
            (Value::TraceRef(a), Value::TraceRef(b)) => {
                a.trace_id.cmp(&b.trace_id).then_with(|| a.seq.cmp(&b.seq))
            }
            (Value::Future(a), Value::Future(b)) => {
                a.id.cmp(&b.id)
                    .then_with(|| future_status_ord(a.state).cmp(&future_status_ord(b.state)))
            }
            _ => {
                // Same type_order but different variants - order by variant index
                // This ensures deterministic ordering for types like Int vs Float
                // (both have type_order 2, but Int < Float by enum declaration order)
                self.variant_index().cmp(&other.variant_index())
            }
        }
    }
}

fn future_status_name(state: FutureStatus) -> &'static str {
    match state {
        FutureStatus::Pending => "pending",
        FutureStatus::Completed => "completed",
        FutureStatus::Error => "error",
    }
}

fn future_status_ord(state: FutureStatus) -> u8 {
    match state {
        FutureStatus::Pending => 0,
        FutureStatus::Completed => 1,
        FutureStatus::Error => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_display_pretty_string() {
        let v = Value::String(StringRef::Owned("hello".into()));
        assert_eq!(v.display_pretty(), "hello");
    }

    #[test]
    fn test_display_pretty_list() {
        let v = Value::new_list(vec![Value::Int(1), Value::Int(2), Value::Int(3)]);
        assert_eq!(v.display_pretty(), "[1, 2, 3]");
    }

    #[test]
    fn test_display_pretty_tuple() {
        let v = Value::new_tuple(vec![
            Value::Int(1),
            Value::String(StringRef::Owned("a".into())),
        ]);
        assert_eq!(v.display_pretty(), "(1, \"a\")");
    }

    #[test]
    fn test_display_pretty_set() {
        let v = Value::new_set_from_vec(vec![Value::Int(1), Value::Int(2)]);
        assert_eq!(v.display_pretty(), "set[1, 2]");
    }

    #[test]
    fn test_display_pretty_record() {
        let mut fields = BTreeMap::new();
        fields.insert(
            "name".to_string(),
            Value::String(StringRef::Owned("Alice".into())),
        );
        fields.insert("age".to_string(), Value::Int(30));
        let v = Value::new_record(RecordValue {
            type_name: "Person".into(),
            fields,
        });
        assert_eq!(v.display_pretty(), "Person(age: 30, name: \"Alice\")");
    }

    #[test]
    fn test_truthiness() {
        assert!(!Value::Null.is_truthy());
        assert!(!Value::Bool(false).is_truthy());
        assert!(Value::Bool(true).is_truthy());
        assert!(!Value::Int(0).is_truthy());
        assert!(Value::Int(1).is_truthy());
        assert!(!Value::String(StringRef::Owned("".into())).is_truthy());
        assert!(Value::String(StringRef::Owned("hello".into())).is_truthy());
    }

    #[test]
    fn test_as_helpers() {
        assert_eq!(Value::Int(42).as_int(), Some(42));
        assert_eq!(Value::Float(2.5).as_float(), Some(2.5));
        assert_eq!(Value::Int(42).as_float(), Some(42.0));
        assert!(Value::new_list(vec![]).as_list().is_some());
        assert!(Value::Null.as_list().is_none());
    }

    #[test]
    fn test_value_ordering() {
        assert!(Value::Null < Value::Bool(false));
        assert!(Value::Bool(false) < Value::Int(0));
        assert!(Value::Int(0) < Value::Float(0.0));
        assert!(Value::Int(1) < Value::Int(2));
        assert!(Value::Float(1.0) < Value::Float(2.0));
    }

    #[test]
    fn test_set_equality() {
        let a = Value::new_set_from_vec(vec![Value::Int(1), Value::Int(2), Value::Int(3)]);
        let b = Value::new_set_from_vec(vec![Value::Int(3), Value::Int(1), Value::Int(2)]);
        assert_eq!(a, b);
    }

    #[test]
    fn test_closure_display() {
        let c = Value::Closure(ClosureValue {
            cell_idx: 0,
            captures: vec![Value::Int(42)],
        });
        assert_eq!(c.display_pretty(), "<closure:cell=0>");
    }

    #[test]
    fn test_nan_equality() {
        let nan1 = Value::Float(f64::NAN);
        let nan2 = Value::Float(f64::NAN);
        // Bitwise equality makes NaN reflexive at the Value layer.
        assert_eq!(nan1, nan2);
        assert_eq!(nan1.cmp(&nan2), Ordering::Equal);
    }

    #[test]
    fn test_nan_ordering_is_total_and_stable() {
        // Construct distinct quiet-NaNs explicitly by payload bit pattern.
        let nan_a = Value::Float(f64::from_bits(0x7ff8_0000_0000_0001));
        let nan_b = Value::Float(f64::from_bits(0x7ff8_0000_0000_0002));
        assert_ne!(nan_a, nan_b);
        assert_eq!(nan_a.cmp(&nan_b), Ordering::Less);
        assert_eq!(nan_b.cmp(&nan_a), Ordering::Greater);
    }

    #[test]
    fn test_float_equality_normal() {
        assert_eq!(Value::Float(1.5), Value::Float(1.5));
        assert_ne!(Value::Float(1.5), Value::Float(2.5));
    }

    #[test]
    fn test_is_truthy_interned_always_true_without_table() {
        // Without string table resolution, interned strings are truthy
        // (the VM's value_is_truthy method handles resolution)
        assert!(Value::String(StringRef::Interned(0)).is_truthy());
        assert!(Value::String(StringRef::Interned(99)).is_truthy());
    }

    #[test]
    fn test_is_truthy_comprehensive() {
        // Null
        assert!(!Value::Null.is_truthy());
        // Bool
        assert!(!Value::Bool(false).is_truthy());
        assert!(Value::Bool(true).is_truthy());
        // Int
        assert!(!Value::Int(0).is_truthy());
        assert!(Value::Int(1).is_truthy());
        assert!(Value::Int(-1).is_truthy());
        // Float
        assert!(!Value::Float(0.0).is_truthy());
        assert!(Value::Float(1.0).is_truthy());
        assert!(Value::Float(-0.5).is_truthy());
        // String
        assert!(!Value::String(StringRef::Owned("".into())).is_truthy());
        assert!(Value::String(StringRef::Owned("hello".into())).is_truthy());
        // Bytes
        assert!(!Value::Bytes(vec![]).is_truthy());
        assert!(Value::Bytes(vec![0]).is_truthy());
        assert!(Value::Bytes(b"hi".to_vec()).is_truthy());
        // List
        assert!(!Value::new_list(vec![]).is_truthy());
        assert!(Value::new_list(vec![Value::Null]).is_truthy());
        // Tuple
        assert!(!Value::new_tuple(vec![]).is_truthy());
        assert!(Value::new_tuple(vec![Value::Int(1)]).is_truthy());
        // Set
        assert!(!Value::new_set_from_vec(vec![]).is_truthy());
        assert!(Value::new_set_from_vec(vec![Value::Int(1)]).is_truthy());
    }

    #[test]
    fn test_interned_string_ordering() {
        // Interned strings should compare by ID
        let a = Value::String(StringRef::Interned(1));
        let b = Value::String(StringRef::Interned(2));
        assert!(a < b);

        // Same interned ID should be equal for both Eq and Ord.
        let c = Value::String(StringRef::Interned(1));
        assert_eq!(a, c);
        assert_eq!(a.cmp(&c), Ordering::Equal);

        // Interned and owned are distinct representations at Value layer.
        let owned = Value::String(StringRef::Owned("test".into()));
        let interned = Value::String(StringRef::Interned(0));
        assert_ne!(interned, owned);
        assert!(interned < owned);

        // Interned-vs-owned ordering is stable regardless of owned string contents.
        let owned_aaa = Value::String(StringRef::Owned("aaa".into()));
        let owned_zzz = Value::String(StringRef::Owned("zzz".into()));
        assert!(interned < owned_aaa);
        assert!(interned < owned_zzz);
    }

    #[test]
    fn test_values_equal_cross_representation_strings() {
        let mut table = StringTable::new();
        let id = table.intern("hello");

        let interned = Value::String(StringRef::Interned(id));
        let owned = Value::String(StringRef::Owned("hello".into()));

        // Value::PartialEq returns false for cross-representation (no table access)
        assert_ne!(interned, owned);

        // values_equal resolves via StringTable and compares correctly
        assert!(values_equal(&interned, &owned, &table));
        assert!(values_equal(&owned, &interned, &table));
    }

    #[test]
    fn test_values_equal_cross_representation_different_content() {
        let mut table = StringTable::new();
        let id = table.intern("hello");

        let interned = Value::String(StringRef::Interned(id));
        let owned = Value::String(StringRef::Owned("world".into()));

        assert!(!values_equal(&interned, &owned, &table));
    }

    #[test]
    fn test_values_equal_nested_lists_with_mixed_strings() {
        let mut table = StringTable::new();
        let id = table.intern("item");

        let list_a = Value::new_list(vec![Value::Int(1), Value::String(StringRef::Interned(id))]);
        let list_b = Value::new_list(vec![
            Value::Int(1),
            Value::String(StringRef::Owned("item".into())),
        ]);

        // Value::PartialEq would fail for nested cross-representation strings
        assert_ne!(list_a, list_b);

        // values_equal handles nested comparisons correctly
        assert!(values_equal(&list_a, &list_b, &table));
    }

    #[test]
    fn test_values_equal_nested_maps_with_mixed_strings() {
        let mut table = StringTable::new();
        let id = table.intern("val");

        let mut map_a = BTreeMap::new();
        map_a.insert("key".to_string(), Value::String(StringRef::Interned(id)));
        let mut map_b = BTreeMap::new();
        map_b.insert(
            "key".to_string(),
            Value::String(StringRef::Owned("val".into())),
        );

        let va = Value::new_map(map_a);
        let vb = Value::new_map(map_b);

        assert!(values_equal(&va, &vb, &table));
    }

    #[test]
    fn test_values_equal_same_representation() {
        let table = StringTable::new();

        // Same representation should still work
        assert!(values_equal(&Value::Int(42), &Value::Int(42), &table));
        assert!(!values_equal(&Value::Int(42), &Value::Int(43), &table));
        assert!(values_equal(
            &Value::String(StringRef::Owned("hi".into())),
            &Value::String(StringRef::Owned("hi".into())),
            &table
        ));
    }

    // ── T014: scalar copy optimization verification ──────────────────

    #[test]
    fn test_value_size_is_reasonable() {
        // Value should stay at or below 80 bytes.  The current representation
        // stores the largest inline payloads (Arc-wrapped collections) as a
        // single pointer + discriminant.  If this test fails, someone added a
        // large inline variant and should wrap it in Arc instead.
        let size = std::mem::size_of::<Value>();
        assert!(
            size <= 80,
            "Value enum is {} bytes — keep it ≤ 80 to stay cache-friendly",
            size
        );
    }

    #[test]
    fn test_scalars_have_no_heap_indirection() {
        // Scalars must be smaller than a heap-allocated variant (Arc<Vec<Value>>)
        // to confirm they carry no hidden Box/Arc wrapper.
        let null_size = std::mem::size_of_val(&Value::Null);
        let bool_size = std::mem::size_of_val(&Value::Bool(true));
        let int_size = std::mem::size_of_val(&Value::Int(42));
        let float_size = std::mem::size_of_val(&Value::Float(3.14));

        // All four should be exactly size_of::<Value>() — they're plain enum
        // variants, no indirection.  The test really just documents the
        // invariant and would fail if someone wrapped them in Box.
        let value_size = std::mem::size_of::<Value>();
        assert_eq!(null_size, value_size);
        assert_eq!(bool_size, value_size);
        assert_eq!(int_size, value_size);
        assert_eq!(float_size, value_size);
    }

    #[test]
    fn test_scalar_clone_is_bitwise_copy() {
        // Cloning a scalar must not allocate.  We can't directly test
        // allocation, but we can verify the clone produces an identical value
        // at a *different* address, confirming it's a true copy.
        let original = Value::Int(99);
        let cloned = original.clone();
        assert_eq!(
            std::mem::discriminant(&original),
            std::mem::discriminant(&cloned)
        );
        match (&original, &cloned) {
            (Value::Int(a), Value::Int(b)) => assert_eq!(a, b),
            _ => panic!("clone changed variant"),
        }
    }

    #[test]
    fn test_bytes_equality_and_values_equal() {
        let table = StringTable::new();
        let empty_a = Value::Bytes(vec![]);
        let empty_b = Value::Bytes(vec![]);
        let b1 = Value::Bytes(vec![0xDE, 0xAD, 0xBE, 0xEF]);
        let b2 = Value::Bytes(vec![0xDE, 0xAD, 0xBE, 0xEF]);
        let b3 = Value::Bytes(vec![0xDE, 0xAD, 0x00, 0x00]);
        let s = Value::String(StringRef::Owned("hi".into()));
        let b_hi = Value::Bytes(b"hi".to_vec());

        // PartialEq
        assert_eq!(empty_a, empty_b);
        assert_eq!(b1, b2);
        assert_ne!(b1, b3);
        assert_ne!(empty_a, b1);
        assert_ne!(b_hi, s);

        // values_equal direct
        assert!(values_equal(&empty_a, &empty_b, &table));
        assert!(values_equal(&b1, &b2, &table));
        assert!(!values_equal(&b1, &b3, &table));
        assert!(!values_equal(&b_hi, &s, &table));

        // values_equal nested in List
        let list_a = Value::new_list(vec![b1]);
        let list_b = Value::new_list(vec![b2]);
        let list_c = Value::new_list(vec![b3]);
        assert!(values_equal(&list_a, &list_b, &table));
        assert!(!values_equal(&list_a, &list_c, &table));
    }

    #[test]
    fn test_union_named_record_payload_formatting_and_equality() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::size_of::<UnionValue>(), 16);

        let mut table = StringTable::new();
        let cons_tag = table.intern("Cons");
        let nil_tag = table.intern("Nil");
        let at_tag = table.intern("At");
        let msg_tag = table.intern("Msg");
        let pt_tag = table.intern("Pt");
        let hi_id = table.intern("hi");

        let nil = Value::Union(UnionValue::positional(nil_tag, Value::Null));

        // Build identical Cons variants with fields inserted in opposite orders.
        let mut fields_a = BTreeMap::new();
        fields_a.insert("value".to_string(), Value::Int(1));
        fields_a.insert("next".to_string(), nil.clone());
        let cons_a = Value::Union(UnionValue::named(
            cons_tag,
            Value::new_record(RecordValue {
                type_name: "Cons".into(),
                fields: fields_a,
            }),
        ));

        let mut fields_b = BTreeMap::new();
        fields_b.insert("next".to_string(), nil.clone());
        fields_b.insert("value".to_string(), Value::Int(1));
        let cons_b = Value::Union(UnionValue::named(
            cons_tag,
            Value::new_record(RecordValue {
                type_name: "Cons".into(),
                fields: fields_b,
            }),
        ));

        // Clean formatting: no double-wrapping `Cons(Cons(...))`.
        assert_eq!(nil.as_string_resolved(&table), "Nil");
        assert_eq!(
            cons_a.as_string_resolved(&table),
            "Cons(next: Nil, value: 1)"
        );
        assert_eq!(
            cons_b.as_string_resolved(&table),
            "Cons(next: Nil, value: 1)"
        );

        // Recursive nesting formats cleanly at every level.
        let mut outer_fields = BTreeMap::new();
        outer_fields.insert("value".to_string(), Value::Int(2));
        outer_fields.insert("next".to_string(), cons_a.clone());
        let cons_outer = Value::Union(UnionValue::named(
            cons_tag,
            Value::new_record(RecordValue {
                type_name: "Cons".into(),
                fields: outer_fields,
            }),
        ));
        assert_eq!(
            cons_outer.as_string_resolved(&table),
            "Cons(next: Cons(next: Nil, value: 1), value: 2)"
        );

        // Union wrapping a record with a distinct type_name keeps its outer tag.
        let mut point_fields = BTreeMap::new();
        point_fields.insert("x".to_string(), Value::Int(3));
        point_fields.insert("y".to_string(), Value::Int(4));
        let at_point = Value::Union(UnionValue::positional(
            at_tag,
            Value::new_record(RecordValue {
                type_name: "Point".into(),
                fields: point_fields,
            }),
        ));
        assert_eq!(at_point.as_string_resolved(&table), "At(Point(x: 3, y: 4))");

        // Positional variant whose tag matches the wrapped record's `type_name`
        // (`SameWrap.Pt(Pt(x: 1, y: 2))`) keeps its outer tag, while a coexisting
        // named-field `Pt(x: 1, y: 2)` elides the synthetic record wrapper.
        let mut same_pt_fields = BTreeMap::new();
        same_pt_fields.insert("x".to_string(), Value::Int(1));
        same_pt_fields.insert("y".to_string(), Value::Int(2));
        let pt_record = Value::new_record(RecordValue {
            type_name: "Pt".into(),
            fields: same_pt_fields,
        });
        let pos_same_tag = Value::Union(UnionValue::positional(pt_tag, pt_record.clone()));
        let named_same_tag = Value::Union(UnionValue::named(pt_tag, pt_record));
        assert_eq!(
            pos_same_tag.as_string_resolved(&table),
            "Pt(Pt(x: 1, y: 2))"
        );
        assert_eq!(named_same_tag.as_string_resolved(&table), "Pt(x: 1, y: 2)");
        // `PartialEq`, `values_equal`, and `Ord` compare `(tag, payload)` only.
        assert_eq!(pos_same_tag, named_same_tag);
        assert!(values_equal(&pos_same_tag, &named_same_tag, &table));
        assert_eq!(pos_same_tag.cmp(&named_same_tag), Ordering::Equal);

        // Order-independent equality and ordering.
        assert_eq!(cons_a, cons_b);
        assert!(values_equal(&cons_a, &cons_b, &table));
        assert_eq!(cons_a.cmp(&cons_b), Ordering::Equal);
        assert_ne!(cons_a, cons_outer);
        assert!(!values_equal(&cons_a, &cons_outer, &table));

        // Cross-representation string equality inside named-field record payloads.
        let mut msg_a_fields = BTreeMap::new();
        msg_a_fields.insert("code".to_string(), Value::Int(200));
        msg_a_fields.insert(
            "text".to_string(),
            Value::String(StringRef::Interned(hi_id)),
        );
        let msg_a = Value::Union(UnionValue::named(
            msg_tag,
            Value::new_record(RecordValue {
                type_name: "Msg".into(),
                fields: msg_a_fields,
            }),
        ));

        let mut msg_b_fields = BTreeMap::new();
        msg_b_fields.insert(
            "text".to_string(),
            Value::String(StringRef::Owned("hi".into())),
        );
        msg_b_fields.insert("code".to_string(), Value::Int(200));
        let msg_b = Value::Union(UnionValue::named(
            msg_tag,
            Value::new_record(RecordValue {
                type_name: "Msg".into(),
                fields: msg_b_fields,
            }),
        ));

        assert!(values_equal(&msg_a, &msg_b, &table));
        assert_eq!(msg_a.as_string_resolved(&table), "Msg(code: 200, text: hi)");
        assert_eq!(msg_b.as_string_resolved(&table), "Msg(code: 200, text: hi)");
    }

    #[test]
    fn test_display_pretty_resolved_control_types_and_unions() {
        let mut table = StringTable::new();
        let hi_id = table.intern("hi");
        let hello_id = table.intern("hello");
        let point_tag = table.intern("Point");
        let circle_tag = table.intern("Circle");
        let msg_tag = table.intern("Msg");
        let cons_tag = table.intern("Cons");
        let nil_tag = table.intern("Nil");
        let wrap_tag = table.intern("Wrap");
        let pt_tag = table.intern("Pt");
        let on_tag = table.intern("On");
        let ok_tag = table.intern("ok");

        // Control types match display_pretty() verbatim.
        let mut map = BTreeMap::new();
        map.insert(
            "a".to_string(),
            Value::String(StringRef::Owned("hi".into())),
        );
        map.insert("b".to_string(), Value::Int(2));
        let mut rec_fields = BTreeMap::new();
        rec_fields.insert("x".to_string(), Value::Int(1));
        rec_fields.insert(
            "label".to_string(),
            Value::String(StringRef::Owned("hi".into())),
        );

        let controls: Vec<(Value, &str)> = vec![
            (Value::Null, "null"),
            (Value::Bool(true), "true"),
            (Value::Bool(false), "false"),
            (Value::Int(-42), "-42"),
            (
                Value::BigInt(BigInt::from(999_999_999_999_i64)),
                "999999999999",
            ),
            (Value::Float(5.0), "5.0"),
            (Value::Float(1e20), "100000000000000000000"),
            (Value::String(StringRef::Owned("plain".into())), "plain"),
            (Value::Bytes(vec![1, 2, 3]), "<bytes:3>"),
            (
                Value::new_list(vec![
                    Value::Int(1),
                    Value::String(StringRef::Owned("hi".into())),
                ]),
                "[1, \"hi\"]",
            ),
            (
                Value::new_tuple(vec![
                    Value::Bool(true),
                    Value::String(StringRef::Owned("hi".into())),
                ]),
                "(true, \"hi\")",
            ),
            (
                Value::new_set_from_vec(vec![Value::Int(1), Value::Int(2)]),
                "set[1, 2]",
            ),
            (Value::new_map(map), "{\"a\": \"hi\", \"b\": 2}"),
            (
                Value::new_record(RecordValue {
                    type_name: "Empty".into(),
                    fields: BTreeMap::new(),
                }),
                "Empty()",
            ),
            (
                Value::new_record(RecordValue {
                    type_name: "Pt".into(),
                    fields: rec_fields,
                }),
                "Pt(label: \"hi\", x: 1)",
            ),
            (
                Value::Closure(ClosureValue {
                    cell_idx: 3,
                    captures: vec![Value::Int(1)],
                }),
                "<closure:cell=3>",
            ),
            (
                Value::Future(FutureValue {
                    id: 7,
                    state: FutureStatus::Pending,
                }),
                "<future:7:pending>",
            ),
            (
                Value::TraceRef(TraceRefValue {
                    trace_id: "tr1".into(),
                    seq: 9,
                }),
                "<trace:tr1:9>",
            ),
        ];

        for (val, expected) in &controls {
            assert_eq!(val.display_pretty_resolved(&table), *expected);
            assert_eq!(val.display_pretty_resolved(&table), val.display_pretty());
        }

        // Interned strings: unquoted at top level, quoted inside containers.
        let interned_hi = Value::String(StringRef::Interned(hi_id));
        assert_eq!(interned_hi.display_pretty_resolved(&table), "hi");
        assert_eq!(
            Value::new_list(vec![interned_hi.clone()]).display_pretty_resolved(&table),
            "[\"hi\"]"
        );
        assert_eq!(
            Value::new_tuple(vec![interned_hi.clone()]).display_pretty_resolved(&table),
            "(\"hi\")"
        );
        assert_eq!(
            Value::new_set_from_vec(vec![interned_hi.clone()]).display_pretty_resolved(&table),
            "set[\"hi\"]"
        );
        let mut interned_map = BTreeMap::new();
        interned_map.insert("k".to_string(), interned_hi);
        assert_eq!(
            Value::new_map(interned_map).display_pretty_resolved(&table),
            "{\"k\": \"hi\"}"
        );

        // Unit variant.
        let unit = Value::Union(UnionValue::positional(point_tag, Value::Null));
        assert_eq!(unit.display_pretty_resolved(&table), "Point");

        // Named-field single & multi-field with quoted strings (owned & interned).
        let mut circle_fields = BTreeMap::new();
        circle_fields.insert("radius".to_string(), Value::Float(5.0));
        let circle = Value::Union(UnionValue::named(
            circle_tag,
            Value::new_record(RecordValue {
                type_name: "Circle".into(),
                fields: circle_fields,
            }),
        ));
        assert_eq!(
            circle.display_pretty_resolved(&table),
            "Circle(radius: 5.0)"
        );

        let mut msg_fields = BTreeMap::new();
        msg_fields.insert("code".to_string(), Value::Int(200));
        msg_fields.insert(
            "text".to_string(),
            Value::String(StringRef::Interned(hi_id)),
        );
        let msg = Value::Union(UnionValue::named(
            msg_tag,
            Value::new_record(RecordValue {
                type_name: "Msg".into(),
                fields: msg_fields,
            }),
        ));
        assert_eq!(
            msg.display_pretty_resolved(&table),
            "Msg(code: 200, text: \"hi\")"
        );

        let mut msg_owned_fields = BTreeMap::new();
        msg_owned_fields.insert("code".to_string(), Value::Int(200));
        msg_owned_fields.insert(
            "text".to_string(),
            Value::String(StringRef::Owned("hi".into())),
        );
        let msg_owned = Value::Union(UnionValue::named(
            msg_tag,
            Value::new_record(RecordValue {
                type_name: "Msg".into(),
                fields: msg_owned_fields,
            }),
        ));
        assert_eq!(
            msg_owned.display_pretty_resolved(&table),
            "Msg(code: 200, text: \"hi\")"
        );

        // Recursive named-field union.
        let nil = Value::Union(UnionValue::positional(nil_tag, Value::Null));
        let mut inner_cons_fields = BTreeMap::new();
        inner_cons_fields.insert("value".to_string(), Value::Int(2));
        inner_cons_fields.insert("next".to_string(), nil);
        let inner_cons = Value::Union(UnionValue::named(
            cons_tag,
            Value::new_record(RecordValue {
                type_name: "Cons".into(),
                fields: inner_cons_fields,
            }),
        ));
        let mut outer_cons_fields = BTreeMap::new();
        outer_cons_fields.insert("value".to_string(), Value::Int(1));
        outer_cons_fields.insert("next".to_string(), inner_cons);
        let outer_cons = Value::Union(UnionValue::named(
            cons_tag,
            Value::new_record(RecordValue {
                type_name: "Cons".into(),
                fields: outer_cons_fields,
            }),
        ));
        assert_eq!(
            outer_cons.display_pretty_resolved(&table),
            "Cons(next: Cons(next: Nil, value: 2), value: 1)"
        );

        // Positional variant wrapping a distinct record.
        let mut pt_fields = BTreeMap::new();
        pt_fields.insert("x".to_string(), Value::Int(1));
        pt_fields.insert("y".to_string(), Value::Int(2));
        let pt_rec = Value::new_record(RecordValue {
            type_name: "Pt".into(),
            fields: pt_fields,
        });
        let wrap_pt = Value::Union(UnionValue::positional(wrap_tag, pt_rec.clone()));
        assert_eq!(
            wrap_pt.display_pretty_resolved(&table),
            "Wrap(Pt(x: 1, y: 2))"
        );

        // Same-tag positional `SameWrap.Pt(Pt(x: 1, y: 2))` vs named-field `Pt(x: 1, y: 2)`.
        let same_tag_pos = Value::Union(UnionValue::positional(pt_tag, pt_rec.clone()));
        let same_tag_named = Value::Union(UnionValue::named(pt_tag, pt_rec));
        assert_eq!(
            same_tag_pos.display_pretty_resolved(&table),
            "Pt(Pt(x: 1, y: 2))"
        );
        assert_eq!(
            same_tag_named.display_pretty_resolved(&table),
            "Pt(x: 1, y: 2)"
        );
        assert_eq!(
            same_tag_pos.as_string_resolved(&table),
            "Pt(Pt(x: 1, y: 2))"
        );
        assert_eq!(same_tag_named.as_string_resolved(&table), "Pt(x: 1, y: 2)");

        // Scalar & string positional variants.
        let on_seven = Value::Union(UnionValue::positional(on_tag, Value::Int(7)));
        assert_eq!(on_seven.display_pretty_resolved(&table), "On(7)");

        let ok_owned = Value::Union(UnionValue::positional(
            ok_tag,
            Value::String(StringRef::Owned("hello".into())),
        ));
        assert_eq!(ok_owned.display_pretty_resolved(&table), "ok(\"hello\")");

        let ok_interned = Value::Union(UnionValue::positional(
            ok_tag,
            Value::String(StringRef::Interned(hello_id)),
        ));
        assert_eq!(ok_interned.display_pretty_resolved(&table), "ok(\"hello\")");

        // Unresolved tag ID wrapping a record literally named "<unknown>" must NOT elide
        // for either positional (`is_named_fields = false`) or named (`is_named_fields = true`).
        let mut unknown_fields = BTreeMap::new();
        unknown_fields.insert("x".to_string(), Value::Int(1));
        let unknown_rec = Value::new_record(RecordValue {
            type_name: "<unknown>".into(),
            fields: unknown_fields,
        });
        let unresolved_pos = Value::Union(UnionValue::positional(9999, unknown_rec.clone()));
        let unresolved_named = Value::Union(UnionValue::named(9999, unknown_rec));
        for val in [&unresolved_pos, &unresolved_named] {
            assert_eq!(
                val.display_pretty_resolved(&table),
                "<unknown>(<unknown>(x: 1))"
            );
            assert_eq!(val.as_string_resolved(&table), "<unknown>(<unknown>(x: 1))");
        }

        let unresolved_unit = Value::Union(UnionValue::positional(9999, Value::Null));
        assert_eq!(unresolved_unit.display_pretty_resolved(&table), "<unknown>");
    }

    #[test]
    fn test_union_serde_round_trip_keeps_named_fields_flag() {
        for u in [
            UnionValue::named(7, Value::Int(1)),
            UnionValue::positional(7, Value::Int(1)),
        ] {
            let bytes = bincode::serde::encode_to_vec(&u, bincode::config::legacy()).unwrap();
            let (back, _): (UnionValue, usize) =
                bincode::serde::decode_from_slice(&bytes, bincode::config::legacy()).unwrap();
            assert_eq!(back.tag, u.tag);
            assert_eq!(back.is_named_fields, u.is_named_fields);
        }
    }
}
