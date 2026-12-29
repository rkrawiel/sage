//! Reminders: when an open task should raise a notification. A checkbox line
//! carries one in the Obsidian Reminder plugin's format, `(@2026-12-01 09:30)`,
//! and a task document in its `reminder:` property, `2026-12-01 09:30`. A date
//! without a time goes off at the default time from the settings.
//!
//! The app reads the open tasks with reminders from the index after every
//! change, and once a minute asks which went off since it last looked. Those
//! that went off while Sage was closed come back the same way, from the last
//! time it looked, and are told as one summary. Times are local and naive, as
//! the vault writes them.

use chrono::{Days, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use regex::Regex;
use rusqlite::Connection;
use sage_watcher::Backend;
use std::path::Path;
use std::sync::LazyLock;

/// The Reminder plugin's own default for a reminder without a time.
pub const DEFAULT_TIME: &str = "09:00";

/// An open task with a reminder, as the index has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Reminder {
    pub path: String,
    /// The checkbox line, `None` for a task document.
    pub line: Option<u32>,
    /// The task as a list shows it: without its dates and reminder.
    pub text: String,
    /// As written: `YYYY-MM-DD HH:MM` or `YYYY-MM-DD`.
    pub when: String,
}

/// `HH:MM`, also `H:MM`; `None` for anything else.
pub fn parse_time(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text.trim(), "%H:%M").ok()
}

/// When a reminder written as `when` goes off. A property may use `T`
/// between the date and the time, as Obsidian's date-and-time type does.
pub fn at(when: &str, default_time: NaiveTime) -> Option<NaiveDateTime> {
    let when = when.trim();
    let (day, time) = match when.split_once([' ', 'T']) {
        Some((day, time)) => (day, parse_time(time)?),
        None => (when, default_time),
    };
    Some(NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?.and_time(time))
}

/// The reminders that went off after `after` and up to `until`, earliest first.
pub fn between(reminders: &[Reminder], after: NaiveDateTime, until: NaiveDateTime, default_time: NaiveTime) -> Vec<&Reminder> {
    let mut hits: Vec<(NaiveDateTime, &Reminder)> = reminders
        .iter()
        .filter_map(|r| at(&r.when, default_time).map(|t| (t, r)))
        .filter(|(t, _)| *t > after && *t <= until)
        .collect();
    hits.sort_by_key(|(t, _)| *t);
    hits.into_iter().map(|(_, r)| r).collect()
}

/// Open checkbox tasks and open task documents that have a reminder. A
/// document is open unless its status is `done` or `cancelled`.
pub fn load(db: &Connection) -> rusqlite::Result<Vec<Reminder>> {
    let mut stmt = db.prepare_cached(
        "SELECT path, line, text, reminder FROM v_tasks
         WHERE reminder IS NOT NULL AND state NOT IN ('x', 'X', '-')
         UNION ALL
         SELECT path, NULL, title, trim(reminder) FROM v_documents
         WHERE type = 'task' AND reminder IS NOT NULL
           AND (status IS NULL OR status NOT IN ('done', 'cancelled'))",
    )?;
    let rows = stmt.query_map([], |r| {
        let line: Option<u32> = r.get(1)?;
        let text: String = r.get(2)?;
        Ok(Reminder {
            path: r.get(0)?,
            line,
            text: if line.is_some() { sage_core::task_display(&text) } else { text },
            when: r.get(3)?,
        })
    })?;
    rows.collect()
}

/// How long a reminder is put off by "Snooze".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Snooze {
    /// This many minutes from now.
    Minutes(u32),
    /// The next morning, at the default time.
    Tomorrow,
}

impl Snooze {
    /// When the reminder goes off again, as it is written in the note:
    /// `YYYY-MM-DD HH:MM`. Minutes are counted from `now`, with the seconds
    /// dropped; tomorrow means the next calendar day at `default_time`.
    pub fn target(self, now: NaiveDateTime, default_time: NaiveTime) -> String {
        let at = match self {
            Snooze::Minutes(n) => (now + Duration::minutes(i64::from(n))).with_second(0).unwrap_or(now),
            Snooze::Tomorrow => now.date().checked_add_days(Days::new(1)).unwrap_or(now.date()).and_time(default_time),
        };
        at.format("%Y-%m-%d %H:%M").to_string()
    }
}

/// The Reminder plugin's `(@2026-12-01 09:30)`, as the scanner reads it.
static ON_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\(@([0-9]{4}-[0-9]{2}-[0-9]{2})(?:[ T]((?:[01][0-9]|2[0-3]):[0-5][0-9]))?\)").unwrap());

/// `text` with the reminder of the task on `line` (0-based, as the index has
/// it) moved to `new`, but only when that line still has a reminder that reads
/// `old`, as `when` in [`Reminder`] does. With no `line`, the note is a task
/// document and its `reminder:` property changes instead. `None` when the note
/// is no longer as the index saw it, so a stale line is never rewritten.
pub fn snoozed(text: &str, line: Option<u32>, old: &str, new: &str) -> Option<String> {
    let (bom, src) = match text.strip_prefix('\u{feff}') {
        Some(rest) => ("\u{feff}", rest),
        None => ("", text),
    };
    let mut lines: Vec<String> = src.split_inclusive('\n').map(str::to_owned).collect();
    match line {
        Some(n) => {
            let target = lines.get_mut(n as usize)?;
            let found = ON_LINE.captures(target)?;
            let written = match found.get(2) {
                Some(time) => format!("{} {}", &found[1], time.as_str()),
                None => found[1].to_owned(),
            };
            if written != old {
                return None;
            }
            let span = found.get(0)?.range();
            target.replace_range(span, &format!("(@{new})"));
        }
        None => {
            if lines.first().map(|l| l.trim_end()) != Some("---") {
                return None;
            }
            let close = (1..lines.len()).find(|&i| matches!(lines[i].trim_end(), "---" | "..."))?;
            let at = (1..close).find(|&i| lines[i].split_once(':').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("reminder")))?;
            let (key, value) = lines[at].split_once(':')?;
            if value.trim().trim_matches(['"', '\'']).replace('T', " ") != old {
                return None;
            }
            let ending = &lines[at][lines[at].trim_end_matches(['\r', '\n']).len()..];
            lines[at] = format!("{key}: {new}{ending}");
        }
    }
    Some(format!("{bom}{}", lines.concat()))
}

/// Moves the reminder on disk; see [`snoozed`]. Returns the note's new text.
pub fn snooze(path: &Path, line: Option<u32>, old: &str, new: &str, backend: Backend) -> Result<String, String> {
    crate::write_note(path, false, backend, |text| {
        snoozed(text, line, old, new).ok_or_else(|| "the note changed since it was indexed, try again in a moment".to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    fn nine() -> NaiveTime {
        parse_time(DEFAULT_TIME).unwrap()
    }

    fn reminder(text: &str, when: &str) -> Reminder {
        Reminder { path: "n.md".into(), line: Some(0), text: text.into(), when: when.into() }
    }

    #[test]
    fn a_reminder_goes_off_at_its_time_or_the_default() {
        assert_eq!(at("2026-12-01 18:30", nine()), Some(t("2026-12-01 18:30")));
        assert_eq!(at("2026-12-01T07:05", nine()), Some(t("2026-12-01 07:05")));
        assert_eq!(at("2026-12-01", nine()), Some(t("2026-12-01 09:00")));
        assert_eq!(at("2026-12-01", parse_time("7:15").unwrap()), Some(t("2026-12-01 07:15")));
        assert_eq!(at("2026-12-01 noon", nine()), None);
        assert_eq!(at("soon", nine()), None);
    }

    #[test]
    fn the_window_is_open_before_and_closed_after() {
        let list = [
            reminder("late", "2026-12-01 10:00"),
            reminder("edge", "2026-12-01 09:00"),
            reminder("early", "2026-12-01 08:59"),
            reminder("default", "2026-12-01"),
            reminder("broken", "tomorrow"),
        ];
        let hits = between(&list, t("2026-12-01 08:59"), t("2026-12-01 10:00"), nine());
        let names: Vec<&str> = hits.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(names, ["edge", "default", "late"]);
        assert!(between(&list, t("2026-12-01 10:00"), t("2026-12-01 10:01"), nine()).is_empty());
    }

    #[test]
    fn open_tasks_with_reminders_are_read_from_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        std::fs::write(
            vault.join("A.md"),
            "- [ ] Call Anna 📅 2026-12-01 (@2026-12-01 09:30)\n- [x] Paid (@2026-12-01)\n- [-] Dropped (@2026-12-01)\n- [ ] Plain\n",
        )
        .unwrap();
        std::fs::write(vault.join("T.md"), "---\ntype: task\ntitle: Renew\nstatus: todo\nreminder: 2026-12-02 08:00\n---\n").unwrap();
        std::fs::write(vault.join("D.md"), "---\ntype: task\ntitle: Old\nstatus: done\nreminder: 2026-12-02\n---\n").unwrap();
        let db_path = dir.path().join("index.db");
        let mut ix = sage_indexer::Indexer::open(vault.canonicalize().unwrap(), &db_path).unwrap();
        ix.reconcile(&mut |_| {}).unwrap();
        drop(ix);
        let db = sage_db::open_reader(&db_path).unwrap();

        let mut list = load(&db).unwrap();
        list.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(
            list,
            [
                Reminder { path: "A.md".into(), line: Some(0), text: "Call Anna".into(), when: "2026-12-01 09:30".into() },
                Reminder { path: "T.md".into(), line: None, text: "Renew".into(), when: "2026-12-02 08:00".into() },
            ]
        );
    }

    #[test]
    fn snoozing_counts_minutes_or_waits_for_the_morning() {
        assert_eq!(Snooze::Minutes(10).target(t("2026-12-01 09:00"), nine()), "2026-12-01 09:10");
        assert_eq!(Snooze::Minutes(60).target(t("2026-12-01 23:30"), nine()), "2026-12-02 00:30");
        assert_eq!(Snooze::Tomorrow.target(t("2026-12-31 18:20"), nine()), "2027-01-01 09:00");
        assert_eq!(Snooze::Tomorrow.target(t("2026-12-01 00:05"), parse_time("7:15").unwrap()), "2026-12-02 07:15");
    }

    #[test]
    fn a_snoozed_task_line_changes_only_its_reminder() {
        let note = "\u{feff}# T\r\n- [ ] Call 📅 2026-12-01 (@2026-12-01 09:00) #task\r\n- [ ] Other (@2026-12-01 09:00)\r\n";
        let out = snoozed(note, Some(1), "2026-12-01 09:00", "2026-12-01 09:10").unwrap();
        assert_eq!(out, "\u{feff}# T\r\n- [ ] Call 📅 2026-12-01 (@2026-12-01 09:10) #task\r\n- [ ] Other (@2026-12-01 09:00)\r\n");
        let dated = "- [ ] Call (@2026-12-01)\n";
        assert_eq!(snoozed(dated, Some(0), "2026-12-01", "2026-12-02 09:00").unwrap(), "- [ ] Call (@2026-12-02 09:00)\n");
        assert_eq!(snoozed(note, Some(1), "2026-12-05 09:00", "x"), None, "a different reminder is left alone");
        assert_eq!(snoozed(note, Some(9), "2026-12-01 09:00", "x"), None, "a line that is gone is left alone");
        assert_eq!(snoozed("- [ ] No reminder\n", Some(0), "2026-12-01", "x"), None);
    }

    #[test]
    fn a_snoozed_task_document_changes_its_reminder_property() {
        let note = "---\ntype: task\nreminder: 2026-12-01 09:00\nstatus: todo\n---\nBody (@2026-12-01 09:00)\n";
        let out = snoozed(note, None, "2026-12-01 09:00", "2026-12-01 09:10").unwrap();
        assert_eq!(out, "---\ntype: task\nreminder: 2026-12-01 09:10\nstatus: todo\n---\nBody (@2026-12-01 09:00)\n");
        assert_eq!(snoozed(note, None, "2026-12-09", "x"), None);
        assert_eq!(snoozed("no frontmatter\n", None, "2026-12-01", "x"), None);
        let quoted = "---\nreminder: \"2026-12-01T07:05\"\r\n---\r\n";
        assert_eq!(snoozed(quoted, None, "2026-12-01 07:05", "2026-12-01 07:15").unwrap(), "---\nreminder: 2026-12-01 07:15\r\n---\r\n");
    }

    #[test]
    fn snoozing_writes_the_note_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("n.md");
        std::fs::write(&path, "- [ ] Call (@2026-12-01 09:00)\n").unwrap();
        let text = snooze(&path, Some(0), "2026-12-01 09:00", "2026-12-01 09:10", Backend::Native).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        assert!(snooze(&path, Some(0), "2026-12-01 09:00", "2026-12-01 09:20", Backend::Native).is_err());
    }
}
