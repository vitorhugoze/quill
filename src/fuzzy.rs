//! Fuzzy (subsequence) search for the command palette, opening files, and
//! completing names. Scoring rewards word starts, camelCase transitions,
//! consecutive runs, and exact case, and penalizes gaps.

/// Points per matched character.
const SCORE_MATCH: i32 = 10;
/// Bonus when the match starts at the candidate's first character.
const BONUS_START: i32 = 20;
/// Bonus after a separator (`/`, `_`, `-`, space, `.`, `:`, etc.).
const BONUS_AFTER_SEPARATOR: i32 = 18;
/// Bonus on a lowercase -> uppercase transition (camelCase).
const BONUS_CAMEL: i32 = 16;
/// Bonus when the previous character also matched (continuous run).
const BONUS_CONSECUTIVE: i32 = 15;
/// Bonus when the case is exactly as typed in the query.
const BONUS_EXACT_CASE: i32 = 5;
/// Penalty per skipped character before the end of the match.
const PENALTY_GAP: i32 = 1;

fn is_separator(c: char) -> bool {
    matches!(
        c,
        '/' | '\\' | '_' | '-' | ' ' | '.' | ':' | ';' | ',' | '(' | ')' | '[' | ']' | '{'
            | '}' | '<' | '>' | '|' | '=' | '+' | '\'' | '"' | '\t'
    )
}

fn chars_equal_ignore_case(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// Positional bonus for matching `candidate[index]`.
fn position_bonus(candidate: &[char], index: usize) -> i32 {
    if index == 0 {
        return BONUS_START;
    }
    let prev = candidate[index - 1];
    let current = candidate[index];
    if is_separator(prev) {
        BONUS_AFTER_SEPARATOR
    } else if prev.is_lowercase() && current.is_uppercase() {
        BONUS_CAMEL
    } else if prev.is_ascii_digit() != current.is_ascii_digit() && current.is_alphanumeric() {
        // Letter <-> digit transition, e.g. "v2" or "utf8".
        BONUS_CAMEL / 2
    } else {
        0
    }
}

/// `true` if `query` is a subsequence of `candidate` (ignoring case).
pub fn is_subsequence(query: &str, candidate: &str) -> bool {
    let mut rest = candidate.chars();
    for wanted in query.chars() {
        let mut found = false;
        for c in rest.by_ref() {
            if chars_equal_ignore_case(c, wanted) {
                found = true;
                break;
            }
        }
        if !found {
            return false;
        }
    }
    true
}

struct Scorer {
    query: Vec<char>,
    candidate: Vec<char>,
    /// memo[i][j][consecutive] = best score matching query[i..]
    /// starting at candidate[j..]; outer `None` = not computed yet.
    memo: Vec<Vec<[Option<Option<i32>>; 2]>>,
}

impl Scorer {
    fn new(query: &str, candidate: &str) -> Scorer {
        let query: Vec<char> = query.chars().collect();
        let candidate: Vec<char> = candidate.chars().collect();
        let memo = vec![vec![[None, None]; candidate.len() + 1]; query.len() + 1];
        Scorer {
            query,
            candidate,
            memo,
        }
    }

    /// Best score matching `query[i..]` inside `candidate[j..]`.
    /// `prev_matched` means `candidate[j - 1]` matched `query[i - 1]`.
    fn solve(&mut self, i: usize, j: usize, prev_matched: bool) -> Option<i32> {
        if i == self.query.len() {
            return Some(0);
        }
        if j == self.candidate.len() {
            return None;
        }
        let slot = prev_matched as usize;
        if let Some(cached) = self.memo[i][j][slot] {
            return cached;
        }
        // Option 1: skip candidate[j] (a gap).
        let skip = self
            .solve(i, j + 1, false)
            .map(|score| score - PENALTY_GAP);
        // Option 2: match query[i] with candidate[j], if possible.
        let take = if chars_equal_ignore_case(self.candidate[j], self.query[i]) {
            let mut gain = SCORE_MATCH + position_bonus(&self.candidate, j);
            if prev_matched {
                gain += BONUS_CONSECUTIVE;
            }
            if self.candidate[j] == self.query[i] {
                gain += BONUS_EXACT_CASE;
            }
            self.solve(i + 1, j + 1, true).map(|score| score + gain)
        } else {
            None
        };
        let best = match (skip, take) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        self.memo[i][j][slot] = Some(best);
        best
    }

    /// Reconstructs the matched indices by following the optimal decisions.
    /// On a tie, prefers matching (earlier, more continuous highlighting).
    fn reconstruct(&mut self) -> Option<Vec<usize>> {
        self.solve(0, 0, false)?;
        let mut indices = Vec::with_capacity(self.query.len());
        let (mut i, mut j, mut prev_matched) = (0usize, 0usize, false);
        while i < self.query.len() {
            if j >= self.candidate.len() {
                return None;
            }
            let current = self.solve(i, j, prev_matched)?;
            let can_take = chars_equal_ignore_case(self.candidate[j], self.query[i]);
            let take_score = if can_take {
                let mut gain = SCORE_MATCH + position_bonus(&self.candidate, j);
                if prev_matched {
                    gain += BONUS_CONSECUTIVE;
                }
                if self.candidate[j] == self.query[i] {
                    gain += BONUS_EXACT_CASE;
                }
                self.solve(i + 1, j + 1, true).map(|s| s + gain)
            } else {
                None
            };
            if take_score == Some(current) {
                indices.push(j);
                i += 1;
                j += 1;
                prev_matched = true;
            } else {
                j += 1;
                prev_matched = false;
            }
        }
        Some(indices)
    }
}

/// Fuzzy score of `query` against `candidate`, or `None` if the query
/// is not a subsequence of the candidate. An empty query scores 0.
///
/// Comparison ignores case, but exact case earns a bonus. Higher
/// scores are better; only compare scores for the same query.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    if candidate.is_empty() {
        return None;
    }
    // Quick rejection before the dynamic programming.
    if !is_subsequence(query, candidate) {
        return None;
    }
    Scorer::new(query, candidate).solve(0, 0, false)
}

/// Indices (in chars) of the candidate that match the query, in order,
/// for visual highlighting. `None` if there is no match.
pub fn matched_indices(query: &str, candidate: &str) -> Option<Vec<usize>> {
    if query.is_empty() {
        return Some(Vec::new());
    }
    if candidate.is_empty() || !is_subsequence(query, candidate) {
        return None;
    }
    Scorer::new(query, candidate).reconstruct()
}

/// Contiguous `[start, end)` ranges in chars for highlighting the match,
/// merging neighboring indices. Useful for drawing highlighted spans.
pub fn highlight_ranges(query: &str, candidate: &str) -> Option<Vec<(usize, usize)>> {
    let indices = matched_indices(query, candidate)?;
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for index in indices {
        match ranges.last_mut() {
            Some((_, end)) if *end == index => *end = index + 1,
            _ => ranges.push((index, index + 1)),
        }
    }
    Some(ranges)
}

/// Filters and sorts candidates by descending score. Ties are
/// broken by the shorter candidate and then alphabetically,
/// so the list does not "jump around" between keystrokes.
pub fn fuzzy_filter<'a>(query: &str, candidates: &[&'a str]) -> Vec<(&'a str, i32)> {
    let mut scored: Vec<(&'a str, i32)> = candidates
        .iter()
        .filter_map(|candidate| fuzzy_score(query, candidate).map(|s| (*candidate, s)))
        .collect();
    sort_scored(&mut scored);
    scored
}

/// Like [`fuzzy_filter`], but returns at most `limit` items.
pub fn fuzzy_filter_limit<'a>(
    query: &str,
    candidates: &[&'a str],
    limit: usize,
) -> Vec<(&'a str, i32)> {
    let mut scored = fuzzy_filter(query, candidates);
    scored.truncate(limit);
    scored
}

/// Best candidate for the query, if any matches.
pub fn best_match<'a>(query: &str, candidates: &[&'a str]) -> Option<(&'a str, i32)> {
    fuzzy_filter(query, candidates).into_iter().next()
}

fn sort_scored(scored: &mut [(&str, i32)]) {
    scored.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.chars().count().cmp(&b.0.chars().count()))
            .then_with(|| a.0.cmp(b.0))
    });
}

/// Sorts a mutable list of strings by fuzzy score, removing the ones
/// that do not match. A convenience for lists the caller already owns.
pub fn sort_by_fuzzy(query: &str, candidates: &mut Vec<String>) {
    let mut scored: Vec<(String, i32)> = candidates
        .drain(..)
        .filter_map(|candidate| fuzzy_score(query, &candidate).map(|s| (candidate, s)))
        .collect();
    scored.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.chars().count().cmp(&b.0.chars().count()))
            .then_with(|| a.0.cmp(&b.0))
    });
    candidates.extend(scored.into_iter().map(|(candidate, _)| candidate));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_subsequence() {
        assert!(fuzzy_score("abc", "abc").is_some());
        assert!(fuzzy_score("abc", "aXbXc").is_some());
        assert!(fuzzy_score("abc", "acb").is_none());
        assert!(fuzzy_score("abcd", "abc").is_none());
        assert!(is_subsequence("ace", "abcde"));
        assert!(!is_subsequence("aec", "abcde"));
    }

    #[test]
    fn empty_query_and_empty_candidate() {
        assert_eq!(fuzzy_score("", "anything"), Some(0));
        assert_eq!(fuzzy_score("", ""), Some(0));
        assert_eq!(fuzzy_score("a", ""), None);
        assert_eq!(matched_indices("", "abc"), Some(Vec::new()));
        assert_eq!(matched_indices("a", ""), None);
    }

    #[test]
    fn ignores_case_but_rewards_exact_case() {
        let exact = fuzzy_score("Foo", "FooBar").unwrap();
        let different = fuzzy_score("foo", "FooBar").unwrap();
        assert!(exact > different);
        assert!(fuzzy_score("FOO", "foobar").is_some());
    }

    #[test]
    fn consecutive_beats_scattered() {
        let together = fuzzy_score("abc", "xabcx").unwrap();
        let scattered = fuzzy_score("abc", "aXbXc").unwrap();
        assert!(together > scattered);
    }

    #[test]
    fn word_start_is_worth_more() {
        // "fb" in "foo_bar": f at the start and b after '_'.
        let words = fuzzy_score("fb", "foo_bar").unwrap();
        let middle = fuzzy_score("fb", "xfxxbxx").unwrap();
        assert!(words > middle);
        let path = fuzzy_score("main", "src/main.rs").unwrap();
        let loose = fuzzy_score("main", "src/domain.rs").unwrap();
        assert!(path > loose);
    }

    #[test]
    fn camel_case_is_worth_more() {
        let camel = fuzzy_score("fb", "fooBar").unwrap();
        let plain = fuzzy_score("fb", "foobar").unwrap();
        assert!(camel > plain);
    }

    #[test]
    fn bigger_gap_penalizes_more() {
        let near = fuzzy_score("ab", "axb").unwrap();
        let far = fuzzy_score("ab", "axxxxxxxb").unwrap();
        assert!(near > far);
    }

    #[test]
    fn exact_match_is_best() {
        let exact = fuzzy_score("main", "main").unwrap();
        let prefix = fuzzy_score("main", "main.rs").unwrap();
        // Trailing characters are not penalized, so they tie or the exact
        // match wins in the filter on the size tiebreak; its score is never lower.
        assert!(exact >= prefix);
        let filtered = fuzzy_filter("main", &["main.rs", "main", "domain"]);
        assert_eq!(filtered[0].0, "main");
    }

    #[test]
    fn matched_indices_work() {
        assert_eq!(matched_indices("abc", "abc"), Some(vec![0, 1, 2]));
        assert_eq!(matched_indices("fb", "foo_bar"), Some(vec![0, 4]));
        assert_eq!(matched_indices("xyz", "abc"), None);
        // Prefers the later continuous run over loose letters at the start.
        assert_eq!(matched_indices("ab", "xaXab"), Some(vec![3, 4]));
    }

    #[test]
    fn indices_with_unicode() {
        // Indices are in chars: "cafe" with an accent has 4 chars.
        assert_eq!(matched_indices("f\u{00e9}", "caf\u{00e9}"), Some(vec![2, 3]));
        assert!(fuzzy_score("F\u{00c9}", "caf\u{00e9}").is_some());
    }

    #[test]
    fn highlight_ranges_work() {
        assert_eq!(
            highlight_ranges("main", "src/main.rs"),
            Some(vec![(4, 8)])
        );
        assert_eq!(
            highlight_ranges("fb", "foo_bar"),
            Some(vec![(0, 1), (4, 5)])
        );
        assert_eq!(highlight_ranges("zz", "abc"), None);
    }

    #[test]
    fn filter_sorts_and_discards() {
        let candidates = ["src/search.rs", "src/main.rs", "README.md", "src/fuzzy.rs"];
        let result = fuzzy_filter("main", &candidates);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].0, "src/main.rs");
        let result = fuzzy_filter("src", &candidates);
        assert_eq!(result.len(), 3);
        assert!(result.windows(2).all(|w| w[0].1 >= w[1].1));
    }

    #[test]
    fn filter_with_limit_and_best() {
        let candidates = ["alpha", "alpine", "beta", "alphabet"];
        assert_eq!(fuzzy_filter_limit("alp", &candidates, 2).len(), 2);
        assert_eq!(fuzzy_filter_limit("alp", &candidates, 0).len(), 0);
        assert_eq!(best_match("beta", &candidates).map(|m| m.0), Some("beta"));
        assert_eq!(best_match("zzz", &candidates), None);
    }

    #[test]
    fn stable_ordering_on_tie() {
        // Same match, different lengths: the shorter one comes first.
        let result = fuzzy_filter("ab", &["abxxxx", "abx", "ab"]);
        let names: Vec<&str> = result.iter().map(|r| r.0).collect();
        assert_eq!(names, vec!["ab", "abx", "abxxxx"]);
    }

    #[test]
    fn sort_by_fuzzy_in_place() {
        let mut list = vec![
            "src/fuzzy.rs".to_string(),
            "docs/guide.md".to_string(),
            "src/main.rs".to_string(),
        ];
        sort_by_fuzzy("main", &mut list);
        assert_eq!(list, vec!["src/main.rs".to_string()]);
    }

    #[test]
    fn query_longer_than_candidate() {
        assert_eq!(fuzzy_score("abcdef", "abc"), None);
        assert_eq!(matched_indices("abcdef", "abc"), None);
    }
}
