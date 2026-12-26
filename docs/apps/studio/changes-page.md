# The Changes page

Status: built.
Code: `crates/apps/studio/src/ui/changes_page.rs` (`screen`), `crates/apps/studio/src/ui/changes_page/history.rs` (`draw`), `crates/apps/studio/src/ui/changes_page/disc.rs` (`draw`), `crates/apps/studio/src/app/changes_rows.rs` (`App::package_rows`, `App::move_rows`), `crates/apps/studio/src/app/changes_disc.rs` (`App::package_against_disc`). Tests: `app/changes_rows.rs`, `app/changes_disc.rs`, `ui/changes_page/history.rs`, `ui/changes_page/disc.rs`, `headless/package_shots.rs`, `headless/history_shots.rs`, `headless/changes_disc_shots.rs`.
Switch: none.

A package is a group of changes you want to release. The Changes page
shows every local package's changes in one place and moves them between
packages after the fact. It is the link page `LinkPage::Packages` (`pkg:`
in an address); the package chip's **All packages…** and **Open Changes**
open it ([frame.md](frame.md#the-package-chip)). A move takes rows out of
one package and files them in the other: nothing is copied and left
behind.

## How it works

The package picker and the selected package's pane use the same content
inset as [Imports](imports.md).

```text
 Changes                                                             [Import…] [New package…]
 ┌ Packages ────────────┐  Reach BR · working · on · 12 changes · v2
 │ [ Filter           ] │   Now   History   Against disc   Stack
 │ ▣ Unsorted        5  │ ─────────────────────────────────────────────────────────────────
 │ ✓ Reach BR       12  │  Unsaved → Reach BR  3                                  [Save all]
 │   Lockout night  31  │   ▌ battle_rifle                                          Open
 │                      │  In this package  12                                   2 ticked
 │                      │  [Move to…] [Revert] [Turn on] [Turn off]
 │                      │  ☑ ▾ battle_rifle        2 changes · every map             ◉
 │                      │     ☑ Magazine size 36 → 60   every map · p-0009        ◉
 │                      │     ☐ Zoom levels 2 → 3       every map · p-0011        ◉
 │                      │  ☐ slayer_pro.rules           rules · all               
 └──────────────────────┘
```

| Part | What it is |
|---|---|
| Packages | A filter, then every local package: Unsorted first (amber while it holds changes), the working one ticked, the rest by when they were last written, each with its count of changes (`App::package_summaries`). A click shows that package |
| Head | The package's name and `working · on · 12 changes · v2`. Unsorted says it cannot be released and explains how to move saved changes to a named package using **Move to…** on **Now** |
| Tabs | **Now**, [**History**](#the-history-tab), [**Against disc**](#against-disc) and **Stack**, the load order with each package's switch, Up, Down and Export (`package_bar::stack_body`) |
| Unsaved | The edits Quit asks about (`App::unsaved_rows`), each with **Open** (where it is edited); **Save all** saves them to the working package. Listed on every package's Now tab, headed with where they go; one line says when there are none |
| In this package | Its patches by tag (`App::package_rows`): a tag row with a tick for all its patches, its count and reach and a switch; open, a row per patch (the field and change, its reach and id, a tick and a switch). Then its items no patch lowers to, each with a tick |
| **Move to…** | The Move dialog: the ticked rows, **From**, **To** (another package, or **New package…** and a name), **Move**. `App::move_rows` files a patch's lines in the other package as Save files a draft, so a moved field joins the patch already there; a patch whose op is not `set` or `block` and an item move whole, their files copied first. The other package is written first; each package's journal records its side (`Moved 3 rows from Unsorted`, `Moved 3 rows to Reach BR`, [package-journal.md](../../tools/workspace/package-journal.md)), and the Log says it |
| **Revert** | Takes the ticked rows out of the package: a patch leaves its list, an item its manifest (its files stay) |
| **Turn on**, **Turn off**, a switch | The ticked patches, a tag's or one patch's, on or off. An item has no switch of its own: the package's does |

`change.rows` and `change.move` do the same without the window
([agent-api-workspace.md](agent-api/agent-api-workspace.md#changes)).

## The History tab

The shown package's [journal](../../tools/workspace/package-journal.md)
lists changes newest first. Each row gives the name, time in UTC, author,
row count and map reach. **Show** switches between **All** and **by
agents**, which includes the Chat and the Director.

Pick a change to see its ID, time, author and map reach beside the list.
**Field**, **Disc**, **Before** and **After** show the tag field and the
values the journal holds. Text files such as rules and YAML show a line
diff, and other files show their kind and sizes. A package field and a
manifest item show their values before and after.

**Rename** updates the change's name in its journal.
**Revert this change** records a new change at the top and opens it.
If a later change wrote the same place or the package no longer holds
the recorded value, History shows the full refusal.

On a tag page, **Show in Changes** on the
[Save receipt](tag-editing.md#save-and-live) opens the exact journal
entry. The tag aside's **History** opens entries the same way.

## Against disc

What the shown package does to each map. The maps it reaches are at the
left, each with its count of differences and how many changes it skips;
the picked map's are beside them.

| Section | What it lists |
|---|---|
| Fields | Each tag field the map ends up with other than the disc's: **Field**, **Disc**, **This package**. A later patch on a field wins, and a field put back to the disc's value is not listed. The disc's value is the one the patch names (`from`), a dash where it names none. The tooltip gives the tag, the path and the patch |
| Other changes | Block, raw, new and take patches, and the items that change a map (`workspace::changes_map`) |
| Skipped on this map | Each change the map does not take, with why: the map holds another value than the patch was made for, or lacks a tag the patch names it for |

Patches resolve as Save and the build resolve them
(`workspace::patches::resolve`), so a skip here is a skip in the build.
Patches that are off do nothing and are counted in the first line. While
the tag tree is not read, only the open map and the maps the changes name
are listed, no value is checked, and the tab says so.

The tab shows one package alone. `package.diff` answers for a whole load
order, by asset, over the API.

## Rules and limits

- The rows are a package's patches and its items no patch lowers to
  (`workspace::patches::is_lowered`); a patch's lowered files are not rows.
- A move refuses the same package as both ends, and a file the other
  package holds already with other bytes. Each row it cannot move is
  left where it was and named in the Log; the rest move.
- Unsorted cannot be exported or released: Export is off there with
  "Move these into a package first".
- The Game sync drawer holds what the running game has and waits for; the
  unsaved edits and the packages' rows are this page's.

## Related

[frame.md](frame.md#the-package-chip) (the package chip),
[tag-editing.md](tag-editing.md#save-and-live) (Save and its receipt),
[tag-workspace.md](../../tools/workspace/tag-workspace.md#patches) (the patch model).
