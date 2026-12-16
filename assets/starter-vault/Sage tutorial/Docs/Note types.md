---
title: Note types
type: doc
status: stable
area: organising
aliases: [Types, Person notes, Personal CRM]
tags: [docs, docs/organising]
---
# Note types

A **note type** is a kind of note your vault knows about: a Person, a Company, a Meeting, a Project. Each type has a folder, a list of fields and a starting body. A note of a type is still a plain Markdown note: its frontmatter says `type: person` and holds the fields as properties, so Obsidian and every [[View blocks|view]] read it as they read any note.

Back to the [[Sage guide]]. See also [[Properties]] and [[Typed documents]].

## Make a note of a type

1. Press `Ctrl+P` and run **New note from a type** (or type `new type` in the palette).
2. Choose the type, say *Person*.
3. Fill in the form. Required fields are marked, dates take `today` and `tomorrow`, choices are buttons, and links take a plain name: `Acme` is written as `[[Acme]]`. `Tab` moves between fields, `Enter` creates the note.

The form refuses a value the field cannot hold, so a note starts out valid. It never overwrites a note that exists.

## The starter types

**Add starter note types** adds these (a starter vault has them already), leaving any type of yours with the same name alone:

| Type | Folder | Fields |
|---|---|---|
| Person | `People` | company, role, email, phone, birthday, met, keep_in_touch, last_contacted |
| Company | `Companies` | website, industry, location |
| Meeting | `MeetingNotes` | date (required), attendees, project |
| Project | `Projects` | status (required), area, due |

## See every note of a type

**Open a type's index** makes `Types/<Type> index.md`, a `view` table of the notes of that type, and opens it. Edit it as you like; Sage never rewrites it. For your own lists, use a `view` block with `source: "[type:person]"`; see [[View blocks]].

## Check the vault

**Check vault for problems** lists, with the note to open for each:

- fields that are required but empty, or hold something other than a number, a date, a yes or no, one of the choices, or a link;
- a `type` that is almost, but not quite, one of yours (`persn`);
- link fields that point to a note that does not exist, or to a note of another type;
- notes of one type with the same name or the same email, which are probably the same person;
- links in the text that lead nowhere.

Nothing is changed by the check. Choose a problem to open its note and fix it there.

## Your own types

Types live in `.sage/settings.json` under `types`, so they travel with the vault. Fields have a `type` of `text`, `number`, `date`, `checkbox`, `list`, `select` (with `options`) or `link` (with `link_to`, and `many` for several links):

```json
{
  "types": [
    {
      "name": "Book",
      "folder": "Books",
      "fields": [
        { "key": "author", "type": "link" },
        { "key": "rating", "type": "number" },
        { "key": "shelf", "type": "select", "options": ["want", "reading", "read"], "default": "want", "required": true }
      ],
      "body": "## Notes\n"
    }
  ]
}
```

A type can start from a template note instead of a `body`: set `"template": "Templates/Template, book.md"`. The form's values win over the template's properties, and its other properties are kept.
