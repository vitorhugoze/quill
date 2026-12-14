//! Named registers and the kill ring.
//!
//! Registers store text under a letter, as in classic editors.
//! The ring keeps recent kills: pasting uses the most recent one,
//! and "paste the previous one" (yank-pop) cycles through the ring.

use std::collections::HashMap;

/// Maximum capacity of the kill ring.
pub const KILL_RING_CAPACITY: usize = 30;

/// The editor's set of registers.
#[derive(Debug, Clone, Default)]
pub struct Registers {
    named: HashMap<char, String>,
    kill_ring: Vec<String>,
    yank_index: usize,
}

impl Registers {
    /// Creates empty registers.
    pub fn new() -> Self {
        Registers::default()
    }

    /// Stores text in a named register, replacing the previous content.
    /// Empty text deletes the register.
    pub fn set_named(&mut self, name: char, text: &str) {
        if text.is_empty() {
            self.named.remove(&name);
        } else {
            self.named.insert(name, text.to_string());
        }
    }

    /// Appends text to the end of a register (creating it if needed).
    pub fn append_named(&mut self, name: char, text: &str) {
        if text.is_empty() {
            return;
        }
        self.named
            .entry(name)
            .or_default()
            .push_str(text);
    }

    /// Content of a named register, if it exists.
    pub fn get_named(&self, name: char) -> Option<&str> {
        self.named.get(&name).map(|s| s.as_str())
    }

    /// Deletes a register; says whether it existed.
    pub fn delete_named(&mut self, name: char) -> bool {
        self.named.remove(&name).is_some()
    }

    /// List of `(name, size_in_chars)` for the registers, sorted.
    pub fn list_named(&self) -> Vec<(char, usize)> {
        let mut list: Vec<(char, usize)> = self
            .named
            .iter()
            .map(|(name, text)| (*name, text.chars().count()))
            .collect();
        list.sort_by_key(|(name, _)| *name);
        list
    }

    /// Pushes a kill onto the ring.
    ///
    /// Empty kills are ignored, and a kill equal to the most recent one
    /// is not duplicated. Past capacity, the oldest one drops out.
    /// Pushing resets the paste position to the new kill.
    pub fn push_kill(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.kill_ring.last().map(|s| s.as_str()) == Some(text) {
            self.yank_index = self.kill_ring.len() - 1;
            return;
        }
        self.kill_ring.push(text.to_string());
        if self.kill_ring.len() > KILL_RING_CAPACITY {
            let excess = self.kill_ring.len() - KILL_RING_CAPACITY;
            self.kill_ring.drain(0..excess);
        }
        self.yank_index = self.kill_ring.len() - 1;
    }

    /// Current kill to paste (the most recent, or the one chosen by the
    /// last ring rotation).
    pub fn current_kill(&self) -> Option<&str> {
        self.kill_ring.get(self.yank_index).map(|s| s.as_str())
    }

    /// Rotates to the previous kill (yank-pop) and returns it.
    ///
    /// After the oldest, it wraps back to the most recent. With an empty
    /// ring it returns `None`; with a single item, that item itself.
    pub fn rotate_kill(&mut self) -> Option<&str> {
        if self.kill_ring.is_empty() {
            return None;
        }
        if self.yank_index == 0 {
            self.yank_index = self.kill_ring.len() - 1;
        } else {
            self.yank_index -= 1;
        }
        self.current_kill()
    }

    /// Rotates to the next kill (the opposite direction of yank-pop).
    pub fn rotate_kill_forward(&mut self) -> Option<&str> {
        if self.kill_ring.is_empty() {
            return None;
        }
        self.yank_index = (self.yank_index + 1) % self.kill_ring.len();
        self.current_kill()
    }

    /// Number of kills in the ring.
    pub fn kill_ring_len(&self) -> usize {
        self.kill_ring.len()
    }

    /// Kills in the ring, from oldest to most recent.
    pub fn kill_ring(&self) -> &[String] {
        &self.kill_ring
    }

    /// Empties the kill ring (named registers stay).
    pub fn clear_kill_ring(&mut self) {
        self.kill_ring.clear();
        self.yank_index = 0;
    }

    /// Empties everything: registers and ring.
    pub fn clear_all(&mut self) {
        self.named.clear();
        self.clear_kill_ring();
    }

    /// One-line preview of a text, for showing in lists:
    /// the first line truncated, with an indication of more lines.
    pub fn preview(text: &str, max_chars: usize) -> String {
        let mut lines = text.lines();
        let first = lines.next().unwrap_or("");
        let extra_lines = lines.count();
        let mut shown: String = first.chars().take(max_chars).collect();
        if first.chars().count() > max_chars {
            shown.push_str("...");
        }
        if extra_lines > 0 {
            shown.push_str(&format!(" (+{} lines)", extra_lines));
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_registers() {
        let mut regs = Registers::new();
        assert_eq!(regs.get_named('a'), None);
        regs.set_named('a', "hello");
        regs.set_named('b', "world");
        assert_eq!(regs.get_named('a'), Some("hello"));
        regs.set_named('a', "later");
        assert_eq!(regs.get_named('a'), Some("later"));
        assert_eq!(regs.list_named(), vec![('a', 5), ('b', 5)]);
        regs.set_named('a', "");
        assert_eq!(regs.get_named('a'), None);
        assert!(regs.delete_named('b'));
        assert!(!regs.delete_named('b'));
    }

    #[test]
    fn append_to_register() {
        let mut regs = Registers::new();
        regs.append_named('x', "one ");
        regs.append_named('x', "two");
        regs.append_named('x', "");
        assert_eq!(regs.get_named('x'), Some("one two"));
    }

    #[test]
    fn ring_basics() {
        let mut regs = Registers::new();
        assert_eq!(regs.current_kill(), None);
        assert_eq!(regs.rotate_kill(), None);
        regs.push_kill("first");
        regs.push_kill("second");
        assert_eq!(regs.kill_ring_len(), 2);
        assert_eq!(regs.current_kill(), Some("second"));
        assert_eq!(regs.rotate_kill(), Some("first"));
        // Rotates back to the most recent.
        assert_eq!(regs.rotate_kill(), Some("second"));
        assert_eq!(regs.rotate_kill_forward(), Some("first"));
    }

    #[test]
    fn ring_without_consecutive_duplicates() {
        let mut regs = Registers::new();
        regs.push_kill("a");
        regs.push_kill("a");
        regs.push_kill("");
        assert_eq!(regs.kill_ring_len(), 1);
        regs.push_kill("b");
        regs.push_kill("a"); // not consecutive: it goes in again
        assert_eq!(regs.kill_ring_len(), 3);
        assert_eq!(regs.current_kill(), Some("a"));
    }

    #[test]
    fn ring_respects_capacity() {
        let mut regs = Registers::new();
        for i in 0..(KILL_RING_CAPACITY + 5) {
            regs.push_kill(&format!("item{}", i));
        }
        assert_eq!(regs.kill_ring_len(), KILL_RING_CAPACITY);
        assert_eq!(regs.kill_ring().first().map(|s| s.as_str()), Some("item5"));
        assert_eq!(regs.current_kill(), Some("item34"));
    }

    #[test]
    fn pushing_resets_position() {
        let mut regs = Registers::new();
        regs.push_kill("a");
        regs.push_kill("b");
        assert_eq!(regs.rotate_kill(), Some("a"));
        regs.push_kill("c");
        assert_eq!(regs.current_kill(), Some("c"));
        regs.clear_kill_ring();
        assert_eq!(regs.current_kill(), None);
        assert_eq!(regs.kill_ring_len(), 0);
    }

    #[test]
    fn preview_works() {
        assert_eq!(Registers::preview("short", 10), "short");
        assert_eq!(Registers::preview("a very long line", 7), "a very ...");
        assert_eq!(Registers::preview("one\ntwo\nthree", 10), "one (+2 lines)");
        assert_eq!(Registers::preview("", 10), "");
    }
}
