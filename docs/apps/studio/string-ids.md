# String IDs

Status: Built. A map saved with new strings has not been loaded by the game yet.
Code: `crates/apps/studio/src/ui/kit/string_id.rs` (the field), `crates/apps/studio/src/fields/string_id.rs` (what it finds and writes), `crates/apps/studio/src/ui/string_ids.rs` (the **String IDs** window, rename and merge), `crates/apps/studio/src/app/string_ids.rs` (every name and its uses, rename and merge), `crates/apps/studio/src/api/string_ids.rs`, `crates/tools/tag-document/src/tag_doc/strings.rs` (search and check), `TagDoc::{string_matches, check_new_string, set_string}`, `tag_api::string_choices`. Tests: those files, `a_string_the_map_lacks_is_added_and_saved` and `string_ids_are_suggested_and_new_ones_checked` in `crates/apps/studio/src/app/tag_tests.rs`, `a_string_opens_what_uses_it` in `crates/apps/studio/src/headless/tag_page.rs`.
Switch: none.

A string ID field picks from the open map's string table and the strings
added this session, and says how many fields use the one it has. Text the map
lacks is added only on an explicit **New string**, never by Enter or leaving
the box, so a typo does not become a new string. Part of the Tags tool's
field panel
([editor-tags.md](editor-tags.md)).

## How it works

A string ID field is a text box over the map's string table and the
strings added this session. At its right stand how many fields use the
name, an icon that opens [every name](#every-name-and-what-uses-it) and one
that lists the names without typing:

```
 warthog_d                 used by 9 [open] [v]
```

Typing opens a list under the box, searched by `TagDoc::string_matches`
(`crates/tools/tag-document/src/tag_doc/strings.rs`):

```
 my_markr                New string [open] [v]
 Did you mean
   my_marker               close, used by 4
 ------------------------------------------
 The level has no my_markr
 [+ New string]
 Up and Down choose, Return uses it, Esc leaves it
```

| Order | Match |
|---|---|
| 1 | close names: the same letters in another case or with other separators (`_`, space, `-`, `.`, `/`), or from four letters one letter added, dropped or changed; at most 3, only when no string is the text exactly |
| 2 | exact, then the same letters in another case |
| 3 | a prefix, then a prefix of a word, then inside |
| 4 | every word of the text inside |

Shorter strings come first within a rank, then by text; the list shows 8
and says how many matched. An empty box lists every string. Each says how
many fields use it, and a string added this session says **yours**.

| Key or gesture | Does |
|---|---|
| Up/Down | moves the highlight through the list |
| Enter | sets the highlighted string, else the text if the map has it; text the map lacks keeps the list open on **New string** |
| A click on a suggestion | sets that row on release. Pressing inside the list keeps the field open even if the typed text already matches another string |
| Leaving the box | sets text the map has; an empty box sets no string; text the map lacks stays in the list until a click elsewhere, which reverts it |
| Esc | reverts |
| **New string** | adds the text and sets the field (below). Off, with why on hover, when `TagDoc::check_new_string` refuses it: empty, a control character, a space at either end, 128 bytes or more, or already in the map |
| **Open** | opens **String IDs** on the field's name, on a field that cannot be changed too |

Each set is its own undo step. `tag.choices` on a string ID field returns
the same list and check (`tag_api::string_choices`); `tag.set` with text
the map lacks adds it after the same check.

## Every name, and what uses it

`app/string_ids.rs` lists the map's names and follows each to its uses. A
name joins things: a seat finds the animations and markers called the
same, so a name is changed everywhere or the match breaks.

| Call | Does |
|---|---|
| `string_id.list` | every name, whether it is the game's or yours (added since the map was opened), and how many fields hold it; searched, paged, by name or most used first |
| `string_id.uses` | a name's fields by tag and path, and the kinds of field it joins |
| `string_id.new` | adds a name with nothing using it |
| `string_id.rename` | gives every field that holds a name a new one; `tag` and `path` limit it to one tag's or one field's |
| `string_id.merge` | gives every field that holds one of several names one the map has |

In Studio, a field's open icon opens **String IDs** (`ui/string_ids.rs`):

| Part | Does |
|---|---|
| Search, and the list beside it | All names, the game's, yours, or those nothing uses. Typing picks the best match |
| The list | Each name, where it is from and how many fields use it. A column's head sorts by it. Up and Down walk it, ⌘ and ⇧ click pick several |
| Beside the list | What the name joins, and every field that uses it. Both lists scroll and keep their height as the search narrows. A click opens the tag at the field |
| **New…** | `string_id.new` |
| **Rename…** | The rename below, for the name picked |
| **Merge…** | The same for two names or more. It starts on the most used one |
| **Use** *name*, Return, a double click | Sets the field the window was opened from |

**Rename it everywhere** on a name's right click in a tag's form opens the
rename alone. It lists the fields that change and what would break. A blank
name or one the map already has leaves the typed words beside the reason.
**Merge…** in the list joins several names.

The index of uses (`TagDoc::string_uses`) reads every string ID field of
every tag with data in the map, nested lists included. It is kept until a
write lands on one of the fields or list counts it read, or the shape of the
document changes. The window never reads the level: a thread counts over a
copy of the document (`TagDoc::string_uses_kept`). So the list under a field
and **String IDs** open in the frame that asks for them, draw only the rows
in view, and fill in the uses once they are counted; the last ones stand
while they are counted again. A rename waits for the count, since it changes
what the count lists. Tags whose data is in a shared map are not read;
`unread` counts them.

A rename and a merge are one undo step each, all of it or none, with the
name added in the same step. The step belongs to no single tag when it
changes several, so it is undone from the map's own undo, not a tag tab's. On the
Strings page, which opens **String IDs**, Undo takes it in its place among the
words typed there, while it is the map's next step too (`App::names_next`).
A rename to a name the map has is refused: that is a merge, and it cannot
be told apart again except by undo. `preview` answers with the same counts
and warnings and changes nothing.

| Warning | Means |
|---|---|
| `kept` | fields that keep the old name, because the rename was limited or their tag cannot be written here: they no longer match the ones renamed |
| `clash` | two entries of one list end with the same name; the game takes the first |
| `built` | longer names with this one as a word in them (`warthog_d_enter`), which stay as they are |
| `code` | a marker the game's own code looks for by name (`tags::engine_markers::ENGINE_MARKERS`) |

The game finds an animation graph's modes, weapon classes, types, actions,
overlays and damage entries, and the damage groups and armour modifiers of
the globals, by binary search over the string ID. So every edit of one of
those names, a rename here or a field set, pasted or reset in the tag, puts its list (`string_ids::SORTED`) back in ascending order in
the same step, and the numbers that point at its entries follow
([tag-form-actions.md](tag-form-actions.md)). `tag.set` and `tag.reset`
answer the entry's new `path` when it moved, and an entry added, copied or
pasted goes in where its name does (`sorted`, with its `index`). Such a
list's entries are not moved by hand: the reason says so. The form keeps
showing the entry it showed, with what was open in it
(`form::Shown::reordered`), and the selected row goes with its entry
(`fields::PanelState::keep_selection`).

Tests: `api/tests/string_id_tests.rs` and `app/string_ids.rs`.

## Saving new strings

New strings are added after the map's own, with the value their
index and length encode (index in the low 24 bits, byte length in the top
8), as one undo step with the write (`TagAction::SetString`,
`TagDoc::set_string`); undo takes the string back. On save
`MapEditor::add_string` rewrites the three string tables (the 0x80-byte
fixed slots, the offset index, the blob) whole, the source's entries first
and unchanged, and points the header's `+0x160..+0x174` at them; the old
tables stay as dead bytes. The new ones go before the tag index, so the map
can still grow blocks and a package can be built over it. On a map that
takes no raw data there (`Map::raw_append_refusal`) they go at the end of
the file, and that map cannot grow until it is rebuilt. Maps written so have
not been loaded by the game yet.

A name no field uses is kept in a saved map. A package keeps the names its
field lines write, so an unused one is not in it.
