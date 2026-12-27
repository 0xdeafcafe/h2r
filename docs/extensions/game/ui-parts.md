# Kit parts: a few pieces drawn together, by name

Status: Built. Studio puts them on a screen and makes new ones ([Menus and HUD](../../apps/studio/design/hud-ui.md#parts)).
Code: `content/ui/parts.yaml`, `crates/extensions/game-core/src/ui_kit/parts.rs`. Tests: `ui_kit::parts::tests`, `an_icon_on_a_page_has_a_block_of_the_games`.

A [view](ui-views.md) places a whole screen. A part is smaller: a label and
its value, a heading and its lines. A screen names it with a place, in the
room its view leaves.

```yaml
# content/ui/screens/<name>.yaml
view: list
options:
  place: left
parts:
  server: { part: fact, at: [39, 100], texts: { label: "Server", value: "Berlin" } }
  owner: { icon: person, at: [39, 60] }
```

| Field | What it says |
|---|---|
| the entry's name | its id on the screen; its pieces are `server.label`, `server.value` |
| `part` or `icon` | a part of `parts.yaml`, or an icon of [`icons.yaml`](ui-icons.md) |
| `at` | its top left corner, from the page's middle, y up |
| `texts` | the words of its pieces; a piece left out keeps the part's own |

## The parts

| Part | What it is |
|---|---|
| `fact` | one label and its value, on a line as wide as the right column |
| `note` | a heading and three lines under it, as wide as the right column |

## A part's own file

```yaml
# content/ui/parts.yaml
parts:
  fact:
    words: "Fact"
    does: "one label and its value, on a line as wide as the right column"
    pieces:
      label:
        component: text.emphasis
        text: "Label"
        at: [0, 0]
        size: [126, 20]
```

A piece is a text or a picture on a component of `design.yaml`, so its font
and colour are the kit's. Its `at` is from the part's corner: x to the right,
y 0 or less.

## Views with room for parts

`list`, `detail`, `form`, `scoreboard`, `message`, `notice` and `progress`
(`parts::ON`). The others draw all of their screen.

## Refused, and found

| Refused when the file is read | Found by the checks |
|---|---|
| a part, an icon or a piece there is none of | a part over another piece, with where it could go |
| a part off the page | a text longer than its piece |
| a part on a screen with no view | a picture off its own size |
| a part's piece under `widgets:` | |
| an icon that no menu of the game's has | |

Over another piece is a finding so that a part can be dragged past one.

## Icons on a page

The game makes a picture from a copy of a block of its own menus, so an icon
goes on a page when one of those blocks shows its bitmap (`parts::BLOCKS`).
The blocks are in the main menu's interface: on another map the picture is
left out, with one line in the log. A screen draws at most four pictures
(`list_class::MAX_PANEL_ART`), its view's among them. A glyph is a text and
goes anywhere.

## The calls

`ScreenDoc` has them. Each gives the changed doc, or what to do instead.

| Call | What it does |
|---|---|
| `with_part(part, at)` | puts a part on, and gives its id |
| `with_icon(icon, to)` | puts an icon on the page (`IconTo::Page`), in a text (`Widget`), in a row (`Row`), or in a settings dialog's header (`Header`) |
| `with_part_at(id, at)`, `without_part(id)` | moves or takes off a part, or an icon on the page |
| `with_part_text(id, piece, text)` | words a piece; `None` puts the part's own words back |
| `part_of(widget)` | the part, or the icon, a drawn piece belongs to |

| Function | What it does |
|---|---|
| `parts::part_from(doc, ids, name, words)` | a part made of picked pieces; the title, legend, description and rows are the screen's |
| `parts::changes(part)` | each screen the changed part changes, before and after, to show before a save |
| `parts::used_by(name)` | the screens that have it |
| `parts::reload(parts)` | uses changed parts, and lays out their screens again |
| `parts::sample(name)` | the part alone on a page, for a preview with `views::spec_of` |

## A package's parts

A package's `parts.yaml` has the same form, and its parts are named
`<package>/<name>`. `parts::add_package` uses them beside the kit's.
Nothing calls it at boot, so a package's parts show in tools only.
