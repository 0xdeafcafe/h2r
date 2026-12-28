# Effect

Status: Built, in the desktop window. What an effect does over time, played on
its own or on the thing that uses it. The game has no call that plays an
effect, so where the particles are is Studio's own and how each looks is the
game's particle draw.
Code: `crates/apps/studio/src/ui/screens/effect/` (`Effect`), `crates/apps/studio/src/app/fx.rs` (`Read`), `crates/apps/studio/src/app/fx/render.rs` (`Stage`), `crates/apps/studio/src/app/effect_edit.rs` (`EffectAction`), `crates/tools/effect-edit/src/tag.rs` (`EffectTag`).
Tests: `ui::screens::effect`, `api::effect::tests`, `app::fx`, `crates/tools/effect-edit/tests/`.
Switch: none.

```text
 add | start play repeat Speed [0.25x] | Fired from [battle_rifle] again [Show] | [lamp] [Retail] | [Timeline|Form]
+---------------------------------------------------------------+  +---------------+
| the effect, drawn by the game's own code                      |  | what is picked|
+---------------------------------------------------------------+  | how many      |
| Timeline   start play repeat | key snap split | Clips Curves   |  | over its life |
|  At once          |==|                                         |  | shape         |
|   muzzle_flash    |=|                                          |  | far away      |
|   smoke           |==============|                             |  |               |
+---------------------------------------------------------------+  +---------------+
```

Effects, particles, decals, flares and lights share one screen. A part
opened alone has one track with its own curves underneath. **Seen in**
plays a particle in an effect that uses it. The bar keeps playback,
source, **Show**, the lamp and the lighting choice beside the switch
between **Timeline** and **Form**. The lamp changes the level's light.
Particles keep their own colours.

**Properties** starts with [Edits apply to](../click-to-edit.md#only-here-everywhere-on-this-map-in-every-map).
**Backdrop** follows it. The Effect screen and Tag preview share that
choice. **Grid** draws before the particles so their blends and distortion
sample it. **Plain** adds **Behind it** to choose a dark or light ground.
**Level** is for model previews.

| Size | Points |
|---|---|
| Timeline to start | 264 for an effect, 184 when empty, 280 in the game |
| Names, a track, a curve track | 240, 20, 56 in Curves view (names drag to 120) |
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
| K | Adds a key to the picked curve, where the clock is |
| Space, Home, `,` and `.` | Plays, goes to the start, one frame back and on |

**Start another event here** cuts the effect at the clock: the game plays
the events of an effect one after another, so what is added after the cut
starts there.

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
| Fired from | An object of the level, or nothing. Each particle starts at the object's marker of that name; the object shows as its box and its markers. A name the game knows itself (`up`, `gravity`, `normal`, `forward`, `backward`, `reflection`) is a way, not a marker: the track says it in words ("upwards") and its particles go that way |
| Drag, wheel, F | Turns, zooms, fits. A [controller](../component-kit.md#a-controller) flies it |
| Show | Where each particle starts, its path, its box, the ground, a figure for size |
| Again | Plays it once more from the start |
| Lamp | Changes the lighting of the level. The particles use their own colours |

**Preview** runs the local clock. **In the game** keeps the timeline and
properties in place and shows the paired desktop game's picture. A click
(Enter for the centre) casts from the frame camera against the open
level's triangles. The point and facing normal ignore moving objects.
**Use a marker** picks a live copy of **Fired from** and one of its named
markers. Changing level, effect or game epoch discards the target. Losing
an object clears its marker. These choices do not edit the tag.

**Dependencies** checks the effect and its direct references against the
loaded tag set, or the map's own entries before that set arrives. Hover a
missing name for its path. Bring missing tags into the map before using
**Play level** for the usual build and reload path. The browser has the
local preview and checks. It cannot connect to a game. Individual playback,
replay and stop need simulation support and stay disabled.

For a decal, **Form → Preview** draws the bitmap at the larger radius
with the midpoint tint and starting opacity. Drag to orbit, scroll to
zoom and press F to fit.

## States

| State | Shows |
|---|---|
| Nothing in it | What to drag there, **Add particles**, **Start from another effect** |
| Nothing to see yet | "Starts after 0.40 s" and **Go there** |
| Building | The last picture stays |
| Decal bitmap | Loading while the picture is read, or a reason if the picture is missing |
| A part is missing | Its track is red with **Pick another** |
| Too many particles | The count is gold over 4,000, the most drawn alone (`MAX_PARTICLES`) |
| Something this screen can't draw | The track says "In the game only" |

## Calls

`fx.read`, `fx.render`, `tag.set`, `tag.block.add`, `tag.block.move`,
`function.read`, `function.sample`, `function.set`, `function.colours`,
`game.preview`.
