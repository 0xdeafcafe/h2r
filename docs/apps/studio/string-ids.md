# String IDs in the field panel

Status: Built. A map saved with new strings has not been loaded by the game yet.
Code: `crates/apps/studio/src/fields/string_id.rs` (the box), `crates/apps/studio/src/app/tag_doc/strings.rs` (search and check), `TagDoc::{string_matches, check_new_string, set_string}`, `tag_api::string_choices`. Tests: those files, and `a_string_the_map_lacks_is_added_and_saved`, `string_ids_are_suggested_and_new_ones_checked` in `crates/apps/studio/src/app/tag_tests.rs`.
Switch: none.

A string ID field picks from the open map's string table and the strings
added this session. Text the map lacks is added only on an explicit
**Add as new string ID**, never by Enter or leaving the box, so a typo does
not become a new string. Part of the Tags tool's field panel
([editor-tags.md](editor-tags.md)).

## How it works

A string ID field is a text box over the map's string table and the
strings added this session (`fields/string_id.rs`). Typing opens a list
under the box, searched by `TagDoc::string_matches`
(`app/tag_doc/strings.rs`):

```
 my_markr                           <- the box
 Did you mean
   my_marker                 close
 ---------------------------------
 ! "my_markr" is not in this map
 [+ Add as new string ID]
 Up/Down choose · Enter set · Esc cancel
```

| Order | Match |
|---|---|
| 1 | close names: the same letters in another case or with other separators (`_`, space, `-`, `.`, `/`), or from four letters one letter added, dropped or changed; at most 3, only when no string is the text exactly |
| 2 | exact, then the same letters in another case |
| 3 | a prefix, then a prefix of a word, then inside |
| 4 | every word of the text inside |

Shorter strings come first within a rank, then by text; the list shows 8
and says how many matched. An empty box lists every string. A string added
this session says **added, unsaved**.

| Key or gesture | Does |
|---|---|
| Up/Down | moves the highlight through the list |
| Enter | sets the highlighted string, else the text if the map has it; text the map lacks keeps the list open on its Add row |
| A click on a suggestion | sets that row on release. Pressing inside the list keeps the field open even if the typed text already matches another string |
| Leaving the box | sets text the map has; an empty box sets no string; text the map lacks stays in the list until a click elsewhere, which reverts it |
| Esc | reverts |
| **Add as new string ID** | adds the text and sets the field (below). Off, with why on hover, when `TagDoc::check_new_string` refuses it: empty, a control character, a space at either end, 128 bytes or more, or already in the map |

Each set is its own undo step. `tag.choices` on a string ID field returns
the same list and check (`tag_api::string_choices`); `tag.set` with text
the map lacks adds it after the same check.

## Saving new strings

New strings are added after the map's own, with the value their
index and length encode (index in the low 24 bits, byte length in the top
8), as one undo step with the write (`TagAction::SetString`,
`TagDoc::set_string`); undo takes the string back. On save
`MapEditor::add_string` rewrites the three string tables (the 0x80-byte
fixed slots, the offset index, the blob) whole at the end of the file,
the source's entries first and unchanged, and points the header's
`+0x160..+0x174` at them; the old tables stay as dead bytes. Maps written
so have not been loaded by the game yet. The string tables then follow
the metadata, so a map saved with new strings cannot grow blocks until it
is rebuilt.
