//! Text pasted from an email or a web page, with its links kept.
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
}
