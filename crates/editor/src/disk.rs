//! The protocol between an open note and its file: when it was loaded, what
//! the disk held then (the base), whether the tab has unsaved edits, a save
//! under way, a conflict, or a merge waiting for the user.
//!
//! Every rule that keeps edits from being clobbered (rule 5) lives here: a
//! read that arrives while a save is under way is looked at again after it;
//! text changed elsewhere is merged with the edits, and only overlapping
//! sections wait for the user; a merge is saved on the next autosave tick;
//! a save that met a changed file reads it again and merges. The UI owns the
//! editor's text and runs the IO: it tells a [`Disk`] what happened and does
//! what the answer says. No toolkit and no clock of its own (`now` comes in),
//! so every race is tested here.

use std::time::{Duration, Instant};

use crate::merge::{self, Choice, Merge};
use crate::SaveError;

/// How long typing must pause before autosave writes the note.
pub const AUTOSAVE_AFTER: Duration = Duration::from_millis(1500);

/// A file's modification time in nanoseconds and its size: what changes when
/// something else writes it.
pub type Stamp = (i64, u64);

/// A merge waiting for the user's choices, shown in place of the editor.
pub struct Resolve {
    pub source: ResolveSource,
    pub merge: Merge,
    /// One per conflict, `None` until chosen.
    pub choices: Vec<Option<Choice>>,
}

pub enum ResolveSource {
    /// The note changed on disk under unsaved edits. Its new text becomes the base.
    Disk { theirs: String },
    /// A OneDrive conflict copy, moved to .trash once merged in.
    Copy { path: String },
}

/// Text to put in the editor in place of what it shows: a merge, with the
/// choices that decide it. The cursor follows its line through the merge.
pub struct Take {
    pub merge: Merge,
    pub choices: Vec<Choice>,
    pub text: String,
}

/// What a read of the note's file means for the tab.
pub enum Read {
    /// The first read: the editor shows this text.
    First(String),
    /// The disk holds the base: an own save coming back, or a touch.
    Unchanged,
    /// A save is under way and decides what the disk holds; it reads again after.
    Later,
    /// Changed elsewhere and merged without conflicts: a reload when the tab
    /// had no edits (`had_edits` false).
    Merged { take: Take, had_edits: bool },
    /// Changed elsewhere where the tab has edits: this many sections wait for
    /// the user in [`Disk::resolve`]. Autosave waits too.
    Conflicts(usize),
}

/// A save to start: the text as of edit `seq`, guarded against `base`, or
/// forced over whatever the disk holds when `base` is `None`.
pub struct Save {
    pub seq: u64,
    pub base: Option<String>,
}

/// What a finished save means for the tab.
pub enum Saved {
    /// Written. `reread` when a read came in during the save: read again.
    Written { reread: bool },
    /// Written where the note was before it moved: not a save of the note
    /// where it is now, which stays unsaved.
    Stray,
    /// The file changed since the tab read it: read it again, which merges.
    Conflict,
    /// Failed; autosave backs off before it tries again.
    Failed(String),
}

/// A merge the user has decided: the text to show, and a conflict copy that
/// now has nothing left to offer.
pub struct Settled {
    pub take: Take,
    pub copy: Option<String>,
}

pub struct Disk {
    loaded: bool,
    base: String,
    dirty: bool,
    saving: bool,
    conflict: bool,
    reread: bool,
    /// Counts edits, so a save knows whether more came in while it ran.
    edit_seq: u64,
    last_edit: Instant,
    stamp: Option<Stamp>,
    resolve: Option<Resolve>,
}

impl Disk {
    pub fn new(now: Instant) -> Self {
        Self {
            loaded: false,
            base: String::new(),
            dirty: false,
            saving: false,
            conflict: false,
            reread: false,
            edit_seq: 0,
            last_edit: now,
            stamp: None,
            resolve: None,
        }
    }

    /// Read at least once, so the editor holds the note.
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// The text on disk as of the last read or save.
    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn dirty(&self) -> bool {
        self.dirty
    }

    pub fn saving(&self) -> bool {
        self.saving
    }

    /// Autosave must not write: a merge waits, or the file went away.
    pub fn conflict(&self) -> bool {
        self.conflict
    }

    pub fn last_edit(&self) -> Instant {
        self.last_edit
    }

    pub fn resolve(&self) -> Option<&Resolve> {
        self.resolve.as_ref()
    }

    /// The waiting merge, for the user's choices.
    pub fn resolve_mut(&mut self) -> Option<&mut Resolve> {
        self.resolve.as_mut()
    }

    /// Unsaved, being saved, or in conflict: text the app must not replace.
    pub fn busy(&self) -> bool {
        self.dirty || self.saving || self.conflict
    }

    pub fn wants_autosave(&self, now: Instant) -> bool {
        self.loaded && self.dirty && !self.conflict && !self.saving && now.duration_since(self.last_edit) >= AUTOSAVE_AFTER
    }

    /// The user changed the text.
    pub fn edited(&mut self, now: Instant) {
        self.dirty = true;
        self.edit_seq += 1;
        self.last_edit = now;
    }

    /// The editor now shows `text`, exactly as the disk holds it.
    pub fn took(&mut self, text: &str) {
        text.clone_into(&mut self.base);
        self.loaded = true;
        self.dirty = false;
        self.conflict = false;
    }

    /// Text the app itself just wrote to the note's file. True when the editor
    /// should show it; a tab with edits of its own keeps them, and its next
    /// save meets the conflict guard.
    pub fn follow(&mut self, text: &str) -> bool {
        let follow = self.loaded && !self.busy();
        if follow {
            self.took(text);
        }
        follow
    }

    /// The note's file was read and holds `text`. `ours` gives the editor's
    /// text, asked for only when a merge needs it.
    pub fn read(&mut self, text: String, ours: impl FnOnce() -> String, now: Instant) -> Read {
        if !self.loaded {
            self.took(&text);
            return Read::First(text);
        }
        if text == self.base {
            return Read::Unchanged;
        }
        if self.saving {
            self.reread = true;
            return Read::Later;
        }
        let merge = merge::merge3(&self.base, &ours(), &text);
        let conflicts = merge.conflicts();
        if conflicts == 0 {
            let had_edits = self.dirty;
            return Read::Merged { take: self.take(merge, Vec::new(), text, now), had_edits };
        }
        self.conflict = true;
        self.resolve = Some(Resolve { source: ResolveSource::Disk { theirs: text }, merge, choices: vec![None; conflicts] });
        Read::Conflicts(conflicts)
    }

    /// Starts a save when there is something to write, or always when
    /// `force`d, unless one is already under way.
    pub fn start_save(&mut self, force: bool) -> Option<Save> {
        if !self.loaded || self.saving || (!self.dirty && !force) {
            return None;
        }
        self.saving = true;
        Some(Save { seq: self.edit_seq, base: (!force).then(|| self.base.clone()) })
    }

    /// The save of edit `seq` finished with `result`, the text written.
    /// `moved` when the note moved while it ran.
    pub fn saved(&mut self, seq: u64, result: Result<String, SaveError>, moved: bool, now: Instant) -> Saved {
        self.saving = false;
        match result {
            Ok(_) if moved => {
                self.dirty = true;
                self.last_edit = now;
                Saved::Stray
            }
            Ok(text) => {
                self.base = text;
                self.conflict = false;
                // "Overwrite file on disk" settles a merge that was waiting.
                if matches!(self.resolve, Some(Resolve { source: ResolveSource::Disk { .. }, .. })) {
                    self.resolve = None;
                }
                self.dirty = self.edit_seq != seq;
                Saved::Written { reread: std::mem::take(&mut self.reread) }
            }
            Err(SaveError::Conflict) => {
                self.reread = false;
                Saved::Conflict
            }
            Err(SaveError::Io(error)) => {
                self.last_edit = now;
                Saved::Failed(error)
            }
        }
    }

    /// The file's stamp, polled. True when it changed since the last poll and
    /// the note should be read; the first stamp is only a reference point.
    /// Own saves change it too; their read finds the base and stops there.
    pub fn polled(&mut self, stamp: Stamp) -> bool {
        self.stamp.replace(stamp).is_some_and(|old| old != stamp)
    }

    /// Offers a OneDrive conflict copy's differences for the user to choose.
    /// False when a merge is already waiting.
    pub fn offer_copy(&mut self, path: String, merge: Merge) -> bool {
        if self.resolve.is_some() {
            return false;
        }
        let conflicts = merge.conflicts();
        self.resolve = Some(Resolve { source: ResolveSource::Copy { path }, merge, choices: vec![None; conflicts] });
        true
    }

    /// Puts off a conflict copy's merge. A disk merge has to be decided.
    pub fn dismiss_copy(&mut self) {
        if matches!(self.resolve, Some(Resolve { source: ResolveSource::Copy { .. }, .. })) {
            self.resolve = None;
        }
    }

    /// The waiting merge, once every conflict has a choice.
    pub fn settle(&mut self, now: Instant) -> Option<Settled> {
        let resolve = self.resolve.take()?;
        let Some(choices) = resolve.choices.iter().copied().collect::<Option<Vec<Choice>>>() else {
            self.resolve = Some(resolve);
            return None;
        };
        Some(match resolve.source {
            ResolveSource::Disk { theirs } => Settled { take: self.take(resolve.merge, choices, theirs, now), copy: None },
            // The disk still holds this note's text, so it stays the base and
            // autosave writes the merge.
            ResolveSource::Copy { path } => {
                let base = self.base.clone();
                Settled { take: self.take(resolve.merge, choices, base, now), copy: Some(path) }
            }
        })
    }

    /// The note's file went away under unsaved edits: the tab keeps them, and
    /// autosave stops failing on a file that is gone. Force save writes it back.
    pub fn orphaned(&mut self) {
        self.conflict = true;
    }

    /// A merge's result for the editor. `base` is the text on disk now; the
    /// tab stays dirty while the merge differs from it, and is saved on the
    /// next autosave tick rather than after a quiet period.
    fn take(&mut self, merge: Merge, choices: Vec<Choice>, base: String, now: Instant) -> Take {
        let text = merge.resolve(&choices);
        let dirty = text != base;
        self.took(&base);
        self.resolve = None;
        if dirty {
            self.dirty = true;
            self.edit_seq += 1;
            self.last_edit = now.checked_sub(AUTOSAVE_AFTER).unwrap_or(now);
        }
        Take { merge, choices, text }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(text: &str) -> (Disk, Instant) {
        let now = Instant::now();
        let mut disk = Disk::new(now);
        assert!(matches!(disk.read(text.into(), || unreachable!(), now), Read::First(_)));
        (disk, now)
    }

    fn written(disk: &mut Disk, text: &str, now: Instant) -> Saved {
        let save = disk.start_save(false).expect("a save starts");
        disk.saved(save.seq, Ok(text.into()), false, now)
    }

    #[test]
    fn edits_are_saved_after_typing_pauses() {
        let (mut disk, t0) = loaded("a\n");
        assert!(disk.start_save(false).is_none(), "nothing to write");
        disk.edited(t0);
        assert!(!disk.wants_autosave(t0));
        assert!(disk.wants_autosave(t0 + AUTOSAVE_AFTER));
        let save = disk.start_save(false).unwrap();
        assert_eq!(save.base.as_deref(), Some("a\n"));
        assert!(disk.start_save(false).is_none(), "one save at a time");
        assert!(matches!(disk.saved(save.seq, Ok("b\n".into()), false, t0), Saved::Written { reread: false }));
        assert_eq!((disk.base(), disk.dirty()), ("b\n", false));
    }

    #[test]
    fn an_edit_during_a_save_keeps_the_tab_unsaved() {
        let (mut disk, t0) = loaded("a\n");
        disk.edited(t0);
        let save = disk.start_save(false).unwrap();
        disk.edited(t0);
        disk.saved(save.seq, Ok("b\n".into()), false, t0);
        assert!(disk.dirty());
    }

    #[test]
    fn a_read_during_a_save_is_looked_at_after_it() {
        let (mut disk, t0) = loaded("a\n");
        disk.edited(t0);
        let save = disk.start_save(false).unwrap();
        assert!(matches!(disk.read("x\n".into(), || unreachable!(), t0), Read::Later));
        assert!(matches!(disk.saved(save.seq, Ok("b\n".into()), false, t0), Saved::Written { reread: true }));
        // The own save coming back changes nothing.
        assert!(matches!(disk.read("b\n".into(), || unreachable!(), t0), Read::Unchanged));
    }

    #[test]
    fn a_change_elsewhere_reloads_or_merges() {
        let (mut disk, t0) = loaded("a\nb\nc\n");
        // No edits here: a reload, and nothing to save.
        let Read::Merged { take, had_edits: false } = disk.read("a\nB\nc\n".into(), || "a\nb\nc\n".into(), t0) else { panic!() };
        assert_eq!(take.text, "a\nB\nc\n");
        assert!(!disk.dirty());
        // Edits on both sides, apart: merged, and written on the next tick.
        disk.edited(t0);
        let read = disk.read("A\nB\nc\n".into(), || "a\nB\nC\n".into(), t0);
        let Read::Merged { take, had_edits: true } = read else { panic!() };
        assert_eq!((take.text.as_str(), disk.base()), ("A\nB\nC\n", "A\nB\nc\n"));
        assert!(disk.dirty() && disk.wants_autosave(t0));
    }

    #[test]
    fn overlapping_changes_wait_for_the_user() {
        let (mut disk, t0) = loaded("a\n");
        disk.edited(t0);
        assert!(matches!(disk.read("theirs\n".into(), || "ours\n".into(), t0), Read::Conflicts(1)));
        assert!(disk.conflict() && !disk.wants_autosave(t0 + AUTOSAVE_AFTER));
        assert!(disk.settle(t0).is_none(), "undecided");
        disk.resolve_mut().unwrap().choices[0] = Some(Choice::Ours);
        let settled = disk.settle(t0).unwrap();
        assert_eq!((settled.take.text.as_str(), disk.base(), settled.copy), ("ours\n", "theirs\n", None));
        assert!(!disk.conflict() && disk.wants_autosave(t0));
    }

    #[test]
    fn overwriting_settles_a_waiting_disk_merge() {
        let (mut disk, t0) = loaded("a\n");
        disk.edited(t0);
        disk.read("theirs\n".into(), || "ours\n".into(), t0);
        let save = disk.start_save(true).unwrap();
        assert_eq!(save.base, None);
        disk.saved(save.seq, Ok("ours\n".into()), false, t0);
        assert!(disk.resolve().is_none() && !disk.conflict());
    }

    #[test]
    fn a_refused_save_reads_again_and_a_failed_one_backs_off() {
        let (mut disk, t0) = loaded("a\n");
        disk.edited(t0);
        let save = disk.start_save(false).unwrap();
        assert!(matches!(disk.saved(save.seq, Err(SaveError::Conflict), false, t0), Saved::Conflict));
        assert!(disk.dirty());
        let later = t0 + AUTOSAVE_AFTER;
        let save = disk.start_save(false).unwrap();
        assert!(matches!(disk.saved(save.seq, Err(SaveError::Io("busy".into())), false, later), Saved::Failed(_)));
        assert!(!disk.wants_autosave(later));
        // A write to where the note used to be is no save of it.
        assert!(matches!(written_moved(&mut disk, later), Saved::Stray));
        assert!(disk.dirty());
    }

    fn written_moved(disk: &mut Disk, now: Instant) -> Saved {
        let save = disk.start_save(false).unwrap();
        disk.saved(save.seq, Ok("b\n".into()), true, now)
    }

    #[test]
    fn own_writes_are_followed_only_without_edits() {
        let (mut disk, t0) = loaded("a\n");
        assert!(disk.follow("b\n"));
        assert_eq!(disk.base(), "b\n");
        disk.edited(t0);
        assert!(!disk.follow("c\n"));
        written(&mut disk, "d\n", t0);
        assert!(disk.follow("e\n"));
    }

    #[test]
    fn a_conflict_copy_merges_against_the_base_on_disk() {
        let (mut disk, t0) = loaded("a\n");
        assert!(disk.offer_copy("n (1).md".into(), merge::diff2("a\n", "b\n")));
        assert!(!disk.offer_copy("n (2).md".into(), merge::diff2("a\n", "c\n")), "one merge at a time");
        disk.dismiss_copy();
        assert!(disk.resolve().is_none());
        disk.offer_copy("n (1).md".into(), merge::diff2("a\n", "b\n"));
        disk.resolve_mut().unwrap().choices.iter_mut().for_each(|c| *c = Some(Choice::Theirs));
        let settled = disk.settle(t0).unwrap();
        assert_eq!((settled.take.text.as_str(), disk.base(), settled.copy.as_deref()), ("b\n", "a\n", Some("n (1).md")));
        assert!(disk.dirty());
    }

    #[test]
    fn stamps_count_from_the_first_poll() {
        let (mut disk, _) = loaded("a\n");
        assert!(!disk.polled((1, 2)));
        assert!(!disk.polled((1, 2)));
        assert!(disk.polled((3, 2)));
    }
}
