//! Small line icons for the lists in the palette and the popups: 16 px, drawn
//! as strokes and tinted with the secondary text colour, as the tree's are.

use crate::theme::Tokens;
use crate::Message;
use iced::widget::svg;
use iced::Element;

macro_rules! icon {
    ($name:ident, $body:expr) => {
        pub const $name: &[u8] = concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">"#,
            $body,
            "</svg>"
        )
        .as_bytes();
    };
}

icon!(NOTE, r#"<path d="M9.5 1.5H4a1 1 0 0 0-1 1v11a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1V5z"/><path d="M9.5 1.5V5H13"/><path d="M5.5 8.5h5M5.5 11h5"/>"#);
icon!(NOTE_PLUS, r#"<path d="M9.5 1.5H4a1 1 0 0 0-1 1v11a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1V5z"/><path d="M9.5 1.5V5H13"/><path d="M8 7.5v5M5.5 10h5"/>"#);
icon!(FOLDER, r#"<path d="M1.5 4a1 1 0 0 1 1-1h3.5l1.5 1.5h6a1 1 0 0 1 1 1V12.5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z"/>"#);
icon!(FOLDER_PLUS, r#"<path d="M1.5 4a1 1 0 0 1 1-1h3.5l1.5 1.5h6a1 1 0 0 1 1 1V12.5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z"/><path d="M8 7v4.5M5.75 9.25h4.5"/>"#);
icon!(COMMAND, r#"<path d="M3 4.5 7 8l-4 3.5"/><path d="M8.5 12h4.5"/>"#);
icon!(CLOCK, r#"<circle cx="8" cy="8" r="6"/><path d="M8 4.5V8l2.5 1.5"/>"#);
icon!(BOLT, r#"<path d="M9 1.5 3.5 9H8l-1 5.5L12.5 7H8z"/>"#);
icon!(ARROW, r#"<path d="M2.5 8h11M10 4.5 13.5 8 10 11.5"/>"#);
icon!(TYPE, r#"<path d="M3 3.5h10M8 3.5v9"/>"#);
icon!(HASH, r#"<path d="M6 2.5 5 13.5M11 2.5l-1 11M3 6h10.5M2.5 10h10.5"/>"#);
icon!(PERSON, r#"<circle cx="8" cy="5.5" r="2.5"/><path d="M3 14c0-3 2.2-4.5 5-4.5s5 1.5 5 4.5"/>"#);
icon!(CALENDAR, r#"<rect x="2.5" y="3.5" width="11" height="10" rx="1"/><path d="M2.5 7h11M5.5 2v3M10.5 2v3"/>"#);
icon!(IMAGE, r#"<rect x="2" y="3" width="12" height="10" rx="1"/><circle cx="6" cy="7" r="1.2"/><path d="m2.5 12 3.5-3.5 3 3 2-2 2.5 2.5"/>"#);

/// `bytes` as a 16 px icon in the secondary text colour.
pub fn glyph<'a>(bytes: &'static [u8], t: Tokens) -> Element<'a, Message> {
    svg(svg::Handle::from_memory(bytes)).width(16).height(16).style(move |_, _| svg::Style { color: Some(t.text_2) }).into()
}
