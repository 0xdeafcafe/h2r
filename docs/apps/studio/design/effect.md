# Effect

Status: Planned. What an effect does over time, played on its own or from the
thing that uses it. Drawn with the battle rifle's shot and with nothing in it.
Code: `crates/apps/studio/src/fields/fx.rs`, `crates/apps/studio/src/app/fx.rs`, `crates/apps/studio/src/app/fx/render.rs`.
Switch: none.

```text
 add | start play repeat  Speed [0.25x] | Fired from [battle_rifle] again   [Show] | light [Retail] | [Timeline|Form]
+---------------------------------------------------------------+  +---------------+
| the effect, drawn by the game's own code                      |  | what is picked|
+---------------------------------------------------------------+  | how many      |
| Timeline   start play repeat | key snap split | Clips Curves   |  | over its life |
|  At once          |==|                                         |  | shape         |
|   muzzle_flash    |=|                                          |  | far away      |
|   smoke           |==============|                             |  |               |
+---------------------------------------------------------------+  +---------------+
```

One screen for effects, particles, trails, decals, flares and lights. A
particle opened alone has one track.

| Size | Points |
|---|---|
| Timeline to start | 264, drags 120 to 600 |
| Names, a track, a curve track | 240, 20, 20 (drags to 160) |
| Ruler | 24 |
| A curve in the right pane | 28 high, 108 wide |

## Timeline

This is the kit's one [timeline](../component-kit.md#the-timeline), the same in
Clip, Cinematic and Sound.

| Gesture | Does |
|---|---|
| Drag a bar, its end | Moves its start, changes how long it lasts |
| Drag a bar's lighter part | The most and the least it waits, when that differs each time |
| Double click a bar | Opens its particle, sound or decal |
| Right click | Duplicate, delete, mute, play only this, copy its curves |
| Drop from the Library | A particle, light, sound, decal or damage, starting where it lands |
| Click the ruler, drag it | Goes there, plays under the pointer |
| K, on a value | Adds a key |
| Space, Home, `,` and `.` | Plays, goes to the start, one frame back and on |

A tick at the left of a track mutes it on hover. **Curves** shows the picked
track's curves together, with their numbers at the left.

## A particle

| Section | Holds |
|---|---|
| The top | Its particle, where on the thing it comes from, how it moves, which view sees it |
| Comes out | How many, how long each lives, how fast |
| Over its life | Size, turn, brightness, opacity, colour, picture |
| Shape | A point, line, ring, ball or box, its spread, its offset |
| Far away | Where it thins out and where it stops |

Each value is a curve with its number. A click opens the curve below it, a
drag on the number scales the whole curve, a right click has flat, rise, fall,
hump and flicker, copy and paste. A value that differs each time has two
curves with the space between them filled.

## The picture

| Part | Does |
|---|---|
| Fired from | A weapon, a vehicle, a thing in the World, or nothing. The effect plays where it would |
| Drag, wheel, F | Turns, zooms, fits |
| Show | Where each particle starts, its path, its box, the ground, a figure for size |
| Again | Plays once. With **Fired from** a weapon, fires |

## States

| State | Shows |
|---|---|
| Nothing in it | What to drag there, **Add particles**, **Start from another effect** |
| Nothing to see yet | "Starts after 0.40 s" and **Go there** |
| Building | The last picture stays |
| A part is missing | Its track is red with **Pick another** |
| Too many particles | The count is gold over 4,000, the most drawn alone (`MAX_PARTICLES`) |
| Something this screen can't draw | The track says "Seen in the game only", with **Play it there** |

## Calls

`fx.read`, `fx.render`, `tag.set`, `tag.block.add`, `tag.block.move`,
`function.read`, `function.sample`, `function.set`, `function.colours`,
`game.preview`.
