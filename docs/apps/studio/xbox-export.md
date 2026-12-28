# One project, two games: the original Xbox

Status: Partly built. The export, the check in Problems, the window and the preview are written and have tests on an invented map. No exported file has been played by a console.
Code: `crates/tools/workspace/src/xbox.rs` (what the file is), `xbox/kinds.rs` (each kind of thing), `xbox/pictures.rs`, `crates/apps/studio/src/app/xbox.rs` (the work in Studio), `crates/apps/studio/src/ui/xbox_dialog.rs` (the shared window), `ui/export_host.rs` and `ui/browser/export_host.rs` (destinations), `crates/apps/studio/src/app/browser/xbox.rs` and `crates/apps/h2-web/src/xbox.rs` (the browser's), `crates/apps/studio/src/ui/play_as.rs` (the choice of game, in the World's bar), `crates/apps/studio/src/play/as_xbox.rs` (playing the file), `crates/apps/studio/src/api/xbox.rs` (the agent API). Tests: `crates/tools/workspace/src/xbox_tests.rs`, `h2_web::xbox::tests`, `crates/apps/studio/src/app/xbox_tests.rs`, `crates/apps/studio/src/api/tests/xbox_tests.rs`, the tests in `as_xbox.rs`, and with the disc [those on the original's loader](#tried-on-the-originals-loader).
Switches are **Original Xbox** in the **Check again** menu in Problems and **Show > Preview as** in the World's bar.

A level made in Studio is one project with two outputs: a map for this build
of the game, and a map for Halo 2 on the original Xbox (2004). Save keeps
everything, once. The Xbox file is made from the same project each time: what
is ours is taken out, or something the original can do stands in for it. The
rule that must hold: **an export never changes the project, and says each
thing it leaves out before it writes.**

```text
the level as it is open, unsaved edits too
      │  a copy, as Play makes one
      ├─► the package in front built in ─► this build's file (Export map for this game)
      │
      └─► workspace::xbox::make
              scripts: a call of ours becomes a value
              pictures: none larger than the largest on the disc
              tags, groups and areas of ours come out (cache_export)
              laid out again, read back
                 ├─► rows and gauges ─► Problems, the export's window
                 └─► the file, and its words beside it
```

## In the window

| Where | What it does |
|---|---|
| File > Export > **Export map for this game...** | the whole map for this build ([editor-scenario.md](editor-scenario.md)) |
| File > Export > **Export map for the original Xbox (2004)...** | makes the file, lists what it leaves out and what it does another way, a line each, then asks where it goes |
| The menu beside Play | the same two |
| The box beside Play | says **Original Xbox** while that is picked. A pick of this computer there brings this game back |
| The World's bar > **Show > Preview as** | **This game** or **Original Xbox** ([Play it as the original has it](#play-it-as-the-original-has-it)) |
| Problems > **Check again** menu > **Original Xbox** | keeps the check on. It runs again when the level has been left alone for 2 seconds |

Both commands open **Export level** with the corresponding target selected.
The heading shows the open level, its picture when available and the package
that receives saves. Switching targets leaves **Preview as** alone.
**This game** offers a copy under the suggested name. It refuses a map
marked as built from your disc. **Original Xbox (2004)** checks a working
copy. **Carry on behind** leaves the check running. Reopen Export to return.

The two gauges show file size and tag memory against the console limits.
The checklist groups individual findings under **Has to change**, **Left out**,
**Done another way** and **Kept as it is**. Empty groups stay hidden. A **File size**
or **Tag memory** refusal shows how much to remove, calculated from the excess
bytes. **Choose where to save…**
is disabled while anything has to change. Return then opens **Show in Problems**,
which turns on the check and lists the same findings with links to their targets.
These open the relevant tag, package item, placement list, script or sky.
Use Tab to reach a control, arrows to change target, Space to open or close a
group and Escape to leave the window.

The destination receives nothing until a file is chosen. The Xbox checklist
sits beside the map as `<name>.map.txt`. A level using geometry from your own
disc stays on your own Xbox. The checklist filename's tooltip explains that
a successful file check cannot confirm play on hardware.

In Problems the source is `xbox`. What stops an export is an error. What is
left out and the room that is taken (file size, tag memory, how many of each
kind of object are placed) are notes, so they are not counted on the
Problems tab. The check is off when Studio starts.

## What becomes of each thing

Every line is one of four: **stops** the export, is **left out**, is **turned
into** something else, or is **kept**. What is not named in the check is in
the file as it is.

| In the project | Where it is | On the original Xbox | |
|---|---|---|---|
| Structure, collision, placements, models, animations, strings, cutscenes | the World, Blender, the packages | as they are | kept |
| The sky, its fog, the planar fog | the sky screen | as they are | kept |
| Clouds with depth | the sky screen | the painted ones they stand in for, standing still ([the sky of a map made here](water-and-sky.md)) | left out |
| Rain, snow | the Weather tab | Halo 2's own flat sheets, dry under the same roofs ([weather.md](weather.md)) | turned into |
| Ash | the Weather tab | the disc's own sheets of blown specks, in the ash's colour | turned into |
| The lighter of two falls at once | the Weather tab | nothing: a level has one kind of weather there | left out |
| Lightning, thunder, the weather's sound, a row each | the Weather tab | nothing | left out |
| Gusts | the Weather tab | how hard they blow; when they blow is the original's own | turned into |
| More than 32 dry places in a part of a level | the roofs, and the document's own | joined until there are 32 | turned into |
| The light of the sky (Evolve) | the sky screen | the lightmaps baked into the level | turned into |
| Lightmaps of our own bake | the package | the ones in the level, coarser | turned into |
| A picture larger than any on the disc | its `bitm` tag | half the bytes with the same colours, else a smaller copy of it | turned into |
| One that cannot be made smaller | its `bitm` tag | as it is, and the check says it may not show | kept |
| A script's calls of ours | Scripts | the script goes on without them; `time_of_day_get` answers -1 | left out |
| Time of day | the sky screen | the hour the level's light was baked for | left out |
| Water of ours with its styles and shores, materials and primitives | the package | nothing: a level has the water of its own surfaces and the materials of its own tags | left out |
| Rules scripts, game type variants, playlists, Forge variants | the package | the game types on the disc | left out |
| The areas drawn for the game types' flags | the World | the round area Halo 2 gives each | left out |
| HUDs, settings pages, sandboxes, VR grips, map pictures, files | the package | nothing | left out |
| A sound no tag plays | the package | nothing | left out |
| What a thing from Halo 1 or Halo 3 has beyond Halo 2 (extension areas, tag groups of ours) | its tag | Halo 2's part of it | left out |
| More placements than the original keeps state for | the World | | stops |
| A file or tag memory over the original's | the World | | stops |
| Geometry past the original's level format (`wgeo`) | the World | | stops |
| A sound with a codec the original has not | its `snd!` tag | | stops |
| A shader with none of Halo 2's templates | its `shad` tag | | stops |
| More script words than the original has room for | Scripts | | stops |
| A level brought in whole from another Halo | the level | Studio does not offer the export | stops |

`xbox::of_kind` is a `match` over every kind of package item, so a new kind
does not compile until it says what the original gets of it. The groups are
`xbox::of_group`. The bounds are `map::CacheTarget::Xbox`'s, and what the
export takes out of a map is on
[cache-targets.md](../../formats/map/cache-targets.md).

## Play it as the original has it

With the switch on **Original Xbox**, Play (F5) makes the file the export
would write and plays that file, so what is seen is what is exported. A level
that something stops is not played: the export's window opens with what has
to change.

It is this build of the original's code, not the console itself: the switch
says so. What only a console can show is in
[unfinished.md](../../unfinished.md#a-level-on-an-original-xbox).

```text
Play ─► the file (App::begin_xbox) ─► a folder of its own ─► h2 play --editor
                                                               │ settings for this run only
                                                               └ our features off
```

| Off, or as the original has it | How |
|---|---|
| Lighting, picture quality, clouds, drawing distance, HUD place | `--set graphics.*`: Retail lighting and preset, no clouds of ours |
| Field of view 70, 30 frames a second, the original's own sandbox | `--set graphics.fov`, `graphics.fps`, `game.sandbox` |
| Rules scripts, game type variants, Pogo Stick, Superbounce, the match's time of day, the medal announcer | `H2_FEATURES` ([switches](../../runtime/switches.md)) |
| Edits, light, sun, sky, water, ground, shaders and scripts of the open level | nothing is sent to the game: it plays the file as it was written |
| Live's games and bots | the game is Studio's own, with one player |

- **The game type** is the one picked beside Play. One of the disc's own
  plays as the disc has it, and a person's variant of one without the
  options that are ours. A built-in script that stands for a type of the disc
  plays as that type. Any other script plays as Slayer, and Studio says so.
- **The picture** is as large as the World. **640 by 480, 4:3** under the
  switch draws it at the size and shape of the original's own picture, with
  bars round it.
- **A change to the level** is not in the file that is playing. Play makes
  the file again when the level has changed, and comes back to the running
  game when it has not.
- Stop ends the game. **This game** puts Play back as it was.
- The room the original has is held by the check: this build has larger pools
  than the console, so a level over a bound would play here. The export
  refuses it before that.

There is no view of both at once. The World draws one camera at a time: this
game's picture and the preview's come from two processes, each with a level
of its own loaded, and one of them would have to draw to a second pane and
follow the first one's camera.

## From the agent API

| Call | Does |
|---|---|
| `map.check {target?}` | makes the file, writes nothing, and answers what the check says: `fits`, `rows`, `gauges`, `of_disc` |
| `map.export {target, path}` | `this` or `xbox`: writes the map, and for the Xbox the words beside it |
| `game.preview {as, screen?}` | the World's switch, and the 640 by 480 picture |

`game.play` follows the switch and answers `step: "xbox"`. `game.status` has
the switch as `plays_as`. Without Studio, `h2 cache export MAP --target xbox`
writes a map as it is, with none of the project's own things turned into
something else ([cache-targets.md](../../formats/map/cache-targets.md)).

## The words beside the file

An export writes two files: `<name>.map`, and `<name>.map.txt` with the room
it takes and every line of the check. A map with something built from its
maker's disc in it ([structure-pack.md](structure-pack.md#built-from-your-disc))
goes to its maker's own Xbox and nowhere else. The mark is in the project and
in the words beside the file. It is not in the file's own bytes, since only
what the original reads goes there. The words are written first, so a marked
file is never without them.

## In the browser

With a level open, **Save patched copy** selects **This game** in the same
window. A tag-only copy uses the browser's patched copy command directly.
**Original Xbox (2004)** offers **Make the file** before **Save to downloads**. The work holds the whole level some four times over
(`workspace::xbox::memory`), so it is done in a worker of its own while the
page goes on, and the window says what it takes before anything begins.

```text
the window: "about 1064 MB of memory" ─► Make the file
      │ what is saved of the level: its geometry's patch, the package saves go to and those it needs
      ▼
 a worker of its own (h2_web::xbox::make) ── each step ─► the window's line of progress
      │ asks for all of the memory first: none, and it says so and ends
      ▼
 rows and gauges ─► the window ─► Save to downloads: <name>.map.txt, then <name>.map
```

| Step | Code |
|---|---|
| Ask | `App::start_xbox` (`crates/apps/studio/src/app/browser/xbox.rs`). Edits that are not saved are refused: the file is made from what is saved |
| Drive | `makeXbox` (`web/src/halo2/studio/xbox.ts`). A worker that the browser ends for want of memory is told in the same words as a refusal |
| Make | `h2_web::xbox::make`: the level of the disc, or a map made here, with its saved geometry laid over it, the packages built in, then `workspace::xbox::make_step` |
| Give out | the file stays with the page until **Save to downloads**, and goes when the window closes |

- **Carry on behind**, Close and Escape hide progress while the worker runs.
  Open the export again to see progress or save the completed file.
  **Stop** ends the worker and releases its memory.
- The file is made of the visitor's own disc and is sent nowhere. One with
  something built from the disc in it says so in the window and in its words.
- **Check after each save** in the window has the same work done by itself, two
  seconds after a save (`app/browser/xbox_watch.rs`). It is off until it is
  ticked, and when the page is opened again. It waits for a map that is being
  built and for a file that was asked for, says in the status bar whether the
  level fits, and lists its rows when the window is opened. An edit lets go of
  what it found. A check that fails turns it off, as it would fail after every
  save.
- There is no check of edits that are not saved, and none in Problems. The
  agent API's calls and **Preview as** are `h2studio`'s.

## Onto a console

The guide's page **For the original Xbox**
([its words](../../../crates/apps/studio/assets/guide/original-xbox.md)) says
this to a person. What it stands on:

| The game's own way | From | What ick does |
|---|---|---|
| A map of the disc is opened as `d:\maps\<name>.map`, by its file's name | [map-pack-playing.md](../../formats/content/map-pack-playing.md), 8.1 | writes a file; which map it stands in for is its name |
| A map in an installed package is opened from the package, and listed from the package's `patch.lvl`, one map to a package | the same | nothing for a console. `h2 maps install` writes such packages for this build ([maps-new-maps.md](../../formats/content/maps-new-maps.md)) |
| A package's `ContentMeta.xbx` is signed with the console's own hard disk key | the same, 7 | holds no console's key and asks for none, so a package made here is refused by a console |

## Tried on the original's loader

The nearest thing to the console here is the original's own code for reading
a map. The tests run it on the interpreter, over the player's `default.xbe`,
in tag memory of the console's size and at its addresses
(`lifted::map_load::Loader`):

| The original's | Asks |
|---|---|
| `0x122870`, `0x12130` | the header's signatures, size, type, name and version, and the build string |
| `0x123110` | the sum of all that follows the header, a megabyte at a time |
| `0x1228f0` | that the tags fit the arena, and that they have their mark; then it publishes them |
| `0x122c10` | each tag by its datum, through the group table |
| `0x122b40` | each structure BSP into its place, clear of the tags |

Whether a level names the `mainmenu`, `shared` and `single_player_shared` maps
of the same disc is a stretch in the middle of the copy to the cache, so that
one is read here and not run (`map_load::names_its_maps`).

| Test | What goes through it | Run |
|---|---|---|
| `crates/tools/starter-map/tests/original_xbox.rs` | four of the disc's maps as they are, three of them written again, and each template of New map, and a level whose ground was shaped, stood on in the console's memory by the simulation's collision | `H2_DISC`, `H2_XBE`: `cargo xtask test -p starter-map --disc -E 'binary(original_xbox)'` |
| `crates/apps/studio/src/headless/xbox_disc.rs` | a multiplayer level and a level of the campaign, sculpted in Studio | the same: `cargo xtask test -p studio --disc -E 'test(xbox_disc)'` |
| `scripts/xbox-boot-check.sh MAP...` | exported files played in this build with what is ours off, for 600 ticks, after which the player must have a body | `H2_DISC`, `H2_IMAGE` |

The loader reads no further than this: what a tag says inside, how it draws
and how it sounds is the game's own work after the load. This build plays the
file with larger pools than the console has, so a boot shows that the
original's code runs the level, not that a console has the room.

## Rules and limits

- The file is made of the level as it is open. One that changed while the
  window was up is refused: ask again.
- The copy goes in Play's scratch folder and is deleted with the work.
- The check is the whole work of an export, on two threads. Its own copy of
  the level is not kept: a file is held in memory only while the window is
  up.
- `Export map for this game` keeps its refusal of a marked map: that file is
  one to hand on.

## Not verified

- No console has played an exported file, and the tests on the original's
  loader read the disc, so only a machine with one runs them.
- The preview has tests on an invented map alone: the disc's levels and new
  maps are to be played in it.
- The largest picture on the disc is 1,398,144 bytes. That the original takes
  no larger one is read from the disc, not from its code.
- How a half-size picture's level-of-detail offsets are read by the
  original.
