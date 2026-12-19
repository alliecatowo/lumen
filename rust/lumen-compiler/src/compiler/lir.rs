//! LIR (Lumen Intermediate Representation) data types.
//! 32-bit fixed-width instructions, Lua-style register VM.

use num_bigint::BigInt;
use serde::{Deserialize, Serialize};

/// Opcodes for the Lumen register VM.
/// Hex values match SPEC section 40.2.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    strum_macros::EnumIter,
    strum_macros::EnumCount,
)]
#[repr(u8)]
pub enum OpCode {
    // Misc
    Nop = 0x00, // Ax: no operation

    // Register and constant ops
    LoadK = 0x01,    // A, Bx: load constant Bx into register A
    LoadNil = 0x02,  // A, B:  set registers A..A+B to nil
    LoadBool = 0x03, // A, B, C: load bool B into A; if C, skip next
    LoadInt = 0x04,  // A, sB: R[A] = sB as i64 (small integer)
    Move = 0x05,     // A, B:  copy register B to A
    MoveOwn = 0x0C,  // A, B:  move register B to A (B becomes Null) — used when B is dead after

    // Data construction
    NewList = 0x06,       // A, B:  create list from B values at A+1..
    NewMap = 0x07,        // A, B:  create map from B kv pairs at A+1..
    NewRecord = 0x08,     // A, Bx: create record of type Bx
    NewUnion = 0x09,      // A, B, C: create union tag=B payload=C
    NewTuple = 0x0A,      // A, B:  create tuple from B values at A+1..
    NewSet = 0x0B,        // A, B:  create set from B values at A+1..
    NewNamedUnion = 0x0D, // A, B, C: create named-field union tag=B payload=C

    // Access
    GetField = 0x10, // A, B, C: A = B.field[C]
    SetField = 0x11, // A, B, C: A.field[B] = C
    GetIndex = 0x12, // A, B, C: A = B[C]
    SetIndex = 0x13, // A, B, C: A[B] = C
    GetTuple = 0x14, // A, B, C: A = R[B].elements[C]

    // Arithmetic
    Add = 0x20,      // A, B, C: A = B + C
    Sub = 0x21,      // A, B, C: A = B - C
    Mul = 0x22,      // A, B, C: A = B * C
    Div = 0x23,      // A, B, C: A = B / C
    Mod = 0x24,      // A, B, C: A = B % C
    Pow = 0x25,      // A, B, C: A = B ** C
    Neg = 0x26,      // A, B:    A = -B
    Concat = 0x27,   // A, B, C: A = B ++ C
    FloorDiv = 0x2E, // A, B, C: A = B // C (floor division)

    // Bitwise
    BitOr = 0x28,  // A, B, C: A = B | C
    BitAnd = 0x29, // A, B, C: A = B & C
    BitXor = 0x2A, // A, B, C: A = B ^ C
    BitNot = 0x2B, // A, B:    A = ~B
    Shl = 0x2C,    // A, B, C: A = B << C
    Shr = 0x2D,    // A, B, C: A = B >> C

    // Comparison / logic
    Eq = 0x30,     // A, B, C: if (B == C) != A then skip next
    Lt = 0x31,     // A, B, C: if (B < C) != A then skip next
    Le = 0x32,     // A, B, C: if (B <= C) != A then skip next
    Not = 0x33,    // A, B:    A = not B
    And = 0x34,    // A, B, C: A = B and C
    Or = 0x35,     // A, B, C: A = B or C
    In = 0x36,     // A, B, C: A = B in C
    Is = 0x37,     // A, B, C: A = typeof(B) == type(C)
    NullCo = 0x38, // A, B, C: A = if B != null then B else C
    Test = 0x39,   // A, C: if (Reg[A] is truthy) != C then skip next

    // Control flow
    Jmp = 0x40,      // Ax: jump by signed offset
    Call = 0x41,     // A, B, C: call A with B args, C results
    TailCall = 0x42, // A, B, C: tail-call A with B args
    Return = 0x43,   // A, B: return B values starting from A
    Halt = 0x44,     // A: halt with error message in A
    Loop = 0x45,     // AsB: decrement counter, jump if > 0
    ForPrep = 0x46,  // A, sB: prepare for-loop
    ForLoop = 0x47,  // A, sB: iterate for-loop
    ForIn = 0x48,    // A, B, C: for-in iterator step
    Break = 0x49,    // Ax: break from enclosing loop
    Continue = 0x4A, // Ax: continue to next iteration

    // Intrinsics
    Intrinsic = 0x50, // A, B, C: A = intrinsic[B](args at C)

    // Closures
    Closure = 0x51,  // A, Bx: R[A] = closure(proto=Bx, upvalues from regs)
    GetUpval = 0x52, // A, B:  R[A] = upvalue[B]
    SetUpval = 0x53, // A, B:  upvalue[B] = R[A]

    // Effects
    ToolCall = 0x60,   // A, Bx: tool_call(tool=Bx, args from subsequent regs)
    Schema = 0x61,     // A, B: validate A against schema type B
    Emit = 0x62,       // A: emit output R[A]
    TraceRef = 0x63,   // A: R[A] = current trace reference
    Await = 0x64,      // A, B: R[A] = await future R[B]
    Spawn = 0x65,      // A, Bx: R[A] = spawn async(proto=Bx)
    Perform = 0x66,    // A, B, C: perform effect B, operation C, result to A
    HandlePush = 0x67, // Ax: push effect handler scope at offset Ax
    HandlePop = 0x68,  // pop current effect handler scope
    Resume = 0x69,     // A: resume suspended computation with value in A

    // List ops
    Append = 0x70, // A, B: append B to list A

    // Type checks
    IsVariant = 0x71, // A, Bx: if A is variant w/ tag Bx, skip next
    Unbox = 0x72,     // A, B: A = B.payload (for unions)
}

/// Intrinsic function IDs
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    strum_macros::EnumIter,
    strum_macros::EnumCount,
)]
#[repr(u8)]
pub enum IntrinsicId {
    Length = 0,
    Count = 1,
    Matches = 2,
    Hash = 3,
    Diff = 4,
    Patch = 5,
    Redact = 6,
    Validate = 7,
    TraceRef = 8,
    Print = 9,
    ToString = 10,
    ToInt = 11,
    ToFloat = 12,
    TypeOf = 13,
    Keys = 14,
    Values = 15,
    Contains = 16,
    Join = 17,
    Split = 18,
    Trim = 19,
    Upper = 20,
    Lower = 21,
    Replace = 22,
    Slice = 23,
    Append = 24,
    Range = 25,
    Abs = 26,
    Min = 27,
    Max = 28,
    // New stdlib intrinsics
    Sort = 29,
    Reverse = 30,
    Map = 31,
    Filter = 32,
    Reduce = 33,
    FlatMap = 34,
    Zip = 35,
    Enumerate = 36,
    Any = 37,
    All = 38,
    Find = 39,
    Position = 40,
    GroupBy = 41,
    Chunk = 42,
    Window = 43,
    Flatten = 44,
    Unique = 45,
    Take = 46,
    Drop = 47,
    First = 48,
    Last = 49,
    IsEmpty = 50,
    Chars = 51,
    StartsWith = 52,
    EndsWith = 53,
    IndexOf = 54,
    PadLeft = 55,
    PadRight = 56,
    Round = 57,
    Ceil = 58,
    Floor = 59,
    Sqrt = 60,
    Pow = 61,
    Log = 62,
    Sin = 63,
    Cos = 64,
    Clamp = 65,
    Clone = 66,
    Sizeof = 67,
    Debug = 68,
    ToSet = 69,
    // Map/Set operations
    HasKey = 70,
    Merge = 71,
    Size = 72,
    Add = 73,
    Remove = 74,
    Entries = 75,
    Compose = 76,
    Format = 77,
    Partition = 78,
    ReadDir = 79,
    Exists = 80,
    Mkdir = 81,
    Eval = 82,
    Guardrail = 83,
    Pattern = 84,
    Exit = 85,
    ReadLines = 86,
    WalkDir = 87,
    GlobMatch = 88,
    PathJoin = 89,
    PathParent = 90,
    PathExtension = 91,
    PathFilename = 92,
    PathStem = 93,
    Exec = 94,
    ReadStdin = 95,
    Eprint = 96,
    Eprintln = 97,
    CsvParse = 98,
    CsvEncode = 99,
    TomlParse = 100,
    TomlEncode = 101,
    RegexMatch = 102,
    RegexReplace = 103,
    RegexFindAll = 104,
    ReadLine = 105,
    StringConcat = 106,
    // HTTP client builtins
    HttpGet = 107,
    HttpPost = 108,
    HttpPut = 109,
    HttpDelete = 110,
    HttpRequest = 111,
    // TCP/UDP networking builtins
    TcpConnect = 112,
    TcpListen = 113,
    TcpSend = 114,
    TcpRecv = 115,
    UdpBind = 116,
    UdpSend = 117,
    UdpRecv = 118,
    TcpClose = 119,
    // Wave 4A: stdlib completeness (T361-T370)
    MapSortedKeys = 120,
    ParseInt = 121,
    ParseFloat = 122,
    Log2 = 123,
    Log10 = 124,
    IsNan = 125,
    IsInfinite = 126,
    MathPi = 127,
    MathE = 128,
    SortAsc = 129,
    SortDesc = 130,
    SortBy = 131,
    BinarySearch = 132,
    Hrtime = 133,
    FormatTime = 134,
    Args = 135,
    SetEnv = 136,
    EnvVars = 137,
}

/// A 32-bit instruction
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Instruction {
    pub op: OpCode,
    pub a: u8,
    pub b: u8,
    pub c: u8,
}

impl Instruction {
    pub fn abc(op: OpCode, a: u8, b: u8, c: u8) -> Self {
        Self { op, a, b, c }
    }
    pub fn abx(op: OpCode, a: u8, bx: u16) -> Self {
        Self {
            op,
            a,
            b: (bx >> 8) as u8,
            c: (bx & 0xFF) as u8,
        }
    }
    pub fn ax(op: OpCode, ax: u32) -> Self {
        Self {
            op,
            a: ((ax >> 16) & 0xFF) as u8,
            b: ((ax >> 8) & 0xFF) as u8,
            c: (ax & 0xFF) as u8,
        }
    }
    /// Signed 24-bit AX constructor for jump offsets (supports negative values)
    pub fn sax(op: OpCode, offset: i32) -> Self {
        let bits = (offset as u32) & 0xFFFFFF;
        Self {
            op,
            a: ((bits >> 16) & 0xFF) as u8,
            b: ((bits >> 8) & 0xFF) as u8,
            c: (bits & 0xFF) as u8,
        }
    }
    pub fn bx(&self) -> u16 {
        ((self.b as u16) << 8) | (self.c as u16)
    }
    pub fn ax_val(&self) -> u32 {
        ((self.a as u32) << 16) | ((self.b as u32) << 8) | (self.c as u32)
    }
    /// Signed 24-bit AX value with sign extension for jump offsets
    pub fn sax_val(&self) -> i32 {
        let raw = self.ax_val();
        if raw & 0x800000 != 0 {
            (raw | 0xFF000000) as i32
        } else {
            raw as i32
        }
    }
    pub fn sbx(&self) -> i16 {
        self.bx() as i16
    }

    /// Losslessly widen this 32-bit instruction to 64-bit encoding.
    /// All field values are zero-extended from 8-bit to 16-bit.
    pub fn widen(&self) -> Instruction64 {
        Instruction64 {
            op: self.op,
            a: self.a as u16,
            b: self.b as u16,
            c: self.c as u16,
            pad: 0,
        }
    }
}

/// A 64-bit instruction — experimental wider encoding for cells that exceed
/// the 32-bit `Instruction`'s 256-register / 64K-constant limits.
///
/// Layout (8 bytes total, fixed-width):
///
/// ```text
/// ABC format:  [op:8][a:16][b:16][c:16][pad:8]  — 65,536 registers per operand
/// ABx format:  [op:8][a:16][bx_hi:16][bx_lo:16][pad:8]  — 32-bit constant index
/// Ax  format:  [op:8][ax_hi:16][ax_mid:16][ax_lo:16][pad:8]  — 48-bit immediate
/// ```
///
/// This type is **additive** — it does not replace `Instruction`. Existing code
/// continues to use the 32-bit encoding. This type is available for future use
/// when a cell exceeds the 32-bit limits.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[repr(C)]
pub struct Instruction64 {
    pub op: OpCode,
    pub pad: u8,
    pub a: u16,
    pub b: u16,
    pub c: u16,
}

impl Instruction64 {
    /// Three-register constructor (ABC format).
    pub fn abc(op: OpCode, a: u16, b: u16, c: u16) -> Self {
        Self {
            op,
            a,
            b,
            c,
            pad: 0,
        }
    }

    /// Register + 32-bit constant index constructor (ABx format).
    /// The constant index is split across `b` (high 16 bits) and `c` (low 16 bits).
    pub fn abx(op: OpCode, a: u16, bx: u32) -> Self {
        Self {
            op,
            a,
            b: (bx >> 16) as u16,
            c: (bx & 0xFFFF) as u16,
            pad: 0,
        }
    }

    /// Unsigned 48-bit immediate constructor (Ax format).
    /// The value is split across `a` (high), `b` (mid), `c` (low), each 16 bits.
    pub fn ax(op: OpCode, ax: u64) -> Self {
        Self {
            op,
            a: ((ax >> 32) & 0xFFFF) as u16,
            b: ((ax >> 16) & 0xFFFF) as u16,
            c: (ax & 0xFFFF) as u16,
            pad: 0,
        }
    }

    /// Signed 48-bit immediate constructor (sAx format) for jump offsets.
    pub fn sax(op: OpCode, offset: i64) -> Self {
        let bits = (offset as u64) & 0xFFFF_FFFF_FFFF;
        Self {
            op,
            a: ((bits >> 32) & 0xFFFF) as u16,
            b: ((bits >> 16) & 0xFFFF) as u16,
            c: (bits & 0xFFFF) as u16,
            pad: 0,
        }
    }

    /// Reconstruct the 32-bit constant index from b (high) and c (low).
    pub fn bx(&self) -> u32 {
        ((self.b as u32) << 16) | (self.c as u32)
    }

    /// Reconstruct the unsigned 48-bit immediate from a, b, c.
    pub fn ax_val(&self) -> u64 {
        ((self.a as u64) << 32) | ((self.b as u64) << 16) | (self.c as u64)
    }

    /// Reconstruct the signed 48-bit immediate with sign extension.
    pub fn sax_val(&self) -> i64 {
        let raw = self.ax_val();
        // Sign bit is bit 47
        if raw & (1u64 << 47) != 0 {
            (raw | 0xFFFF_0000_0000_0000) as i64
        } else {
            raw as i64
        }
    }

    /// Signed 32-bit reinterpretation of bx() for signed constant offsets.
    pub fn sbx(&self) -> i32 {
        self.bx() as i32
    }

    /// Size of one instruction in bytes.
    pub const fn size_bytes() -> usize {
        8
    }

    /// Try to narrow this 64-bit instruction to 32-bit encoding.
    /// Returns `None` if any register operand exceeds `u8::MAX` (255).
    pub fn narrow(&self) -> Option<Instruction> {
        if self.a > 255 || self.b > 255 || self.c > 255 {
            return None;
        }
        Some(Instruction {
            op: self.op,
            a: self.a as u8,
            b: self.b as u8,
            c: self.c as u8,
        })
    }
}

/// Constant value in the constant pool
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Constant {
    Null,
    Bool(bool),
    Int(i64),
    BigInt(BigInt),
    Float(f64),
    String(String),
    /// Raw byte sequence literal (`b"..."`).
    Bytes(Vec<u8>),
}

/// Type definition in LIR
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirType {
    pub kind: String,
    pub name: String,
    pub fields: Vec<LirField>,
    pub variants: Vec<LirVariant>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirField {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub constraints: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirVariant {
    pub name: String,
    pub payload: Option<String>,
}

/// A compiled cell in LIR
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirCell {
    pub name: String,
    pub params: Vec<LirParam>,
    pub returns: Option<String>,
    pub registers: u16,
    pub constants: Vec<Constant>,
    pub instructions: Vec<Instruction>,
    /// Metadata for effect handler scopes pushed by HandlePush instructions in this cell.
    /// Each entry maps a HandlePush's `a` field (meta index) to the effect name and operation
    /// that the handler scope matches against.
    #[serde(default)]
    pub effect_handler_metas: Vec<LirEffectHandlerMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirParam {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub register: u8,
    #[serde(default)]
    pub variadic: bool,
}

/// Tool declaration in LIR
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirTool {
    pub alias: String,
    pub tool_id: String,
    pub version: String,
    pub mcp_url: Option<String>,
}

/// Policy/grant in LIR
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirPolicy {
    pub tool_alias: String,
    pub grants: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirAgent {
    pub name: String,
    pub methods: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirAddon {
    pub kind: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirEffect {
    pub name: String,
    pub operations: Vec<LirEffectOp>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirEffectOp {
    pub name: String,
    pub params: Vec<LirParam>,
    pub returns: Option<String>,
    pub effects: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirEffectBind {
    pub effect_path: String,
    pub tool_alias: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirHandler {
    pub name: String,
    pub handles: Vec<LirHandle>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirHandle {
    pub operation: String,
    pub cell: String,
}

/// Metadata for an inline effect handler in a handle...with...end expression
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirEffectHandlerMeta {
    pub effect_name: String,
    pub operation: String,
    pub param_count: u8,
    pub handler_ip: usize,
    /// Base register index in the handler cell where `perform` arguments are
    /// copied when this handler clause is entered (`param_base .. param_base + param_count`).
    /// `None` for legacy/hand-assembled modules that do not bind handler parameters.
    #[serde(default)]
    pub param_base: Option<u8>,
    /// 0-based index of this clause within its enclosing `handle ... with ... end`
    /// expression so the VM can pop all sibling clauses as a group when entered.
    #[serde(default)]
    pub group_offset: u8,
}

/// Complete LIR module
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LirModule {
    pub version: String,
    pub doc_hash: String,
    pub strings: Vec<String>,
    pub types: Vec<LirType>,
    pub cells: Vec<LirCell>,
    pub tools: Vec<LirTool>,
    pub policies: Vec<LirPolicy>,
    pub agents: Vec<LirAgent>,
    pub addons: Vec<LirAddon>,
    pub effects: Vec<LirEffect>,
    pub effect_binds: Vec<LirEffectBind>,
    pub handlers: Vec<LirHandler>,
}

impl LirModule {
    pub fn new(doc_hash: String) -> Self {
        Self {
            version: "1.0.0".to_string(),
            doc_hash,
            strings: Vec::new(),
            types: Vec::new(),
            cells: Vec::new(),
            tools: Vec::new(),
            policies: Vec::new(),
            agents: Vec::new(),
            addons: Vec::new(),
            effects: Vec::new(),
            effect_binds: Vec::new(),
            handlers: Vec::new(),
        }
    }

    /// Merge another module's definitions into this module.
    ///
    /// This is used during import resolution to link imported modules into the main module.
    /// String table entries, tool indices, and cell indices are remapped in newly merged cell
    /// bytecode instructions. Synthetic anonymous cells (`<lambda/...>`, `<compose/...>`) are
    /// always appended with fresh unique names on collision, and module tables (including
    /// addons) are deduplicated.
    ///
    /// Returns `(name in other, name in self)` for every cell that was added.
    pub fn merge(&mut self, other: &LirModule) -> Vec<(String, String)> {
        use std::collections::{HashMap, HashSet};

        // Build a map from old string indices in `other` to new indices in `self`
        let mut string_remap: HashMap<usize, usize> = HashMap::new();
        for (old_idx, s) in other.strings.iter().enumerate() {
            if let Some(existing_idx) = self.strings.iter().position(|x| x == s) {
                string_remap.insert(old_idx, existing_idx);
            } else {
                string_remap.insert(old_idx, self.strings.len());
                self.strings.push(s.clone());
            }
        }

        // Merge types
        for ty in &other.types {
            if !self.types.iter().any(|t| t.name == ty.name) {
                self.types.push(ty.clone());
            }
        }

        // Merge tools and build a map from old tool indices in `other` to new indices in `self`
        let mut tool_remap: HashMap<usize, usize> = HashMap::new();
        for (old_idx, tool) in other.tools.iter().enumerate() {
            if let Some(existing_idx) = self.tools.iter().position(|t| t.alias == tool.alias) {
                tool_remap.insert(old_idx, existing_idx);
            } else {
                tool_remap.insert(old_idx, self.tools.len());
                self.tools.push(tool.clone());
            }
        }

        // Merge cells and build a map from old cell indices in `other` to new indices in `self`.
        // Synthetic anonymous cells (`<lambda/...>`, `<compose/...>`) are always appended with a
        // fresh unique name on collision so closures from separate modules never collide.
        let mut existing_cells: HashSet<String> =
            self.cells.iter().map(|c| c.name.clone()).collect();
        let mut cell_remap: HashMap<usize, usize> = HashMap::new();
        let mut added_cell_indices: Vec<usize> = Vec::new();
        for (old_idx, cell) in other.cells.iter().enumerate() {
            let is_synthetic =
                cell.name.starts_with("<lambda/") || cell.name.starts_with("<compose/");
            if is_synthetic {
                let mut cloned = cell.clone();
                if existing_cells.contains(&cloned.name) {
                    let prefix = if cloned.name.starts_with("<compose/") {
                        "<compose/"
                    } else {
                        "<lambda/"
                    };
                    let mut suffix = self.cells.len();
                    let mut candidate = format!("{}{}>", prefix, suffix);
                    while existing_cells.contains(&candidate) {
                        suffix += 1;
                        candidate = format!("{}{}>", prefix, suffix);
                    }
                    cloned.name = candidate;
                }
                let new_idx = self.cells.len();
                existing_cells.insert(cloned.name.clone());
                cell_remap.insert(old_idx, new_idx);
                added_cell_indices.push(new_idx);
                self.cells.push(cloned);
            } else if let Some(existing_idx) = self.cells.iter().position(|c| c.name == cell.name) {
                cell_remap.insert(old_idx, existing_idx);
            } else {
                let new_idx = self.cells.len();
                existing_cells.insert(cell.name.clone());
                cell_remap.insert(old_idx, new_idx);
                added_cell_indices.push(new_idx);
                self.cells.push(cell.clone());
            }
        }

        let renames: Vec<(String, String)> = cell_remap
            .iter()
            .filter(|(_, new_idx)| added_cell_indices.contains(new_idx))
            .map(|(&old, &new)| (other.cells[old].name.clone(), self.cells[new].name.clone()))
            .collect();

        // Remap string, tool, and cell indices in instructions of newly merged cells
        for cell_idx in added_cell_indices {
            if let Some(cell) = self.cells.get_mut(cell_idx) {
                for instr in &mut cell.instructions {
                    match instr.op {
                        OpCode::NewRecord | OpCode::IsVariant | OpCode::Schema => {
                            let old_bx = usize::from(instr.bx());
                            if let Some(new_bx) = string_remap
                                .get(&old_bx)
                                .and_then(|&idx| u16::try_from(idx).ok())
                            {
                                *instr = Instruction::abx(instr.op, instr.a, new_bx);
                            }
                        }
                        OpCode::GetField => {
                            let old_c = usize::from(instr.c);
                            if let Some(new_c) = string_remap
                                .get(&old_c)
                                .and_then(|&idx| u8::try_from(idx).ok())
                            {
                                instr.c = new_c;
                            }
                        }
                        OpCode::SetField => {
                            let old_b = usize::from(instr.b);
                            if let Some(new_b) = string_remap
                                .get(&old_b)
                                .and_then(|&idx| u8::try_from(idx).ok())
                            {
                                instr.b = new_b;
                            }
                        }
                        OpCode::ToolCall => {
                            let old_bx = usize::from(instr.bx());
                            if let Some(new_bx) = tool_remap
                                .get(&old_bx)
                                .and_then(|&idx| u16::try_from(idx).ok())
                            {
                                *instr = Instruction::abx(instr.op, instr.a, new_bx);
                            }
                        }
                        OpCode::Closure | OpCode::Spawn => {
                            let old_bx = usize::from(instr.bx());
                            if let Some(new_bx) = cell_remap
                                .get(&old_bx)
                                .and_then(|&idx| u16::try_from(idx).ok())
                            {
                                *instr = Instruction::abx(instr.op, instr.a, new_bx);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        // Merge policies
        for policy in &other.policies {
            if !self
                .policies
                .iter()
                .any(|p| p.tool_alias == policy.tool_alias)
            {
                self.policies.push(policy.clone());
            }
        }

        // Merge agents
        for agent in &other.agents {
            if !self.agents.iter().any(|a| a.name == agent.name) {
                self.agents.push(agent.clone());
            }
        }

        // Merge addons (deduplicated by kind and name)
        for addon in &other.addons {
            if !self
                .addons
                .iter()
                .any(|a| a.kind == addon.kind && a.name == addon.name)
            {
                self.addons.push(addon.clone());
            }
        }

        // Merge effects
        for effect in &other.effects {
            if !self.effects.iter().any(|e| e.name == effect.name) {
                self.effects.push(effect.clone());
            }
        }

        // Merge effect bindings
        for bind in &other.effect_binds {
            if !self
                .effect_binds
                .iter()
                .any(|b| b.effect_path == bind.effect_path && b.tool_alias == bind.tool_alias)
            {
                self.effect_binds.push(bind.clone());
            }
        }

        // Merge handlers
        for handler in &other.handlers {
            if !self.handlers.iter().any(|h| h.name == handler.name) {
                self.handlers.push(handler.clone());
            }
        }

        renames
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn make_cell(name: &str, instructions: Vec<Instruction>) -> LirCell {
        LirCell {
            name: name.to_string(),
            params: Vec::new(),
            returns: None,
            registers: 8,
            constants: Vec::new(),
            instructions,
            effect_handler_metas: Vec::new(),
        }
    }

    #[test]
    fn test_merge_remaps_string_operands() {
        let mut main_mod = LirModule::new("main".to_string());
        main_mod.strings = vec![
            "MainRec".to_string(),
            "Shared".to_string(),
            "other_field".to_string(),
        ];
        main_mod.cells.push(make_cell(
            "main",
            vec![
                Instruction::abx(OpCode::NewRecord, 0, 0),
                Instruction::abc(OpCode::SetField, 0, 2, 1),
                Instruction::abc(OpCode::GetField, 2, 0, 2),
            ],
        ));

        let mut other_mod = LirModule::new("other".to_string());
        other_mod.strings = vec![
            "Shared".to_string(),
            "Point".to_string(),
            "x".to_string(),
            "Some".to_string(),
            "SchemaRec".to_string(),
        ];
        other_mod.cells.push(make_cell(
            "helper",
            vec![
                Instruction::abx(OpCode::NewRecord, 0, 1),
                Instruction::abc(OpCode::SetField, 0, 2, 1),
                Instruction::abc(OpCode::GetField, 2, 0, 2),
                Instruction::abx(OpCode::IsVariant, 3, 3),
                Instruction::abx(OpCode::Schema, 0, 4),
                Instruction::abx(OpCode::NewRecord, 4, 0),
            ],
        ));

        main_mod.merge(&other_mod);

        assert_eq!(
            main_mod.strings,
            vec![
                "MainRec",
                "Shared",
                "other_field",
                "Point",
                "x",
                "Some",
                "SchemaRec",
            ]
        );

        // Pre-existing cell instructions remain untouched
        let main_instrs = &main_mod.cells[0].instructions;
        assert_eq!(main_instrs[0].bx(), 0);
        assert_eq!(main_instrs[1].b, 2);
        assert_eq!(main_instrs[2].c, 2);

        // Merged cell instructions are remapped to the new string table indices
        let helper_instrs = &main_mod.cells[1].instructions;
        assert_eq!(helper_instrs[0].op, OpCode::NewRecord);
        assert_eq!(helper_instrs[0].a, 0);
        assert_eq!(helper_instrs[0].bx(), 3); // "Point"
        assert_eq!(helper_instrs[1].op, OpCode::SetField);
        assert_eq!(helper_instrs[1].a, 0);
        assert_eq!(helper_instrs[1].b, 4); // "x"
        assert_eq!(helper_instrs[1].c, 1);
        assert_eq!(helper_instrs[2].op, OpCode::GetField);
        assert_eq!(helper_instrs[2].a, 2);
        assert_eq!(helper_instrs[2].b, 0);
        assert_eq!(helper_instrs[2].c, 4); // "x"
        assert_eq!(helper_instrs[3].op, OpCode::IsVariant);
        assert_eq!(helper_instrs[3].a, 3);
        assert_eq!(helper_instrs[3].bx(), 5); // "Some"
        assert_eq!(helper_instrs[4].op, OpCode::Schema);
        assert_eq!(helper_instrs[4].a, 0);
        assert_eq!(helper_instrs[4].bx(), 6); // "SchemaRec"
        assert_eq!(helper_instrs[5].op, OpCode::NewRecord);
        assert_eq!(helper_instrs[5].a, 4);
        assert_eq!(helper_instrs[5].bx(), 1); // deduplicated "Shared"
    }

    #[test]
    fn test_merge_remaps_colliding_lambdas_and_cell_indices() {
        let mut main_mod = LirModule::new("main".to_string());
        main_mod.strings = vec!["LocalRec".to_string()];
        main_mod.cells = vec![
            make_cell("main", vec![Instruction::abx(OpCode::Closure, 0, 1)]),
            make_cell(
                "<lambda/0>",
                vec![Instruction::abc(OpCode::Return, 0, 1, 0)],
            ),
            make_cell(
                "<compose/0>",
                vec![Instruction::abc(OpCode::Return, 0, 1, 0)],
            ),
        ];

        let mut other_mod = LirModule::new("other".to_string());
        other_mod.strings = vec!["ImportedRec".to_string()];
        other_mod.cells = vec![
            make_cell(
                "helper",
                vec![
                    Instruction::abx(OpCode::Closure, 0, 1),
                    Instruction::abx(OpCode::Closure, 1, 2),
                    Instruction::abx(OpCode::Spawn, 2, 3),
                ],
            ),
            make_cell(
                "<lambda/0>",
                vec![
                    Instruction::abx(OpCode::NewRecord, 0, 0),
                    Instruction::abx(OpCode::Closure, 1, 2),
                ],
            ),
            make_cell(
                "<compose/0>",
                vec![Instruction::abc(OpCode::Return, 0, 1, 0)],
            ),
            make_cell("worker", vec![Instruction::abc(OpCode::Return, 0, 1, 0)]),
        ];

        main_mod.merge(&other_mod);

        assert_eq!(main_mod.cells.len(), 7);
        let unique_names: HashSet<&str> = main_mod.cells.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(unique_names.len(), main_mod.cells.len());

        // Main module's own closure target is untouched
        assert_eq!(main_mod.cells[0].instructions[0].bx(), 1);
        assert_eq!(main_mod.cells[1].name, "<lambda/0>");
        assert_eq!(main_mod.cells[2].name, "<compose/0>");

        // Merged helper points to the newly appended synthetic cells and worker
        assert_eq!(main_mod.cells[3].name, "helper");
        let helper_instrs = &main_mod.cells[3].instructions;
        assert_eq!(helper_instrs[0].bx(), 4);
        assert_eq!(helper_instrs[1].bx(), 5);
        assert_eq!(helper_instrs[2].bx(), 6);

        // Colliding synthetic cells were renamed uniquely and their bodies remapped
        assert!(main_mod.cells[4].name.starts_with("<lambda/"));
        assert_ne!(main_mod.cells[4].name, "<lambda/0>");
        assert_eq!(main_mod.cells[4].instructions[0].bx(), 1); // "ImportedRec"
        assert_eq!(main_mod.cells[4].instructions[1].bx(), 5); // nested compose closure

        assert!(main_mod.cells[5].name.starts_with("<compose/"));
        assert_ne!(main_mod.cells[5].name, "<compose/0>");
        assert_eq!(main_mod.cells[6].name, "worker");
    }

    #[test]
    fn test_merge_remaps_tool_calls_and_deduplicates_addons() {
        let mut main_mod = LirModule::new("main".to_string());
        main_mod.tools = vec![
            LirTool {
                alias: "tool_a".to_string(),
                tool_id: "a".to_string(),
                version: "1.0".to_string(),
                mcp_url: None,
            },
            LirTool {
                alias: "tool_shared".to_string(),
                tool_id: "shared".to_string(),
                version: "1.0".to_string(),
                mcp_url: None,
            },
        ];
        main_mod.addons = vec![
            LirAddon {
                kind: "const".to_string(),
                name: Some("PI".to_string()),
            },
            LirAddon {
                kind: "attr".to_string(),
                name: None,
            },
        ];

        let mut other_mod = LirModule::new("other".to_string());
        other_mod.tools = vec![
            LirTool {
                alias: "tool_shared".to_string(),
                tool_id: "shared".to_string(),
                version: "1.0".to_string(),
                mcp_url: None,
            },
            LirTool {
                alias: "tool_b".to_string(),
                tool_id: "b".to_string(),
                version: "1.0".to_string(),
                mcp_url: None,
            },
        ];
        other_mod.addons = vec![
            LirAddon {
                kind: "const".to_string(),
                name: Some("PI".to_string()),
            },
            LirAddon {
                kind: "attr".to_string(),
                name: None,
            },
            LirAddon {
                kind: "const".to_string(),
                name: Some("E".to_string()),
            },
        ];
        other_mod.cells.push(make_cell(
            "use_tools",
            vec![
                Instruction::abx(OpCode::ToolCall, 0, 0),
                Instruction::abx(OpCode::ToolCall, 1, 1),
            ],
        ));

        main_mod.merge(&other_mod);

        let tool_aliases: Vec<&str> = main_mod.tools.iter().map(|t| t.alias.as_str()).collect();
        assert_eq!(tool_aliases, vec!["tool_a", "tool_shared", "tool_b"]);

        let tool_instrs = &main_mod.cells[0].instructions;
        assert_eq!(tool_instrs[0].bx(), 1); // deduplicated "tool_shared"
        assert_eq!(tool_instrs[1].bx(), 2); // newly appended "tool_b"

        assert_eq!(main_mod.addons.len(), 3);
        assert_eq!(main_mod.addons[0].name.as_deref(), Some("PI"));
        assert_eq!(main_mod.addons[1].name, None);
        assert_eq!(main_mod.addons[2].name.as_deref(), Some("E"));
    }
}
