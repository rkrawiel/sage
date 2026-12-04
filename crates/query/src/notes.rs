//! The index lookups the app makes outside view blocks: where a link key
//! resolves, which notes link to a note and which it links to, and the text
//! the index last read of a note.
//!
//! Link resolution follows Obsidian through `sage_core::resolve` (a file name
//! anywhere, `[[folder/Note]]` by path suffix on a segment boundary, the
//! shortest path), then a bare key's frontmatter `id`, as the indexer's SQL
//! does. The app asks it only here, so the rule cannot drift between callers.

use rusqlite::{Connection, OptionalExtension};

/// The vault path link key `key` (see `sage_core::target_key`) resolves to.
pub fn resolve(db: &Connection, key: &str) -> Option<String> {
    let name = key.rsplit('/').next().unwrap_or("");
    let mut stmt = db.prepare_cached("SELECT path FROM files WHERE name_key = ?1").ok()?;
    let paths: Vec<String> = stmt.query_map([name], |r| r.get(0)).ok()?.flatten().collect();
    if let Some(path) = sage_core::resolve(key, paths.iter().map(String::as_str)) {
        return Some(path.to_owned());
    }
    if name.is_empty() || name != key {
        return None;
    }
    db.prepare_cached("SELECT path FROM files WHERE id_key = ?1 ORDER BY length(path), path LIMIT 1")
        .ok()?
        .query_row([key], |r| r.get(0))
        .ok()
}

/// The task document link `target`, written in the note at `from`, names,
/// if it names one.
pub fn task_document(db: &Connection, target: &str, from: &str) -> Option<String> {
    let path = resolve(db, &sage_core::target_key(target, from))?;
    let is_task = db
        .prepare_cached("SELECT 1 FROM v_documents WHERE path = ?1 AND type = 'task'")
        .ok()?
        .query_row([&path], |_| Ok(()))
        .optional()
        .ok()?;
    is_task.map(|()| path)
}

/// The note's text as the index last read it: the base a write merges with
/// when the note changed since.
pub fn indexed_text(db: &Connection, path: &str) -> Option<String> {
    db.prepare_cached("SELECT t.text FROM texts t JOIN files f ON f.id = t.file_id WHERE f.path = ?1")
        .ok()?
        .query_row([path], |r| r.get(0))
        .ok()
}

/// The other notes that link to the note at `path`, as path and title, by title.
pub fn backlinks(db: &Connection, path: &str) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt = db.prepare_cached(
        "SELECT DISTINCT b.src_path, b.src_title
         FROM v_backlinks b JOIN files f ON f.id = b.file_id
         WHERE f.path = ?1 AND b.src_file_id <> b.file_id
         ORDER BY b.src_title COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([path], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
    rows
}

/// The links in the note at `path` to anything but itself, in the order they
/// are written: the target as written, and the path it resolves to if any.
pub fn outgoing(db: &Connection, path: &str) -> rusqlite::Result<Vec<(String, Option<String>)>> {
    let mut stmt = db.prepare_cached(
        "SELECT l.target, d.path FROM links l
         JOIN files s ON s.id = l.src_file_id
         LEFT JOIN files d ON d.id = l.dst_file_id
         WHERE s.path = ?1 AND l.target <> '' AND (d.id IS NULL OR d.id <> s.id)
         ORDER BY l.line, l.col",
    )?;
    let rows = stmt.query_map([path], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
    rows
}

/// How many other notes link to the note at `path`: those a rename rewrites.
pub fn linking_notes(db: &Connection, path: &str) -> i64 {
    db.prepare_cached(
        "SELECT count(DISTINCT l.src_file_id) FROM links l JOIN files f ON f.id = l.dst_file_id
         WHERE f.path = ?1 AND l.src_file_id <> l.dst_file_id",
    )
    .and_then(|mut stmt| stmt.query_row([path], |r| r.get(0)))
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn indexed(files: &[(&str, &str)]) -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        for (rel, text) in files {
            let path = vault.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let db_path = dir.path().join("index.db");
        let mut ix = sage_indexer::Indexer::open(vault.canonicalize().unwrap(), &db_path).unwrap();
        ix.reconcile(&mut |_| {}).unwrap();
        drop(ix);
        let db = sage_db::open_reader(&db_path).unwrap();
        (dir, db)
    }

    #[test]
    fn links_resolve_as_in_obsidian() {
        let (_dir, db) = indexed(&[
            ("Note.md", "# Note\n"),
            ("deep/a/Note.md", "x"),
            ("folder/Plan.md", "x"),
            ("xfolder/Plan.md", "x"),
            ("Projects/Long name.md", "---\nid: P-1\n---\n"),
            ("Hub.md", "[[Note]] [[a/Note]] [[folder/Plan]] [[P-1]] [[missing]]\n"),
        ]);
        // The indexer resolves the same links in SQL; the two must agree.
        for (target, path) in outgoing(&db, "Hub.md").unwrap() {
            assert_eq!(path, resolve(&db, &sage_core::target_key(&target, "Hub.md")), "{target}");
        }
        assert_eq!(resolve(&db, "note").as_deref(), Some("Note.md"), "the shortest path wins");
        assert_eq!(resolve(&db, "a/note").as_deref(), Some("deep/a/Note.md"));
        assert_eq!(resolve(&db, "folder/plan").as_deref(), Some("folder/Plan.md"), "a suffix on a segment boundary");
        assert_eq!(resolve(&db, "p-1").as_deref(), Some("Projects/Long name.md"), "a frontmatter id");
        assert_eq!(resolve(&db, "missing"), None);
    }

    #[test]
    fn only_a_task_document_is_one() {
        let task = "---\ntype: task\nstatus: todo\n---\n";
        let (_dir, db) = indexed(&[
            ("Tasks/plan.md", task),
            ("xTasks/plan.md", task),
            ("Tasks/abc.md", "plain"),
            ("Notes/Idea.md", "plain"),
        ]);
        // Never `xTasks/plan.md`: a path suffix counts on a segment boundary.
        assert_eq!(task_document(&db, "Tasks/plan", "Notes/Idea.md").as_deref(), Some("Tasks/plan.md"));
        assert_eq!(task_document(&db, "../Tasks/plan", "Notes/Idea.md").as_deref(), Some("Tasks/plan.md"));
        // A plain note is no task.
        assert_eq!(task_document(&db, "abc", "Notes/Idea.md"), None);
        assert_eq!(task_document(&db, "Idea", "Tasks/plan.md"), None);
    }

    #[test]
    fn links_both_ways_and_the_indexed_text() {
        let (_dir, db) = indexed(&[("A.md", "[[B]] [[C]] [[A]]\n"), ("B.md", "[[A]]\n"), ("C.md", "")]);
        assert_eq!(backlinks(&db, "A.md").unwrap(), [("B.md".to_owned(), "B".to_owned())]);
        let out: Vec<_> = outgoing(&db, "A.md").unwrap().into_iter().map(|(t, p)| (t, p.unwrap())).collect();
        assert_eq!(out, [("B".to_owned(), "B.md".to_owned()), ("C".to_owned(), "C.md".to_owned())]);
        assert_eq!(linking_notes(&db, "A.md"), 1);
        assert_eq!(indexed_text(&db, "B.md").as_deref(), Some("[[A]]\n"));
    }
}
