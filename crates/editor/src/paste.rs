//! Text pasted from an email or a web page, with its links kept, a table
//! copied from a web page or a spreadsheet written as a Markdown table, and
//! an address pasted over selected words made a link on them.
//!
//! A copy puts two versions on the clipboard: plain text and HTML. The plain
//! text is what pastes, but only the HTML has the links' addresses; the plain
//! text has a link's words alone, or Outlook's `words <url>`. Each link from
//! the HTML is found in the plain text, in order, and written there as
//! `[words](url)`. Everything else pastes exactly as the plain text has it,
//! and a link that cannot be found is left as its words.

use regex::Regex;
use std::sync::LazyLock;

static ANCHOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<a\s+(?:[^>]*?\s)?href\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>"']+))[^>]*>(.*?)</a\s*>"#).unwrap()
});
static TABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<table[\s>].*?</table\s*>").unwrap());
static ROW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<tr[\s>].*?</tr\s*>").unwrap());
static CELL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<t[hd](?:\s[^>]*)?>(.*?)</t[hd]\s*>").unwrap());
static HIDDEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<(head|style|script|title)[^>]*>.*?</(head|style|script|title)\s*>").unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(#[0-9]+|#[xX][0-9a-fA-F]+|[a-zA-Z]+);").unwrap());

/// A link in the HTML: its words, on one line, and its address.
#[derive(Debug, PartialEq)]
struct Anchor {
    text: String,
    url: String,
}

/// `plain` with the links from `html` written in as Markdown links, or
/// `None` when not one of them could be placed and `plain` pastes as it is.
pub fn with_links(plain: &str, html: &str) -> Option<String> {
    let mut out = String::with_capacity(plain.len());
    let mut from = 0;
    let mut linked = false;
    for Anchor { text, url } in anchors(html) {
        let at_url = find(plain, &url, from);
        // A link that shows its own address is one already.
        if text == url || url.strip_prefix("mailto:").is_some_and(|address| address.eq_ignore_ascii_case(&text)) {
            if let Some((_, end)) = at_url.or_else(|| find(plain, &text, from)) {
                out.push_str(&plain[from..end]);
                from = end;
            }
            continue;
        }
        let at_text = find(plain, &text, from);
        let span = match (at_text, at_url) {
            // Outlook writes a link as `words <url>`.
            (Some((start, end)), Some((u, u_end))) if plain[end..u].trim() == "<" && plain[u_end..].starts_with('>') => (start, u_end + 1),
            (_, Some((u, u_end))) if at_text.is_none_or(|(t, _)| u < t) => {
                let bracketed = plain[..u].ends_with('<') && plain[u_end..].starts_with('>');
                if bracketed { (u - 1, u_end + 1) } else { (u, u_end) }
            }
            (Some(span), _) => span,
            (None, _) => continue,
        };
        out.push_str(&plain[from..span.0]);
        out.push_str(&markdown_link(&text, &url));
        from = span.1;
        linked = true;
    }
    linked.then(|| out + &plain[from..])
}

/// What to paste for a clipboard with `plain` text and `html`: a table in
/// the HTML as a Markdown table, else the plain text with its links written
/// in (see [`with_links`]). `None` when the plain text pastes as it is.
pub fn from_clipboard(plain: &str, html: &str) -> Option<String> {
    table(html).or_else(|| with_links(plain, html))
}

/// An address pasted over selected words: those words as a Markdown link to
/// it. `None` unless `selection` is words on one line and `pasted` is one web
/// address alone, so that pasting over a selection stays a replacement
/// everywhere else, as it is in every editor.
pub fn link_over_selection(selection: &str, pasted: &str) -> Option<String> {
    let url = pasted.trim();
    let lower = url.to_ascii_lowercase();
    let web = ["http://", "https://"].iter().any(|scheme| lower.starts_with(scheme) && url.len() > scheme.len());
    if !web || url.contains(char::is_whitespace) {
        return None;
    }
    let words = selection.trim();
    if words.is_empty() || words.contains(['\n', '\r']) {
        return None;
    }
    // Words that are an address or a link already are replaced, not nested.
    let lower = words.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || (words.starts_with('[') && words.contains("](")) {
        return None;
    }
    // Spaces around the selection stay outside the link.
    let lead = &selection[..selection.len() - selection.trim_start().len()];
    let trail = &selection[selection.trim_end().len()..];
    Some(format!("{lead}{}{trail}", markdown_link(words, url)))
}

/// The one table in `html` as a Markdown table, its first row the header, or
/// `None` when there is not exactly one table, other words stand beside it, or
/// it has fewer than two columns, and a table is no better than the plain
/// text. Cells keep their words on one line, with `|` escaped.
fn table(html: &str) -> Option<String> {
    let mut found = TABLE.find_iter(html);
    let table = found.next()?;
    if found.next().is_some() {
        return None;
    }
    // Any words beside the table mean a copy of more than the table, which
    // pastes as the plain text has it. Styles and the `<head>` show no words.
    let outside = format!("{}{}", &html[..table.start()], &html[table.end()..]);
    let outside = HIDDEN.replace_all(&outside, "");
    if !decode(&TAG.replace_all(&outside, "")).trim().is_empty() {
        return None;
    }
    let rows: Vec<Vec<String>> = ROW
        .find_iter(table.as_str())
        .map(|row| {
            CELL.captures_iter(row.as_str())
                .map(|c| {
                    let text = decode(&TAG.replace_all(&c[1], " "));
                    text.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "\\|")
                })
                .collect::<Vec<_>>()
        })
        .filter(|cells| !cells.is_empty())
        .collect();
    let columns = rows.iter().map(Vec::len).max()?;
    if columns < 2 {
        return None;
    }
    let line = |cells: &[String]| {
        let cells: Vec<&str> = (0..columns).map(|i| cells.get(i).map_or("", String::as_str)).collect();
        format!("| {} |", cells.join(" | "))
    };
    let mut out = vec![line(&rows[0])];
    out.push(format!("|{}|", vec![" --- "; columns].join("|")));
    out.extend(rows[1..].iter().map(|r| line(r)));
    Some(out.join("\n") + "\n")
}

/// The links in `html` that point at a web page or an email address, in
/// document order. Links on a picture alone have no words and are skipped.
fn anchors(html: &str) -> Vec<Anchor> {
    ANCHOR
        .captures_iter(html)
        .filter_map(|c| {
            let url = decode(c.get(1).or(c.get(2)).or(c.get(3))?.as_str().trim());
            let text = decode(&TAG.replace_all(&c[4], "")).split_whitespace().collect::<Vec<_>>().join(" ");
            let lower = url.to_ascii_lowercase();
            let web = ["http://", "https://", "mailto:"].iter().any(|scheme| lower.starts_with(scheme));
            (web && !text.is_empty()).then_some(Anchor { text, url })
        })
        .collect()
}

/// `text` with HTML's character references read. Named ones other than the
/// few that turn up in links stay as they are.
fn decode(text: &str) -> String {
    ENTITY
        .replace_all(text, |c: &regex::Captures| {
            let name = &c[1];
            let code = match name.strip_prefix('#') {
                Some(n) => match n.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => n.parse().ok(),
                },
                None => match name {
                    "amp" => Some('&' as u32),
                    "lt" => Some('<' as u32),
                    "gt" => Some('>' as u32),
                    "quot" => Some('"' as u32),
                    "apos" => Some('\'' as u32),
                    "nbsp" => Some(0xA0),
                    _ => None,
                },
            };
            code.and_then(char::from_u32).map_or_else(|| c[0].to_owned(), String::from)
        })
        .into_owned()
}

/// The first place at or after `from` where `hay` has `needle` as whole
/// words. A space in `needle` stands for any run of white space, so words
/// the plain text wraps or joins with a non-breaking space still match.
fn find(hay: &str, needle: &str, from: usize) -> Option<(usize, usize)> {
    let first = needle.chars().next()?;
    hay[from..].char_indices().find_map(|(i, c)| {
        let start = from + i;
        let end = (c == first).then(|| matches_at(hay, start, needle))??;
        let before = hay[..start].chars().next_back().is_some_and(char::is_alphanumeric);
        let after = hay[end..].chars().next().is_some_and(char::is_alphanumeric);
        (!before && !after).then_some((start, end))
    })
}

/// Where `needle` ends if `hay` has it at `start`.
fn matches_at(hay: &str, start: usize, needle: &str) -> Option<usize> {
    let mut rest = hay[start..].char_indices().peekable();
    let mut end = start;
    for n in needle.chars() {
        if n == ' ' {
            let mut spaces = 0;
            while let Some((i, c)) = rest.next_if(|&(_, c)| c.is_whitespace()) {
                end = start + i + c.len_utf8();
                spaces += 1;
            }
            if spaces == 0 {
                return None;
            }
        } else {
            let (i, c) = rest.next().filter(|&(_, c)| c == n)?;
            end = start + i + c.len_utf8();
        }
    }
    Some(end)
}

/// `[text](url)`, with brackets in the words escaped and an address that has
/// spaces or parentheses written so Markdown still reads it whole.
fn markdown_link(text: &str, url: &str) -> String {
    let text = text.replace('[', "\\[").replace(']', "\\]");
    let url = url.replace(' ', "%20");
    if url.contains(['(', ')']) { format!("[{text}](<{url}>)") } else { format!("[{text}]({url})") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_words_alone_in_the_plain_text_become_a_markdown_link() {
        let html = r#"<div>See the <a href="https://example.com/report">quarterly report</a> before Friday.</div>"#;
        let plain = "See the quarterly report before Friday.";
        assert_eq!(with_links(plain, html).unwrap(), "See the [quarterly report](https://example.com/report) before Friday.");
    }

    #[test]
    fn outlooks_words_and_bracketed_address_become_one_link() {
        let html = r#"<p class=MsoNormal>Join <a href="https://teams.example.com/meet?id=1&amp;p=2"><span style='color:#0563C1'>the meeting</span></a><o:p></o:p></p>"#;
        let plain = "Join the meeting <https://teams.example.com/meet?id=1&p=2>\r\n";
        assert_eq!(with_links(plain, html).unwrap(), "Join [the meeting](https://teams.example.com/meet?id=1&p=2)\r\n");
        let joined = "Join the meeting<https://teams.example.com/meet?id=1&p=2>";
        assert_eq!(with_links(joined, html).unwrap(), "Join [the meeting](https://teams.example.com/meet?id=1&p=2)");
    }

    #[test]
    fn an_address_alone_in_the_plain_text_gets_the_links_words() {
        let html = r#"Docs: <a href='https://docs.example.com'>Handbook</a>"#;
        assert_eq!(with_links("Docs: https://docs.example.com", html).unwrap(), "Docs: [Handbook](https://docs.example.com)");
        assert_eq!(with_links("Docs: <https://docs.example.com>", html).unwrap(), "Docs: [Handbook](https://docs.example.com)");
    }

    #[test]
    fn links_are_placed_in_order_and_the_layout_is_kept() {
        let html = r#"<p><a href="https://a.example">here</a> and <a href="https://b.example">here</a></p><p>Bye</p>"#;
        let plain = "Click here and here\r\n\r\nBye";
        assert_eq!(with_links(plain, html).unwrap(), "Click [here](https://a.example) and [here](https://b.example)\r\n\r\nBye");
    }

    #[test]
    fn words_match_only_whole_and_across_wrapped_or_non_breaking_spaces() {
        let html = r#"<a href="https://x.example">the plan</a>"#;
        assert_eq!(with_links("theplan, then the\u{a0}plan", html).unwrap(), "theplan, then [the plan](https://x.example)");
        assert_eq!(with_links("read the\nplan", html).unwrap(), "read [the plan](https://x.example)");
    }

    #[test]
    fn nothing_changes_without_a_link_that_can_be_placed() {
        assert_eq!(with_links("Hello", "<b>Hello</b>"), None);
        assert_eq!(with_links("Hello", r#"<a href="https://x.example">elsewhere</a>"#), None);
        assert_eq!(with_links("Top", r##"<a href="#top">Top</a>"##), None);
        assert_eq!(with_links("x", r#"<a href="https://x.example"><img src="logo.png"></a>"#), None);
    }

    #[test]
    fn links_that_show_their_own_address_stay_bare() {
        let html = r#"<a href="https://x.example">https://x.example</a> mail <a href="mailto:ann@example.com">ann@example.com</a> or <a href="https://y.example">Y</a>"#;
        let plain = "https://x.example mail ann@example.com or Y";
        assert_eq!(with_links(plain, html).unwrap(), "https://x.example mail ann@example.com or [Y](https://y.example)");
    }

    #[test]
    fn brackets_in_words_and_parentheses_in_addresses_are_kept_safe() {
        let html = r#"<a href="https://en.example.org/wiki/Rust_(language)">[draft] notes</a>"#;
        assert_eq!(with_links("[draft] notes", html).unwrap(), r"[\[draft\] notes](<https://en.example.org/wiki/Rust_(language)>)");
    }

    #[test]
    fn character_references_in_words_are_read() {
        let html = r#"<a href="https://x.example">Tom &amp; Jerry&#39;s&nbsp;page</a>"#;
        assert_eq!(with_links("Tom & Jerry's page", html).unwrap(), "[Tom & Jerry's page](https://x.example)");
    }

    #[test]
    fn an_address_pasted_over_words_makes_them_a_link() {
        assert_eq!(link_over_selection("the report", "https://example.com/r").unwrap(), "[the report](https://example.com/r)");
        assert_eq!(link_over_selection(" the report ", " https://example.com/r\r\n").unwrap(), " [the report](https://example.com/r) ");
        assert_eq!(link_over_selection("Rust", "https://en.example.org/wiki/Rust_(language)").unwrap(), "[Rust](<https://en.example.org/wiki/Rust_(language)>)");
        assert_eq!(link_over_selection("a [b]", "http://x.example").unwrap(), r"[a \[b\]](http://x.example)");
        assert_eq!(link_over_selection("", "https://x.example"), None, "nothing is selected");
        assert_eq!(link_over_selection("two\nlines", "https://x.example"), None);
        assert_eq!(link_over_selection("words", "two words https://x.example"), None, "not an address alone");
        assert_eq!(link_over_selection("words", "https://"), None);
        assert_eq!(link_over_selection("words", "ftp://x.example"), None);
        assert_eq!(link_over_selection("https://old.example", "https://x.example"), None, "an address is replaced");
        assert_eq!(link_over_selection("[done](https://old.example)", "https://x.example"), None, "a link is replaced");
    }

    #[test]
    fn a_copied_table_pastes_as_a_markdown_table() {
        let html = "<html><head><style>td{color:red}</style></head><body><!--StartFragment--><table><tr><th>Name</th><th>Qty</th></tr>\
                    <tr><td>Tea <b>bags</b></td><td>2</td></tr><tr><td>A | B</td></tr></table><!--EndFragment--></body></html>";
        assert_eq!(
            from_clipboard("Name\tQty\nTea bags\t2", html).unwrap(),
            "| Name | Qty |\n| --- | --- |\n| Tea bags | 2 |\n| A \\| B |  |\n"
        );
    }

    #[test]
    fn a_table_is_left_alone_when_it_is_not_all_there_is() {
        let table = "<table><tr><td>a</td><td>b</td></tr></table>";
        assert_eq!(table_of(&format!("<p>See this:</p>{table}")), None, "words beside it");
        assert_eq!(table_of(&format!("{table}{table}")), None, "two tables");
        assert_eq!(table_of("<table><tr><td>a</td></tr><tr><td>b</td></tr></table>"), None, "one column");
        assert_eq!(table_of("<table></table>"), None);
        assert!(table_of(table).is_some());
    }

    fn table_of(html: &str) -> Option<String> {
        table(html)
    }
}
