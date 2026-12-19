//! Register allocator with temporary recycling.
//! Assigns registers to cell params, let bindings, and temporaries.
//! Implements a free-list for temporary registers to enable reuse.

use std::collections::{HashMap, HashSet};

/// Maximum number of registers available per cell.
/// Currently constrained to 255 by the 8-bit register fields in 32-bit Instruction encoding.
/// When Instruction64 is adopted, this can be raised to u16::MAX (65535).
pub const MAX_REGISTERS: u16 = 255;

/// Register allocation state for a single cell
#[derive(Debug)]
pub struct RegAlloc {
    /// Next register index for new allocations when free list is empty
    next_reg: u16,
    /// Map of variable names to their permanent registers
    bindings: HashMap<String, u16>,
    /// All registers ever allocated as permanent named bindings (never recycled even after restore)
    permanent_regs: HashSet<u16>,
    /// Cell name for error reporting
    cell_name: String,
    /// Pool of free temporary registers available for reuse
    free_temps: Vec<u16>,
    /// Track the maximum register count ever used (for reporting, not recycling)
    max_reg_ever_used: u16,
    /// Count of how many temps have been recycled (for diagnostics)
    temps_recycled: usize,
    /// High-water mark for named bindings - temps allocated below this
    /// might be used for long-term storage and shouldn't be auto-freed
    named_bindings_high_water: u16,
}

impl Default for RegAlloc {
    fn default() -> Self {
        Self::new("<anonymous>")
    }
}

impl RegAlloc {
    pub fn new(cell_name: &str) -> Self {
        Self {
            next_reg: 0,
            bindings: HashMap::new(),
            permanent_regs: HashSet::new(),
            cell_name: cell_name.to_string(),
            free_temps: Vec::new(),
            max_reg_ever_used: 0,
            temps_recycled: 0,
            named_bindings_high_water: 0,
        }
    }

    /// Check that a u16 register index fits in u8 for the current instruction encoding.
    /// Panics with a clear message if the index exceeds the 8-bit limit.
    fn check_u8_overflow(&self, reg: u16) -> u8 {
        if reg > u8::MAX as u16 {
            panic!(
                "Register allocation error in cell '{}': internal register index {} exceeds \
                 the 8-bit instruction encoding limit (max {}). \
                 This will be resolved when Instruction64 encoding is adopted.",
                self.cell_name,
                reg,
                u8::MAX
            );
        }
        reg as u8
    }

    /// Allocate a named register for a parameter or let binding.
    /// Named registers are permanent and are never recycled.
    pub fn alloc_named(&mut self, name: &str) -> u8 {
        let reg = self.next_reg;
        if reg >= MAX_REGISTERS {
            panic!(
                "Register allocation error in cell '{}': exceeded maximum of {} registers. \
                 This cell is too complex. Consider breaking it into smaller helper cells.",
                self.cell_name, MAX_REGISTERS
            );
        }
        self.bindings.insert(name.to_string(), reg);
        self.permanent_regs.insert(reg);
        self.next_reg += 1;
        self.max_reg_ever_used = self.max_reg_ever_used.max(self.next_reg);
        // Update high-water mark for named bindings
        self.named_bindings_high_water = self.named_bindings_high_water.max(self.next_reg);
        self.check_u8_overflow(reg)
    }

    /// Allocate a temporary register.
    /// First tries to reuse a free temp from the pool, only allocating
    /// a new register if the pool is empty.
    pub fn alloc_temp(&mut self) -> u8 {
        // First, try to reuse a free temp from the pool
        if let Some(reg) = self.free_temps.pop() {
            self.temps_recycled += 1;
            return self.check_u8_overflow(reg);
        }

        // No free temps available - allocate a new one
        let reg = self.next_reg;
        if reg >= MAX_REGISTERS {
            panic!(
                "Register allocation error in cell '{}': exceeded maximum of {} registers \
                 even with recycling ({} temps were reused). \
                 This cell is too complex. Consider breaking it into smaller helper cells.",
                self.cell_name, MAX_REGISTERS, self.temps_recycled
            );
        }
        self.next_reg += 1;
        self.max_reg_ever_used = self.max_reg_ever_used.max(self.next_reg);
        self.check_u8_overflow(reg)
    }

    /// Allocate a contiguous block of temporary registers.
    /// This bypasses the free pool to ensure contiguity, as required by
    /// some VM opcodes (Call, NewList, etc).
    pub fn alloc_block(&mut self, count: u8) -> u8 {
        if count == 0 {
            return self.check_u8_overflow(self.next_reg);
        }
        let start = self.next_reg;
        let end = start as u32 + count as u32;
        if end > MAX_REGISTERS as u32 {
            panic!(
                "Register allocation error in cell '{}': contiguous block of {} registers \
                 starting at r{} would exceed the maximum of {} registers.",
                self.cell_name, count, start, MAX_REGISTERS
            );
        }
        self.next_reg += count as u16;
        self.max_reg_ever_used = self.max_reg_ever_used.max(self.next_reg);
        self.check_u8_overflow(start)
    }

    /// Mark a temporary register as free for reuse.
    /// This should only be called for temporary registers, not named bindings.
    /// Safe to call multiple times on the same register - duplicates are ignored.
    pub fn free_temp(&mut self, reg: u8) {
        let reg16 = reg as u16;
        // Don't free registers that are bound to names or were ever allocated as permanent named bindings
        if self.permanent_regs.contains(&reg16) || self.bindings.values().any(|&r| r == reg16) {
            return;
        }

        // Don't add duplicates to the free list
        if self.free_temps.contains(&reg16) {
            return;
        }

        self.free_temps.push(reg16);
    }

    /// Free multiple temporary registers at once.
    pub fn free_temps(&mut self, regs: &[u8]) {
        for &reg in regs {
            self.free_temp(reg);
        }
    }

    /// Look up a named binding
    pub fn lookup(&self, name: &str) -> Option<u8> {
        self.bindings.get(name).map(|&r| r as u8)
    }

    /// Get the maximum register count used.
    /// This returns the high-water mark of register usage, which is
    /// what's needed for the VM to allocate sufficient register space.
    /// Returns u16 to feed directly into LirCell.registers.
    pub fn max_regs(&self) -> u16 {
        self.max_reg_ever_used
    }

    /// Get the total number of unique registers allocated (named + temps in use + free temps).
    /// This represents the actual register file size needed.
    pub fn register_file_size(&self) -> u8 {
        // The register file needs to be large enough for:
        // 1. All named bindings
        // 2. All currently-in-use temps (allocated but not freed)
        // 3. Any other registers allocated up to next_reg
        self.next_reg as u8
    }

    /// Get the number of temps that have been recycled
    pub fn recycle_count(&self) -> usize {
        self.temps_recycled
    }

    /// Get the number of temps currently in the free pool
    pub fn free_temp_count(&self) -> usize {
        self.free_temps.len()
    }

    /// Source-visible variables and their registers, ordered by register.
    pub fn named_bindings(&self) -> Vec<(String, u8)> {
        let mut vars: Vec<(String, u8)> = self
            .bindings
            .iter()
            .filter(|(name, _)| !name.starts_with("__"))
            .map(|(name, &reg)| (name.clone(), reg as u8))
            .collect();
        vars.sort_by_key(|(_, reg)| *reg);
        vars
    }

    /// Manually bind a name to an existing register (for temporary shadowing)
    pub fn bind(&mut self, name: &str, reg: u8) {
        self.bindings.insert(name.to_string(), reg as u16);
    }

    /// Unbind a name (for temporary shadowing)
    pub fn unbind(&mut self, name: &str) {
        self.bindings.remove(name);
    }

    /// Permanently protect `reg` from temporary recycling (for example,
    /// registers allocated via [`Self::alloc_block`] and bound with [`Self::bind`]).
    pub fn mark_permanent(&mut self, reg: u8) {
        let reg16 = reg as u16;
        self.permanent_regs.insert(reg16);
        self.free_temps.retain(|&r| r != reg16);
    }

    /// Get the current next_reg value (for manual tracking)
    pub fn current_reg_count(&self) -> u8 {
        self.next_reg as u8
    }

    /// Free all temporary registers that were allocated above the named bindings high-water mark.
    /// This should be called at the end of statements to recycle temps that are no longer needed.
    pub fn free_statement_temps(&mut self) {
        // Any register index >= named_bindings_high_water that's not already in the free list
        // and not a named binding can be freed
        let named_regs: Vec<u16> = self.bindings.values().copied().collect();

        for reg in self.named_bindings_high_water..self.next_reg {
            if !self.permanent_regs.contains(&reg)
                && !named_regs.contains(&reg)
                && !self.free_temps.contains(&reg)
            {
                self.free_temps.push(reg);
            }
        }
    }

    /// Get the high-water mark for named bindings
    pub fn named_bindings_count(&self) -> u8 {
        self.named_bindings_high_water as u8
    }

    /// Free specific temporary registers.
    /// This is used to manually free temps that are known to be dead.
    /// Named registers are never freed.
    pub fn free_specific_temps(&mut self, regs: &[u8]) {
        for &reg in regs {
            self.free_temp(reg);
        }
    }

    /// Clear the temporary free list so subsequent allocations receive fresh
    /// registers that cannot alias temporaries from earlier expressions in the
    /// same cell (used when lowering inline effect handler clauses).
    pub fn clear_free_temps(&mut self) {
        self.free_temps.clear();
    }

    /// Pin all currently allocated temporaries by raising the high-water mark
    /// to `self.next_reg` and clearing the temporary free list.
    ///
    /// Subsequent calls to [`Self::free_statement_temps`] will not recycle any
    /// register allocated before this pin, protecting live temporaries across
    /// `handle` bodies and handler clauses. Returns the previous high-water
    /// mark to pass to [`Self::unpin_live_temps`].
    pub fn pin_live_temps(&mut self) -> u16 {
        let saved_hw = self.named_bindings_high_water;
        self.named_bindings_high_water = self.named_bindings_high_water.max(self.next_reg);
        self.free_temps.clear();
        saved_hw
    }

    /// Unpin live temporaries by clearing the temporary free list and
    /// restoring the high-water mark returned by [`Self::pin_live_temps`].
    pub fn unpin_live_temps(&mut self, saved_hw: u16) {
        self.free_temps.clear();
        self.named_bindings_high_water = saved_hw;
    }

    /// Snapshot the current variable-to-register binding map so lexical sub-scopes
    /// (such as `handle` bodies and handler clauses) cannot leak shadowed bindings
    /// into sibling clauses or enclosing code.
    pub fn snapshot_bindings(&self) -> HashMap<String, u16> {
        self.bindings.clone()
    }

    /// Restore a previously snapshotted variable-to-register binding map.
    pub fn restore_bindings(&mut self, saved: HashMap<String, u16>) {
        self.bindings = saved;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_regalloc_basic() {
        let mut ra = RegAlloc::new("test");
        let r0 = ra.alloc_named("x");
        let r1 = ra.alloc_named("y");
        let r2 = ra.alloc_temp();
        assert_eq!(r0, 0);
        assert_eq!(r1, 1);
        assert_eq!(r2, 2);
        assert_eq!(ra.lookup("x"), Some(0));
        assert_eq!(ra.lookup("y"), Some(1));
        assert_eq!(ra.max_regs(), 3);
    }

    #[test]
    fn test_temp_recycling() {
        let mut ra = RegAlloc::new("test");

        // Allocate some temps
        let t1 = ra.alloc_temp();
        let t2 = ra.alloc_temp();
        let t3 = ra.alloc_temp();

        assert_eq!(t1, 0);
        assert_eq!(t2, 1);
        assert_eq!(t3, 2);
        assert_eq!(ra.max_regs(), 3);
        assert_eq!(ra.recycle_count(), 0);

        // Free a temp
        ra.free_temp(t2);
        assert_eq!(ra.free_temp_count(), 1);

        // Next allocation should reuse t2
        let t4 = ra.alloc_temp();
        assert_eq!(t4, t2); // Reused!
        assert_eq!(ra.recycle_count(), 1);
        assert_eq!(ra.free_temp_count(), 0);

        // max_regs should still reflect the high-water mark
        assert_eq!(ra.max_regs(), 3);
    }

    #[test]
    fn test_temp_recycling_multiple() {
        let mut ra = RegAlloc::new("test");

        // Allocate and free several temps
        let t1 = ra.alloc_temp();
        let _t2 = ra.alloc_temp();
        let t3 = ra.alloc_temp();

        ra.free_temp(t1);
        ra.free_temp(t3);

        // Next allocations should reuse in LIFO order
        let t4 = ra.alloc_temp();
        let t5 = ra.alloc_temp();

        assert_eq!(t4, t3); // Most recently freed first
        assert_eq!(t5, t1);
        assert_eq!(ra.recycle_count(), 2);
    }

    #[test]
    fn test_named_regs_not_recycled() {
        let mut ra = RegAlloc::new("test");

        // Allocate a named register
        let named = ra.alloc_named("x");

        // Try to free it (should be a no-op)
        ra.free_temp(named);

        // Should still be able to look it up
        assert_eq!(ra.lookup("x"), Some(named));

        // Next temp allocation should NOT reuse the named register
        let t1 = ra.alloc_temp();
        assert_ne!(t1, named);
    }

    #[test]
    fn test_no_duplicate_free() {
        let mut ra = RegAlloc::new("test");

        let t1 = ra.alloc_temp();
        ra.free_temp(t1);
        ra.free_temp(t1); // Duplicate free - should be ignored
        ra.free_temp(t1); // Another duplicate - should be ignored

        // Should only have one entry in free list
        assert_eq!(ra.free_temp_count(), 1);

        // Should only recycle once
        let t2 = ra.alloc_temp();
        assert_eq!(t2, t1);
        assert_eq!(ra.recycle_count(), 1);
    }

    #[test]
    fn test_free_temps_batch() {
        let mut ra = RegAlloc::new("test");

        let t1 = ra.alloc_temp();
        let t2 = ra.alloc_temp();
        let t3 = ra.alloc_temp();

        ra.free_temps(&[t1, t2, t3]);

        assert_eq!(ra.free_temp_count(), 3);
        assert_eq!(ra.recycle_count(), 0); // None recycled yet

        // Allocate again - should reuse
        let _ = ra.alloc_temp();
        let _ = ra.alloc_temp();
        let _ = ra.alloc_temp();

        assert_eq!(ra.recycle_count(), 3);
    }

    #[test]
    fn test_manual_temp_freeing() {
        let mut ra = RegAlloc::new("test");

        // Allocate some initial registers
        let _ = ra.alloc_named("x");

        // Allocate temps
        let t1 = ra.alloc_temp();
        let t2 = ra.alloc_temp();

        assert_eq!(ra.max_regs(), 3); // x, t1, t2

        // Free the specific temps manually
        ra.free_specific_temps(&[t1, t2]);

        // max_regs should still be 3 (high-water mark)
        assert_eq!(ra.max_regs(), 3);

        // Free temps should include t1 and t2
        assert_eq!(ra.free_temp_count(), 2);

        // Next allocation should recycle
        let t3 = ra.alloc_temp();
        assert!(t3 == t1 || t3 == t2);
        assert_eq!(ra.recycle_count(), 1);
    }

    #[test]
    fn test_recycling_reduces_register_pressure() {
        let mut ra = RegAlloc::new("test");

        // Simulate a complex expression that uses many temps
        for i in 0..100 {
            let t1 = ra.alloc_temp();
            let t2 = ra.alloc_temp();
            let t3 = ra.alloc_temp();

            // Free them when done with this iteration
            ra.free_temp(t1);
            ra.free_temp(t2);
            ra.free_temp(t3);

            // Without recycling, max_regs would be 300+
            // With recycling, it should stay low
            assert!(
                ra.max_regs() < 10,
                "Register pressure should stay low with recycling, got {} at iteration {}",
                ra.max_regs(),
                i
            );
        }

        // Should have recycled many times
        assert!(ra.recycle_count() > 200);
    }

    #[test]
    fn test_register_file_size() {
        let mut ra = RegAlloc::new("test");

        // Initially empty
        assert_eq!(ra.register_file_size(), 0);

        // Allocate some registers
        let _ = ra.alloc_named("x");
        let _ = ra.alloc_named("y");
        let t1 = ra.alloc_temp();
        let t2 = ra.alloc_temp();

        // Register file should account for all allocated
        assert_eq!(ra.register_file_size(), 4);

        // Free temps - register file size stays the same (high-water mark)
        ra.free_temp(t1);
        ra.free_temp(t2);
        assert_eq!(ra.register_file_size(), 4);

        // Recycle - still the same high-water mark
        let _ = ra.alloc_temp();
        assert_eq!(ra.register_file_size(), 4);
    }

    #[test]
    fn test_pin_and_unpin_live_temps() {
        let mut ra = RegAlloc::new("test");
        let _x = ra.alloc_named("x"); // r0
        let t1 = ra.alloc_temp(); // r1
        let t2 = ra.alloc_temp(); // r2
        ra.free_temp(t2);
        assert_eq!(ra.free_temp_count(), 1);

        // Pinning clears free_temps and protects r1, r2 from free_statement_temps
        let saved_hw = ra.pin_live_temps();
        assert_eq!(saved_hw, 1);
        assert_eq!(ra.free_temp_count(), 0);
        assert_eq!(ra.named_bindings_count(), 3);

        let t3 = ra.alloc_temp(); // r3
        assert_eq!(t3, 3);
        ra.free_statement_temps();
        // Only r3 (>= pinned high-water mark 3) should be freed; r1 and r2 stay pinned
        assert_eq!(ra.free_temp_count(), 1);
        let t4 = ra.alloc_temp();
        assert_eq!(t4, t3);
        assert_ne!(t4, t1);
        assert_ne!(t4, t2);

        // Unpinning clears free_temps and restores the original high-water mark
        ra.free_statement_temps();
        ra.unpin_live_temps(saved_hw);
        assert_eq!(ra.free_temp_count(), 0);
        assert_eq!(ra.named_bindings_count(), 1);

        // Now free_statement_temps can recycle temps above the original high-water mark
        ra.free_statement_temps();
        assert_eq!(ra.free_temp_count(), 3);
    }

    #[test]
    fn test_restore_bindings_preserves_permanent_named_regs() {
        let mut ra = RegAlloc::new("test");
        let outer_x = ra.alloc_named("x"); // r0
        let saved = ra.snapshot_bindings();

        let inner_x = ra.alloc_named("x"); // r1 (shadows outer x)
        let inner_y = ra.alloc_named("y"); // r2 (inner-only)
        let t1 = ra.alloc_temp(); // r3

        assert_eq!(ra.lookup("x"), Some(inner_x));
        assert_eq!(ra.lookup("y"), Some(inner_y));

        ra.restore_bindings(saved);
        assert_eq!(ra.lookup("x"), Some(outer_x));
        assert_eq!(ra.lookup("y"), None);

        // Shadowed/restored permanent named registers must never be recycled by free_temp
        ra.free_temp(inner_x);
        ra.free_temp(inner_y);
        assert_eq!(ra.free_temp_count(), 0);

        // Nor by free_statement_temps (only the temporary r3 should be recycled)
        ra.free_statement_temps();
        assert_eq!(ra.free_temp_count(), 1);
        let recycled = ra.alloc_temp();
        assert_eq!(recycled, t1);
        let fresh = ra.alloc_temp();
        assert_ne!(fresh, inner_x);
        assert_ne!(fresh, inner_y);
    }

    #[test]
    fn test_permanent_named_regs_survive_pin_restore_unpin() {
        let mut ra = RegAlloc::new("test");
        let outer_x = ra.alloc_named("x"); // r0
        let t_before = ra.alloc_temp(); // r1

        let saved_hw = ra.pin_live_temps();
        let saved_bindings = ra.snapshot_bindings();

        let inner_named = ra.alloc_named("defer_local"); // r2 (permanent)
        let t_inner = ra.alloc_temp(); // r3

        ra.restore_bindings(saved_bindings);
        ra.unpin_live_temps(saved_hw);

        // Even though unpin lowered named_bindings_high_water below r2 and restore_bindings
        // removed "defer_local" from active bindings, r2 must not be recycled.
        assert_eq!(ra.lookup("x"), Some(outer_x));
        assert_eq!(ra.lookup("defer_local"), None);

        ra.free_statement_temps();
        assert_eq!(ra.free_temp_count(), 2);

        let a = ra.alloc_temp();
        let b = ra.alloc_temp();
        assert!(
            (a == t_before && b == t_inner) || (a == t_inner && b == t_before),
            "expected only temps ({t_before}, {t_inner}) to be recycled, got ({a}, {b})"
        );
        assert_ne!(a, inner_named);
        assert_ne!(b, inner_named);

        let c = ra.alloc_temp();
        assert_ne!(c, inner_named);
    }

    #[test]
    fn test_mark_permanent_protects_bound_block_reg_after_unpin() {
        let mut ra = RegAlloc::new("test");
        let _x = ra.alloc_named("x"); // r0
        let saved_hw = ra.pin_live_temps();
        let saved_bindings = ra.snapshot_bindings();

        let param_base = ra.alloc_block(1); // r1
        ra.bind("p", param_base);
        ra.mark_permanent(param_base);
        let t1 = ra.alloc_temp(); // r2

        ra.restore_bindings(saved_bindings);
        ra.unpin_live_temps(saved_hw);

        // Even after unpinning and restoring bindings, param_base must never be recycled
        ra.free_temp(param_base);
        ra.free_statement_temps();
        assert_eq!(ra.free_temp_count(), 1);
        assert_eq!(ra.alloc_temp(), t1);
        assert_ne!(ra.alloc_temp(), param_base);
    }
}
