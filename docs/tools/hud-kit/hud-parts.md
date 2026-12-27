# HUD parts: pieces drawn together, by name

Status: Built.
Code: `content/ui/hud-parts/`, `crates/tools/hud-kit/src/parts.rs`, and Studio's in `crates/apps/studio/src/app/package_hud/parts.rs`. Tests: `parts::tests`, `app::package_hud::tests`.

A HUD of ours is a list of pieces ([hud-kit.md](hud-kit.md)). A part is the
pieces of one thing: a counter is a pill, the pill's end and its number. It is
put in a HUD whole, moved whole, and found again.

| Part | What it is | Placed |
|---|---|---|
| `counter` | a number of two digits in a pill | from the next place in the grenade row |
| `counter-wide` | a number of four digits across a pill | the same |
| `icon-text` | a number with a small picture at its right | from a right corner |
| `meter` | a strip, 92 by 8, that fills from the left | from a corner |
| `line` | a line of words; it runs away from its corner | from a corner |
| `message`, `prompt` | the pickup list's line, the button's line | by the game |
| `banner` | one line over the frame's bottom, three seconds | by the game |

## A part's file

`content/ui/hud-parts/<name>.hud.yaml` is a HUD file. Its first line says what
it is, its pieces are named from the part, and its first piece is at 0, 0.

```yaml
# Icon and number: a number with a small picture at its right, in a right corner
name: icon-text
elements:
  - id: icon-text
    kind: text
    ...
  - id: icon-text.icon
    kind: gauge
    ...
```

Put in as `ff.lives`, the pieces are `ff.lives` and `ff.lives.icon`. They are
written out in the HUD's own file, so the game reads it with no part of its
own to look up, and code sets each piece's value by its id.

## What it shares with the menus

| | |
|---|---|
| spacing | rows of words are `spacing.hud_line` (21) of `content/ui/design.yaml` apart, or more. The test `rows_of_words_are_a_line_apart` names the HUDs that are closer: `siege`, at 14 |
| fonts | the game's two HUD fonts, `hud` and `lcd`. A menu's fonts are others |
| colours | the game's: a widget has a `Style` (`Normal`, `Dim`, `Flash`), never a colour ([hud-kit.md](hud-kit.md#colours)), so the menus' palette does not reach it |

## The calls

All are in `hud_kit::parts`. They take a HUD's file as text and give the
changed text, or what to do instead; the caller writes files.

| Call | What it does |
|---|---|
| `builtin()`, `Part::parse(name, text)` | the kit's parts; one from a file |
| `put(hud, n, part, id, at)` | puts a part in before piece `n`; a taken name gets a number |
| `uses(hud, parts)` | the parts a HUD has, by their pieces' names, kinds and places, and each piece that has drifted from its part |
| `moved(hud, use, mode, by)` | moves a part whole, in one shape of the screen |
| `again(hud, n, use)` | another of a part a HUD has, with its words, before piece `n` |
| `straight(hud, use)` | every piece of a part back where the part has it |
| `part_from(hud, ids, name, words, does)` | a part made of picked pieces |
| `used_by(files, parts, name)`, `changes(files, parts, part)` | the HUDs that have a part; what a changed one makes of each, before it is saved |

A changed part keeps each HUD's words and where it has the part, and rewrites
only the pieces that differ.

Studio's Kit puts them on a HUD, moves and copies them whole, and makes new ones
([hud-ui.md](../../apps/studio/design/hud-ui.md#of-a-hud)). It reads every file of the
folder. `FILES` in `parts.rs` has the ones ick comes with, so a new part that others
are to have is added there.

| Refused | Why |
|---|---|
| a navpoint or a world mark in a part | it stands in the world |
| a message, prompt or banner with other pieces, or with a place | the game places it |
| pieces that hang from different corners | they part when the screen's shape changes |
| a piece drawn on one that was not picked | it would be left over nothing |

The test `our_huds_have_the_parts` fails when a pill, its end or its number in
one of our HUDs is not where its part has it.
