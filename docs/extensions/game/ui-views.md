# Views: whole arrangements of a menu, by name

Status: Built. Seven views; 22 of our 84 screens are on them, the rest are listed in `views::BY_HAND`. In Studio: design.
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
| `list` | rows to choose from | `place`: full, left, right, top · `description`: none, under, side · `picture`: none, map, skull · `rows`: 1 to 13 · `table`: 0 to 10 lines · `heading` |
| `detail` | one thing in full: an action, words, a picture, facts and ticks | `facts`: 1 to 10 · `checks`: 0 to 4 rows |
| `settings` | rows of settings over the screen beneath | |
| `picker` | one setting's values, with what it does beside them | |
| `message` | words over the screen beneath, answered with a button or with rows | |
| `code` | a code entered a digit at a time | |
| `cards` | a row of cards | |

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

Our 84 screens, the `design.*` specimens left out, by what each is.
"On a view" counts the ones that name one.

| Arrangement | Screens | On a view |
|---|---:|---|
| List as wide as the page, no description | 14 | `coop`, `layout.list` |
| The same with a description | 6 | `layout.list.description`, `.texts`, `.top` |
| List in one column, with a description, a picture or a table | 16 | `campaign-home`, `skulls`, `skulls.h1`, `layout.list.level-select`, `.side`, `.right`, `.table` |
| Detail page | 4 | `mods.detail`, `layout.detail` |
| Cards | 3 | `kit.cards` |
| Settings dialog | 7 | `clankers`, `layout.dialog.settings` |
| Dialog of words | 5 | `layout.dialog.message` |
| Dialog of rows | 14 | `layout.dialog.large`, `layout.dialog.over-screen` |
| Value picker | 10 | `layout.picker` |
| Code entry | 2 | `layout.code-entry` |
| Over the live picture | 3 | none: a floating menu is not a view |

Not a view: two columns, tabs, a grid of cards, a scoreboard, progress, a
notice, a form of several fields, a small dialog, and a list's sections,
loading and empty states.
