# Changes

Status: Built. What each package changes, its history and the levels it
reaches, on one page. It is drawn on invented packages in the tests; it has
not been used on a real one.
Code: `crates/apps/studio/src/ui/screens/changes/` (`Changes`), `crates/apps/studio/src/app/changes_view.rs` (`ChangesPage`, `Held`), `crates/apps/studio/src/app/changes_history.rs` (`Entry`, `DiffRow`), `crates/apps/studio/src/app/changes_disc.rs` (`App::package_against_disc`), `crates/apps/studio/src/app/changes_rows.rs` (`App::package_rows`, `App::move_rows`), `crates/apps/studio/src/api/change_page.rs` (`change.page`, `change.disc`).
Tests: `crates/apps/studio/src/ui/screens/changes/tests.rs`, `crates/apps/studio/src/app/changes_view_tests.rs`, `crates/apps/studio/src/app/changes_history.rs`, `crates/apps/studio/src/headless/changes_shots.rs`, `crates/apps/studio/src/headless/history_shots.rs`, `crates/apps/studio/src/headless/narrow_pages.rs`.
Switch: none.

A package is a group of changes to release together. Every save goes into one
([frame.md](../frame.md#saves-to)). This page shows what is in each, moves
changes between them, and undoes a save. The toolbar's **Saves to** box opens
it (**All packages...**, **Open Changes**), and so does **Show in Changes** on
a tag's [Save receipt](../tag-editing.md#save-and-live).

```text
 [Changes][History][Levels] | [Save all] | [Move to][Turn off][Take out]        [Find a change]
+-Packages-----------+--------------------------------------------------------+-Properties-----------+
| [New][Import] [<][>]| Change              | Game | Package | Levels | State  | v Battle rifle       |
| [Find a package   ] | v Not saved yet                                      1 |   Tag  weap:...      |
| v Yours, in order 3 |   Assault rifle                                   [S]  |   In the game  Yes   |
|   Reach BR       12 | v Battle rifle  2 changes                          (o) |   Levels every level |
|   Unsorted        5 |   Magazine size     | 36   | 60      | every  | On     | v What it sets     1 |
|   Night         off |   Zoom levels       | 2    | 3       | every  | 1 level| v Levels that skip 1 |
| v With the game   2 | v Files and other items                              1 | v Actions            |
|   ...               |   slayer_pro.rules  | -    | Script  | all    | On     |   Open, Move, ...    |
+---------------------+--------------------------------------------------------+----------------------+
 Return opens it where it is edited. Shift and Command pick more        1 not saved | 13 changes
```

## The packages

Yours are listed in the order they load. Where two set the same field, the one
that loads last has the last word: **Load it earlier** and **Load it later**
change that. Saves go to the one marked **Saves go here**.

| Gesture | Does |
|---|---|
| Click, or the arrows | Shows the package |
| Double-click, Return | Opens [its own page](package.md) |
| The eye at the row's end | Turns it on or off |
| Right click | Its page, save here, on or off, earlier, later, export |
| **New**, **Import** | Makes a package; reads a `.h2pkg` and says what it would do before anything is written |

Unsorted holds what was saved with no package chosen. It can't be exported or
released: its changes are moved into a package first. The packages that come
with the game are listed apart, and hold nothing that can be listed here.

## Changes

A band for each tag, with a switch for all of its changes, and a row for each
field a change sets: the game's value, the package's, the levels it is for and
how it stands. The rows of one change are picked together. Under the tags are
the items no change of a tag makes: scripts, sounds, pictures.

| State | Means |
|---|---|
| On | The game gets it |
| Off | The package keeps it and the game does without |
| Overridden | A package that loads later sets the same field |
| Waits for a reload | The game that runs gets it when its level is loaded again |
| 1 level skips it | A level holds another value than the change was made for, or lacks the tag |

A press on a column's head sorts by it: down, up, then by tag again. Sorted,
the rows are one list and each names its tag. On the package that gets the
saves, what is edited and not saved stands first (`App::unsaved_rows`): a press
goes to it, and the mark at its end saves that one.

| Action | What happens |
|---|---|
| Open where it is edited | The tag on that field, on a level that has it, or the item's own page |
| Move to | Files the changes in another package, or in a new one, as a save would (`App::move_rows`), a picture with its layers and its smaller copies. What can't move stays, and the Log says why |
| Turn off, Turn on | For tag changes. A file has no switch of its own: the package's is its switch |
| Take out | Out of the package. Its files stay, and History puts it back |

## History

Every save of the package, day by day, read from its
[journal](../../../tools/workspace/package-journal.md): its name, who made it
(you, an agent, the Chat, the Director), when, how many things it changed and
the levels it reaches. The newest is open at first.

**What it did**, at the foot, lists the rows of the one that is open: the
field, the game's value, and the value before and after. A script or another
text file shows its lines, those that came in green and those that went in red.
Command+C copies the lines picked, or all of them.

A save is renamed in Properties. **Undo this change** puts back what it
changed, as a new save at the top, so it can be undone too. It is refused when
a later save wrote the same place, and Properties says which.

## Levels

What each level gets: a band per level, the one that is open unfolded. Its
fields that end up other than the disc's, the other changes that reach it, and
the changes it skips with why. Changes resolve as the build resolves them
(`workspace::patches::resolve`), so what is skipped here is skipped in the
build. Until the game's tags are read, only the open level and those a change
names are listed, and the page says so.

It is one package alone. `package.diff` answers for the whole load order.

## In the browser

The page is the same one over the packages in the browser's own storage
([web-editor.md](../../studio-web/web-editor.md#packages)). Export downloads
the `.h2pkg`, Import takes one from a picker or a drop, and there is no folder
to show. **Not saved yet** has a row for the open map's changed tags, which
saves into the package saves go to, and one for what is placed on the level,
which downloads the patched copy.

## Keys

| Key | Does |
|---|---|
| Up, Down | The change above, below; in Packages, the package |
| Shift+Up, Shift+Down | Picks up to it |
| Command+A, Escape | Every change shown; none |
| Return | Opens it where it is edited |
| M | Moves what is picked |
| O | Turns it on or off |
| Delete | Takes it out |
| 1, 2, 3 | Changes, History, Levels |
| Option+Up, Option+Down | Loads the package earlier, later |

## For an agent

`change.page` reads what the page shows and sets it: the package, the view, the
search, what is picked and the entry that is open. `change.disc` answers the
Levels view for any package, and `change.rows`, `change.move` and
`change.revert` do the rest
([agent-api-workspace.md](../agent-api/agent-api-workspace.md#changes)).

## Rules and limits

- The rows are the package's patches and the items no patch lowers to
  (`workspace::patches::is_lowered`); the files a patch lowers to are not rows.
- A move refuses the same package as both ends, and a file the other package
  holds with other bytes. The other package is written first, and each
  package's history records its side.
- The [Changes pane](../frame-content.md) at the window's foot is another
  thing: what the running game has and waits for.
