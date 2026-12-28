# Icons: every picture and glyph a menu can use, by name

Status: Built. Studio's picker is the Kit pane of [Menus and HUD](../../apps/studio/design/hud-ui.md#icons).
Code: `content/ui/icons.yaml`, `crates/extensions/game-core/src/ui_kit/icons.rs`. Tests: `ui_kit::icons::tests`, `the_catalogues_icons_are_on_the_disc_at_their_sizes`.

A screen names an icon by its name in `content/ui/icons.yaml` (`crown`,
`voice-muted`), never by bitmap and image. The file holds names, sizes and
places; no picture of the disc's is in the repository.

## Which to take

| For | Take | White |
|---|---|---|
| a mark in a row | `marks`: `tick-on`, `tick-off`, `installed`, `new`, `downloading`, `locked` | all but the two boxes |
| a settings page or a game type, beside its header | `settings`, `game-types` | ours; the game's are pale blue |
| a friend, a message, a voice | `people`, `live` | pale blue, 28 or 21 tall |
| a weapon, a medal | `weapons`, `medals` | white outlines, which take the line's colour |
| a button | `buttons`, which the legend writes | the sticks, triggers and pad |
| a HUD's marker | `waypoints` | grey with a dark edge |

## An entry

```yaml
voice-muted:
  group: live
  words: "Speaker struck out"
  means: "This player is muted."
  used: "Player lists, a muted player"
  find: [mute, voice, quiet, silent, speaker]
  picture: { tag: 'ui\global_bitmaps\live_icons', image: 3 }
  small: { tag: 'ui\global_bitmaps\live_icons_sm', image: 3 }
  size: [28, 28]
  ink: [27, 27]
  sizes: [28, 21]
  tint: one
  where: anywhere
```

| Field | What it says |
|---|---|
| `picture`, `ours`, `glyph` | one of: the game's bitmap and image, a picture of `content/ui/art`, a character of the game's fonts |
| `small`, `pressed` | the same picture smaller, or held down |
| `count`, `from` | a run of pictures, an icon each: `level` with `count: 43, from: 1` is `level-1` to `level-43` |
| `use`, `avoid` | what for and what not, when it is not its group's |
| `size`, `ink` | the picture, and what is drawn in it, in units |
| `sizes` | heights it is sharp at; any other goes soft |
| `tint` | `white` takes any colour, `one` is a single pale colour, `colour` is never tinted |
| `where` | the maps that hold it: `anywhere`, `menu` (the main menu only), `match` |
| `instead` | the icon to take, where this one is a near copy |
| `unsure` | what it shows is a guess: [the list](ui-icons-unsure.md) |

A UI bitmap has no sequences: its images are a flat list, and `image` is the
index in it.

`icons::find("mute")` searches names, then `find`, then the words, and puts a
near copy after the icon it copies. `Icons::parse` refuses a name written
twice, two names for one picture, an `instead` that is no icon, ink larger
than its picture and a size above the picture's own, with the line.

A settings dialog's header (`settings.icon`) shows the pictures of
`mp_games2` only (`dialog::icon::check`). `image-N` is for a picture added
there in Studio that has no name yet; one with a name is refused.

`docs/platform/input/button-icons.md` says how a button's glyph changes with
the device in use.
