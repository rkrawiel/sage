//! What a tab shows besides its text, and when each part has to be brought up
//! to date: the preview, live preview's islands and the outline after an
//! edit; the word count once typing pauses; the views, task lists, embeds and
//! documents after the preview or the index changed; backlinks and outgoing
//! links after the index changed.
//!
//! A [`Derived`] holds only the flags and timings; the tab holds the parsed
//! results and does the work a [`Derived`] asks for. Pure, so its timing
//! rules are tested here.

use std::time::{Duration, Instant};

/// A note that parses faster than this has its preview and outline parsed
/// again on every key; a longer one waits, as [`parse_waits`] says.
const PARSE_FAST: Duration = Duration::from_millis(8);
/// The pause in typing a long note's preview and outline wait for...
pub(crate) const PARSE_SETTLE: Duration = Duration::from_millis(250);
/// ...but never for longer than this after they were last parsed.
const PARSE_STALE: Duration = Duration::from_millis(750);
/// Every autosave changes the index: the active note's views run again for
/// that at most this often, however fast the changes come.
pub(crate) const PREVIEWS_EVERY: Duration = Duration::from_millis(300);

/// What is on screen, so only that is parsed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shown {
    /// A preview pane, or live preview's blocks.
    pub preview: bool,
    pub live: bool,
    pub outline: bool,
}

/// What to bring up to date from the text now, and whether a parse is still
/// waiting for typing to pause.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Work {
    pub islands: bool,
    pub preview: bool,
    pub outline: bool,
    pub count: bool,
    pub waiting: bool,
}

impl Work {
    pub fn any(&self) -> bool {
        self.islands || self.preview || self.outline || self.count
    }
}

/// Whether the index's changes run the views again now.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Rerun {
    /// Nothing changed in the index.
    No,
    /// Drop the views', task lists' and documents' results and run them again.
    Now,
    /// Not yet, in a burst of changes; come back after `PREVIEWS_EVERY`.
    Later,
}

pub(crate) struct Derived {
    /// The text changed since the preview, the islands and the outline were
    /// each parsed from it.
    unparsed: bool,
    islands_stale: bool,
    outline_stale: bool,
    /// How long the preview's last parse took, and when it was.
    parse_cost: Duration,
    parsed_at: Instant,
    /// The text revision the words and characters were counted for.
    counted: u64,
    /// The preview changed; views, embeds and documents have to catch up.
    stale: bool,
    /// The index changed; backlinks and outgoing links have to be read again.
    links_stale: bool,
    /// The index changed; views, task lists and documents run again.
    index_stale: bool,
}

impl Derived {
    pub fn new(now: Instant) -> Self {
        Self {
            unparsed: false,
            islands_stale: false,
            outline_stale: false,
            parse_cost: Duration::ZERO,
            parsed_at: now,
            counted: 0,
            stale: false,
            links_stale: false,
            index_stale: false,
        }
    }

    /// The tab shows new text, `revision`, everything parsed from it already;
    /// its preview took `cost`.
    pub fn text_shown(&mut self, revision: u64, cost: Duration, now: Instant) {
        (self.parse_cost, self.parsed_at) = (cost, now);
        self.counted = revision;
        self.stale = true;
        self.unparsed = false;
        self.islands_stale = false;
        self.outline_stale = false;
    }

    /// The user changed the text.
    pub fn edited(&mut self) {
        self.unparsed = true;
        self.islands_stale = true;
        self.outline_stale = true;
    }

    /// The preview is older than the text: a line number taken from it may
    /// have moved.
    pub fn unparsed(&self) -> bool {
        self.unparsed
    }

    /// What to parse for what is `shown`, of a note at text `revision`, last
    /// edited `since_edit` ago. Islands say which lines live preview draws as
    /// blocks, so they follow the text at once; the preview and outline of a
    /// note slow to parse wait while typing goes on. Words and characters are
    /// counted once typing pauses, in any note.
    pub fn plan(&self, shown: Shown, loaded: bool, revision: u64, since_edit: Duration, now: Instant) -> Work {
        let waits = parse_waits(self.parse_cost, since_edit, now.duration_since(self.parsed_at));
        let preview = shown.preview && self.unparsed;
        let outline = shown.outline && self.outline_stale;
        Work {
            islands: shown.live && self.islands_stale,
            preview: !waits && preview,
            outline: !waits && outline,
            count: loaded && self.counted != revision && since_edit >= PARSE_SETTLE,
            waiting: waits && (preview || outline),
        }
    }

    /// `work` was done for text `revision`; its preview parse took `cost`.
    pub fn done(&mut self, work: &Work, revision: u64, cost: Duration, now: Instant) {
        if work.islands {
            self.islands_stale = false;
        }
        if work.count {
            self.counted = revision;
        }
        if work.preview {
            (self.parse_cost, self.parsed_at) = (cost, now);
            self.unparsed = false;
            self.stale = true;
        }
        if work.outline {
            self.outline_stale = false;
        }
    }

    /// The index changed: links are read again, and views run again.
    pub fn index_changed(&mut self) {
        self.links_stale = true;
        self.index_stale = true;
        self.stale = true;
    }

    /// Results the views showed were dropped, or an embed came in that may
    /// embed more: catch up with the preview again.
    pub fn results_dropped(&mut self) {
        self.stale = true;
    }

    /// Whether backlinks and outgoing links are to be read again, once.
    pub fn take_links(&mut self) -> bool {
        std::mem::take(&mut self.links_stale)
    }

    /// Whether the index's changes run the views again now. `last_run` is
    /// when any tab last did, shared so bursts are spread across tabs too.
    pub fn take_index(&mut self, last_run: &mut Instant, now: Instant) -> Rerun {
        if !self.index_stale {
            return Rerun::No;
        }
        if now.duration_since(*last_run) < PREVIEWS_EVERY {
            return Rerun::Later;
        }
        *last_run = now;
        self.index_stale = false;
        self.stale = true;
        Rerun::Now
    }

    /// Whether the views, embeds and documents are to catch up, once.
    pub fn take_stale(&mut self) -> bool {
        std::mem::take(&mut self.stale)
    }
}

/// Whether a note's preview and outline should wait rather than be parsed
/// again now: only for a note slow to parse (`cost`), while typing goes on
/// (`since_edit`), and not for longer than `PARSE_STALE` (`since_parse`).
fn parse_waits(cost: Duration, since_edit: Duration, since_parse: Duration) -> bool {
    cost > PARSE_FAST && since_edit < PARSE_SETTLE && since_parse < PARSE_STALE
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Shown = Shown { preview: true, live: true, outline: true };
    const SOURCE: Shown = Shown { preview: false, live: false, outline: false };

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn only_slow_notes_wait_to_parse_and_never_long() {
        assert!(!parse_waits(ms(2), ms(0), ms(0)), "a short note parses on every key");
        assert!(parse_waits(ms(17), ms(100), ms(300)), "a long one waits while typing goes on");
        assert!(!parse_waits(ms(17), ms(300), ms(300)), "until typing pauses");
        assert!(!parse_waits(ms(17), ms(100), ms(800)), "or it has waited long enough");
    }

    #[test]
    fn an_edit_is_parsed_for_what_is_shown() {
        let t0 = Instant::now();
        let mut d = Derived::new(t0);
        d.text_shown(1, ms(2), t0);
        assert!(d.take_stale(), "new text: the views catch up");
        assert!(!d.plan(ALL, true, 1, ms(0), t0).any());
        d.edited();
        let work = d.plan(SOURCE, true, 2, ms(0), t0);
        assert!(!work.any(), "the source pane needs nothing parsed on a key");
        assert!(d.unparsed());
        let work = d.plan(ALL, true, 2, ms(0), t0);
        assert_eq!(work, Work { islands: true, preview: true, outline: true, count: false, waiting: false });
        d.done(&work, 2, ms(2), t0);
        assert!(!d.unparsed() && d.take_stale());
        // Counted once typing pauses.
        assert_eq!(d.plan(SOURCE, true, 2, PARSE_SETTLE, t0), Work { count: true, ..Work::default() });
    }

    #[test]
    fn a_slow_note_waits_for_typing_to_pause() {
        let t0 = Instant::now();
        let mut d = Derived::new(t0);
        d.text_shown(1, ms(20), t0);
        d.edited();
        let work = d.plan(ALL, true, 2, ms(50), t0 + ms(100));
        assert_eq!(work, Work { islands: true, waiting: true, ..Work::default() });
        d.done(&work, 2, Duration::ZERO, t0 + ms(100));
        assert!(d.plan(ALL, true, 2, ms(50), t0 + ms(800)).preview, "never longer than PARSE_STALE");
    }

    #[test]
    fn index_changes_rerun_views_at_most_every_so_often() {
        let t0 = Instant::now();
        let (mut a, mut b) = (Derived::new(t0), Derived::new(t0));
        let mut last = t0 - PREVIEWS_EVERY;
        assert_eq!(a.take_index(&mut last, t0), Rerun::No);
        a.index_changed();
        b.index_changed();
        assert!(a.take_links() && !a.take_links(), "links are read once");
        assert_eq!(a.take_index(&mut last, t0), Rerun::Now);
        assert_eq!(b.take_index(&mut last, t0 + ms(100)), Rerun::Later, "a burst is spread out");
        assert_eq!(b.take_index(&mut last, t0 + PREVIEWS_EVERY), Rerun::Now);
        assert_eq!(a.take_index(&mut last, t0 + ms(900)), Rerun::No);
    }
}
