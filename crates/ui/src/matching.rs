//! What the palette and the popups show of a match: which letters of a name
//! the query found, and which commands were used lately. Pure functions, so
//! they are tested here without a window.

use std::ops::Range;

/// A letter compared without its case. A letter whose lowercase is several
/// letters compares as the first of them, which keeps the offsets one to one.
fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The byte ranges of `label` that `query` matched, in order and not
/// touching. Each word of the query is looked for as a run of letters first;
/// a word of three letters or more that is not there is looked for as letters
/// in order, which is how a fuzzy search forgives a gap. Case is ignored.
pub fn ranges(label: &str, query: &str) -> Vec<Range<usize>> {
    let chars: Vec<(usize, usize, char)> = label.char_indices().map(|(i, c)| (i, i + c.len_utf8(), fold(c))).collect();
    let mut marked = vec![false; chars.len()];
    for word in query.split_whitespace() {
        let word: Vec<char> = word.chars().map(fold).collect();
        let run = (0..chars.len().saturating_sub(word.len() - 1)).find(|&i| word.iter().zip(&chars[i..]).all(|(w, (_, _, c))| w == c));
        if let Some(at) = run {
            marked[at..at + word.len()].fill(true);
            continue;
        }
        if word.len() < 3 {
            continue;
        }
        let mut next = 0;
        let picked: Vec<usize> = (0..chars.len())
            .filter(|&i| {
                let hit = next < word.len() && chars[i].2 == word[next];
                next += usize::from(hit);
                hit
            })
            .collect();
        if next == word.len() {
            picked.into_iter().for_each(|i| marked[i] = true);
        }
    }
    let mut found: Vec<Range<usize>> = Vec::new();
    for (i, on) in marked.iter().enumerate() {
        if !on {
            continue;
        }
        match found.last_mut() {
            Some(last) if last.end == chars[i].0 => last.end = chars[i].1,
            _ => found.push(chars[i].0..chars[i].1),
        }
    }
    found
}

/// How recently the command called `name` was used: 0 for the latest, larger
/// for older, and past every used one for a command never used. `recent` is
/// the names of the commands used, latest first.
pub fn recency(name: &str, recent: &[String]) -> usize {
    recent.iter().position(|r| r == name).unwrap_or(recent.len())
}

/// `recent` with `name` put in front, and no more than `keep` kept.
pub fn remember(recent: &mut Vec<String>, name: &str, keep: usize) {
    recent.retain(|r| r != name);
    recent.insert(0, name.to_owned());
    recent.truncate(keep);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(label: &str, query: &str) -> Vec<String> {
        ranges(label, query).into_iter().map(|r| label[r].to_owned()).collect()
    }

    #[test]
    fn a_word_is_marked_wherever_it_is_found_whatever_its_case() {
        assert_eq!(found("Meeting notes", "meet"), ["Meet"]);
        assert_eq!(found("Meeting notes", "NOTES"), ["notes"]);
        assert_eq!(found("Meeting notes", "ing no"), ["ing", "no"]);
        assert_eq!(found("Meeting notes", "zzz"), Vec::<String>::new());
        assert_eq!(found("Meeting notes", ""), Vec::<String>::new());
    }

    #[test]
    fn letters_in_order_are_marked_for_a_fuzzy_word_of_three_or_more() {
        assert_eq!(found("Weekly review", "wkr"), ["W", "k", "r"]);
        assert_eq!(found("Weekly review", "wr"), Vec::<String>::new(), "two letters must be a run");
        assert_eq!(found("Weekly review", "rkw"), Vec::<String>::new(), "out of order");
    }

    #[test]
    fn marks_that_touch_join_and_offsets_follow_multibyte_letters() {
        let joined = ranges("Żółw notes", "żół");
        assert_eq!((joined.len(), joined[0].clone()), (1, 0..6), "three two-byte letters are one range");
        assert_eq!(found("Żółw notes", "NOT"), ["not"]);
        assert_eq!(found("abcd", "ab cd"), ["abcd"], "words that touch are one mark");
        assert_eq!(found("ab", "abc"), Vec::<String>::new(), "a word longer than the name");
    }

    #[test]
    fn commands_used_lately_rank_first_and_the_list_is_kept_short() {
        let mut recent = Vec::new();
        for name in ["a", "b", "c", "a", "d"] {
            remember(&mut recent, name, 3);
        }
        assert_eq!(recent, ["d", "a", "c"]);
        assert_eq!(recency("d", &recent), 0);
        assert_eq!(recency("c", &recent), 2);
        assert_eq!(recency("b", &recent), 3, "a command not used comes after every used one");
    }
}
