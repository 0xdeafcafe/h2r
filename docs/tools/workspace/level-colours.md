# A level's recoloured pictures

Status: Built. The build and `App::recolour_keep` are; no built map has been played yet.
Code: `crates/tools/workspace/src/colours.rs` (`ColoursDoc`, the build), `stored_colours.rs` (a picture's bytes), `crates/tools/bitmap-edit/src/recolour.rs` (`Recolour`), `crates/apps/studio/src/app/recolour.rs`. Tests: beside each.
Switch: none.

A package can give one level other colours in the pictures it has: a wall
turned to night, moss in place of rust. It keeps recipes, never pixels. The
build makes the pixels from the disc's own on the player's machine.

```
 package                          build                            game's map
 -------                          -----                            ----------
 levels/<map>.colours.toml  -->   read the picture's bytes   -->   bitm: the same record,
 (kind = "colours")               recolour each block in place     pixels of the map's own
                                  every size, side and slice
```

Another level that wears the picture keeps its own colours.

## The file

```toml
version = 1
map = "example"

[[picture]]
tag = 'bitm:scenarios\bitmaps\example\wall'
hue = -20.0
light = -0.35
tint = { colour = [0.1, 0.45, 0.5], how_far = 0.4, keep_brightness = true }
gradient = { how_far = 0.25, stops = [[0.0, [0.0, 0.02, 0.05]], [1.0, [0.8, 0.95, 1.0]]] }
```

What each number does is in
[picture-document.md](../bitmap-edit/picture-document.md#recolouring). One
that is 0 is left out, and so is a picture whose recipe changes nothing.

## In the build

| Step | How |
|---|---|
| The pixels | from the map's own file, or the tag tree for a file the levels share (`Assets::shared`) |
| A compressed block | which of its four colours a pixel is stays; the two colours it is made of are worked out again. Its alpha half is not touched |
| A plain pixel | its colour bits change and the rest stay |
| The small copy for far away | recoloured and laid after the others in the map's region (header `+0x158`); two pictures may share one, so none is changed where it is |
| The first pixels | stay in the map's file, named by nothing |

Colours items are built after every other item, so a picture the package
paints or adds is recoloured as the package leaves it. Two packages that
recolour one picture do so one after the other, in load order.

| Refused | What is said |
|---|---|
| a picture the map does not have | its tag |
| greys alone, directions (`P8`, `V8U8`, `G8B8`), floats | why it has no colours to change |
| pixels in a shared file, on a machine with no tag tree | that the tree is missing |
| a recipe out of its range | the tag and the number |

A refusal leaves the package off for that map, as any other does.

## In Studio

| Call | Does |
|---|---|
| `App::recolour_off(tag)` | why a picture cannot be recoloured, before anyone tries |
| `App::recolour_kept(tag)`, `recolours_kept()` | the recipe the open level's package has for it, or all of them |
| `App::recolour_keep(recipes)` | writes them at once, all or none; a recipe that changes nothing takes the picture's out. It is no step of Undo by itself: `App::pictures_change` is the same as one step |

`bitmap.recolour` is the same for an agent, as one step of Undo
([texture-editor.md](../../apps/studio/texture-editor.md#agent-api)). A person
changes many together on a sheet of the level's pictures
([colour.md](../../apps/studio/design/colour.md#the-levels-pictures)).

A normal map kept in a colour format is refused by what the picture is for
(`bitm` usage) and not by the build, which has only the format to go by.

## Rules and limits

- A recoloured picture is as large again in the map's file.
- Compressed colours are kept to 5, 6 and 5 bits, so a dark recipe shows
  steps where the picture had few.

## Not verified

- A built level with recoloured pictures in the running game.
- That a small copy for far away on the disc has its picture's format. The
  build takes it that it has.
