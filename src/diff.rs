//! Line diff between two versions of a text.
//!
//! The algorithm trims the common prefix and suffix and solves the
//! middle with LCS (longest common subsequence) dynamic programming,
//! which is simple, correct, and fast enough for editor files. For
//! middles too huge for the table, it falls back to "delete
//! everything and insert everything", which stays correct (just not minimal).

/// One diff operation. The indices refer to lines of `a` and `b`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffOp {
    /// Equal line: `a[i]` corresponds to `b[j]`.
    Equal(usize, usize),
    /// Deleted line: `a[i]` does not exist in `b`.
    Delete(usize),
    /// Inserted line: `b[j]` did not exist in `a`.
    Insert(usize),
}

impl DiffOp {
    pub fn is_equal(&self) -> bool {
        matches!(self, DiffOp::Equal(_, _))
    }

    pub fn is_change(&self) -> bool {
        !self.is_equal()
    }
}

/// A contiguous block of operations with context, as in a unified diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// Index in `a` of the block's first line.
    pub a_start: usize,
    /// Index in `b` of the block's first line.
    pub b_start: usize,
    pub ops: Vec<DiffOp>,
}

impl Hunk {
    /// How many lines of `a` the block covers (equal + deleted).
    pub fn a_len(&self) -> usize {
        self.ops
            .iter()
            .filter(|op| matches!(op, DiffOp::Equal(_, _) | DiffOp::Delete(_)))
            .count()
    }

    /// How many lines of `b` the block covers (equal + inserted).
    pub fn b_len(&self) -> usize {
        self.ops
            .iter()
            .filter(|op| matches!(op, DiffOp::Equal(_, _) | DiffOp::Insert(_)))
            .count()
    }

    pub fn has_changes(&self) -> bool {
        self.ops.iter().any(|op| op.is_change())
    }
}

/// LCS table cell limit; above it, the simple path is used.
const MAX_LCS_CELLS: usize = 16_000_000;

/// Computes the operations that turn `a` into `b`, in order.
pub fn diff_lines(a: &[String], b: &[String]) -> Vec<DiffOp> {
    let mut ops = Vec::new();
    // Common prefix.
    let mut start = 0usize;
    while start < a.len() && start < b.len() && a[start] == b[start] {
        ops.push(DiffOp::Equal(start, start));
        start += 1;
    }
    // Common suffix (without invading the already-consumed prefix).
    let mut a_end = a.len();
    let mut b_end = b.len();
    while a_end > start && b_end > start && a[a_end - 1] == b[b_end - 1] {
        a_end -= 1;
        b_end -= 1;
    }
    diff_middle(&a[start..a_end], &b[start..b_end], start, start, &mut ops);
    // The trimmed suffix comes back as equal lines.
    let mut i = a_end;
    let mut j = b_end;
    while i < a.len() && j < b.len() {
        ops.push(DiffOp::Equal(i, j));
        i += 1;
        j += 1;
    }
    ops
}

/// Diff of the middle (no common prefix/suffix), with index offsets.
fn diff_middle(
    a: &[String],
    b: &[String],
    a_offset: usize,
    b_offset: usize,
    ops: &mut Vec<DiffOp>,
) {
    if a.is_empty() {
        for j in 0..b.len() {
            ops.push(DiffOp::Insert(b_offset + j));
        }
        return;
    }
    if b.is_empty() {
        for i in 0..a.len() {
            ops.push(DiffOp::Delete(a_offset + i));
        }
        return;
    }
    let cells = (a.len() + 1).saturating_mul(b.len() + 1);
    if cells > MAX_LCS_CELLS {
        // Correct, though not minimal: delete the middle, insert the new one.
        for i in 0..a.len() {
            ops.push(DiffOp::Delete(a_offset + i));
        }
        for j in 0..b.len() {
            ops.push(DiffOp::Insert(b_offset + j));
        }
        return;
    }
    // LCS table: lcs[i][j] = LCS length of a[i..] and b[j..].
    let width = b.len() + 1;
    let mut lcs = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i * width + j] = if a[i] == b[j] {
                lcs[(i + 1) * width + (j + 1)] + 1
            } else {
                lcs[(i + 1) * width + j].max(lcs[i * width + (j + 1)])
            };
        }
    }
    // Rebuilds the path preferring deletions before insertions on
    // ties, as classic diff tools do.
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            ops.push(DiffOp::Equal(a_offset + i, b_offset + j));
            i += 1;
            j += 1;
        } else if lcs[(i + 1) * width + j] >= lcs[i * width + (j + 1)] {
            ops.push(DiffOp::Delete(a_offset + i));
            i += 1;
        } else {
            ops.push(DiffOp::Insert(b_offset + j));
            j += 1;
        }
    }
    while i < a.len() {
        ops.push(DiffOp::Delete(a_offset + i));
        i += 1;
    }
    while j < b.len() {
        ops.push(DiffOp::Insert(b_offset + j));
        j += 1;
    }
}

/// Groups operations into blocks with `context` equal lines around
/// each change, merging blocks that overlap or touch.
/// With no changes, returns an empty list.
pub fn hunks(ops: &[DiffOp], context: usize) -> Vec<Hunk> {
    // Position (in a, in b) before each operation.
    let mut positions: Vec<(usize, usize)> = Vec::with_capacity(ops.len() + 1);
    let (mut a_pos, mut b_pos) = (0usize, 0usize);
    for op in ops {
        positions.push((a_pos, b_pos));
        match *op {
            DiffOp::Equal(i, j) => {
                a_pos = i + 1;
                b_pos = j + 1;
            }
            DiffOp::Delete(i) => a_pos = i + 1,
            DiffOp::Insert(j) => b_pos = j + 1,
        }
    }
    positions.push((a_pos, b_pos));

    // [start, end) ranges of operations to include.
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (index, op) in ops.iter().enumerate() {
        if op.is_equal() {
            continue;
        }
        let start = index.saturating_sub(context);
        let end = (index + context + 1).min(ops.len());
        match ranges.last_mut() {
            Some((_, last_end)) if start <= *last_end => {
                *last_end = (*last_end).max(end);
            }
            _ => ranges.push((start, end)),
        }
    }

    ranges
        .into_iter()
        .map(|(start, end)| Hunk {
            a_start: positions[start].0,
            b_start: positions[start].1,
            ops: ops[start..end].to_vec(),
        })
        .collect()
}

/// Removes a line's trailing line break, if any.
fn strip_newline(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

/// Formats the diff in unified format (`---`, `+++`, `@@ ... @@`).
/// With no differences, returns just the two file headers.
pub fn unified_diff(
    a: &[String],
    b: &[String],
    a_name: &str,
    b_name: &str,
    context: usize,
) -> String {
    let ops = diff_lines(a, b);
    let mut out = String::new();
    out.push_str("--- ");
    out.push_str(a_name);
    out.push('\n');
    out.push_str("+++ ");
    out.push_str(b_name);
    out.push('\n');
    for hunk in hunks(&ops, context) {
        // In unified format, an empty block points at the previous line.
        let a_first = if hunk.a_len() == 0 {
            hunk.a_start
        } else {
            hunk.a_start + 1
        };
        let b_first = if hunk.b_len() == 0 {
            hunk.b_start
        } else {
            hunk.b_start + 1
        };
        out.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            a_first,
            hunk.a_len(),
            b_first,
            hunk.b_len()
        ));
        for op in &hunk.ops {
            match *op {
                DiffOp::Equal(i, _) => {
                    out.push(' ');
                    out.push_str(strip_newline(&a[i]));
                    out.push('\n');
                }
                DiffOp::Delete(i) => {
                    out.push('-');
                    out.push_str(strip_newline(&a[i]));
                    out.push('\n');
                }
                DiffOp::Insert(j) => {
                    out.push('+');
                    out.push_str(strip_newline(&b[j]));
                    out.push('\n');
                }
            }
        }
    }
    out
}

/// `(equal, deleted, inserted)`.
pub fn diff_stats(ops: &[DiffOp]) -> (usize, usize, usize) {
    let mut equal = 0usize;
    let mut deleted = 0usize;
    let mut inserted = 0usize;
    for op in ops {
        match op {
            DiffOp::Equal(_, _) => equal += 1,
            DiffOp::Delete(_) => deleted += 1,
            DiffOp::Insert(_) => inserted += 1,
        }
    }
    (equal, deleted, inserted)
}

/// Rebuilds `b` by applying the operations to `a` (using `b` for the
/// inserted lines). Useful to validate a diff and for undo/redo.
pub fn apply_ops(a: &[String], b: &[String], ops: &[DiffOp]) -> Vec<String> {
    let mut out = Vec::new();
    for op in ops {
        match *op {
            DiffOp::Equal(i, _) => {
                if let Some(line) = a.get(i) {
                    out.push(line.clone());
                }
            }
            DiffOp::Delete(_) => {}
            DiffOp::Insert(j) => {
                if let Some(line) = b.get(j) {
                    out.push(line.clone());
                }
            }
        }
    }
    out
}

/// `true` if the two texts are identical line by line.
pub fn is_identical(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x == y)
}

/// Similarity between 0.0 and 1.0: `2 * equal / (len(a) + len(b))`.
/// Two empty texts count as identical (1.0).
pub fn similarity(a: &[String], b: &[String]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let (equal, _, _) = diff_stats(&diff_lines(a, b));
    (2 * equal) as f64 / (a.len() + b.len()) as f64
}

/// Indices of `b` lines that were inserted or changed,
/// useful for marking the editor gutter.
pub fn inserted_lines(ops: &[DiffOp]) -> Vec<usize> {
    ops.iter()
        .filter_map(|op| match op {
            DiffOp::Insert(j) => Some(*j),
            _ => None,
        })
        .collect()
}

/// Indices of `a` lines that were deleted.
pub fn deleted_lines(ops: &[DiffOp]) -> Vec<usize> {
    ops.iter()
        .filter_map(|op| match op {
            DiffOp::Delete(i) => Some(*i),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn identical_texts() {
        let a = lines(&["one", "two", "three"]);
        let ops = diff_lines(&a, &a.clone());
        assert_eq!(
            ops,
            vec![
                DiffOp::Equal(0, 0),
                DiffOp::Equal(1, 1),
                DiffOp::Equal(2, 2)
            ]
        );
        assert_eq!(diff_stats(&ops), (3, 0, 0));
        assert!(hunks(&ops, 3).is_empty());
        assert!(is_identical(&a, &a));
        assert_eq!(similarity(&a, &a), 1.0);
    }

    #[test]
    fn both_empty() {
        let empty: Vec<String> = Vec::new();
        assert!(diff_lines(&empty, &empty).is_empty());
        assert_eq!(similarity(&empty, &empty), 1.0);
        assert_eq!(
            unified_diff(&empty, &empty, "a.txt", "b.txt", 3),
            "--- a.txt\n+++ b.txt\n"
        );
    }

    #[test]
    fn insertion_into_empty_and_full_deletion() {
        let empty: Vec<String> = Vec::new();
        let b = lines(&["new", "lines"]);
        let ops = diff_lines(&empty, &b);
        assert_eq!(ops, vec![DiffOp::Insert(0), DiffOp::Insert(1)]);
        assert_eq!(apply_ops(&empty, &b, &ops), b);
        let ops = diff_lines(&b, &empty);
        assert_eq!(ops, vec![DiffOp::Delete(0), DiffOp::Delete(1)]);
        assert_eq!(apply_ops(&b, &empty, &ops), empty);
    }

    #[test]
    fn simple_substitution() {
        let a = lines(&["one", "two", "three"]);
        let b = lines(&["one", "TWO", "three"]);
        let ops = diff_lines(&a, &b);
        assert_eq!(diff_stats(&ops), (2, 1, 1));
        assert_eq!(apply_ops(&a, &b, &ops), b);
        assert_eq!(deleted_lines(&ops), vec![1]);
        assert_eq!(inserted_lines(&ops), vec![1]);
    }

    #[test]
    fn insertion_in_the_middle() {
        let a = lines(&["a", "c"]);
        let b = lines(&["a", "b", "c"]);
        let ops = diff_lines(&a, &b);
        assert_eq!(
            ops,
            vec![
                DiffOp::Equal(0, 0),
                DiffOp::Insert(1),
                DiffOp::Equal(1, 2)
            ]
        );
    }

    #[test]
    fn deletion_at_start_and_end() {
        let a = lines(&["x", "a", "b", "y"]);
        let b = lines(&["a", "b"]);
        let ops = diff_lines(&a, &b);
        assert_eq!(diff_stats(&ops), (2, 2, 0));
        assert_eq!(apply_ops(&a, &b, &ops), b);
    }

    #[test]
    fn repeated_lines() {
        let a = lines(&["x", "x", "x"]);
        let b = lines(&["x", "x"]);
        let ops = diff_lines(&a, &b);
        assert_eq!(diff_stats(&ops), (2, 1, 0));
        assert_eq!(apply_ops(&a, &b, &ops), b);
        let ops = diff_lines(&b, &a);
        assert_eq!(diff_stats(&ops), (2, 0, 1));
        assert_eq!(apply_ops(&b, &a, &ops), a);
    }

    #[test]
    fn reordering() {
        let a = lines(&["a", "b", "c", "d"]);
        let b = lines(&["c", "d", "a", "b"]);
        let ops = diff_lines(&a, &b);
        assert_eq!(apply_ops(&a, &b, &ops), b);
        // The LCS has 2 lines; the rest is deletion + insertion.
        assert_eq!(diff_stats(&ops).0, 2);
    }

    #[test]
    fn nothing_in_common() {
        let a = lines(&["a", "b"]);
        let b = lines(&["x", "y", "z"]);
        let ops = diff_lines(&a, &b);
        assert_eq!(diff_stats(&ops), (0, 2, 3));
        assert_eq!(similarity(&a, &b), 0.0);
        assert_eq!(apply_ops(&a, &b, &ops), b);
    }

    #[test]
    fn hunks_with_context() {
        let a: Vec<String> = (0..20).map(|i| format!("line {i}")).collect();
        let mut b = a.clone();
        b[2] = "changed".to_string();
        b[17] = "changed too".to_string();
        let ops = diff_lines(&a, &b);
        let blocks = hunks(&ops, 2);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].a_start, 0);
        assert!(blocks[0].has_changes());
        assert_eq!(blocks[1].a_start, 15);
        // With large context, the blocks merge into one.
        assert_eq!(hunks(&ops, 10).len(), 1);
        // With no context, each change is a block by itself.
        let no_context = hunks(&ops, 0);
        assert_eq!(no_context.len(), 2);
        assert!(no_context.iter().all(|h| h.a_len() == 1 && h.b_len() == 1));
    }

    #[test]
    fn hunk_at_start_and_end() {
        let a = lines(&["a", "b", "c", "d", "e"]);
        let mut b = a.clone();
        b[0] = "A".to_string();
        b[4] = "E".to_string();
        let blocks = hunks(&diff_lines(&a, &b), 1);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].a_start, 0);
        assert_eq!(blocks[0].b_start, 0);
        assert_eq!(blocks[1].a_start, 3);
    }

    #[test]
    fn unified_format() {
        let a = lines(&["one", "two", "three"]);
        let b = lines(&["one", "TWO", "three", "four"]);
        let text = unified_diff(&a, &b, "before.txt", "after.txt", 1);
        let expected = "\
--- before.txt
+++ after.txt
@@ -1,3 +1,4 @@
 one
-two
+TWO
 three
+four
";
        assert_eq!(text, expected);
    }

    #[test]
    fn unified_pure_insertion() {
        let a: Vec<String> = Vec::new();
        let b = lines(&["new"]);
        let text = unified_diff(&a, &b, "a", "b", 3);
        assert_eq!(text, "--- a\n+++ b\n@@ -0,0 +1,1 @@\n+new\n");
    }

    #[test]
    fn unified_strips_line_breaks() {
        let a = vec!["one\n".to_string(), "two\r\n".to_string()];
        let b = vec!["one\n".to_string(), "TWO\n".to_string()];
        let text = unified_diff(&a, &b, "a", "b", 0);
        assert!(text.contains("-two\n"));
        assert!(text.contains("+TWO\n"));
        assert!(!text.contains("\r"));
    }

    #[test]
    fn a_thousand_lines_with_few_changes() {
        let a: Vec<String> = (0..1000).map(|i| format!("line number {i}")).collect();
        let mut b = a.clone();
        b[10] = "changed".to_string();
        b.remove(500);
        b.insert(900, "inserted".to_string());
        let ops = diff_lines(&a, &b);
        assert_eq!(apply_ops(&a, &b, &ops), b);
        let (equal, deleted, inserted) = diff_stats(&ops);
        assert_eq!(equal, 998);
        assert_eq!(deleted, 2); // changed + deleted
        assert_eq!(inserted, 2); // changed + inserted
        assert_eq!(hunks(&ops, 3).len(), 3);
    }

    #[test]
    fn a_thousand_lines_completely_different() {
        let a: Vec<String> = (0..1000).map(|i| format!("a{i}")).collect();
        let b: Vec<String> = (0..1000).map(|i| format!("b{i}")).collect();
        let ops = diff_lines(&a, &b);
        assert_eq!(diff_stats(&ops), (0, 1000, 1000));
        assert_eq!(apply_ops(&a, &b, &ops), b);
    }

    #[test]
    fn applying_always_rebuilds_b() {
        // Varied cases generated deterministically.
        for seed in 0..30u32 {
            let a: Vec<String> = (0..40)
                .map(|i| format!("v{}", (i * 7 + seed) % 11))
                .collect();
            let b: Vec<String> = (0..35)
                .map(|i| format!("v{}", (i * 5 + seed * 3) % 11))
                .collect();
            let ops = diff_lines(&a, &b);
            assert_eq!(apply_ops(&a, &b, &ops), b, "seed {seed}");
            let (equal, deleted, inserted) = diff_stats(&ops);
            assert_eq!(equal + deleted, a.len());
            assert_eq!(equal + inserted, b.len());
        }
    }
}
