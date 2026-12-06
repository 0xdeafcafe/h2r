# Halo 1 multiplayer conversion: measurements

Evidence for [../multiplayer.md](../multiplayer/multiplayer.md).

## 2026-12-06: Halo PC levels hang in the volume query; scenery collision as a tree

Measured on `5f14d16f0b` (before the change) with the levels imported
into `/Volumes/Builds/scratch-h1import/data`. Method: the converted
structure BSPs read straight from the stored loose `sbsp` tags (each
level's variant, named in `tags/halo1/levels/<stem>.toml`), walked with
a Python model of the engine (every index, 2D child and ring as
`0x001de220`/`0x001de2c0` read them; each node's parents; the sphere
walk `0x001ddea0` over 40 random centres in the level's vertex box).

Danger Canyon, Timberland, Ice Fields and Death Island stopped with
`thread 2: TransferLimit` inside `0x001de2c0` (the volume query's
surface test: its vertex, edge and surface lists at 256 or near it).
Every index, 2D child and surface ring of every converted BSP was in
range and closed. What differed was the walk: one copy of each scenery
piece's tree was shared by every level leaf the piece reached, so the
3D tree was a graph, and `0x001ddea0` walks it once per path.

| Level (`sbsp` variant) | Depth | Root-to-leaf paths | Nodes | Leaves | r = 10: leaf visits, mean; worst (distinct leaves) | Most planes recorded, r = 40 |
|---|---|---|---|---|---|---|
| Blood Gulch (`22ff05df1e77`) | 102 | 38,730 | 16,126 | 8,051 | 78; 1,309 (1,161) | 101 |
| Gephyrophobia (`93f9e62b6e1a`) | 36 | 18,880 | 17,867 | 10,357 | 4; 14 (14) | 30 |
| Danger Canyon (`b110274cf37a`) | 130 | 161,475 | 38,683 | 23,319 | 2,634; 17,322 (614) | 125 |
| Timberland (`4d04f0a6d7e5`) | 98 | 213,675 | 44,185 | 26,563 | 1,320; 15,938 (2,392) | 96 |
| Ice Fields (`c7d1bf747b48`) | 133 | 244,094 | 40,226 | 22,741 | 2,965; 56,736 (979) | 133 |
| Death Island (`c354f434d54a`) | 111 | 516,310 | 53,283 | 27,912 | most centres reach no leaf | 11 |

Danger Canyon's worst sphere arrived 28 times at each leaf it touched
(Ice Fields' 58),
and each arrival matches the leaf's references against every recorded
plane and runs the plane-tree walk; the game's 50,000,000-transfer slice
ran out. Danger Canyon and Ice Fields are also deeper than the 128
planes the sphere walk's context holds (`collision::MAX_DEPTH`), and Ice
Fields' sphere recorded 133.

The merge now gives each level leaf its own copy of the piece's tree,
cut to the leaf's cell, behind only the box planes the leaf's region
crosses, and refuses a 3D node with two parents or a tree deeper than
128 nodes (`h1convert::collision::check_bounds`). Level converter 10.

Reproduce: the models are short scripts over the loose tag format
(`tags::repo::format`); the merge's own tests are
`h1convert` `scenery_collision::tests` and the ignored
`h1objects` `scenery_collision_disc` (with `H1_ISO`, `H2_DISC`).

## 2026-11-19: teleporter receiver brightness against Halo 1

Commit `ea154e2cc`. Method: the ignored disc test
`teleporter_receiver_brightness_against_halo1` in
`crates/tools/h1convert/tests/shad_rebuild.rs` computes, from the disc's
bitmaps and the shader constants, the face-on brightness per channel (red,
green, blue) of Halo 1's receiver shaders and of the conversion's. Run it
with `H1_ISO` and `H2_DISC` set and `--ignored`.

The cone (Halo 1 `dust x dust x ramp`, no doubling):

| | Mean | Peak |
|---|---|---|
| Halo 1 | (0.012, 0.030, 0.014) | (0.148, 0.362, 0.175) |
| Conversion | equal by construction (the dropped dust is folded in as its mean) | (0.062, 0.154, 0.073) |

The folded dust's peak is averaged away. Drawn as its least tiled map alone
(the grey dust), the cone's peak was 0.61 in every channel.

The shield, lit, over the picture (simulated before DXT5; the test decodes
the mask the converter writes):

| | Peak | Mean |
|---|---|---|
| Halo 1 | (0.063, 1.0, 0.134) | (0.005, 0.269, 0.047) |
| Conversion | (0.020, 1.0, 0.173) | (0.005, 0.269, 0.046) |

The shield's glow on a dark line:

| | Peak | Mean |
|---|---|---|
| Halo 1 | (0, 0.262, 0.040) | (0, 0.067, 0.014) |
| Conversion | (0, 0.247, 0.051) | (0, 0.066, 0.014) |

Rebuilds that lost: the first plasma rebuild drew the picture's mean colour
masked by its alpha (0.10 to 0.13, nearly flat), peak (0.0005, 0.027,
0.004), 37 times too dim, shapeless and with no glow. Before that the
plasma drew `energy plasma`, white, peak 1.0 in every channel.

## 2026-11-19: the tag memory of a pinned Halo 1 sandbox

Commit: `968f2d157` (Halo 1 weapon effects and sounds merged, converter
version 97). Method: `sandbox_disc::pinned_bloodgulch_fits_its_tag_memory`,
which prints the pinned map's tag memory, the largest base tags kept in
the metadata with what names each, and checks no kept tag names a
dropped one. Reproduce by converting Blood Gulch with `--sandbox h1
--pinned`.

With the weapons taking Halo 1's effects and sounds, Blood Gulch's
Halo 1 sandbox was 0x634000 bytes of tags against the multiplayer
0x62c000 (`map::Error::TagMemory` names the groups); the pinned map
held all of Coagulation's retail tags (546 effects, 708 bitmaps)
beside the conversion's. On the fresh map Blood Gulch drops 510 of
Coagulation's tags (0x74698 bytes, most of it three `jmad`s and retail
shaders and bitmaps).

## 2026-11-19: scenery collision sizes

Commits: `31156269f` (the merge, which as first written copied the
piece's tree into every level leaf the box reached), `f1fb8b182` (one
copy of each piece's tree). Method: `h1objects`
`tests/scenery_collision_disc.rs`, which prints each map's node growth
and collision BSP bytes before and after; Boarding Action is merged
again piece by piece and its growth itemised. Reproduce by running the
test with `H1_MAP_DIR` and `disc/halo2.iso` present.

- As first written, Blood Gulch's 12,071 collision nodes became 51,007
  for 25 placements, past what the pinned build's BSP space holds.
  Merged once, the merge grows the level by one tree and six nodes per
  level leaf.
- Boarding Action's 21 placements with collision take its collision BSP
  from 311,492 bytes to 537,388, and its structure region past Beaver
  Creek's BSP space (its `sbsp` and `ltmp` are 655,344 bytes on the
  disc); a `--pinned` Boarding Action is refused with "BSP space
  outgrew the pinned metadata base".

## 2026-11-19: a10's cryo bay under sky 0

Commit: `61f49ff15` (converter version 81). Method: the agent API on a
running game: the camera's cluster's `+0x6e` set to `0xff` while the
frame was read.

With every cluster no sky reaches naming sky 0 (the state before
converter version 81), a10's cryo bay (`a10a`, 33 clusters, none with a
sky or a portal to one) drew `sky\space\space` as a flat grey slab over
two thirds of the view; the camera's cluster's `+0x6e` set to `0xff`,
the bay drew whole and the sky's draw left the frame.

## 2026-11-18: the player's markers on Blood Gulch

Commit: `9bb0d14ed` (spawns name built collections, the player's camera
and hands name its model's markers; converter version 50). Method: the
owner's report on a Blood Gulch game (the first Halo 1 sandbox builds).

With the rebuilt biped's camera and weapon markers left empty, the
cyborg's camera sat at its origin - the feet in view, the view low,
and its weapons had no marker to attach to, so the player held nothing
(and those builds had no item to pick up either: the spawns named
their `weap` and `vehi` directly, so nothing spawned).

## 2026-11-18: cluster flood and culled surfaces

Commits: `65fe71050` (portals kept, converter version 40), `ab5d0d7ca`
(converter version 65). Method: `h1convert` `tests/portal_flood.rs`
(`bloodgulch_surfaces_in_two_clusters`) and the owner's Blood Gulch
runs.

- Without portals, every collision leaf in cluster 0 and only cluster 0
  drawn: Blood Gulch's capture had one structure draw, cluster 0's
  cliffs, and no ground, and sky showed where the level should be.
- With a surface that crosses a portal listed by its first cluster
  only (the state before converter version 65), looking from another of
  its clusters without seeing the first, it vanished - the culling the
  owner saw on Blood Gulch at converter version 60. The test proves it
  from every spawn turning through 360°: of the surfaces seen (centre
  in the frustum, the sight line clear of solid), drawn with the first
  cluster 189 went missing in 157 of 2556 views; drawn with each, none.

## 2026-11-17: the dark a10 lightmap

Commit: `b1c933d3e`. Method: a capture of a10 at converter version 14
(frame 2806) through the agent API, and the `check_images` disc tests.

a10 at version 14 drew without light: the structure's lighting pass
(pixel shader `r0 = t3 · (1 + v1.a)`, then `× t0 × 2`, `t0` the screen
copy of the albedo pass) had nothing bound at stage 3, and no R5G6B5
texture was created in the whole run. The binding itself was right
(group, checksum and page all pass `0x00018bfe`); the texture cache
returned null, because the converted images lacked the `0x200` cache
flag every retail image has (all 1,686 of Coagulation's and 2,231 of
Delta Approach's: `0x203` DXT, `0x1209` swizzled, `0x290` linear), so
every converted texture drew whatever cache slot 0 held: the level's
one flat colour.

## 2026-11-17: the converted maps in the game

Commit: `87d3e4b78`. Method: game runs by the owner.

The converted multiplayer maps load and play: the engine loads the
converted `sbsp`/`ltmp`, the player stands on the converted collision,
spawn points, flags and weapons land where the Halo 1 map had them,
and the maps are listed and start from the multiplayer lobby.
