//! Edit history: undo, redo and "dirty" detection.
//!
//! An [`Edit`] describes a localized change: at `start`, the text
//! `removed` was replaced by `inserted`. Inserting is an empty `removed`;
//! deleting is an empty `inserted`; replacing fills in both. The inverse
//! edit swaps the two texts, and that is what undo applies -- so callers
//! only need to know how to apply an edit to the document
//! (`delete_range` + `insert_text` at the position) to get undo and redo.
//!
//! The history stores **steps**, and each step is a list of edits:
//! - an ordinary edit is a step with a single edit;
//! - continuous typing is grouped into one step (see [`History::record`]);
//! - a transaction between [`History::begin_group`] and
//!   [`History::end_group`] becomes a step with every edit recorded inside
//!   it, like a "replace all" that undoes in one go.
//!
//! [`History::undo`] returns the inverse edits **in the order they should
//! be applied** (the step's last edit is undone first), and
//! [`History::redo`] returns the original edits in the original order.
//!
//! For the modified-file indicator, each document state has a revision
//! identifier. [`History::mark_saved`] remembers the current revision;
//! [`History::is_at_saved_state`] compares the current revision with the
//! saved one. Undoing back to the saved point is "clean" again, and
//! editing after undoing creates a new revision, which never coincides
//! with the saved one -- even if the text ends up identical by chance,
//! which is the safe behavior so changes are not lost.

use crate::cursor::{advance, char_len, Pos};

/// Maximum interval between two keystrokes for them to group, in milliseconds.
pub const GROUP_WINDOW_MS: u64 = 800;

/// Default limit on steps kept in the history.
pub const DEFAULT_LIMIT: usize = 1000;

/// A localized change to the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// Where the change starts.
    pub start: Pos,
    /// Text that was there and was removed (may contain `\n`).
    pub removed: String,
    /// Text that took its place (may contain `\n`).
    pub inserted: String,
}

impl Edit {
    /// A generic edit: removes `removed` and inserts `inserted` at `start`.
    pub fn new(start: Pos, removed: impl Into<String>, inserted: impl Into<String>) -> Self {
        Edit {
            start,
            removed: removed.into(),
            inserted: inserted.into(),
        }
    }

    /// A pure insertion of `text` at `start`.
    pub fn insertion(start: Pos, text: impl Into<String>) -> Self {
        Edit::new(start, "", text)
    }

    /// A pure deletion of the text `removed` starting at `start`.
    pub fn deletion(start: Pos, removed: impl Into<String>) -> Self {
        Edit::new(start, removed, "")
    }

    /// The edit that undoes this one: removes what was inserted and
    /// reinserts what was removed, at the same position.
    pub fn inverse(&self) -> Edit {
        Edit {
            start: self.start,
            removed: self.inserted.clone(),
            inserted: self.removed.clone(),
        }
    }

    /// True if the edit changes nothing (nothing removed or inserted, or
    /// removed equal to inserted). Such edits do not enter the history.
    pub fn is_empty(&self) -> bool {
        self.removed == self.inserted
    }

    /// True if it is a pure insertion (nothing was removed).
    pub fn is_insertion(&self) -> bool {
        self.removed.is_empty() && !self.inserted.is_empty()
    }

    /// True if it is a pure deletion (nothing was inserted).
    pub fn is_deletion(&self) -> bool {
        self.inserted.is_empty() && !self.removed.is_empty()
    }

    /// True if it removes and inserts at the same time.
    pub fn is_replacement(&self) -> bool {
        !self.removed.is_empty() && !self.inserted.is_empty()
    }

    /// Position just after the inserted text: where the cursor ends up
    /// after applying the edit, and where the next typed key would go.
    pub fn inserted_end(&self) -> Pos {
        advance(self.start, &self.inserted)
    }

    /// Position just after the removed text, in the document from before
    /// the edit: the end of the range that was deleted.
    pub fn removed_end(&self) -> Pos {
        advance(self.start, &self.removed)
    }

    /// True if this edit is typing a single ordinary character (no line
    /// break): the unit of grouping.
    fn is_single_char_typing(&self) -> bool {
        self.is_insertion()
            && char_len(&self.inserted) == 1
            && !self.inserted.contains(['\n', '\r'])
    }
}

/// A history step: edits that undo/redo together, plus the before and
/// after revisions for saved-state tracking.
#[derive(Clone, Debug)]
struct Step {
    edits: Vec<Edit>,
    before: u64,
    after: u64,
    /// Time of the last edit recorded in this step (for grouping).
    last_ms: u64,
    /// Whether this step can receive more grouped typing. Transactions
    /// and edits that are not typing cannot.
    groupable: bool,
}

/// Undo/redo history with grouping and saved state.
#[derive(Clone, Debug)]
pub struct History {
    undo_stack: Vec<Step>,
    redo_stack: Vec<Step>,
    limit: usize,
    /// Edits of the open transaction, if any.
    group: Vec<Edit>,
    group_depth: usize,
    /// Revision of the document's current state.
    current_revision: u64,
    /// Revision at the last save.
    saved_revision: u64,
    next_revision: u64,
}

impl Default for History {
    fn default() -> Self {
        History::new()
    }
}

impl History {
    /// An empty history, in the saved state (a freshly opened document).
    pub fn new() -> Self {
        History {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            limit: DEFAULT_LIMIT,
            group: Vec::new(),
            group_depth: 0,
            current_revision: 0,
            saved_revision: 0,
            next_revision: 1,
        }
    }

    fn fresh_revision(&mut self) -> u64 {
        let revision = self.next_revision;
        self.next_revision += 1;
        revision
    }

    /// Records an edit already applied to the document.
    ///
    /// `now_ms` is a monotonic clock in milliseconds supplied by the caller
    /// (which keeps this module testable without a real clock).
    ///
    /// Typing grouping: if the edit is the insertion of a single character,
    /// on the same line and immediately after the previous insertion, and
    /// at most [`GROUP_WINDOW_MS`] milliseconds have passed since the
    /// previous keystroke, it merges into the previous step instead of
    /// creating a new step. That way, undo deletes the typed word at once,
    /// not letter by letter. Line breaks, pastes and deletions never
    /// group, and any new edit clears the redo stack.
    ///
    /// Inside a transaction ([`History::begin_group`]), the edit merely
    /// accumulates in the group; the step is only born at
    /// [`History::end_group`]. Empty edits are ignored.
    pub fn record(&mut self, edit: Edit, now_ms: u64) {
        if edit.is_empty() {
            return;
        }
        if self.group_depth > 0 {
            if self.group.is_empty() {
                // First edit of the transaction: the alternate future disappears.
                self.redo_stack.clear();
            }
            self.group.push(edit);
            return;
        }
        let branched = !self.redo_stack.is_empty();
        self.redo_stack.clear();
        if !branched && self.try_group_typing(&edit, now_ms) {
            return;
        }
        let groupable = edit.is_single_char_typing();
        let before = self.current_revision;
        let after = self.fresh_revision();
        self.current_revision = after;
        self.undo_stack.push(Step {
            edits: vec![edit],
            before,
            after,
            last_ms: now_ms,
            groupable,
        });
        self.enforce_limit();
    }

    /// Tries to merge `edit` into the last step as continuous typing.
    /// Returns true if it merged.
    fn try_group_typing(&mut self, edit: &Edit, now_ms: u64) -> bool {
        if !edit.is_single_char_typing() {
            return false;
        }
        let Some(step) = self.undo_stack.last_mut() else {
            return false;
        };
        if !step.groupable || step.edits.len() != 1 {
            return false;
        }
        if now_ms < step.last_ms || now_ms - step.last_ms > GROUP_WINDOW_MS {
            return false;
        }
        let previous = &step.edits[0];
        // Same line and adjacent: the key lands where the previous one ended.
        if edit.start.line != previous.start.line || edit.start != previous.inserted_end() {
            return false;
        }
        step.edits[0].inserted.push_str(&edit.inserted);
        step.last_ms = now_ms;
        // The state changed relative to any intermediate save:
        // a new revision ensures "dirty" is detected.
        let after = self.next_revision;
        self.next_revision += 1;
        step.after = after;
        self.current_revision = after;
        true
    }

    /// Records several edits as a single step, without needing to open
    /// and close a transaction explicitly.
    pub fn record_group(&mut self, edits: Vec<Edit>, now_ms: u64) {
        self.begin_group();
        for edit in edits {
            self.record(edit, now_ms);
        }
        self.end_group();
    }

    /// Opens a transaction: edits recorded up to the matching
    /// [`History::end_group`] become a single step. Transactions can be
    /// nested; only the outermost close creates the step.
    pub fn begin_group(&mut self) {
        self.group_depth += 1;
    }

    /// Closes a transaction. If it had edits, they become an undo step;
    /// an empty transaction leaves no trace. Closing without having
    /// opened does nothing.
    pub fn end_group(&mut self) {
        if self.group_depth == 0 {
            return;
        }
        self.group_depth -= 1;
        if self.group_depth > 0 || self.group.is_empty() {
            return;
        }
        let edits = std::mem::take(&mut self.group);
        let before = self.current_revision;
        let after = self.fresh_revision();
        self.current_revision = after;
        self.undo_stack.push(Step {
            edits,
            before,
            after,
            last_ms: 0,
            groupable: false,
        });
        self.enforce_limit();
    }

    /// True if a transaction is open.
    pub fn in_group(&self) -> bool {
        self.group_depth > 0
    }

    /// How many edits have accumulated in the open transaction.
    pub fn pending_group_len(&self) -> usize {
        self.group.len()
    }

    /// Discards the open transaction without recording anything. The
    /// caller is responsible for undoing in the document what it had
    /// already applied.
    pub fn cancel_group(&mut self) {
        self.group.clear();
        self.group_depth = 0;
    }

    /// Undoes the most recent step, returning the inverse edits in the
    /// order they should be applied to the document. `None` if there is
    /// nothing to undo (including during an open transaction).
    pub fn undo(&mut self) -> Option<Vec<Edit>> {
        if self.group_depth > 0 {
            return None;
        }
        let step = self.undo_stack.pop()?;
        let inverses: Vec<Edit> = step.edits.iter().rev().map(|edit| edit.inverse()).collect();
        self.current_revision = step.before;
        self.redo_stack.push(step);
        Some(inverses)
    }

    /// Redoes the most recently undone step, returning the original edits
    /// in the order they should be applied. `None` if there is nothing
    /// to redo.
    pub fn redo(&mut self) -> Option<Vec<Edit>> {
        if self.group_depth > 0 {
            return None;
        }
        let step = self.redo_stack.pop()?;
        let edits = step.edits.clone();
        self.current_revision = step.after;
        self.undo_stack.push(step);
        Some(edits)
    }

    /// True if [`History::undo`] would return something.
    pub fn can_undo(&self) -> bool {
        self.group_depth == 0 && !self.undo_stack.is_empty()
    }

    /// True if [`History::redo`] would return something.
    pub fn can_redo(&self) -> bool {
        self.group_depth == 0 && !self.redo_stack.is_empty()
    }

    /// How many steps can be undone.
    pub fn undo_depth(&self) -> usize {
        self.undo_stack.len()
    }

    /// How many steps can be redone.
    pub fn redo_depth(&self) -> usize {
        self.redo_stack.len()
    }

    /// Empties the history and treats the current state as saved, as when
    /// opening a new file. The current revision is kept, so old
    /// comparisons do not coincide again by accident.
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.group.clear();
        self.group_depth = 0;
        self.saved_revision = self.current_revision;
    }

    /// Sets the maximum number of steps kept; steps older than that are
    /// discarded. Zero means no limit. Lowering the limit below the
    /// current depth discards the oldest steps immediately -- which can
    /// make the saved state unreachable, and in that case the document
    /// stays "dirty" until the next save, as it should.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.enforce_limit();
    }

    /// The current step limit (0 = no limit).
    pub fn limit(&self) -> usize {
        self.limit
    }

    fn enforce_limit(&mut self) {
        if self.limit == 0 {
            return;
        }
        while self.undo_stack.len() > self.limit {
            self.undo_stack.remove(0);
        }
    }

    /// Marks the current state as saved (call after writing the file).
    pub fn mark_saved(&mut self) {
        self.saved_revision = self.current_revision;
    }

    /// True if the document is exactly in the state of the last save.
    /// During a transaction with pending edits, it is false: there are
    /// changes not yet recorded as a step.
    pub fn is_at_saved_state(&self) -> bool {
        self.group.is_empty() && self.current_revision == self.saved_revision
    }

    /// The opposite of [`History::is_at_saved_state`]: there are unsaved
    /// changes.
    pub fn is_dirty(&self) -> bool {
        !self.is_at_saved_state()
    }

    /// The revision of the current state, for debugging and tests.
    pub fn revision(&self) -> u64 {
        self.current_revision
    }

    /// Short description of the next step to undo, for menus like
    /// "Undo typing". `None` if there is nothing to undo.
    pub fn undo_label(&self) -> Option<&'static str> {
        self.undo_stack.last().map(|step| step_label(step))
    }

    /// Short description of the next step to redo.
    pub fn redo_label(&self) -> Option<&'static str> {
        self.redo_stack.last().map(|step| step_label(step))
    }
}

/// Label for a step based on the shape of its edits.
fn step_label(step: &Step) -> &'static str {
    if step.edits.len() > 1 {
        return "multiple edits";
    }
    match step.edits.first() {
        Some(edit) if edit.is_insertion() => {
            if edit.inserted.contains('\n') {
                "line insertion"
            } else if char_len(&edit.inserted) == 1 {
                "typing"
            } else {
                "insertion"
            }
        }
        Some(edit) if edit.is_deletion() => "deletion",
        Some(_) => "replacement",
        None => "edit",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_text(h: &mut History, text: &str, line: usize, start_col: usize, start_ms: u64) {
        for (i, c) in text.chars().enumerate() {
            h.record(
                Edit::insertion(Pos::new(line, start_col + i), c.to_string()),
                start_ms + (i as u64) * 100,
            );
        }
    }

    #[test]
    fn edit_inverse_swaps_removed_and_inserted() {
        let edit = Edit::new(Pos::new(1, 2), "old", "new");
        let inverse = edit.inverse();
        assert_eq!(inverse.start, Pos::new(1, 2));
        assert_eq!(inverse.removed, "new");
        assert_eq!(inverse.inserted, "old");
        assert_eq!(inverse.inverse(), edit);
    }

    #[test]
    fn edit_classification_and_ends() {
        let ins = Edit::insertion(Pos::new(0, 3), "ab\ncd");
        assert!(ins.is_insertion());
        assert!(!ins.is_deletion());
        assert_eq!(ins.inserted_end(), Pos::new(1, 2));
        assert_eq!(ins.removed_end(), Pos::new(0, 3));

        let del = Edit::deletion(Pos::new(2, 1), "xyz");
        assert!(del.is_deletion());
        assert_eq!(del.removed_end(), Pos::new(2, 4));

        let sub = Edit::new(Pos::zero(), "a", "b");
        assert!(sub.is_replacement());
        assert!(!sub.is_empty());
        assert!(Edit::new(Pos::zero(), "", "").is_empty());
        assert!(Edit::new(Pos::zero(), "same", "same").is_empty());
    }

    #[test]
    fn new_history_is_clean_and_empty() {
        let h = History::new();
        assert!(!h.can_undo());
        assert!(!h.can_redo());
        assert_eq!(h.undo_depth(), 0);
        assert_eq!(h.redo_depth(), 0);
        assert!(h.is_at_saved_state());
        assert!(!h.is_dirty());
        assert_eq!(h.limit(), DEFAULT_LIMIT);
    }

    #[test]
    fn undo_redo_basic() {
        let mut h = History::new();
        h.record(Edit::insertion(Pos::zero(), "hello"), 0);
        assert!(h.can_undo());
        assert!(h.is_dirty());

        let undone = h.undo().expect("should undo");
        assert_eq!(undone.len(), 1);
        assert_eq!(undone[0], Edit::deletion(Pos::zero(), "hello"));
        assert!(!h.can_undo());
        assert!(h.can_redo());
        assert!(h.is_at_saved_state());

        let redone = h.redo().expect("should redo");
        assert_eq!(redone[0], Edit::insertion(Pos::zero(), "hello"));
        assert!(h.can_undo());
        assert!(!h.can_redo());
        assert!(h.is_dirty());
    }

    #[test]
    fn undo_redo_without_history_returns_none() {
        let mut h = History::new();
        assert_eq!(h.undo(), None);
        assert_eq!(h.redo(), None);
    }

    #[test]
    fn empty_edit_does_not_enter_history() {
        let mut h = History::new();
        h.record(Edit::new(Pos::zero(), "", ""), 0);
        h.record(Edit::new(Pos::zero(), "x", "x"), 10);
        assert!(!h.can_undo());
        assert!(h.is_at_saved_state());
    }

    #[test]
    fn continuous_typing_groups() {
        let mut h = History::new();
        type_text(&mut h, "rainbow", 0, 0, 0);
        // Seven keystrokes, a single step.
        assert_eq!(h.undo_depth(), 1);
        let undone = h.undo().unwrap();
        assert_eq!(undone.len(), 1);
        assert_eq!(undone[0].removed, "rainbow");
        let redone = h.redo().unwrap();
        assert_eq!(redone[0].inserted, "rainbow");
    }

    #[test]
    fn grouping_respects_time_window() {
        let mut h = History::new();
        h.record(Edit::insertion(Pos::new(0, 0), "a"), 1_000);
        // Exactly at the window limit: it groups.
        h.record(Edit::insertion(Pos::new(0, 1), "b"), 1_000 + GROUP_WINDOW_MS);
        assert_eq!(h.undo_depth(), 1);
        // One millisecond beyond: a new step.
        h.record(
            Edit::insertion(Pos::new(0, 2), "c"),
            1_000 + GROUP_WINDOW_MS * 2 + 1,
        );
        assert_eq!(h.undo_depth(), 2);
        // A clock running backwards does not group either.
        h.record(Edit::insertion(Pos::new(0, 3), "d"), 0);
        assert_eq!(h.undo_depth(), 3);
    }

    #[test]
    fn grouping_requires_adjacency_and_same_line() {
        let mut h = History::new();
        h.record(Edit::insertion(Pos::new(0, 0), "a"), 0);
        // A column jump: not continuous typing.
        h.record(Edit::insertion(Pos::new(0, 5), "b"), 100);
        assert_eq!(h.undo_depth(), 2);
        // Another line: also not.
        h.record(Edit::insertion(Pos::new(1, 6), "c"), 200);
        assert_eq!(h.undo_depth(), 3);
    }

    #[test]
    fn line_break_and_paste_do_not_group() {
        let mut h = History::new();
        type_text(&mut h, "ab", 0, 0, 0);
        assert_eq!(h.undo_depth(), 1);
        // Enter breaks the group...
        h.record(Edit::insertion(Pos::new(0, 2), "\n"), 200);
        assert_eq!(h.undo_depth(), 2);
        // ...and the following typing starts a new group.
        type_text(&mut h, "cd", 1, 0, 300);
        assert_eq!(h.undo_depth(), 3);
        // Pasting multi-character text is its own step.
        h.record(Edit::insertion(Pos::new(1, 2), "pasted"), 500);
        assert_eq!(h.undo_depth(), 4);
    }

    #[test]
    fn deletions_do_not_group() {
        let mut h = History::new();
        h.record(Edit::deletion(Pos::new(0, 2), "c"), 0);
        h.record(Edit::deletion(Pos::new(0, 1), "b"), 100);
        h.record(Edit::deletion(Pos::new(0, 0), "a"), 200);
        assert_eq!(h.undo_depth(), 3);
    }

    #[test]
    fn editing_after_undo_clears_redo() {
        let mut h = History::new();
        h.record(Edit::insertion(Pos::zero(), "one"), 0);
        h.undo();
        assert!(h.can_redo());
        h.record(Edit::insertion(Pos::zero(), "two"), 100);
        assert!(!h.can_redo());
        assert_eq!(h.redo(), None);
    }

    #[test]
    fn typing_after_undo_does_not_merge_with_old_step() {
        let mut h = History::new();
        type_text(&mut h, "ab", 0, 0, 0);
        h.record(Edit::insertion(Pos::new(0, 2), "!"), 5_000);
        assert_eq!(h.undo_depth(), 2);
        h.undo(); // undoes the "!"
        // Typing adjacent to the "ab" group right afterwards must not merge
        // into it: that would mix two different timelines.
        h.record(Edit::insertion(Pos::new(0, 2), "?"), 5_100);
        assert_eq!(h.undo_depth(), 2);
        let undone = h.undo().unwrap();
        assert_eq!(undone[0].removed, "?");
    }

    #[test]
    fn transaction_becomes_a_single_step() {
        let mut h = History::new();
        h.begin_group();
        h.record(Edit::new(Pos::new(0, 0), "foo", "bar"), 0);
        h.record(Edit::new(Pos::new(1, 0), "foo", "bar"), 0);
        h.record(Edit::new(Pos::new(2, 0), "foo", "bar"), 0);
        assert_eq!(h.pending_group_len(), 3);
        assert!(h.in_group());
        h.end_group();
        assert!(!h.in_group());
        assert_eq!(h.undo_depth(), 1);

        let undone = h.undo().unwrap();
        assert_eq!(undone.len(), 3);
        // Inverses in reverse application order: last edit first.
        assert_eq!(undone[0].start, Pos::new(2, 0));
        assert_eq!(undone[1].start, Pos::new(1, 0));
        assert_eq!(undone[2].start, Pos::new(0, 0));
        assert!(undone.iter().all(|e| e.removed == "bar" && e.inserted == "foo"));

        let redone = h.redo().unwrap();
        assert_eq!(redone[0].start, Pos::new(0, 0));
        assert_eq!(redone[2].start, Pos::new(2, 0));
    }

    #[test]
    fn nested_and_empty_transaction() {
        let mut h = History::new();
        h.begin_group();
        h.begin_group();
        h.record(Edit::insertion(Pos::zero(), "x"), 0);
        h.end_group();
        // Still inside the outer transaction: no step created.
        assert_eq!(h.undo_depth(), 0);
        assert!(h.in_group());
        h.end_group();
        assert_eq!(h.undo_depth(), 1);

        // An empty transaction leaves no trace.
        h.begin_group();
        h.end_group();
        assert_eq!(h.undo_depth(), 1);
        // Closing without opening is harmless.
        h.end_group();
        assert_eq!(h.undo_depth(), 1);
    }

    #[test]
    fn record_group_and_cancel_group() {
        let mut h = History::new();
        h.record_group(
            vec![
                Edit::insertion(Pos::new(0, 0), "a"),
                Edit::insertion(Pos::new(1, 0), "b"),
            ],
            0,
        );
        assert_eq!(h.undo_depth(), 1);
        assert_eq!(h.undo().unwrap().len(), 2);

        h.begin_group();
        h.record(Edit::insertion(Pos::zero(), "discarded"), 0);
        h.cancel_group();
        assert!(!h.in_group());
        assert_eq!(h.pending_group_len(), 0);
        assert!(!h.can_undo());
    }

    #[test]
    fn undo_during_transaction_is_refused() {
        let mut h = History::new();
        h.record(Edit::insertion(Pos::zero(), "before"), 0);
        h.begin_group();
        h.record(Edit::insertion(Pos::new(0, 6), "during"), 0);
        assert!(!h.can_undo());
        assert_eq!(h.undo(), None);
        assert!(h.is_dirty());
        h.end_group();
        assert!(h.can_undo());
        assert_eq!(h.undo_depth(), 2);
    }

    #[test]
    fn saved_state_with_undo_and_redo() {
        let mut h = History::new();
        h.record(Edit::insertion(Pos::zero(), "one"), 0);
        h.mark_saved();
        assert!(h.is_at_saved_state());

        h.record(Edit::insertion(Pos::new(0, 3), " two"), 10_000);
        assert!(h.is_dirty());
        h.undo();
        // Back exactly at the saved point: clean again.
        assert!(h.is_at_saved_state());
        h.redo();
        assert!(h.is_dirty());
        h.undo();
        h.undo();
        // Before the saved point is dirty too.
        assert!(h.is_dirty());
    }

    #[test]
    fn saved_state_does_not_coincide_after_branching() {
        let mut h = History::new();
        h.record(Edit::insertion(Pos::zero(), "original"), 0);
        h.mark_saved();
        h.undo();
        // Same text inserted again, but it is another revision: it stays
        // dirty until saved, because the history cannot prove equality.
        h.record(Edit::insertion(Pos::zero(), "original"), 100);
        assert!(h.is_dirty());
        h.mark_saved();
        assert!(h.is_at_saved_state());
    }

    #[test]
    fn saving_in_the_middle_of_grouped_typing() {
        let mut h = History::new();
        type_text(&mut h, "ab", 0, 0, 0);
        h.mark_saved();
        assert!(h.is_at_saved_state());
        // Continuing to type merges into the same step, but the state
        // changes and the dirty indicator must notice.
        h.record(Edit::insertion(Pos::new(0, 2), "c"), 300);
        assert_eq!(h.undo_depth(), 1);
        assert!(h.is_dirty());
        h.undo();
        assert!(h.is_dirty()); // before the save
        h.redo();
        assert!(h.is_dirty()); // after the save
    }

    #[test]
    fn limit_discards_old_steps() {
        let mut h = History::new();
        h.set_limit(3);
        for i in 0..5 {
            h.record(
                Edit::insertion(Pos::new(i, 0), format!("line {i}")),
                (i as u64) * 10_000,
            );
        }
        assert_eq!(h.undo_depth(), 3);
        // The remaining steps are the three most recent.
        let undone = h.undo().unwrap();
        assert_eq!(undone[0].removed, "line 4");
    }

    #[test]
    fn zero_limit_is_unlimited_and_lowering_applies_at_once() {
        let mut h = History::new();
        h.set_limit(0);
        for i in 0..50 {
            h.record(Edit::insertion(Pos::new(i, 0), "x"), (i as u64) * 10_000);
        }
        assert_eq!(h.undo_depth(), 50);
        h.set_limit(10);
        assert_eq!(h.undo_depth(), 10);
        assert_eq!(h.limit(), 10);
    }

    #[test]
    fn clear_empties_and_marks_saved() {
        let mut h = History::new();
        h.record(Edit::insertion(Pos::zero(), "text"), 0);
        assert!(h.is_dirty());
        h.clear();
        assert!(!h.can_undo());
        assert!(!h.can_redo());
        assert!(h.is_at_saved_state());
    }

    #[test]
    fn undo_and_redo_labels() {
        let mut h = History::new();
        assert_eq!(h.undo_label(), None);
        h.record(Edit::insertion(Pos::zero(), "a"), 0);
        assert_eq!(h.undo_label(), Some("typing"));
        h.record(Edit::insertion(Pos::new(0, 1), "\n"), 10_000);
        assert_eq!(h.undo_label(), Some("line insertion"));
        h.undo();
        assert_eq!(h.redo_label(), Some("line insertion"));
        h.record(Edit::deletion(Pos::zero(), "a"), 20_000);
        assert_eq!(h.undo_label(), Some("deletion"));
        h.record_group(
            vec![
                Edit::insertion(Pos::zero(), "x"),
                Edit::insertion(Pos::new(1, 0), "y"),
            ],
            30_000,
        );
        assert_eq!(h.undo_label(), Some("multiple edits"));
    }

    #[test]
    fn revisions_advance_each_step() {
        let mut h = History::new();
        let initial = h.revision();
        h.record(Edit::insertion(Pos::zero(), "one"), 0);
        let after = h.revision();
        assert_ne!(initial, after);
        h.undo();
        assert_eq!(h.revision(), initial);
        h.redo();
        assert_eq!(h.revision(), after);
    }
}
