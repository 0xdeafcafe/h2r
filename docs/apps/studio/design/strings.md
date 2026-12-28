# Strings

Status: Built.
Code: `crates/apps/studio/src/ui/screens/strings/`, `ui/screens/menus/words.rs`, `ui/screens/glyphs.rs`, `app/menus/texts.rs`, `app/string_drafts.rs`, `app/map_text.rs`, `app/glyph_set.rs` and `api/strings.rs`.
Switch: none.

[Back to Studio's screens](screens.md)

**Tag > Strings** opens the words of the level beneath the fitted preview in
[Menus and HUD](hud-ui.md). Choose a row and press Return or double-click it
to edit the words in **String**. The language and the search stay in the
table’s toolbar when the preview changes. The drawer starts at 408 points
with a 116-point language picker and 20-point rows. The Words field is 54
points high.

| Table | Contents |
|---|---|
| **This screen** | The selected screen or HUD's string IDs, words and pieces. Select a row to pick the piece |
| **Every string** | The level's menu text, messages and names, with **String** and **Not saved** on the right |

A string table (`unic`) opens on its own page. **Form** shows the tag's fields.
**Map labels** opens your notes on the level.

## Find and edit a string

| Control | What it does |
|---|---|
| Search | Matches a name, key or the words on screen, including drafts. The match count appears beside the query |
| Column heading | Sorts up, down, then returns to the game's order. Only visible rows are drawn |
| State | **Changed** means the package supplies the words. **Not saved** means there is a draft |
| Table | Shows the string table’s full tag path |
| Words | Counts UTF-16 units out of 255. Drag to select. The preview below the field uses the game's button pictures when available |
| Icons | Inserts a glyph at the cursor. A, B, X and Y are also beside the picker. X appears as `‹E102›` in the field and counts as one unit |
| Put back | Drops the draft and shows the saved words |
| The game's words | Compares the original with the draft or saved replacement. **Use them** restores the original. Undo brings the edited text back as a draft |
| Languages | Lists the translations this table holds and marks drafts. One in letters ick's font does not have (Japanese, Korean, Chinese) says **On disc**. Choose a language to edit that translation without losing the others |
| Used by | Opens a listed screen or HUD with the same search and draft. A direct reference selects its piece. An item prompt appears as a sample over the receiving HUD |
| Not saved | Groups drafts by level, language and package. Each group has **Save** and **Drop**. Choose a draft from this level and package to go to it |

Right-click a row to edit, copy its name or words, put back the draft or
restore the original. Tab and Return operate the buttons, languages and uses.

**Used by** combines menu headings, buttons and text blocks with HUD text
widgets by level and string ID. For weapon and equipment prompts, the editor
follows the level's biped HUD interfaces. These prompts are drawn separately
from the widgets. The sample illustrates the words on a single HUD. The
running game reads saved changes when the level reloads.

Use `menus.set` with `string` (name or ID) and `query` to reveal a string.
The dock state returned by `menus.read` lists the available `uses`. Set
`use` to the zero-based index of one of them to preview it.

## What is typed

Words are kept as they are typed, by level, language, string and package
(`StringDrafts`), so nothing asks before the language, the level or the
package changes. `strings.set {stage: true}` and `strings.draft.*` read and
change the same ones, and what they change shows at once.

| Key or command | What it does |
|---|---|
| Save (Command-S with the Strings dock focused) | Writes the strings of the level, language and package that are listed (`App::save_shown_strings`), as lines of the package's `strings/<map>.yaml`. One over 255 stays, and the pane says so |
| **Save all** | Writes every one |
| Undo, Redo | Steps through what was typed, put back and dropped (`EditOwner::Strings`). All that is typed in one go is a step, and so is **Drop all**. After a save, Undo brings back the words from before it, not saved |

A change shows in the game once its level is loaded again. Quitting and
opening another level ask about what is not saved
([studio-flow.md](../studio-flow.md), "Unsaved edits at every exit").

## Map labels

Notes of your own, each at a place in the level. The World shows the first
line of each. **Place a label** goes to the World, where a press on a surface
puts one and comes back here for its words; **More > Add map text...** in the
World does the same. The table lists them with where they are, and the pane
beside it changes what one says when the box is left. **Delete** takes one
off the map. Undo steps through all of it.

They are kept on this machine for each level and package, under
`studio/map-text` of the data folder (`app/map_text.rs`), and are not part of
the level a player gets.
