//! Note types: a vault's own kinds of note (Person, Company, Meeting, …),
//! each with a folder, typed fields and a starting body, kept in
//! `.sage/settings.json`. A note of a type is a plain Markdown note whose
//! frontmatter has `type: <name>` and the fields as properties, so Obsidian
//! reads it unchanged.
//!
//! This module is the rails around them: it builds the new note a form asks
//! for ([`build`], [`create`]), says what is wrong with a note's properties
//! ([`validate`]) and checks a whole vault ([`check_vault`]) for fields that
//! are missing or malformed, links that go nowhere, misspelt types and
//! duplicates. All of it works on plain strings and maps, so the index, the
//! editor and the tests feed it the same way.

use crate::properties::{self, Value};
use crate::template::{self, Config};
use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    #[default]
    Text,
    Number,
    Date,
    Checkbox,
    /// Several values, written as a YAML list; typed comma-separated.
    List,
    /// One of the field's `options`.
    Select,
    /// A link to another note, written `"[[Name]]"`; with `link_to`, to a
    /// note of that type. Several, if the field is a list: see [`Field::many`].
    Link,
}

impl FieldKind {
    pub const ALL: [FieldKind; 7] =
        [FieldKind::Text, FieldKind::Number, FieldKind::Date, FieldKind::Checkbox, FieldKind::List, FieldKind::Select, FieldKind::Link];

    pub fn label(self) -> &'static str {
        match self {
            FieldKind::Text => "text",
            FieldKind::Number => "number",
            FieldKind::Date => "date",
            FieldKind::Checkbox => "checkbox",
            FieldKind::List => "list",
            FieldKind::Select => "choice",
            FieldKind::Link => "link",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Field {
    /// The property name, as written in the frontmatter.
    pub key: String,
    #[serde(rename = "type")]
    pub kind: FieldKind,
    /// The note is not complete without it: the form insists, and the vault
    /// check reports notes that lack it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// The values a `Select` field takes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// For a `Link` field, the type of note it points to; empty for any.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub link_to: String,
    /// For a `Link` field, whether it holds several links.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub many: bool,
    /// What a new note starts with; template variables such as
    /// `{{date:YYYY-MM-DD}}` are filled in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub default: String,
}

impl Field {
    fn new(key: &str, kind: FieldKind) -> Self {
        Field { key: key.into(), kind, ..Field::default() }
    }

    fn required(mut self) -> Self {
        self.required = true;
        self
    }

    fn options(mut self, options: &[&str]) -> Self {
        self.options = options.iter().map(|o| (*o).to_owned()).collect();
        self
    }

    fn link(mut self, to: &str, many: bool) -> Self {
        self.link_to = to.into();
        self.many = many;
        self
    }

    fn starting(mut self, default: &str) -> Self {
        self.default = default.into();
        self
    }

    /// The name shown in forms: `keep_in_touch` as `Keep in touch`.
    pub fn label(&self) -> String {
        let spaced = self.key.replace(['_', '-'], " ");
        let mut chars = spaced.chars();
        chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
    }

    /// Whether the field takes several values.
    pub fn is_list(&self) -> bool {
        self.kind == FieldKind::List || (self.kind == FieldKind::Link && self.many)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoteType {
    /// The name, which is what `type:` holds, compared ignoring case.
    pub name: String,
    /// Vault-relative folder new notes go in; empty for the vault root.
    pub folder: String,
    pub fields: Vec<Field>,
    /// Vault path of a template to start the body from; it wins over `body`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub template: String,
    /// The text below the frontmatter of a new note.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
}

impl NoteType {
    pub fn named(&self, name: &str) -> bool {
        self.name.trim().eq_ignore_ascii_case(name.trim())
    }
}

pub fn find<'a>(types: &'a [NoteType], name: &str) -> Option<&'a NoteType> {
    types.iter().find(|t| t.named(name))
}

/// The types a vault can start from, for a personal CRM and second brain.
pub fn presets() -> Vec<NoteType> {
    use FieldKind::*;
    vec![
        NoteType {
            name: "Person".into(),
            folder: "People".into(),
            fields: vec![
                Field::new("company", Link).link("Company", false),
                Field::new("role", Text),
                Field::new("email", Text),
                Field::new("phone", Text),
                Field::new("birthday", Date),
                Field::new("met", Text),
                Field::new("keep_in_touch", Select).options(&["weekly", "monthly", "quarterly", "yearly"]),
                Field::new("last_contacted", Date),
            ],
            template: String::new(),
            body: "## Notes\n\n## Log\n".into(),
        },
        NoteType {
            name: "Company".into(),
            folder: "Companies".into(),
            fields: vec![Field::new("website", Text), Field::new("industry", Text), Field::new("location", Text)],
            template: String::new(),
            body: "## Notes\n".into(),
        },
        NoteType {
            name: "Meeting".into(),
            folder: "MeetingNotes".into(),
            fields: vec![
                Field::new("date", Date).required().starting("{{date:YYYY-MM-DD}}"),
                Field::new("attendees", Link).link("Person", true),
                Field::new("project", Link).link("Project", false),
            ],
            template: String::new(),
            body: "## Notes\n\n## Decisions\n\n## Actions\n".into(),
        },
        NoteType {
            name: "Project".into(),
            folder: "Projects".into(),
            fields: vec![
                Field::new("status", Select).required().options(&["active", "on-hold", "done"]).starting("active"),
                Field::new("area", Text),
                Field::new("due", Date),
            ],
            template: String::new(),
            body: "## Notes\n\n## Log\n".into(),
        },
    ]
}

/// Adds the preset types the list does not have yet, by name; returns how
/// many were added.
pub fn add_presets(types: &mut Vec<NoteType>) -> usize {
    let before = types.len();
    for preset in presets() {
        if find(types, &preset.name).is_none() {
            types.push(preset);
        }
    }
    types.len() - before
}

/// A title as a file name: one line, without the characters Obsidian and the
/// file systems refuse in names or links.
pub fn file_name(title: &str) -> String {
    let clean: String = title.chars().filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']')).collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches('.').to_owned()
}

/// The vault path of the note called `title` of this type.
pub fn note_path(ty: &NoteType, title: &str) -> Option<String> {
    let name = file_name(title);
    if name.is_empty() {
        return None;
    }
    let folder = ty.folder.trim().trim_matches('/');
    Some(if folder.is_empty() { format!("{name}.md") } else { format!("{folder}/{name}.md") })
}

/// What a new note's form starts with: each field's default with variables
/// filled in, in field order.
pub fn initial_values(ty: &NoteType, title: &str, now: NaiveDateTime, config: &Config) -> Vec<String> {
    ty.fields.iter().map(|f| template::expand(&f.default, title, now, config)).collect()
}

/// A date as typed: `YYYY-MM-DD`, `today` or `tomorrow`.
fn parse_date(text: &str, today: NaiveDate) -> Option<String> {
    crate::new_task::parse_due(text, today).ok().flatten()
}

/// `value` as the field's frontmatter value, or an error for the form.
/// An empty value is `Ok(None)`. Links and dates are put in their usual
/// form, so people can type `Alice`, `[[Alice]]` or `tomorrow`.
fn typed_value(field: &Field, value: &str, today: NaiveDate) -> Result<Option<Value>, String> {
    let value = value.trim();
    let name = field.label();
    if value.is_empty() {
        return if field.required { Err(format!("{name} is required")) } else { Ok(None) };
    }
    let text = |text: String, quote| Ok(Some(Value::Text { text, quote }));
    match field.kind {
        FieldKind::Text => text(value.to_owned(), None),
        FieldKind::Number => value.parse::<f64>().map(|_| ()).map_err(|_| format!("{name} must be a number")).and_then(|()| text(value.to_owned(), None)),
        FieldKind::Date => match parse_date(value, today) {
            Some(day) => text(day, None),
            None => Err(format!("{name} must be a date: YYYY-MM-DD, today or tomorrow")),
        },
        FieldKind::Checkbox => match value.to_lowercase().as_str() {
            "true" | "yes" | "y" | "x" => Ok(Some(Value::Bool(true))),
            "false" | "no" | "n" => Ok(Some(Value::Bool(false))),
            _ => Err(format!("{name} must be yes or no")),
        },
        FieldKind::Select => match field.options.iter().find(|o| o.eq_ignore_ascii_case(value)) {
            Some(option) => text(option.clone(), None),
            None if field.options.is_empty() => text(value.to_owned(), None),
            None => Err(format!("{name} must be one of {}", field.options.join(", "))),
        },
        FieldKind::List => Ok(Some(Value::List { items: split_items(value), block: false })),
        FieldKind::Link if field.many => {
            Ok(Some(Value::List { items: split_items(value).into_iter().map(|i| as_link(&i)).collect(), block: true }))
        }
        FieldKind::Link => text(as_link(value), Some('"')),
    }
}

fn split_items(value: &str) -> Vec<String> {
    value.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// `Alice` as `[[Alice]]`; a link stays as it is.
fn as_link(text: &str) -> String {
    let text = text.trim();
    if text.starts_with("[[") && text.ends_with("]]") { text.to_owned() } else { format!("[[{text}]]") }
}

/// The text of a new note of type `ty`: frontmatter with `type` and the
/// fields, in field order (empty optional ones are kept, so they can be
/// filled in later), then the body. `values` is one entry per field. Errors
/// are sentences for the form.
pub fn build(
    ty: &NoteType,
    title: &str,
    values: &[String],
    vault: &Path,
    now: NaiveDateTime,
    config: &Config,
) -> Result<String, String> {
    let today = now.date();
    let mut lines = vec![format!("type: {}", ty.name.trim().to_lowercase())];
    for (field, value) in ty.fields.iter().zip(values.iter().map(String::as_str).chain(std::iter::repeat(""))) {
        let value = typed_value(field, value, today)?.unwrap_or_else(|| {
            if field.is_list() { Value::List { items: Vec::new(), block: false } } else { Value::Text { text: String::new(), quote: None } }
        });
        lines.extend(properties::write(&field.key, &value));
    }
    let yaml = lines.join("\n") + "\n";
    let template = (!ty.template.trim().is_empty()).then(|| std::fs::read_to_string(vault.join(ty.template.trim())));
    let (yaml, body) = match template {
        Some(Ok(text)) => {
            let text = template::expand(&text, title, now, config);
            let (fm, body, _) = sage_core::split_frontmatter(&text);
            (template::merge_properties(Some(&yaml), fm.unwrap_or("")), body.to_owned())
        }
        Some(Err(e)) => return Err(format!("{}: {e}", ty.template)),
        None => (yaml, template::expand(&ty.body, title, now, config)),
    };
    let body = body.trim_start_matches(['\r', '\n']);
    Ok(format!("---\n{yaml}---\n{}{}", if body.is_empty() { String::new() } else { format!("\n{}", body.trim_end()) }, "\n"))
}

/// Creates the note, never over an existing one: returns its vault path, or
/// an error when the title is empty or a note of that name exists.
pub fn create(
    vault: &Path,
    ty: &NoteType,
    title: &str,
    values: &[String],
    now: NaiveDateTime,
    config: &Config,
) -> Result<String, String> {
    let rel = note_path(ty, title).ok_or("the note needs a name")?;
    let abs = vault.join(&rel);
    if abs.exists() {
        return Err(format!("{rel} exists already"));
    }
    let text = build(ty, &file_name(title), values, vault, now, config)?;
    if let Some(parent) = abs.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{rel}: {e}"))?;
    }
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&abs).map_err(|e| format!("{rel}: {e}"))?;
    file.write_all(text.as_bytes()).map_err(|e| format!("{rel}: {e}"))?;
    Ok(rel)
}

/// A note's properties as the index holds them: lowercase key to its values,
/// empty ones left out.
pub type Props = BTreeMap<String, Vec<String>>;

/// The properties of a note's frontmatter lines, in the shape of [`Props`].
pub fn props_of(lines: &[String]) -> Props {
    let mut props = Props::new();
    for entry in properties::parse(lines) {
        let values: Vec<String> = match entry.value {
            Value::Text { text, .. } => vec![text],
            Value::Bool(b) => vec![b.to_string()],
            Value::List { items, .. } => items,
            Value::Raw(_) => continue,
        };
        let values: Vec<String> = values.into_iter().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()).collect();
        if !values.is_empty() {
            props.insert(entry.key.to_lowercase(), values);
        }
    }
    props
}

/// The name a link value points at: `[[Alice|Al]]` and `[[Alice#Notes]]`
/// both point at `Alice`.
pub fn link_target(value: &str) -> Option<&str> {
    let inner = value.trim().strip_prefix("[[")?.strip_suffix("]]")?;
    let target = inner.split(['|', '#']).next()?.trim();
    (!target.is_empty()).then_some(target)
}

/// What is wrong with one field's `values`, as sentences; `None` for no
/// values. Links are not looked up here: see [`check_vault`].
fn field_problem(field: &Field, values: Option<&Vec<String>>) -> Option<String> {
    let name = field.key.as_str();
    let Some(values) = values else {
        return field.required.then(|| format!("`{name}` is empty"));
    };
    let first = values.first()?;
    match field.kind {
        FieldKind::Number if values.iter().any(|v| v.parse::<f64>().is_err()) => Some(format!("`{name}` is not a number: {first}")),
        FieldKind::Date if values.iter().any(|v| v.get(..10).and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).is_none()) => {
            Some(format!("`{name}` is not a date (YYYY-MM-DD): {first}"))
        }
        FieldKind::Checkbox if values.iter().any(|v| v != "true" && v != "false") => Some(format!("`{name}` is not yes or no: {first}")),
        FieldKind::Select if !field.options.is_empty() => {
            let bad = values.iter().find(|v| !field.options.iter().any(|o| o.eq_ignore_ascii_case(v)))?;
            Some(format!("`{name}` is `{bad}`, not one of {}", field.options.join(", ")))
        }
        FieldKind::Link => {
            let bad = values.iter().find(|v| link_target(v).is_none())?;
            Some(format!("`{name}` is not a link: {bad}; write [[Name]]"))
        }
        _ => None,
    }
}

/// The problems with a note's properties for its type, as sentences.
pub fn validate(ty: &NoteType, props: &Props) -> Vec<String> {
    ty.fields.iter().filter_map(|f| field_problem(f, props.get(&f.key.to_lowercase()))).collect()
}

/// A note as the vault check sees it.
#[derive(Debug, Clone, Default)]
pub struct NoteInfo {
    pub path: String,
    /// The file name without `.md`.
    pub name: String,
    pub aliases: Vec<String>,
    pub props: Props,
}

/// One thing the vault check found, in the note at `path`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub path: String,
    pub message: String,
    /// A fix that makes a note: the type to make and the name it would have.
    pub create: Option<(String, String)>,
}

/// Edit distance between two short names, for guessing a misspelt type.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + usize::from(ca != *cb)).min(above + 1).min(row[j] + 1);
            diagonal = above;
        }
    }
    row[b.len()]
}

/// Checks notes against the vault's types: field problems, misspelt types,
/// links in link fields to notes that do not exist (or are of another type
/// than `link_to`), and notes of one type that look like the same thing
/// (the same name, or the same email). `known` are the lowercase names,
/// aliases and ids a link can resolve to.
pub fn check_vault(types: &[NoteType], notes: &[NoteInfo]) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut known: HashSet<String> = HashSet::new();
    let mut type_of: HashMap<String, Option<String>> = HashMap::new();
    for n in notes {
        let ty = n.props.get("type").and_then(|v| v.first()).map(|t| t.to_lowercase());
        for name in std::iter::once(&n.name).chain(&n.aliases).chain(n.props.get("id").into_iter().flatten()) {
            known.insert(name.to_lowercase());
            type_of.entry(name.to_lowercase()).or_insert_with(|| ty.clone());
        }
    }
    let mut same: HashMap<(String, String), Vec<&str>> = HashMap::new();
    for n in notes {
        let mut add = |message: String, create: Option<(String, String)>| found.push(Finding { path: n.path.clone(), message, create });
        let Some(declared) = n.props.get("type").and_then(|v| v.first()) else { continue };
        let Some(ty) = find(types, declared) else {
            // Only a near miss is reported: `doc` or `task` may be meant.
            let lower = declared.to_lowercase();
            if let Some(near) = types.iter().find(|t| distance(&lower, &t.name.to_lowercase()) <= 2 && lower.len() > 2) {
                add(format!("type `{declared}`: did you mean `{}`?", near.name), None);
            }
            continue;
        };
        for message in validate(ty, &n.props) {
            add(message, None);
        }
        for field in ty.fields.iter().filter(|f| f.kind == FieldKind::Link) {
            for value in n.props.get(&field.key.to_lowercase()).into_iter().flatten() {
                let Some(target) = link_target(value) else { continue };
                let key = target.to_lowercase();
                // `[[folder/Note]]` is looked up by its last part.
                let key = key.rsplit('/').next().unwrap_or(&key).to_owned();
                if !known.contains(&key) {
                    let fix = (!field.link_to.is_empty() && find(types, &field.link_to).is_some()).then(|| (field.link_to.clone(), target.to_owned()));
                    add(format!("`{}` links to {target}, which does not exist", field.key), fix);
                } else if !field.link_to.is_empty() {
                    if let Some(Some(actual)) = type_of.get(&key) {
                        if !actual.eq_ignore_ascii_case(&field.link_to) {
                            add(format!("`{}` links to {target}, a {actual}, not a {}", field.key, field.link_to), None);
                        }
                    }
                }
            }
        }
        same.entry((ty.name.to_lowercase(), format!("name:{}", n.name.to_lowercase()))).or_default().push(&n.path);
        for email in n.props.get("email").into_iter().flatten() {
            same.entry((ty.name.to_lowercase(), format!("email:{}", email.to_lowercase()))).or_default().push(&n.path);
        }
    }
    for ((_, what), paths) in same {
        if paths.len() > 1 {
            let (kind, value) = what.split_once(':').unwrap_or(("", &what));
            for path in &paths {
                let others: Vec<&str> = paths.iter().copied().filter(|p| p != path).collect();
                found.push(Finding {
                    path: (*path).to_owned(),
                    message: format!("possible duplicate: same {kind} {value} as {}", others.join(", ")),
                    create: None,
                });
            }
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.message.cmp(&b.message)));
    found.dedup();
    found
}

/// A `view` block listing every note of the type, for a type's index note.
pub fn index_block(ty: &NoteType) -> String {
    let mut columns = vec!["file".to_owned()];
    columns.extend(ty.fields.iter().take(5).map(|f| f.key.clone()));
    format!("```view\ntype: table\nsource: \"[type:{}]\"\ncolumns: [{}]\nsort: file\n```\n", ty.name.trim().to_lowercase(), columns.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 16).unwrap().and_hms_opt(9, 0, 0).unwrap()
    }

    fn preset(name: &str) -> NoteType {
        find(&presets(), name).unwrap().clone()
    }

    fn lines(text: &str) -> Vec<String> {
        let (yaml, _, _) = sage_core::split_frontmatter(text);
        yaml.unwrap_or("").lines().map(str::to_owned).collect()
    }

    #[test]
    fn a_new_person_has_the_type_the_fields_and_the_body() {
        let person = preset("Person");
        let mut values = vec![String::new(); person.fields.len()];
        values[0] = "Acme".into();
        values[4] = "tomorrow".into();
        values[6] = "Monthly".into();
        let text = build(&person, "Anna Lee", &values, Path::new("."), now(), &Config::default()).unwrap();
        assert!(text.starts_with("---\ntype: person\ncompany: \"[[Acme]]\"\nrole:\nemail:\n"), "{text}");
        assert!(text.contains("birthday: 2026-12-17\n") && text.contains("keep_in_touch: monthly\n"), "{text}");
        assert!(text.ends_with("---\n\n## Notes\n\n## Log\n"), "{text:?}");
        // What was written reads back as valid.
        assert_eq!(validate(&person, &props_of(&lines(&text))), Vec::<String>::new());
    }

    #[test]
    fn the_form_refuses_what_the_check_would_flag() {
        let meeting = preset("Meeting");
        let build = |values: &[&str]| {
            let values: Vec<String> = values.iter().map(|s| (*s).to_owned()).collect();
            build(&meeting, "Sync", &values, Path::new("."), now(), &Config::default())
        };
        assert_eq!(build(&["", "", ""]).unwrap_err(), "Date is required");
        assert!(build(&["soon", "", ""]).unwrap_err().starts_with("Date must be a date"));
        let text = build(&["2026-12-16", "Anna, [[Bo]]", ""]).unwrap();
        assert!(text.contains("attendees:\n  - \"[[Anna]]\"\n  - \"[[Bo]]\"\n"), "{text}");
        let project = preset("Project");
        let err = super::build(&project, "P", &["paused".into(), String::new(), String::new()], Path::new("."), now(), &Config::default());
        assert_eq!(err.unwrap_err(), "Status must be one of active, on-hold, done");
    }

    #[test]
    fn defaults_fill_in_variables_and_a_template_wins_over_the_body() {
        let meeting = preset("Meeting");
        assert_eq!(initial_values(&meeting, "x", now(), &Config::default()), ["2026-12-16", "", ""]);

        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Templates")).unwrap();
        std::fs::write(dir.path().join("Templates/m.md"), "---\ntags: [meeting]\ndate: 1999-01-01\n---\n# {{title}}\n").unwrap();
        let mut ty = meeting;
        ty.template = "Templates/m.md".into();
        let text = build(&ty, "Sync", &["2026-12-16".into(), String::new(), String::new()], dir.path(), now(), &Config::default()).unwrap();
        assert!(text.contains("date: 2026-12-16\n") && !text.contains("1999"), "the form's values win: {text}");
        assert!(text.contains("tags: [meeting]\n") && text.ends_with("---\n\n# Sync\n"), "{text:?}");
        ty.template = "Templates/missing.md".into();
        assert!(build(&ty, "Sync", &["2026-12-16".into()], dir.path(), now(), &Config::default()).is_err());
    }

    #[test]
    fn creating_never_overwrites_and_makes_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let company = preset("Company");
        let rel = create(dir.path(), &company, "Acme: Inc.", &[], now(), &Config::default()).unwrap();
        assert_eq!(rel, "Companies/Acme Inc.md");
        assert!(std::fs::read_to_string(dir.path().join(&rel)).unwrap().starts_with("---\ntype: company\nwebsite:\n"));
        assert_eq!(create(dir.path(), &company, "Acme Inc", &[], now(), &Config::default()).unwrap_err(), "Companies/Acme Inc.md exists already");
        assert!(create(dir.path(), &company, " ?? ", &[], now(), &Config::default()).is_err());
    }

    #[test]
    fn presets_are_added_once_and_survive_the_settings_file() {
        let mut types = vec![NoteType { name: "person".into(), ..NoteType::default() }];
        assert_eq!(add_presets(&mut types), 3, "a Person of the vault's own is kept");
        assert_eq!(add_presets(&mut types), 0);
        assert!(types[0].fields.is_empty());
        let json = serde_json::to_string(&presets()).unwrap();
        assert_eq!(serde_json::from_str::<Vec<NoteType>>(&json).unwrap(), presets());
        let minimal: NoteType = serde_json::from_str(r#"{"name": "Book", "fields": [{"key": "author"}, {"key": "rating", "type": "number"}]}"#).unwrap();
        assert_eq!(minimal.fields[1].kind, FieldKind::Number);
        assert_eq!(minimal.fields[0].kind, FieldKind::Text);
    }

    #[test]
    fn validation_names_the_field_and_the_value() {
        let ty = NoteType {
            name: "Book".into(),
            fields: vec![
                Field::new("title", FieldKind::Text).required(),
                Field::new("rating", FieldKind::Number),
                Field::new("read", FieldKind::Date),
                Field::new("owned", FieldKind::Checkbox),
                Field::new("shelf", FieldKind::Select).options(&["Now", "Later"]),
                Field::new("author", FieldKind::Link),
            ],
            ..NoteType::default()
        };
        let props = props_of(&lines("---\ntype: book\nrating: great\nread: 2026-13-40\nowned: maybe\nshelf: later\nauthor: Tolkien\n---\n"));
        assert_eq!(
            validate(&ty, &props),
            [
                "`title` is empty",
                "`rating` is not a number: great",
                "`read` is not a date (YYYY-MM-DD): 2026-13-40",
                "`owned` is not yes or no: maybe",
                "`author` is not a link: Tolkien; write [[Name]]",
            ]
        );
        let good = props_of(&lines("---\ntitle: Dune\nrating: 4.5\nread: 2026-01-02 10:00\nowned: true\nshelf: Now\nauthor: \"[[Herbert|Frank]]\"\n---\n"));
        assert_eq!(validate(&ty, &good), Vec::<String>::new());
    }

    fn note(path: &str, yaml: &str) -> NoteInfo {
        let name = path.rsplit('/').next().unwrap().trim_end_matches(".md").to_owned();
        let props = props_of(&lines(&format!("---\n{yaml}\n---\n")));
        NoteInfo { path: path.into(), name, aliases: props.get("aliases").cloned().unwrap_or_default(), props }
    }

    #[test]
    fn the_vault_check_finds_typos_dead_links_and_duplicates() {
        let notes = [
            note("People/Anna.md", "type: person\ncompany: \"[[Acme]]\"\nemail: a@x.org"),
            note("People/Anna Lee.md", "type: Person\ncompany: \"[[Nowhere]]\"\nemail: A@x.org"),
            note("Companies/Acme.md", "type: company"),
            note("Notes/Bo.md", "type: persn"),
            note("Notes/Task.md", "type: task"),
            note("Meetings/Sync.md", "type: meeting\ndate: 2026-12-16\nproject: \"[[Acme]]\"\nattendees: [\"[[Anna]]\"]"),
            note("People/Bob.md", "type: person"),
            note("Other/Bob.md", "type: person"),
        ];
        let findings = check_vault(&presets(), &notes);
        let fixes: Vec<_> = findings.iter().filter_map(|f| f.create.clone()).collect();
        assert_eq!(fixes, [("Company".to_owned(), "Nowhere".to_owned())], "only a link to a missing note of a known type has a fix");
        let found: Vec<String> = findings.into_iter().map(|f| format!("{}: {}", f.path, f.message)).collect();
        assert_eq!(
            found,
            [
                "Meetings/Sync.md: `project` links to Acme, a company, not a Project",
                "Notes/Bo.md: type `persn`: did you mean `Person`?",
                "Other/Bob.md: possible duplicate: same name bob as People/Bob.md",
                "People/Anna Lee.md: `company` links to Nowhere, which does not exist",
                "People/Anna Lee.md: possible duplicate: same email a@x.org as People/Anna.md",
                "People/Anna.md: possible duplicate: same email a@x.org as People/Anna Lee.md",
                "People/Bob.md: possible duplicate: same name bob as Other/Bob.md",
            ]
        );
    }

    #[test]
    fn names_and_links_are_cleaned() {
        assert_eq!(file_name("  A/B: \"C\" #1 [x] "), "AB C 1 x");
        assert_eq!(link_target("[[Folder/Anna|Al]]"), Some("Folder/Anna"));
        assert_eq!(link_target("[[Anna#Log]]"), Some("Anna"));
        assert_eq!(link_target("Anna"), None);
        assert_eq!(Field::new("keep_in_touch", FieldKind::Text).label(), "Keep in touch");
        assert_eq!(distance("persn", "person"), 1);
        assert!(index_block(&preset("Person")).starts_with("```view\ntype: table\nsource: \"[type:person]\"\ncolumns: [file, company, role"));
    }
}
