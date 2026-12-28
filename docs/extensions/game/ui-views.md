# Views: whole arrangements of a menu, by name

Status: Built. Twelve views; 33 of our 93 screens are on them, the rest are listed in `views::BY_HAND`. The game draws what "In the game" lists. Studio's Kit pane shows each and puts a screen on one ([hud-ui.md](../../apps/studio/design/hud-ui.md#kit)).
Code: `crates/extensions/game-core/src/ui_kit/views.rs`, `content/ui/design.yaml`. Tests: `ui_kit::views::tests`, `game::core_whole_game_tests::ui_kit_screens`.

A screen names a view and its options, and gives its words. The view places
the list, the description, the picture, the table and the legend on the
design file's grid, so two screens on one view line up and neither places
anything by hand.

```yaml
screen: campaign-home
view: list
options:
  place: left
  description: side
  picture: map
  rows: 5
  table: 8
backing: shell
states:
  focus-0:
    focus: 0
widgets:
  title:
    text: "Campaign"
```

`views::all()` is the catalogue: each view's options, slots, smallest and
largest size, how it grows and its padding. `views::sample(name, options)`
draws one with a few plain words.

## The views

| View | What it is | Options |
|---|---|---|
| `list` | rows to choose from | `place`: full, left, right, top · `description`: none, under, side · `picture`: none, map, skull · `rows`: 1 to 13 · `table`: 0 to 10 lines · `heading` · `columns`: 1 or 2 · `tabs`: 0 to 5 |
| `detail` | one thing in full: an action, words, a picture, facts and ticks | `facts`: 1 to 10 · `checks`: 0 to 4 rows |
| `settings` | rows of settings over the screen beneath | |
| `picker` | one setting's values, with what it does beside them | |
| `form` | fields, then the row that sends them, and a line for what is wrong | `rows`: 2 to 8 |
| `scoreboard` | names, each with its figures in columns | `lines`: 1 to 13 · `columns`: 1 to 5 |
| `message` | words over the screen beneath, answered with a button or with rows | `size`: large, small · `answers`: 0 to 5 |
| `notice` | one thing to have read, on the small dialog | |
| `progress` | what is under way, how far, what is left, and one row to stop it | |
| `code` | a code entered a digit at a time | |
| `cards` | things to choose by their picture, or a grid of names | `show`: row, carousel, grid |
| `floating` | what can be done to the thing under it, over the live picture | |

`rows` and `answers`, left out, are as many as the doc has.

The menus are drawn once over the whole window, in the middle 640 by 480 of
it, and are never split: a view has one layout for every window. A HUD's
pieces have three (full, half, quarter), checked by `hud_edit::checks`.

## The grid

Every place comes from `spacing:` in `content/ui/design.yaml`.

| Name | Units | What it is |
|---|---:|---|
| `gap_tight`, `gap_small`, `gap_medium`, `gap_large`, `gap_wide` | 4, 8, 12, 16, 24 | the five gaps |
| `line`, `heading` | 20, 26 | a line of body text, a heading over a table |
| `row_default` | 22 | a table's lines, and the rows of a narrow list |
| `page_left`, `page_right` | -258, 259 | the page's sides |
| `page_top`, `page_foot` | 177, -179 | the first text's top, and the last one's bottom over the legend |
| `column_right` | 39 | the right column's left |
| `list_right` | 204 | where the words of a list as wide as the page end |
| `fact_label` | 82 | a fact's label |

The bars, their pitch and their text places are the game's own list skins:
skin 2 (26 a row) for a list as wide as the page, skin 0 (22 a row) for a
column. A view chooses the skin; no screen does.

## Where a list puts things

| Place | List | Description under | Description at the side | Picture |
|---|---|---|---|---|
| `full` | 8 rows from y 130 | four lines from 8 under the last bar | refused: no side | refused |
| `top` | 3 rows, up to 5 | as `full` | refused | refused |
| `left` | up to 13 rows, bars to x -5, the level select's bracket | in the list's column | right column, 7 lines under a picture, else the whole height | right column |
| `right` | up to 13 rows, bars ending at `page_right` | in the list's column | left column | left column |

Left out, `rows` is as many as fit over what is under them. A table starts
16 under the last bar or the description, its values in the right two fifths.

A picture or a frame borrowed from one of the game's screens with a list
goes only with a list in that screen's place. So `picture: map` is the level
select's block at `left` and the lobby's, the same size, at `right`; and a
list as wide as the page has the Controls screen's frame, but none under
tabs, which move it down.

Two columns are the level select's column twice, at the page's left and
right, level: the rows run on from the foot of the first, and left and right
cross between them (`Placed::across`). Tabs are a line of names over the
first row, which moves down 32 for them.

```
 columns: 2                          tabs: 3
 | Row 1        |  | Row 9        |   First      Second     Third
 | Row 2        |  | Row 10       |  | Row 1                        |
 | ...          |  | Row 11       |  | Row 2                        |
 the focused row's help              the focused row's help
```

## Where a detail puts things

The action, the words on the lobby's panel and the picture under it share
the left edge. The facts are beside the panel. The ticks are under the facts
and never higher than the panel's foot, so they start at `column_right` and
two of the longest fit side by side.

## Dialogs

```
 message, answers: 2          message, size: small    progress
 TITLE                        LEAVE GAME              DOWNLOADING
 three lines of words         three lines             what is under way
                                                      37%
 | Yes |                      | Leave |               12 MB of 32 MB
 | No  |                      | Stay  |               | Cancel |
        (A) SELECT (B) BACK     (A) SELECT (B) BACK     (A) SELECT (B) BACK
```

The answers are at the foot of the dialog. The last sits where
`confirmation_dialog` has its own, with extra space above the list if its
first row's cap would meet the title. The words have the lines the answers
leave: five with none, three over two, one over three. Words that need more are
refused with the number that fit. The `code` view has its cells 8 under two
lines of words, and the status line 12 under the cells.

## Sections

A row of `kind: heading` names the rows under it, in capitals. The focus
passes over it (`spec::step_over`, `Rows::vertical_focus`).

## While there are no rows

```yaml
blank:
  loading: { text: "Loading" }
  empty: { text: "No games", help: "Start a game and others can join it." }
  failed: { text: "Could not load", help: "Check the connection." }
```

Each is one row in place of the list's, with its own help, and needs a state
of its name. The legend is `B BACK`; a failed list adds `A TRY AGAIN`
(`ScreenDoc::blank_row`).

## In the game

A kit screen (`KitScreen::from_doc`) draws a view with the game's own list,
panel texts and pictures.

| View or option | In the game |
|---|---|
| `list`, `form`, `scoreboard`, headings, `tabs`, `message`, `notice`, `progress` | drawn; live texts are set with `KitScreen::line(id, ...)`, tabs with `KitScreen::tabs` |
| `columns: 2` | refused by `from_doc`: the game's list has one column, so the screen needs a class of its own |
| `cards`: row and grid | one card at a time, as `carousel` |
| `settings`, `picker`, `code`, `floating` | their own classes |

A screen has at most 40 panel texts (`list_class::MAX_PANEL_TEXTS`), so a
scoreboard of three figures has at most 12 names, and at most four pictures
(`list_class::MAX_PANEL_ART`).

What a view leaves room for is filled with [parts](ui-parts.md): a label and
its value, a note, an icon.

## What is refused

`ScreenDoc::parse` refuses these with the file, the line and what to write
instead (`content/ui/screens/t.yaml:4 options.description: ...`):

- a value an option does not take, or an option the view does not have
- a side description, or a picture, on a list as wide as the page
- a heading with no table; more rows or table lines than the page has room for
- `at`, `size`, `art` or `component` on a piece the view places
- `kind` or `layout` beside `view`
- a piece the view does not have, and a second legend
- a legend with no `B`
- more rows than show without `scrolls`, whose focus would run off the end
- a key written twice
- columns or tabs on a list of half the page, both at once, or one tab; a
  `kind: value` row on either, whose left and right are taken
- a heading that is first, last, or over another heading
- a `blank:` entry with no state of its name
- a form with no field, or whose last row does not send it
- a scoreboard's row with more or fewer figures than its columns
- more words than a dialog has lines for

The test `a_screen_is_on_a_view_or_still_to_move` fails on a screen that has
no view and is not on `views::BY_HAND`.

## The legend

With no `prompts`, the legend is made from the focused row (`views::legend`):
`A` and what it does to that row, the screen's own buttons, then `B BACK`. A
row that does nothing has no `A`.

## Changing one

`ScreenDoc::with_view` and `with_option` give the changed doc, or the
refusal. The words stay; what was placed by hand goes. `data::to_yaml` writes
a doc on a view without anything the view gives.

A screen whose rows the code makes reads its places from the same doc:
`views::of(name)` gives `list()`, `description()`, `block(id)` and
`width(id)` for its class.

A screen on a view has a state named `full`: the most rows it lists, each
with its longest words, the focus on the row that says the most. A page whose
words are all its doc's is filled by its view (`views::spec_of`); one whose
code makes its rows gives a sample (`screens::full_page`).

## What our screens repeat

Our 93 screens, the `design.*` specimens left out, by what each is.
"On a view" counts the ones that name one.

| Arrangement | Screens | On a view |
|---|---:|---|
| List as wide as the page, no description | 13 | `coop`, `layout.list` |
| The same with a description | 7 | `layout.list.description`, `.texts`, `.top`, `.columns`, `.tabs` |
| List in one column, with a description, a picture or a table | 18 | `campaign-home`, `skulls`, `skulls.h1`, `layout.list.level-select`, `.side`, `.right`, `.table`, `.sections`, `.states` |
| Form, scoreboard | 2 | `layout.form`, `layout.scoreboard` |
| Detail page | 4 | `mods.detail`, `layout.detail` |
| Cards | 4 | `kit.cards`, `layout.cards.grid` |
| Settings dialog | 7 | `clankers`, `layout.dialog.settings` |
| Dialog of words | 6 | `layout.dialog.message`, `layout.dialog.notice` |
| Dialog of rows | 16 | `layout.dialog.large`, `layout.dialog.over-screen`, `layout.dialog.small`, `layout.dialog.progress` |
| Value picker | 10 | `layout.picker` |
| Code entry | 2 | `layout.code-entry` |
| Over the live picture | 4 | `layout.floating` |
