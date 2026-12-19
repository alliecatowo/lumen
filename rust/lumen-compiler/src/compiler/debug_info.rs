//! Source-level debug information produced by debug builds of a module.
//!
//! This is a side table: it is not part of the LIR format and is only built
//! when `CompileOptions::debug_info` is set (debug builds also skip the
//! peephole passes so instruction indices and variables stay faithful).

/// The start of one source statement in a cell's instruction stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StmtMark {
    /// Index of the statement's first instruction.
    pub pc: usize,
    /// 1-based source line.
    pub line: usize,
    /// Variables in scope when the statement starts, with their registers.
    pub vars: Vec<(String, u8)>,
}

/// Debug information for one cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellDebug {
    pub name: String,
    /// Logical import path of the defining module; `None` for the entry source.
    pub module: Option<String>,
    /// Statement starts, sorted by `pc`, at most one per `pc`.
    pub stmts: Vec<StmtMark>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DebugInfo {
    pub cells: Vec<CellDebug>,
}

impl DebugInfo {
    pub fn cell(&self, name: &str) -> Option<&CellDebug> {
        self.cells.iter().find(|c| c.name == name)
    }

    /// Adopt entries for the cells of an imported module. `renames` lists
    /// `(name in that module, name in the merged module)` for each added cell.
    pub(crate) fn merge(&mut self, other: &DebugInfo, path: &str, renames: &[(String, String)]) {
        for (old, new) in renames {
            if let Some(cell) = other.cell(old) {
                let mut cell = cell.clone();
                cell.name = new.clone();
                cell.module.get_or_insert_with(|| path.to_string());
                self.cells.push(cell);
            }
        }
    }

    pub(crate) fn alias(&mut self, original: &str, alias: &str) {
        if self.cell(alias).is_some() {
            return;
        }
        if let Some(mut cell) = self.cell(original).cloned() {
            cell.name = alias.to_string();
            self.cells.push(cell);
        }
    }
}
