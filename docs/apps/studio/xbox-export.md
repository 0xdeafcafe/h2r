# One project, two games: the original Xbox

Status: Partly built. The export, the check in Problems and the window are written and have tests on an invented map. No exported file has been played by anything yet, and playing one from Studio is not built.
Code: `crates/tools/workspace/src/xbox.rs` (what the file is), `xbox/kinds.rs` (each kind of thing), `xbox/pictures.rs`, `crates/apps/studio/src/app/xbox.rs` (the work in Studio), `crates/apps/studio/src/ui/xbox_dialog.rs` (the window). Tests: `crates/tools/workspace/src/xbox_tests.rs`, `crates/apps/studio/src/app/xbox_tests.rs`.
Switch: the Original Xbox switch in Problems.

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
| Problems > **Original Xbox** | keeps the check on: it runs again when the level has been left alone for 2 seconds |

The window writes nothing until **Choose where to save...**. With something
under **Has to change** there is no such choice: each line names what to
change. **Show in Problems** turns the check on and lists the same lines
there, where each opens what it is about: the tag, the package's item, the
list of placements, the scripts or the sky.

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
| Clouds with depth | the sky screen | painted into the sky, standing still | turned into |
| The light of the sky (Evolve) | the sky screen | the lightmaps baked into the level | turned into |
| Lightmaps of our own bake | the package | the ones in the level, coarser | turned into |
| A picture larger than any on the disc | its `bitm` tag | half the bytes with the same colours, else a smaller copy of it | turned into |
| One that cannot be made smaller | its `bitm` tag | as it is, and the check says it may not show | kept |
| A script's calls of ours | Scripts | the script goes on without them; `time_of_day_get` answers -1 | left out |
| Time of day | the sky screen | the hour the level's light was baked for | left out |
| Water, materials and primitives of ours | the package | nothing: a level has the water of its own surfaces and the materials of its own tags | left out |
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

A sky changed after the level was built with it is not the one in the map, so
its clouds cannot be painted there: the check says to build the level again.

## The words beside the file

An export writes two files: `<name>.map`, and `<name>.map.txt` with the room
it takes and every line of the check. A map with something built from its
maker's disc in it ([structure-pack.md](structure-pack.md#built-from-your-disc))
goes to its maker's own Xbox and nowhere else. The mark is in the project and
in the words beside the file. It is not in the file's own bytes, since only
what the original reads goes there. The words are written first, so a marked
file is never without them.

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

- No console has played an exported file, nor has this build of the game.
- The largest picture on the disc is 1,398,144 bytes. That the original takes
  no larger one is read from the disc, not from its code.
- How a half-size picture's level-of-detail offsets are read by the
  original.
