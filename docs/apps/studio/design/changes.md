# Changes

Status: Built. The packages one after the other, and the saves of each. What a
package changes is on [its own page](package.md) too, which is where it is
described.
Code: `crates/apps/studio/src/ui/screens/changes/` (`Changes`), `crates/apps/studio/src/app/changes_view.rs` (`ChangesPage`, `Held`), `crates/apps/studio/src/app/changes_history.rs` (`Entry`, `DiffRow`), `crates/apps/studio/src/app/changes_disc.rs` (`App::package_against_disc`), `crates/apps/studio/src/app/changes_rows.rs` (`App::package_rows`, `App::move_rows`), `crates/apps/studio/src/api/change_page.rs` (`change.page`, `change.disc`).
Tests: `crates/apps/studio/src/ui/screens/changes/tests.rs`, `crates/apps/studio/src/app/changes_view_tests.rs`, `crates/apps/studio/src/app/changes_history.rs`, `crates/apps/studio/src/headless/changes_shots.rs`, `crates/apps/studio/src/headless/history_shots.rs`, `crates/apps/studio/src/headless/narrow_pages.rs`.
Switch: none.

A package is a group of changes to release together. Every save goes into one
([frame.md](../frame.md#saves-to)). This page shows what is in each, moves
changes between them, and undoes a save. The toolbar's **Saves to** box opens
it (**All packages...**, **Open Changes**), and so does **Show in Changes** on
a tag's [Save receipt](../tag-editing.md#save-and-live).

```text
 [Changes][History][Levels] | [As a list] | [Save all] | [Move to][Turn off][Take out]        [Find a change]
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

The list at the left is the one of [a package's page](package.md#the-other-packages).
Here a press shows the package without leaving the page, and a double-click or
Return opens its own page. The packages that come with the game hold nothing
that can be listed here.

## Changes

The cards, or **As a list** the rows above, with **Before and after** under them:
[What it changes](package.md#what-it-changes). Properties, at the right, is of
what is picked.

## History of a package

Every save of the package, day by day, read from its
[journal](../../../tools/workspace/package-journal.md): its name, who made it
(you, an agent, the assistant, the Director), when, how many things it changed and
the levels it reaches. The newest is open at first.

**What it did**, at the foot, lists the rows of the one that is open: the
field, the game's value, and the value before and after. A script or another
text file shows its lines, those that came in green and those that went in red.
Command+C copies the lines picked, or all of them.

A save is renamed in Properties. **Undo this change** puts back what it
changed, as a new save at the top, so it can be undone too. It is refused when
a later save wrote the same place, and Properties says which.

## Levels

What each level gets of the package, and what it skips with why
([Levels](package.md#levels)).

## In the browser

The page is the same one over the packages in the browser's own storage
([web-editor.md](../../studio-web/web-editor.md#packages)). Export downloads
the `.h2pkg`, Import takes one from a picker or a drop, and there is no folder
to show. **Not saved yet** has a row for the open map's changed tags and one
for what is placed on the level. Both save into the package saves go to.

## Keys

Those of [What it changes](package.md#what-it-changes), but for 1, 2 and 3:
Changes, History, Levels. Up and Down in Packages go from package to package,
and Option+Up and Option+Down load the one shown earlier or later.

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
