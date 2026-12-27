# Strings

Status: Built.
Code: `crates/apps/studio/src/ui/screens/strings/`, `crates/apps/studio/src/ui/screens/menus/words.rs` (the table of one screen, and a text's Properties) and `crates/apps/studio/src/ui/screens/glyphs.rs` (words as the game draws them), over `app/string_drafts.rs` (what is typed), `app/map_text.rs` (the labels), `app/glyph_set.rs` (the game's icons) and `api/strings.rs`.
Switch: none.

[Back to Studio's screens](screens.md)

The words of the open level in one language: its menus, messages and the
names of things. **Tag > Strings** opens **Strings** at the foot of
[Menus and HUD](hud-ui.md), where a switch has two tables:

| Table | Has |
|---|---|
| **This screen** | The texts of the screen or the HUD picked: the string ID, the words in the language of the preview bar, and the piece. A press picks the piece, a double press types over it |
| **Every string** | Every string of the level, with **String** and **Not saved** as panes beside it |

Picking a screen for the preview keeps Strings in front.

A string table (`unic`) opens as a page with that table's strings alone, and
**Form** at the right of its bar shows the tag's fields. **Map labels** opens the
page of your own notes on the level. The page looks like this:

```text
+-----------------------------------------------------------------------------------+
| [undo][eraser] | [save all][drop all]     [English v] [Find a string] Strings Map labels |
+----------------------------------------------------------+------------------------+
| Name             Words                        State      | String | Not saved 2   |
| a_button_prompt  Press (A) to start                      | Name   flag_taken      |
| flag_taken       Stolen by the enemy (A)      Not saved  | Table  ui\mp_messages  |
| flag_dropped     Dropped                      Changed    | Words        21 of 255 |
| ...                                                      | [Stolen by the enemy ] |
|                                                          | [Icons...]             |
|                                                          | In the game            |
|                                                          | |Stolen by the enemy(A)|
|                                                          | The game's own words   |
|                                                          | Taken by the enemy     |
|                                                          | [Use them]             |
|                                                          | Also in 1 table        |
+----------------------------------------------------------+------------------------+
| Return goes to its words...      2 not saved | 212 strings | Saves to Unsorted    |
+-----------------------------------------------------------------------------------+
```

| Part | What it does |
|---|---|
| Table | Every string, however many there are (`strings.list` is read whole and the rows in sight are drawn). A press on a column sorts by it, twice the other way, three times the game's own order. A name too long for its column is cut before its last word, so names that differ at the end stay apart |
| Words | As the game draws them: an icon is the picture its font has, an empty box where it has none. Gold is what is not the game's own |
| State | **Changed** is saved in the package, **Not saved** is only typed |
| Search | The name, the key and what it says, as it is typed |
| String pane | In front once a string is pressed. The words to type in, how long they are of the 255 the game holds, how they look in the game, the game's own when the package has others, and the other tables that hold the string and change with it |
| **Icons...** | Every icon of the game's font. A press puts it in at the cursor, where it stands by its code (`‹E100›`) |
| **Put back** | Drops what was typed since it was saved |
| **Use the game's words** | Takes the package's words out (`strings.reset`). Undo brings them back as words that are not saved |
| Not saved pane | Every string that is typed and not saved, by level, language and package, each with **Save** and **Drop**. A press on one of this level goes to it |

Double-click or Return goes from the table to the words. A right-click has
what can be done to the string, with **Copy its words** and **Copy its name**.

## What is typed

Words are kept as they are typed, by level, language, string and package
(`StringDrafts`), so nothing asks before the language, the level or the
package changes. `strings.set {stage: true}` and `strings.draft.*` read and
change the same ones, and what they change shows at once.

| Key or command | What it does |
|---|---|
| Save | Writes the strings of the level, language and package that are listed (`App::save_shown_strings`), as lines of the package's `strings/<map>.yaml`. One over 255 stays, and the pane says so |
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
