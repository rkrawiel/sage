//! Note types in the interface: the form that makes a note of a type, the
//! palette lists for choosing a type and for the vault check, the check
//! itself and the index note a type gets.
//!
//! The rules (what a field takes, what a note needs, what counts as a
//! problem) are in `sage_editor::types`. Everything that reads or writes
//! files runs off the UI thread and comes back as a `Message`.

use super::*;
use sage_editor::types::{self, Field, FieldKind, NoteInfo, NoteType};
use iced::widget::{button, column, container, row, space, text, text_input, scrollable};

/// What choosing a type in the palette does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Opens the form for a new note of the type.
    New,
    /// Opens the type's index note, made if it is missing.
    Index,
}

/// One result of the vault check.
#[derive(Debug, Clone)]
pub struct Problem {
    pub path: String,
    /// The 0-based line to open, for problems found in the text.
    pub line: Option<usize>,
    pub message: String,
    /// A note that would fix it: the type to make and its name.
    pub create: Option<(String, String)>,
}

/// The form for a new note of a type. Field `0` is the title, field `n` the
/// type's `n - 1`th field.
#[derive(Debug, Clone)]
pub struct TypedForm {
    pub ty: NoteType,
    pub title: String,
    pub values: Vec<String>,
    pub field: usize,
    pub error: Option<String>,
}

fn input_id(field: usize) -> String {
    format!("typed-input-{field}")
}

/// The folder type index notes are made in.
const INDEXES: &str = "Types";

impl App {
    /// The palette over the vault's types, or a hint to add some.
    pub(super) fn start_types(&mut self, purpose: Purpose) -> Task<Message> {
        self.completion = None;
        self.palette = Some(Palette { mode: PaletteMode::Types(purpose), ..Palette::default() });
        self.search();
        iced::widget::operation::focus(PALETTE_INPUT)
    }

    pub(super) fn typed_hits(&self) -> Option<Vec<Hit>> {
        let palette = self.palette.as_ref()?;
        let filter = palette.query.trim().to_lowercase();
        Some(match &palette.mode {
            PaletteMode::Types(purpose) => {
                if self.settings.types.is_empty() {
                    return Some(vec![
                        Hit {
                            label: "Add the starter note types".into(),
                            detail: "Person, Company, Meeting and Project, with their fields".into(),
                            action: HitAction::Run(Command::AddStarterTypes),
                        },
                        Hit {
                            label: "Or define your own".into(),
                            detail: "`types` in .sage/settings.json: see Note types in the guide".into(),
                            action: HitAction::Nothing,
                        },
                    ]);
                }
                self.settings
                    .types
                    .iter()
                    .enumerate()
                    .filter(|(_, ty)| filter.is_empty() || ty.name.to_lowercase().contains(&filter))
                    .map(|(i, ty)| Hit {
                        label: ty.name.clone(),
                        detail: match purpose {
                            Purpose::New => format!("new note in {}", if ty.folder.is_empty() { "the vault root" } else { &ty.folder }),
                            Purpose::Index => "a table of every note of this type".into(),
                        },
                        action: HitAction::Type(i, *purpose),
                    })
                    .collect()
            }
            PaletteMode::Problems(problems) => {
                let mut hits: Vec<Hit> = Vec::new();
                for p in problems.iter().filter(|p| filter.is_empty() || p.path.to_lowercase().contains(&filter) || p.message.to_lowercase().contains(&filter)) {
                    hits.push(Hit {
                        label: p.message.clone(),
                        detail: p.path.clone(),
                        action: match p.line {
                            Some(line) => HitAction::OpenAt(p.path.clone(), line),
                            None => HitAction::Open(p.path.clone()),
                        },
                    });
                    // The fix follows the problem it is for.
                    if let Some((ty, name)) = &p.create {
                        if let Some(i) = self.settings.types.iter().position(|t| t.named(ty)) {
                            hits.push(Hit { label: format!("    Create {} “{name}”", self.settings.types[i].name), detail: "fills in the form for it".into(), action: HitAction::TypeNamed(i, name.clone()) });
                        }
                    }
                }
                if hits.is_empty() && problems.is_empty() {
                    vec![Hit { label: "No problems found".into(), detail: "every typed note and link checks out".into(), action: HitAction::Nothing }]
                } else {
                    hits
                }
            }
            _ => return None,
        })
    }

    /// Adds the preset types the vault lacks.
    pub(super) fn add_starter_types(&mut self) -> Task<Message> {
        self.palette = None;
        let added = types::add_presets(&mut self.settings.types);
        if added == 0 {
            self.notice("The vault has the starter types already".into());
        } else {
            self.settings_edited();
            self.notice(format!("Added {added} note types; New note from a type uses them"));
        }
        Task::none()
    }

    pub(super) fn type_chosen(&mut self, i: usize, purpose: Purpose) -> Task<Message> {
        let Some(ty) = self.settings.types.get(i).cloned() else { return Task::none() };
        match purpose {
            Purpose::New => self.open_typed_form(i, String::new()),
            Purpose::Index => {
                self.palette = None;
                let vault = self.vault.clone();
                Task::perform(
                    async move { tokio::task::spawn_blocking(move || make_index(&vault, &ty)).await.unwrap_or_else(|e| Err(e.to_string())) },
                    |result| Message::TypedNote { result, created: false },
                )
            }
        }
    }

    /// Opens the form for a new note of type `i` called `title`, which may be empty.
    pub(super) fn open_typed_form(&mut self, i: usize, title: String) -> Task<Message> {
        let Some(ty) = self.settings.types.get(i).cloned() else { return Task::none() };
        let values = types::initial_values(&ty, &title, sage_editor::now(), &self.template_config());
        self.palette = None;
        let field = usize::from(!title.is_empty());
        self.typed_form = Some(TypedForm { ty, title, values, field, error: None });
        iced::widget::operation::focus(input_id(field))
    }

    /// Tab moves to the next field, from the last back to the title.
    pub(super) fn typed_tab(&mut self) -> Task<Message> {
        let Some(form) = &mut self.typed_form else { return Task::none() };
        form.field = (form.field + 1) % (form.ty.fields.len() + 1);
        iced::widget::operation::focus(input_id(form.field))
    }

    pub(super) fn typed_edit(&mut self, field: usize, value: String) {
        let Some(form) = &mut self.typed_form else { return };
        form.error = None;
        match field.checked_sub(1) {
            None => form.title = value,
            Some(i) => {
                if let Some(slot) = form.values.get_mut(i) {
                    *slot = value;
                }
            }
        }
    }

    pub(super) fn submit_typed_form(&mut self) -> Task<Message> {
        let (vault, config, now) = (self.vault.clone(), self.template_config(), sage_editor::now());
        let Some(form) = &mut self.typed_form else { return Task::none() };
        if types::file_name(&form.title).is_empty() {
            form.error = Some("the note needs a name".into());
            form.field = 0;
            return iced::widget::operation::focus(input_id(0));
        }
        // Checked here as well as on creation so an error leaves the form open.
        if let Err(error) = types::build(&form.ty, &types::file_name(&form.title), &form.values, &vault, now, &config) {
            form.error = Some(error);
            return Task::none();
        }
        let Some(form) = self.typed_form.take() else { return Task::none() };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || types::create(&vault, &form.ty, &form.title, &form.values, now, &config))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
            },
            |result| Message::TypedNote { result, created: true },
        )
    }

    pub(super) fn on_typed_note(&mut self, result: Result<String, String>, created: bool) -> Task<Message> {
        match result {
            Ok(path) => {
                if created {
                    self.notice(format!("Created {path}"));
                }
                self.open(path)
            }
            Err(error) => {
                self.notice(error);
                Task::none()
            }
        }
    }

    /// Reads the whole vault off the UI thread and lists what is wrong.
    pub(super) fn check_vault(&mut self) -> Task<Message> {
        let (db_path, note_types) = (self.db_path.clone(), self.settings.types.clone());
        self.notice("Checking the vault…".into());
        Task::perform(
            async move { tokio::task::spawn_blocking(move || run_check(&db_path, &note_types)).await.unwrap_or_else(|e| Err(e.to_string())) },
            Message::VaultChecked,
        )
    }

    pub(super) fn vault_checked(&mut self, result: Result<Vec<Problem>, String>) -> Task<Message> {
        match result {
            Ok(problems) => {
                self.notice(if problems.is_empty() { "No problems found".to_owned() } else { format!("{} problems found", problems.len()) });
                self.completion = None;
                self.palette = Some(Palette { mode: PaletteMode::Problems(problems), ..Palette::default() });
                self.search();
                iced::widget::operation::focus(PALETTE_INPUT)
            }
            Err(error) => {
                self.notice(format!("Vault check failed: {error}"));
                Task::none()
            }
        }
    }

    pub(super) fn typed_form_overlay<'a>(&'a self, t: Tokens, form: &'a TypedForm) -> Element<'a, Message> {
        let input = |label: String, field: usize, placeholder: &'a str, value: &'a str| {
            column![
                text(label).size(12).color(t.text_2),
                text_input(placeholder, value)
                    .id(input_id(field))
                    .on_input(move |v| Message::TypedEdit(field, v))
                    .on_submit(Message::TypedSubmit)
                    .size(15)
                    .padding(8)
                    .style(move |_, s| theme::input(t, s)),
            ]
            .spacing(4)
        };
        let mut fields = column![input("Name".into(), 0, "What this note is called", &form.title)].spacing(12);
        for (i, field) in form.ty.fields.iter().enumerate() {
            let value = form.values.get(i).map_or("", String::as_str);
            let label = if field.required { format!("{} (required)", field.label()) } else { field.label() };
            let mut cell = column![input(label, i + 1, hint(field), value)].spacing(6);
            if field.kind == FieldKind::Select {
                let chips = field.options.iter().fold(row![].spacing(6), |chips, option| {
                    let current = value.eq_ignore_ascii_case(option);
                    // Choosing the chosen option again clears it.
                    let next = if current { String::new() } else { option.clone() };
                    chips.push(
                        button(text(option).size(13))
                            .padding([3, 10])
                            .style(move |_, status| theme::nav_button(t, current, status))
                            .on_press(Message::TypedEdit(i + 1, next)),
                    )
                });
                cell = cell.push(chips);
            }
            fields = fields.push(cell);
        }
        let mut body = column![
            text(format!("New {}", form.ty.name.to_lowercase())).size(20).font(theme::SERIF).color(t.text),
            text(format!("Created in {} and opened.", if form.ty.folder.is_empty() { "the vault root" } else { &form.ty.folder })).size(13).color(t.text_2),
            scrollable(container(fields).padding([0, 10])).height(iced::Length::Shrink),
        ]
        .spacing(12);
        if let Some(error) = &form.error {
            body = body.push(text(error).size(13).color(t.error));
        }
        let choice = |label: &'a str, current: bool, message: Message| {
            button(text(label).size(14)).padding([6, 14]).style(move |_, status| theme::nav_button(t, current, status)).on_press(message)
        };
        body = body.push(
            row![
                text("Enter creates · Tab moves · Esc cancels").size(12).color(t.text_2),
                space().width(Fill),
                choice("Cancel", false, Message::Key(crate::Shortcut::Escape)),
                choice("Create", true, Message::TypedSubmit),
            ]
            .spacing(8)
            .align_y(iced::Center),
        );
        let panel = container(body).padding(18).width(520).max_height(640).style(move |_| theme::panel(t));
        iced::widget::opaque(
            container(panel)
                .width(Fill)
                .height(Fill)
                .align_x(iced::Center)
                .padding(iced::Padding { top: 80.0, ..iced::Padding::ZERO })
                .style(move |_| theme::scrim(t)),
        )
    }
}

/// What a field takes, as a placeholder.
fn hint(field: &Field) -> &'static str {
    match field.kind {
        FieldKind::Text => "",
        FieldKind::Number => "a number",
        FieldKind::Date => "YYYY-MM-DD, today or tomorrow",
        FieldKind::Checkbox => "yes or no",
        FieldKind::List => "separate with commas",
        FieldKind::Select => "or pick below",
        FieldKind::Link if field.many => "names, separated by commas",
        FieldKind::Link => "the name of a note",
    }
}

/// The type's index note: a `view` table of every note of the type. An
/// existing note is opened as it is, never rewritten.
fn make_index(vault: &Path, ty: &NoteType) -> Result<String, String> {
    let rel = format!("{INDEXES}/{} index.md", types::file_name(&ty.name));
    let abs = vault.join(&rel);
    if abs.exists() {
        return Ok(rel);
    }
    std::fs::create_dir_all(abs.parent().unwrap_or(vault)).map_err(|e| format!("{rel}: {e}"))?;
    let text = format!("---\ntype: index\n---\n# {}\n\n{}", ty.name, types::index_block(ty));
    use std::io::Write;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&abs)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|e| format!("{rel}: {e}"))?;
    Ok(rel)
}

/// The vault check: the typed-note rules of `sage_editor::types`, plus links
/// that lead nowhere. Reads the index with a connection of its own.
fn run_check(db_path: &Path, note_types: &[NoteType]) -> Result<Vec<Problem>, String> {
    let db = sage_db::open_reader(db_path).map_err(|e| format!("{e:#}"))?;
    let err = |e: rusqlite::Error| e.to_string();
    let mut notes: std::collections::HashMap<i64, NoteInfo> = std::collections::HashMap::new();
    let mut stmt = db.prepare("SELECT id, path, name FROM v_notes").map_err(err)?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).map_err(err)? {
        let (id, path, name) = row.map_err(err)?;
        notes.insert(id, NoteInfo { path, name, ..NoteInfo::default() });
    }
    let mut stmt = db.prepare("SELECT file_id, key, value FROM frontmatter WHERE value IS NOT NULL AND trim(value) <> '' ORDER BY file_id, key, ord").map_err(err)?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).map_err(err)? {
        let (id, key, value) = row.map_err(err)?;
        if let Some(note) = notes.get_mut(&id) {
            note.props.entry(key).or_default().push(value.trim().to_owned());
        }
    }
    let mut stmt = db.prepare("SELECT file_id, alias FROM aliases").map_err(err)?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map_err(err)? {
        let (id, alias) = row.map_err(err)?;
        if let Some(note) = notes.get_mut(&id) {
            note.aliases.push(alias);
        }
    }
    let notes: Vec<NoteInfo> = notes.into_values().collect();
    let mut problems: Vec<Problem> =
        types::check_vault(note_types, &notes).into_iter().map(|f| Problem { path: f.path, line: None, message: f.message, create: f.create }).collect();
    // Links in the text that lead nowhere, which the index records with no destination.
    let mut stmt = db
        .prepare(
            "SELECT s.path, l.target, l.line FROM links l JOIN files s ON s.id = l.src_file_id
             WHERE l.dst_file_id IS NULL AND l.is_embed = 0 AND s.ext = 'md' ORDER BY s.path, l.line LIMIT 500",
        )
        .map_err(err)?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))).map_err(err)? {
        let (path, target, line) = row.map_err(err)?;
        // A link field is indexed as a link too; its own message says more.
        let said = format!("links to {target}, ");
        if problems.iter().any(|p| p.path == path && p.message.contains(&said)) {
            continue;
        }
        problems.push(Problem { path, line: Some(line.max(0) as usize), message: format!("broken link: {target}"), create: None });
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_note_is_made_once_and_its_view_parses() {
        let dir = tempfile::tempdir().unwrap();
        let person = types::find(&types::presets(), "person").unwrap().clone();
        assert_eq!(make_index(dir.path(), &person).unwrap(), "Types/Person index.md");
        let path = dir.path().join("Types/Person index.md");
        let text = std::fs::read_to_string(&path).unwrap();
        let block = text.split("```view\n").nth(1).unwrap().split("```").next().unwrap();
        assert!(sage_query::parse_spec(block).is_ok(), "{block}");
        std::fs::write(&path, "mine").unwrap();
        make_index(dir.path(), &person).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine", "an index the user edited is kept");
    }

    #[test]
    fn the_check_reads_typed_notes_and_broken_links_from_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        std::fs::create_dir_all(vault.join("People")).unwrap();
        std::fs::write(vault.join("People/Anna.md"), "---\ntype: person\ncompany: \"[[Nowhere]]\"\nkeep_in_touch: sometimes\n---\nSee [[Missing note]].\n").unwrap();
        let db_path = dir.path().join("index.db");
        let mut ix = sage_indexer::Indexer::open(vault.canonicalize().unwrap(), &db_path).unwrap();
        ix.reconcile(&mut |_| {}).unwrap();
        drop(ix);
        let problems = run_check(&db_path, &types::presets()).unwrap();
        let found: Vec<String> = problems.iter().map(|p| format!("{} {:?} {}", p.path, p.line, p.message)).collect();
        assert_eq!(
            found,
            [
                "People/Anna.md None `company` links to Nowhere, which does not exist",
                "People/Anna.md None `keep_in_touch` is `sometimes`, not one of weekly, monthly, quarterly, yearly",
                "People/Anna.md Some(5) broken link: Missing note",
            ]
        );
    }
}
