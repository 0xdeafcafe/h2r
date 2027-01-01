# Scenario editor (`crates/tools/scenario-edit`)

Status: Built. Code: `crates/tools/scenario-core/src` (the blocks, edits, geometry and saving), `crates/tools/scenario-edit/src` (the session, packages, recipes and viewport). Tests: in-source unit tests.
Switch: none.

A Sapien-style placement editor for Halo 2 cache files. It reads the
scenario's placement blocks, lets you move, rotate, retarget, delete and
add entries, and writes a new `.map`: the source byte for byte, except the
edited fields, the counts and pointers of changed blocks, any block that
grew (appended to the metadata), the header sizes that grow with it, and
the header checksum. It never writes the source, and nothing
from the disc goes into the repository.

Studio uses the default `native-preview` feature to enable `wgpu` and
`gfx/gpu` for the viewport and material previews. The command-line map
tools and boot's test-map recipes disable defaults. Both paths read
lightmap bucket streams through `tags::structure::streams` and classify
Xbox blends using `gfx::pass_state`.

Evidence labels are those of [forge.md](../../extensions/forge/forge.md): **E** read from the
retail XBE with a disassembler, **V** checked over every scenario on the
owner's disc (the ignored test `disc_scenarios_read_and_fields_are_plausible`),
**C** the public Halo 2 scenario layout, used only as a cross-check.

The disc test read all 27 campaign and multiplayer scenarios on the owner's
disc. Every palette index is -1 or inside its palette. Every tag reference
resolves with its stated group. Netgame items are collections or object
groups, and palette entries name their block's group. Rotations and facings
are finite and within ±7 radians, and teams and flag types are small. 14,167
of 14,194 positions lie within 10 units of the drawn BSP bounds. The other 27
are campaign scenery, machines and vehicles placed beyond the drawn level.
Addresses are guest virtual addresses of the 1.0 XBE.

## 1. Blocks

The `scnr` root holds each block as a `(count, address)` pair. Every block
this editor reads lies inside the scenario tag's own payload, or (a block
it grew, §6) in ordinary metadata no tag owns (past every tag when it
grew; a later `map::build` may add tags after it); a block anywhere else,
or two placement blocks that share bytes, make the read fail.

| Block | `scnr` | Stride | Stride evidence |
|---|---|---|---|
| Scenery / palette | `+0x50` / `+0x58` | `0x5c` / `0x28` | E, object type table `0x00468630` ([objects.md](../../formats/tags/objects.md)) |
| Vehicles / palette | `+0x70` / `+0x78` | `0x54` / `0x28` | E, same |
| Equipment / palette | `+0x80` / `+0x88` | `0x38` / `0x28` | E, same |
| Weapons / palette | `+0x90` / `+0x98` | `0x54` / `0x28` | E, same |
| Machines / palette | `+0xa8` / `+0xb0` | `0x48` / `0x28` | E, same |
| Sound scenery / palette | `+0xd8` / `+0xe0` | `0x50` / `0x28` | E, same |
| Crates / palette | `+0x328` / `+0x330` | `0x4c` / `0x28` | E for `0x4c`; palette stride V |
| Device groups | `+0xa0` | `0x28` | V, the names on the disc's maps; C |
| Controls / palette | `+0xb8` / `+0xc0` | `0x44` / `0x28` | E, object type table `0x00468630` |
| Lights / palette | `+0xe8` / `+0xf0` | `0x6c` / `0x28` | V, palette indices and positions; C |
| Decals / palette | `+0x138` / `+0x140` | `0x10` / `0x8` | V, same; C |
| Creatures / palette | `+0x368` / `+0x370` | `0x34` / `0x28` | E, object type table `0x00468630` |
| Player starting locations | `+0x100` | `0x34` | **E**: `0x0014ef96` `imul eax,34h` on `[scnr+0x104]`; `0x0014bcb8` steps `0x34` |
| Netgame flags | `+0x118` | `0x20` | **E**: `0x0019cbcb`, `0x00241875` `shl eax,5` on `[scnr+0x11c]` |
| Netgame equipment | `+0x120` | `0x90` | E: `0x0015aeea` `(i*9)<<4` |
| Starting equipment | `+0x128` | `0x9c` | **E**: `0x0019efa6` `add ebx,9Ch` per entry of `[scnr+0x12c]` |

The three strides forge.md listed as "at most" (starting locations,
netgame flags, starting equipment) are now confirmed by engine loops.

## 2. Fields

Only these fields are typed. Every other byte of an element is kept as
read and is never written.

**Object placements** (scenery, vehicles, equipment, weapons, machines,
controls, sound scenery, crates, creatures) share a head, and a light has the same:

| Offset | Field | Type | Editable | Evidence |
|---|---|---|---|---|
| `+0x00` | palette index | i16, -1 = none | yes, -1 or a palette entry | V, C |
| `+0x02` | name index | i16 | no | C |
| `+0x04` | placement flags | u32 | yes (raw) | C |
| `+0x08` | position | 3 × f32 | yes | V ([live-art.md](../../live/live-server/art/live-art.md) machines; 99.8% inside the BSP bounds on disc), C |
| `+0x14` | rotation: yaw, pitch, roll (radians) | 3 × f32 | yes | V (live-art.md), C |
| `+0x20` | scale, 0 meaning 1 | f32 | yes, ≥ 0 | V (live-art.md), C |

A palette entry starts with an 8-byte tag reference: the group as a
little-endian FourCC, then the full salted tag ID. The rest is kept as
read, and is zero in an entry the editor adds ("Palettes" in section 6).

Every object placement on the disc also has a header the editor writes in
a new one and does not type: an ID no other placement has at `+0x28`, its
object type at `+0x2e` (zero is a biped), its source at `+0x2f` (1, the
editor) and -1 for no folder at `+0x32` (V, eleven retail multiplayer
maps).

**Creatures** (`crea`: animals, and other things no squad leads) are the head
and that header, and nothing more. No map on the disc places one, so nothing
here is checked against a retail row. The game's own table names the block, the
palette and the stride for the type, and places it with every other
object (`sim_objects::placement_respawn`). A flock makes its creatures itself
and places none here.

**Machines and controls** end in four fields: power group `+0x34` and
position group `+0x36` (i16, -1 or a device group; "Device groups" in
section 6), device flags `+0x38` u32 (starts open, starts off, changes
only once, position reversed, not usable from any side; E `0x001076e0`),
and the machine's (E `0x00115020`) or control's (C) own flags `+0x3c` u32.

**Device groups** (`0x28`): a name of 32 bytes, up to the first NUL, the
value it starts at `+0x20` f32 (0 off or closed, 1 on or open) and flags
`+0x24` u32 (bit 0 changes only once) (C).

**Sound scenery** has its reach after the head: volume type `+0x34` (0
sphere, 1 vertical cylinder), height `+0x38`, minimum and maximum distance
`+0x3c` and `+0x40`, inner and outer cone angle `+0x44` and `+0x48` in
radians, and outer cone gain `+0x4c` in dB. The sound build `0x0018cbc0`
reads each, and leaves the sound's own where one is not set (E).

**Lights** (`0x6c`) are not objects: their type and ID are zero, and an
object name that names one has no type (V). After the head come the light
type `+0x3c` (sphere, orthogonal, projective, pyramid), light flags
`+0x3e` (bit 0 the shape below and not the tag's), lightmap type `+0x40`,
target point `+0x4c`, width `+0x58`, height scale `+0x5c`, field of view
`+0x60`, falloff `+0x64` and cutoff `+0x68` (C). The two group fields are
-1 on every retail light (V) and read only.

**Decals** (`0x10`): palette index `+0x0`, yaw `+0x2` and pitch `+0x3`,
position `+0x4` (V, C). Yaw and pitch are signed bytes and say the way
into the surface: 127 is half a turn of yaw and a quarter turn of pitch
(V, [the note](../../formats/tags/notes/2026-12-27-decal-rows.md)). The
Properties panel shows and edits them in degrees
(`app::props::byte_degrees`), in the byte's steps of about 1.4 and 0.7.
The level document, the package and `scenario.get` and `scenario.set` have
the byte. A decal placed at the pointer, dropped or brushed takes both from
the surface it lands on (`Session::lay_on_surface`,
`tags::decal_rows::turn_onto`); one that is moved keeps the turn it has.

The game makes its decals from the structure's own rows and reads none of
the scenario's (V: a structure has a row for each scenario decal in it). A
save gives the structures the rows the scenario gained and takes those it
lost (`scenario-core`'s `save::decal_writes`,
[structure-bsp.md](../../formats/tags/structure-bsp.md#decals)).

**Player starting locations** (`0x34`): position `+0x00` (E `0x0023cec7`),
facing `+0x0c` f32 (E `0x0023cee1`), team `+0x10` i16 (V, C), player type
`+0x2c` i16 (E: `0x0014bcb0` and `0x001529d9` compare it with -1 and 1;
read-only here). No engine reader of `+0x12` to `+0x2b` was found, where
the public layout puts game types and spawn types (C): every load of the
block (`0x0014bcaa`, `0x0014ef90`, `0x0014f154`, `0x0014f3da`,
`0x0014f4c6`, `0x001526ad`, `0x001529ce`, `0x0023ceba`) reads only the
position, the facing or the player type, and the spawn chooser
`0x0014ef00` weighs every entry by position (E,
[notes](../../formats/rules/notes/2026-11-23-item-game-types.md)). Those bytes are
kept and not typed.

**Netgame flags** (`0x20`): position `+0x00` (E `0x0019cbce`..`0x0019cbd9`),
facing `+0x0c` (E `0x0019cf65`), type `+0x10` u16, team `+0x12` u16
(V, C) and identifier `+0x14` i16 (V: the teleporter channel; on every
retail map with teleporters a source pairs with the destinations of its
identifier, while the team is 8 or mixed). Flags `+0x16` u16 say which
flag or bomb setting of the game type uses the entry
(`map::scenario_layout::flag_rules`):

| Bit | Definition's name | Used when the setting is |
|---|---|---|
| 0 (1) | `multi_flag_bomb` | one for each team |
| 1 (2) | `single_flag_bomb` | a single one |
| 2 (4) | `neutral_flag_bomb` | a neutral one |

`0x00243b10` tests them for types 0 to 3 alone (flag and bomb spawns and
goals) and skips an entry that lacks the bit (E). They are not game types:
the type field says which game uses the entry. All 926 flags of the retail
multiplayer maps hold the same values (V):

| Type | Team | Flags |
|---|---|---|
| 0, 2: flag spawn, bomb spawn | 0 to 3 | 3 |
| 0, 2 | 8 (neutral) | 4 |
| 1, 3: flag goal, bomb goal | any | 7 |
| 4 and up | any | 0 |

A new flag gets the flags of its type and team, and a step that changes
either changes the flags with it, unless they were chosen by hand
(`Scenario::with_flag_rules`). Opening a map changes no flag.
`Scenario::left_out_flags` lists those of types 0 to 3 with no bit their
kind needs, and `Session::fix_left_out_flags` puts them in play in one
undo step.

**Netgame equipment** (`0x90`), all read in the spawner `0x0015aad0` and
its tick `0x0015ae70`:

| Offset | Field | Evidence |
|---|---|---|
| `+0x00` | flags (u32; bit 0 read at spawn) | E |
| `+0x04`..`+0x0b` | game types: four i16 slots, passed to the matcher `0x0015a090`; an entry whose slots do not match the running engine is skipped that tick (below) | E `0x0015af2b`..`0x0015af3a` |
| `+0x0e` | respawn time, i16; 0 = the collection's own (`itmc`/`vehc` `+8`) | E `0x0015ac6d` |
| `+0x10` | abandon limit, i16: the tick counts an object away from its spot and respawns past this | E `0x0015af7d`, `0x0015b020` |
| `+0x12` | respawn mode, i16: what starts the respawn countdown while the entry's object exists (below) | E `0x0015b05d` |
| `+0x14` | type byte: 0, 1..7, 8..9 pick the definition | E `0x0015b0ef` |
| `+0x40` | position | E `0x0015afa8`..`0x0015afbc` |
| `+0x4c` | orientation, 3 × f32 | E (offset); V |
| `+0x58` | item: tag reference, a collection or an object | E `0x0015ac83` |

**The matcher** `0x0015a090` takes the slots and the running engine's
code, slot `+0x00` of the engine's vtable (King of the Hill 0, CTF 1,
Slayer 2, Oddball 3, Juggernaut 7, Territories 8, Assault 9;
[engine-vtables](../../engine/notes/2026-11-21-engine-vtables.md)), and
returns the first slot that matches, or -1. On the script index, which
every multiplayer game runs on, the code is the kind of the running script
([forge-map-variants-games-ai.md](../../extensions/forge/forge-map-variants-games-ai.md),
"The kind of a script"). A slot matches when it equals
the code; when code and slot are each 1 or 9; when it is 12; or when it is
13 or 14 and the code is neither 1 nor 9. With no engine object only a
slot of 0 matches. Its only other caller is the starting equipment pass,
for the slots at its own `+0x04` (E; `map::scenario_layout::game_types`,
tested by `game_type_matcher_follows_the_engine_routine`).

**The respawn mode.** Each entry has a state of object, countdown and
abandon count (`[0x4e9ae8]+0x7dc`, 8 bytes an entry). The reset
`0x0015ad30`, called from `0x00157ae0`, deletes every entry's object and
sets each countdown to 1, so every entry whose slots match spawns at the
start whatever its mode. In the tick, an entry with no countdown running
and no object arms the countdown at once; with an object, mode 0 arms it
when the object is of type 2 to 4 with bit 0 or 1 of its byte `+0x12c`
set, or lies farther from the entry than the distance at `0x0045dbc0`;
mode 1 arms it when bit 2 of the object's byte `+0x10a` is set; any other
mode never arms it. The countdown is the respawn time (`0x0015ac50`)
scaled by the game options for the type byte (`0x0015b0ef`). When it runs
out the entry spawns again, deleting its old object first when flags bit
1 is set and the object is not a weapon (`0x0015b156`) (E).

The item may be retargeted to any tag in the map whose group is `itmc`,
`vehc`, or a placeable object group; the reference must name a tag that
exists with that group.

**Starting equipment** (`0x9c`): five tag references at `+0x3c + 8k`
(k = 0..4). The loop at `0x0019efe1` reads the ID half (`+0x40 + 8k`) and
rolls each with `collection_select`. Shown, not editable. Four game-type
slots at `+0x04` go to the same matcher (`0x0019ef8a`); the first entry
that matches is used (E). They are not typed here.

The spawn pass checks the game variant's loadout only after finding a
matching entry, so on a map with no entry players spawn unarmed in every game
type. A retail multiplayer map has one entry for every game type, whose first
reference is the SMG's collection. The new-map templates name the same one in
`multiplayer.starts_with`, and `starter_map::build::place` writes the entry
after clearing the base placements. Incursion sets
`multiplayer.variant_loadout` in `content/new-map/incursion.yaml` instead, and
its all-games entry has null collection references. The variant supplies starting equipment to players and late
joins independently of the pad's netgame equipment.

### Scenario tag inspection

The Tags panel reads the `0x3e0`-byte root through
`crates/formats/tag-defs-data/defs/scnr.txt`. It shows the placement and
palette fields above and the following labelled fields.

| Root offset | Labelled fields | Evidence |
|---|---|---|
| `+0x8`, `+0x10` | Sky references and scenario type | `scenario_edit::scene::skies_in` and [UI formats](../../formats/tags/ui.md) |
| `+0x48` | Object names, types and placement indices | `layout::OBJECT_NAMES` and §6 |
| `+0xe8`, `+0xf0` | Light-fixture palette index, name index, position and light reference | `h1_convert::convert::BASE_BLOCKS` |
| `+0x108`, `+0x130`, `+0x230` | Trigger volume name, parent object, directions, origin and extents. BSP-switch trigger volume, source and destination. Kill trigger volume | below, "Trigger volumes, kill triggers and BSP switches" |
| `+0x110` | Recording name, versions, ticks and stream | `h1_campaign::cutscenes::recordings_block` |
| `+0x1b0`–`+0x1c8`, `+0x238` | Script strings, definitions, globals, references and syntax nodes | [HaloScript layouts](../../formats/hs/haloscript.md) |
| `+0x208`, `+0x210` | HUD message reference, BSP region descriptor and paired BSP and lightmap references | `h1_campaign::scenario::FRESH_NULL_REFS` and [map formats](../../formats/map/map-format.md#bsp-and-lightmap-metadata) |
| `+0x250`, `+0x258`, `+0x378` | Background sound and sound environment palettes, decorator references | `h1_convert::ambience` and `h1_convert::convert::BASE_BLOCKS` |

### Trigger volumes, kill triggers and BSP switches

`scenario_edit::volumes` reads three root blocks to draw, pick and edit
them. The editor keeps them as its own block list
(`volumes::VolumeBlock`, held by `Scenario` beside the placement blocks),
not as `map::scenario_layout` blocks: Forge documents validate against
that layout, so a block added there changes what a Forge document may
hold.

| Block | Stride | Field | Meaning | Evidence |
|---|---|---|---|---|
| `+0x108` trigger volumes | `0x44` | `+0x0` | name, a string ID | S: `h1_campaign::scenario` writes the names the converted scripts look up |
| | | `+0x4` | parent object name index, i16, -1 for none | S: the game-side volume view (`agent::debug_views::debug_static`) draws a volume as world space only with -1 here |
| | | `+0xc`, `+0x18` | forward and up | S: `h1_convert::convert` and `h1_campaign::scenario` write Halo 1's frame there |
| | | `+0x24` | origin, a corner of the box | S: as above; `debug_static::box_edges` |
| | | `+0x30` | full lengths along forward, left (up × forward) and up | S: as above |
| `+0x230` kill triggers | `0x2` | `+0x0` | trigger volume index, i16 | S: `h1_campaign::scenario` (indices of the level's own volumes); `debug_static` |
| `+0x130` BSP switches | `0xe` | `+0x0`, `+0x2`, `+0x4` | trigger volume, source BSP, destination BSP, i16 each | S: `cli::live_geometry::bsp_switches`, `h1_campaign::scenario` |

The engine's own readers of these blocks have not been disassembled, so
every row is S. A volume with a parent object keeps its frame relative to
that object; the editor lists it and does not draw it.

Edits (`Session` in `session/volume_edit.rs`, the `Op::Volume*` commands
in `edit.rs`) follow the placement rules of §6:

- A trigger volume's frame is written whole: forward and up made unit
  and square, the size positive, every other byte of the entry kept.
  Kill trigger entries must name an existing volume.
- Removal swap-removes, and the kill triggers and BSP switches that named
  the moved last volume are repointed to its new slot in the same step.
  It is refused while a kill trigger or BSP switch names the volume (the
  refusal names them), and, in a map with compiled script nodes
  (`scnr+0x238` count), for a volume the map came with: script atoms
  name volumes by index, and the editor does not read the source atoms'
  types. A script compiled in Studio holds the volumes it names in place
  the same way (section 6, "Names").
- Adding appends, in place up to the source count and as a grown copy
  past it (saved with the other grown blocks, `Changes::tag_grown`).
- BSP switches are read only: what else refers to a switch by index has
  not been surveyed.
- A volume block that does not read, or overlaps another block, is drawn
  and not edited.

## 3. Edit model

- `Scenario::read` keeps each block's elements as raw bytes, plus a copy
  of the source bytes, and the scenario object names block (`scnr+0x48`,
  §6). A block may lie in the scenario's payload or, when this editor grew
  it, in ordinary metadata no tag owns; anywhere else the read fails.
- `Scenario::set(block, index, field, value)` validates and writes one
  field: editable only, finite floats, nonnegative scale, integers in
  range for the type, palette index -1 or inside the palette, tag
  references to tags that exist with the stated, accepted group.
- `Scenario::remove(block, index)` swap-removes an entry and repoints the
  object names (§6); `unremove` puts the count, both slots and the names
  back exactly. `Scenario::add(block, bytes)` appends one element;
  `new_entry(block, like, position)` makes one (a copy of `like`, or
  zeroed with the palette's first entry and name index -1) with its
  position set. A fresh object placement has its header (section 2) with
  an ID of its own, and a fresh device is in no device group. A fresh
  netgame flag has the flags of its kind. Fresh netgame and starting
  equipment is in every game type (slot 12) with null collection
  references: the zeros would mean King of the Hill alone and tag 0.
- `Scenario::palette_slot(tag)` says which palette entry places a tag, or
  which entry placing it adds (`Op::PaletteAdd`, section 6, "Palettes").
- `Op::ObjectName` and `Op::VolumeName` give a placement or a trigger
  volume the name scripts call it by, or take it off (section 6, "Names").
- `History` applies `Command`s (one or more `Op`s: set, remove, add) with
  undo and redo. A command that fails part-way is rolled back. Commands
  of field sets with the same merge key in a row (one drag, or typing
  into one field) are one undo step; `seal` ends a merge. Undo restores
  source values without validation, so a damaged source value comes back
  exactly.
- `Scenario::changes` compares current and source and returns `Changes`:
  - `patches`: one `(virtual address, bytes)` per contiguous run of
    changed bytes in blocks that still fit their source space, plus the
    root count of a block whose length changed. A removal leaves the old
    tail element's bytes in place as dead data.
  - `grown`: each block with more entries than its source, as a whole new
    copy.
  Undoing everything gives no changes.
- `save::write_patched` queues the patches through
  `MapEditor::patch_metadata`, appends each grown block with
  `MapEditor::append_metadata` and points its root `(count, address)`
  there, and streams the map; `MapEditor::write_to` grows the header sizes
  and recomputes the checksum at `+0x2d0`. `save::save_as` writes a
  sibling `.partial` file, syncs it and renames it over the destination,
  and refuses to write the source path.

Tests on an invented cache check that an unedited save is byte-identical,
that each editable field changes only its own bytes and the checksum, that
the result validates and reads back, the undo, merge and rollback rules,
that a removal writes only the slot, the count and the names, and that a
grown block changes only its root pair and the header sizes and lands
after the old end of the metadata.

## 4. The session

`scenario_edit::Session` holds the editor's state and every command, with
no UI; `h2studio`'s scenario tool (`crates/apps/studio`,
[editor.md](../../apps/studio/editor.md)) draws it:

```rust
pub fn new() -> Self
pub fn open(&mut self, source: MapSource) -> Result<()>   // a .map file, or a map inside an XISO
pub fn open_named(&mut self, source: MapSource, name: &str) -> Result<()>
pub fn set_data_root(&mut self, root: impl Into<PathBuf>) // packages in <root>/maps
pub fn save_package(&mut self, form: &PackageForm) -> Result<SavedPackage>
pub fn packages(&self) -> Vec<content::Package>          // for the open map
pub fn open_package(&mut self, dir: &str) -> Result<content::MapId>
pub fn open_disc(&mut self, iso: &Path) -> Result<()>     // fills the map list
pub fn is_dirty(&self) -> bool
pub fn save_as(&mut self, path: impl AsRef<Path>) -> Result<u64>
pub fn undo(&mut self) -> bool
pub fn redo(&mut self) -> bool
pub fn apply(&mut self, command: Command) -> Result<()>
pub fn remove_entry(&mut self, kind: BlockKind, index: usize) -> Result<()>
pub fn add_entry(&mut self, kind: BlockKind, like: Option<usize>) -> Result<usize>
pub fn remove_refusal(&self, kind: BlockKind) -> Option<&'static str>
pub fn add_refusal(&self, kind: BlockKind) -> Option<&'static str>
pub fn set_allow_growth(&mut self, allow: bool)
pub fn begin_gesture(&mut self)                           // a gizmo drag: one undo step
pub fn gesture_set(&mut self, position: Vec3, ypr: Vec3) -> Result<()>
pub fn end_gesture(&mut self)
pub fn gesture_scale(&mut self, scale: f32) -> Result<()>

// session/multi.rs: the multi-selection (the primary first)
pub fn selection(&self) -> Vec<(BlockKind, usize)>
pub fn toggle_select(&mut self, entry: (BlockKind, usize))
pub fn select_many(&mut self, entries: Vec<(BlockKind, usize)>)
pub fn shared_fields(&self) -> Vec<&'static FieldDef>
pub fn edit_selection(&mut self, field: &str, edit: FieldEdit, merge: u64) -> Result<usize>
pub fn remove_selection(&mut self) -> Result<usize>
pub fn duplicate_selection(&mut self) -> Result<Vec<(BlockKind, usize)>>
pub fn surface_hit(&self, ray: &Ray) -> Option<Vec3>
pub fn add_entry_at(&mut self, kind: BlockKind, like: Option<usize>, at: Vec3) -> Result<usize>
pub fn selection_sphere(&self) -> Option<(Vec3, f32)>
```

- **Outliner:** blocks, then entries labelled with the base name of their
  palette tag or item, read from the map's own tag names at run time.
  Delete and Duplicate act on the selection (all of it, when several are
  selected: delete removes from each block's end first so indices stay
  good; duplicate copies each in place); right-click an entry for
  Duplicate / Delete / Add new / Place a copy with the mouse, or a block
  header for Add new / Place new with the mouse. A new entry is a copy of
  the selected one (or zeroed with the palette's first item) placed at
  the camera focus, or where the cursor's ray meets the level
  (`surface_hit`, `add_entry_at`). Each is one undo step. A refused
  action is greyed out with its reason on hover.
- **Growth:** adding to a block that is full (as many entries as the
  source) grows it, out of the map's tag memory (§6, "Tag memory"). It is
  on by default and refused only when the map has no tag memory left.
  `set_allow_growth(false)` (the editor's **Edit > Allow growing full
  blocks**, on) turns it off, and then add works only in the room a
  removal made.
- **Inspector:** each typed field with its offset and evidence (hover);
  vectors and numbers as drag values, palette index and item as
  searchable pickers, flags as checkboxes. With several selected, the
  fields all of them have; an edit applies to each as one undo step
  (`edit_selection` with a `FieldEdit`: the whole value, one vector
  component, or one flag bit, keeping each entry's others).
- **Viewport:** the scenario's sky, the structure BSPs (through
  `tags::structure`), textured, the placed objects' models, and a glyph
  per placement, coloured by block (editor.md, "What the viewport
  shows"). Right button held: look, WASD/QE fly, wheel sets the speed;
  Alt+left drag orbits; middle drag pans; the wheel dollies; F frames.
  Click selects, Cmd/Ctrl+click adds; the selection's gizmo moves,
  rotates or scales it (`begin_gesture`, `gesture_set`, `gesture_scale`,
  `end_gesture`), the rest of the selection riding along, one drag being
  one undo step.

`render::Viewport` renders offscreen into its own colour and depth
textures; the editor registers the colour texture with Dear ImGui and
shows it as an image, so the viewport's pipelines are independent of the
UI's render pass. The math (camera, rays, picking, rotation) and the
renderer have unit and headless-GPU tests.

The BSP walk repeats `cli::live_geometry::bsp_triangles` in a few lines
(the CLI crate is a binary with many dependencies). Object models come
from `tags::object` (editor.md, "What the viewport shows").

### The level's own water

`Session::water` is the water the open map came with
(`scenario_core::water`), read with its structure. Water the editor lays
([water.md](../../apps/studio/water.md)) is not in it.

| Water | In the map | Read as |
|---|---|---|
| Open water | A BSP's first water definition (`sbsp +0x214`, `tags::ocean`): its height `+0x84`. The game draws it round the camera at that height, and not at all with the angle `+0x7c` zero or no shader ([display.md](../../engine/render-bridge/display.md), "The water end") | That height over the whole floor the BSP covers, and a `Body` of its own, `bsp:<structure checksum>:sea`, last of its BSP's. It covers where water comes to at that height, out to the horizon ([water.md](../../engine/native-render/water.md#the-open-sea)), and is no part of the structure (`part` is none) |
| Pools, lakes | Drawn parts whose shader's template is in a `water` folder | Their triangles, but for those steeper than 45 degrees: a waterfall is no surface |
| Each see-through one of those | The same parts of kind 4, in the order the structure draws them | A `Body`: the ID the game gives it (`bsp:<structure checksum>:<index>`), its shader's name, its middle and all its triangles. An imported Halo 3 level's are not among them: `in_packs` names the BSPs that have some, and only their packs have its IDs ([water.md](../../apps/studio/water.md#the-levels-own-water)) |

### Tool options

Open **Options** on the World toolbar. One set, held by the
app (`App::tool_options`, `viewport/placing.rs`), is read by the pointer
(`viewport/tools.rs`), the nudge keys (`ui/tool_options.rs`) and the
`tool.*` methods ([agent API](../../apps/studio/agent-api/agent-api-methods.md)), and the Game panel's
picture places through the same code as the viewport.

| Option | Default | Effect |
| --- | --- | --- |
| Nudge | 0.1 | World units one arrow, PgUp or PgDn press moves the selection |
| Angular nudge | 5 | Degrees one Shift press turns it |
| Gravity | off | A new or nudged entry rests on the first surface below it |
| Max nudge slope | 45 | With gravity, a nudge onto a steeper surface (degrees from flat) is refused |
| Snap to markers | off | A new entry within 1 unit of a placement's marker goes onto it, over gravity |
| Align to the surface (`ground_align`) | off | Snap to ground and a slide tilt a placement that turns to the surface's normal ([Snap to ground](../../apps/studio/editor-scenario.md#snap-to-ground-and-move-along-the-ground)) |
| Slide (`slide`) | off | A Move drag follows the surface under the pointer; Shift does it for one drag |
| Leans with slope (`lean`) | 0 | A fraction between upright (0) and the full slope (1). Switching Snap to normal on sets full tilt |
| Sinks in (`sink`) | 0 | Lower a placement by 0 to 1 world units. A marker snap or a Shift click on a Library piece keeps its height |
| Size (`piece_size`) | [1, 1] | Smallest and largest scale of a Library piece, each from 0.1 to 10 |
| Snap to normal | off | A new entry's pitch and roll tilt its up to the surface's normal; walls and ceilings leave it upright |
| Random yaw, pitch, roll | off | A new entry is turned by chance: yaw a full circle, pitch and roll within 15 degrees; `seed` repeats a run |
| Transparent geometry | on | Draw blended scene passes, including glass and water. Cut-out surfaces still draw. This view setting is also available through `view.layers`. |
| Readout | on | The strip below the picture shows the unsnapped surface hit and camera in X/Y/Z order, fly speed, selection count and viewport width × height in physical pixels. A dash marks an unavailable hit or camera |

| Keys | Move | With Shift |
| --- | --- | --- |
| Up, Down | Forward, back | Pitch up, down |
| Left, Right | Left, right | Yaw left, right |
| PgUp, PgDn | Up, down | Roll right, left |

A nudge or a placement with an option that turns it is one undo step.

## 5. How a patched map reaches the game

### In the edit target (the default)

Every tag change to a base map is an edit line in the edit target, a local
package under `<data>/packages/` (`app::edit_target`,
[studio-redesign.md](../../apps/studio/studio-redesign.md), "Editing a disc asset"), where
`<data>` is the runtime's data root (`h2studio --data`, default
`~/Library/Application Support/h2recomp/data`, as `h2 play`). **Save**
writes the package's files, the placements as a level document
([level-document.md](level-document.md)). With no package chosen it goes to Unsorted
(`scratch`); nothing asks, and there is no package form. A map package ([maps.md](../../formats/content/maps.md) §1,
§8) that **Open package...** lists, and that
`scenario_edit::package` writes, contains

- `manifest.toml`: `[base]` the disc map's name and SHA-256; one
  `[[patch]]`; `[result] geometry` (maps.md, "The geometry hash");
- the patch, base to current: PPF3 when the map kept its length, BPS
  when a block grew (§6);
- `preview.png` or `preview.jpg`, if given.

The status line and toolbar show the package's `MapId`. The disc and
the source map are read-only. At the next boot, the package gets its
own content path and appears under **Change Map > Mods** if there is
room in the list. The game applies the patch when it opens that path.
[Map selection](../../extensions/game/map-select.md#separate-slots-for-mods)

**Open package...** lists the packages for the open map in `<data>/maps`
(name, directory, `MapId`). Opening one resolves it over the disc's map
exactly as the runtime does and makes the result the unedited state, so
further edits extend it; it is refused while there are unsaved edits, as
switching maps is. Saving to the same directory replaces its patch with a
new one from the base to the current state, so a package always has one
layer. Saving to another existing directory is refused.

Tests (synthetic maps): the resolved package equals the edited map, PPF3
and BPS; manifest contents and a stable `MapId`; reopen, edit and save
again (one layer, both edits); image validation; `active.toml`; refusal
over unsaved edits. The ignored disc test `disc_package_round_trip` does
the same on the first multiplayer map of the owner's disc.

### As a whole `.map` (export)

Through a map override directory. Save the edited map under the disc's
file name in a directory of your choosing, and start the game with
`H2_MAP_DIR` naming that directory:

```sh
mkdir -p ~/h2-maps
# In the editor: Save as ~/h2-maps/ascension.map (the disc's name; `h2 maps` lists them)
H2_MAP_DIR=~/h2-maps h2 play
```

The game then reads `D:\maps\ascension.map` from that file instead of the
disc: its bytes, its size, and its size in listings of `D:\maps`. Every
other file, and every map without an edited copy, still comes from the
disc. Names match in any case. Stderr says once per map which file was
used (`map override: maps\ascension.map from ...`), or why one was
refused. A refused or missing file is a warning, never a failure: the
disc's map is used. Remove the file (or unset `H2_MAP_DIR`) to go back to
the retail map. The disc image is never touched.
[storage.md](../../runtime/vfs/storage.md) "Map overrides" has the backend's rules.

The header checksum is checked by the cache copy path (`0x2141f0`,
[map-format.md](../../formats/map/map-format.md), [cache-slots.md](../../runtime/cache-slots.md)); the
writer repairs it, so a patched map passes that check, and the copy reads
the override like any disc file. Multiplayer and campaign maps (and the
main menu) are copied into cache slots 2-5 on N:, which is emptied on
every boot, so an edit is always copied afresh. `shared.map` and
`single_player_shared.map` go to slots 0 and 1 on Z:, which persists; the
cache reuses a slot whose header names the same `d:\maps\...` path
without comparing contents, so an override of those two takes effect only
after Z:'s cache files are removed. The scenario editor never edits them.

The cache dependency identities and the build string are passed through
unchanged. Multiplayer peers must all load the same bytes; that is the
problem `MapId` solves ([maps.md](../../formats/content/maps.md) section 5).

## 6. Adding and removing entries

### What refers to entries by index

Read in the XBE (**E**) unless marked:

- **Scenario object names** (`scnr+0x48`, stride `0x24`, at most
  [2,048](../../engine/sim-objects/object-update.md#object-names); 640 on
  an Xbox: `cmp ax,280h` at `0x000bb765` and five other lookups). `object_create`
  by name (`0x000bb670`, stride from `lea ecx,[eax+eax*8]` at
  `0x000bb702`) reads the object type (i16 `+0x20`, an index into the
  type table `0x00468630`) and the placement index (i16 `+0x22`); -1
  creates nothing (`0x000bb716`). So names point at placements by index.
  The placement's own `+0x02` points the other way, at its name, and
  moves with the element. HaloScript and the runtime keep name indices,
  not placement indices (`0x0011c380`, `0x0029fd80`, `0x0020a130`).
- The placement's object ID (`+0x28`) is matched by value
  (`0x000bf760`), not by index. New scenery rows each take the lowest free
  ID (`scenario/object_ids.rs`), several in one command included. A
  placement copied with Duplicate or placed at the cursor also gets
  its own ID and starts without a scenario object name.
- Runtime objects keep their placement index (`+0x1a`) and the
  placement's object ID (type `+0xaa`, source `+0xab`); the re-create pass
  `0x000d5640` rebuilds its mask from them each time it runs (see "Object
  placement limits" below). Network object creation sends a placement
  index (`0x000a73b0`), bounds checked against the client's own count.
  Both are fine when every peer loads the same map.
- Player starting locations (`0x0014ef90`, `0x0014bcb0`), netgame flags
  (`0x0019ec40`, results cached per game at `[0x4e9ae8]+0xafc`), netgame
  equipment (`0x0015aad0`, `0x0015ae70`) and starting equipment
  (`0x0019ef64`) are walked from 0 to count; no tag field stores an
  index into them. The netgame equipment index travels as an i8 on the
  spawned object (`0x0015ac15`), rebuilt per game. Ties between starting
  locations go to the lower index, and the first matching starting
  equipment entry wins, so order can matter (S).
- Not disassembled: the AI, device-group and trigger-volume readers. In
  the public layout they hold name or palette indices, or the reference
  runs from the placement to them (S). Kill triggers, BSP switches and
  script atoms name trigger volumes by index (S, see "Trigger volumes,
  kill triggers and BSP switches"), so a volume's removal follows the
  rules there.

### Remove

Every block allows removal. The last element moves into the removed slot
and the count drops (two fixed-size patches; the old tail stays as dead
data). For object placements the names are repointed in the same edit:
the name that named the last placement (same type) now names the slot it
moved to, and a name that named the removed placement now names nothing
(-1, which `object_create` skips). The inspector says when a placement is
named. Undo restores the count, both slots and the names byte for byte.

### Add

New entries are appended. While a block has no more entries than its
source (after a removal), they are written in place. Past that the block
grows: the save appends a full copy of the block to the ordinary
metadata (`MapEditor::append_metadata`, [map-format.md](../../formats/map/map-format.md)
"Growing the metadata") and points the root `(count, address)` at it.
The old elements stay where they were, unreferenced.

Entry limits, enforced on add, are `map::limits::Limits::ENGINE`
(`BlockDef::max_count`): object placements per object type (see "Object
placement limits"), and netgame equipment 255: retail's runtime array is
cleared for 100 entries (`0x0015acf4`) and its loops do not check, and
this engine sizes the array by the limit
([netgame-equipment.md](../../engine/engine/netgame-equipment.md)). No
limit was found for starting locations, netgame flags or starting
equipment.

`Scenario::add` refuses an entry past the limit naming the
block and the limit (`refused: the Netgame equipment block is at the
engine's entry limit (255 entries)`). Studio's place tools, the agent's
`world.placement.edit`, Forge's budgets and the Halo 3 converter read the
same `max_count`. An Xbox export refuses a count past
`Limits::RETAIL` (`tags::cache_export`).

### Palettes

A tag the map holds can be placed whether or not a palette lists it.
`Scenario::palette_slot` (`scenario/palette.rs`) finds the entry that
lists the tag, else the block whose palette takes the tag's group and the
entry it needs. The placing command then starts with `Op::PaletteAdd`, so
the entry and the placement are one undo step. A viewport drop and
`place.scatter` both place this way.

Placements name palette entries by index, so entries are only appended,
and only an undo takes one off. The save appends the whole palette to the
metadata and points the root pair at it, as for a block that grew; it
needs the same tag memory and the same **Allow growing full blocks**
setting. No engine limit on a palette's length is known. A placement's
index is 16 bits, so the editor refuses a 32,769th entry. No game has
loaded a map with a grown palette.

A tag another map holds is copied into the open map's package first
([studio-redesign.md](../../apps/studio/studio-redesign.md), "Drag and
drop"); from then on it is placed as above.

A package can also add the tag, which the map then has once it is built.
`Scenario::expect_tag` names such a tag to come, and it is placed, undone
and saved in the level document like any other:

| | A placement of a tag to come |
|---|---|
| level document | written, by the tag's path. Opening it needs the tag expected again |
| map (`save_as`, `write_patched`) | refused, naming the tag |
| play copy (`save_preview`) | in, with its tag built into the copy, when `Scenario::set_play_tags` says what builds it. Else left out with its palette entry, so the rest plays (`Scenario::playable`) |

Its ID counts up from `0xffff0000` and never reaches a file. A netgame
item or a starting item names its tag itself, with no palette, and the
same holds for it.

A palette keeps the entry of a tag to come that nothing places any more,
since placements name entries by their place. The level document leaves
such an entry out at the end of the list, and else lists another of the
palette's tags there (`Scenario::listed_palette`), so no build is asked
for the tag.

### Device groups

A device group is a value from 0 to 1 that devices share. A machine or
control names one as its power, one as its position, or neither (-1), by
index. `scenario/devices.rs` keeps the index right:

- A device takes only a group the level has.
- A group a device names is not removed, and the refusal names the device.
- Removing a group moves the last one to its slot. The devices of the one
  that moved follow, in the same undo step.
- A group a compiled script names stays where it is, as does one that came
  with a map that has scripts.

`Op::Add`, `Op::Remove` and `Op::Set` edit a group as any row, and
`Op::ObjectName` names it ("Names").

### Names

Scripts name objects, trigger volumes, squads, squad groups, device groups
and recordings. The compiled script holds the thing's index, never its text
(`NameKind::script_value`, V in
[scripts.md](../../games/h1/campaign/scripts.md), "Step 4"):

| Kind | Where the name is | A literal's data |
|---|---|---|
| Object | the object names block (`+0x48`), and the placement's `+0x02` points back at the entry | `0xffff0000 \| entry` |
| Trigger volume | a string ID at the volume's `+0x0` | the volume's index |
| Squad | 32 bytes at the squad's `+0x0` | the squad's index |
| Squad group | 32 bytes at the group's `+0x0` | `0x40000000 \| group` |
| Device group | 32 bytes at the group's `+0x0` | `(0xe564 + group) << 16 \| group` |
| Recording | 32 bytes at the recording's `+0x0` | the recording's index |

`scenario/names.rs` adds, changes and looks them up:

- **Rename** writes the text in the entry the placement already has, so
  scripts compiled before still find the object.
- **Name an object that has none** appends an entry, up to the 2,048 the
  engine reads. It takes an entry with that text that names nothing,
  when there is one.
- **Take a name off** leaves its entry in the block, naming nothing (-1):
  removing it would move the entries scripts hold by index.
- **Name a volume** uses the map's own string when its table has the text.
  Otherwise the save adds the string after the tag editor's, and only when
  a volume still uses it.
- **Squads and groups** are named through the encounters
  ([encounters.md](encounters.md)).
- **A device group's** name is written in its row. A copy of a group has
  none.
- **A recording's** name comes with a take
  ([rich-editors.md](../../apps/studio/rich-editors.md#recordings)). The
  level's document says it (`RecordingsDoc::names`).

A name is unique among its kind, ignoring case; squads and groups are one
kind, since one script type (`ai`) names both. It is ASCII with no space,
bracket, quote or semicolon, at most 31 characters (127 for a volume),
and not `none`, `true` or `false`. A map's own names are kept as they
are, repeats included.

`Scenario::script_value(type, token)` answers the script compiler
(`hs::Options::resolve`) from the names as they are. It answers nothing
for a name two things share, one that names nothing, or an object of
another type than the literal's (`weapon_name` takes weapons only).
`Session::set_script_uses` holds the volumes, squads and device groups the
scripts compiled in Studio name: none is removed, or moved to another index by a
removal, until the script stops naming it. An undo or redo that would do
either, or leave a name a script holds with no object, is refused and says
to undo or change the script first (`History::step_refusal`). The scripts
keep their own undo steps; one that would bring back a script naming a
thing the level has lost since is refused too.

Not covered: a squad's starting locations. Their value is known
(`0xc0000000 | squad << 16 | location`), but not how a script spells one,
so only one the map's scripts already spell compiles. When its squad gets
another name with `names.set` and `update_scripts`, the scripts say
`<new name>/<location>` and the package keeps them
(`workspace::level_scripts::compile`). No game has loaded
a map with a name added here.

The agent API is `names.list` and `names.set`
([agent-api-pairing.md](../../apps/studio/agent-api/agent-api-pairing.md)).
No panel sets an object's or a volume's name.

### Object placement limits

| Type | Retail (`0x0044074c`) | This engine (`Limits::ENGINE`) | What holds the engine's |
|---|---:|---:|---|
| biped | 128 | 8,192 | 13-bit network index |
| vehicle | 256 | 8,192 | 13-bit network index |
| weapon | 128 | 32,767 | signed-word index |
| equipment | 256 | 32,767 | signed-word index |
| scenery | 2,000 | 32,767 | signed-word index |
| machine | 400 | 8,192 | 13-bit network index |
| control | 100 | 32,767 | signed-word index |
| light fixture | 500 | 32,767 | signed-word index |
| sound scenery | 256 | 32,767 | signed-word index |
| crate | 1,024 | 8,192 | 13-bit network index |
| creature | 128 | 8,192 | 13-bit network index |

Garbage and projectiles have no placement block (their descriptors at
`0x00468630` hold -1 at `+0xa`). The editor's blocks are nine of these
(scenery, vehicles, equipment, weapons, machines, controls, sound scenery,
crates, creatures).

**Retail's mask (E).** `0x000d5640` (called at the game's start
`0x0006af26`, the round reset `0x0015a084` and `0x000d4e51`) gives each
type with a block the table's count of bits in one mask on its stack
(`0xa2` dwords, 5,176 bits used): bipeds from bit 0, vehicles 128, weapons
384, equipment 512, scenery 768, machines 2768, controls 3168, light
fixtures 3268, sound scenery 3768, crates 4024, creatures 5048. Every live
object whose source byte (`+0xab`) is 0 or 1 sets bit `first[+0xaa] +
(i16)[+0x1a]`, unchecked; the pass then makes each unnamed placement
whose bit is clear. A block past its count spills into the next type's
bits (vehicle 280 hides weapon 24), and past the mask into the frame.
`0x000d5060` writes the index into the object only for bipeds, vehicles,
machines, crates and creatures (`0x1883`); a placed object of another
type has -1 there and marks the last slot of the type before its own.

**This engine.** `OBJECT_PLACEMENTS_RESPAWN` is a typed entry
(`sim_bridge::sim_placement_respawn` over
`sim_objects::placement_respawn`): each type gets `Limits::RETAIL`'s
count of bits or its block's count, whichever is more, so a map within
retail's limits gets retail's layout bit for bit, -1 marks included, and
a larger block keeps its own bits. A bit outside the mask (an index of -1
on a biped, which retail writes into the creatures' first bit) is
dropped. The mask lives in the call; no other function, global or
checkpoint reads it.

**What caps a type.** The placement index is a signed word everywhere it
is kept: the object's `+0x1a`, a scenario object name's `+0x22`, and the
create pass `0x000d5560`, which counts placements in a word (`movsx
ebx,ax` at `0x000d5617`) and would turn negative at 32,768. For the
`0x1883` types the network object creation (`0x0009d280` copies
`+0x1a`) writes the index in 13 bits (`0x000a66e0`, a log past `0x2000`
at `0x000a66bc`) and the client reads 13 (`0x000a6862`), so placement
8,192 would arrive as placement 0. Readers of the index besides the
pass: `0x000d4e60` (through `0x000d5260`, bounded by the block's count)
and `0x0009d280`.

**Tag memory.** The loader (`0x1228f0`) places the metadata at
`base + (+0x1c) - (+0x18)`, so growing both by the same amount keeps every
tag where it was. It allocates `+0x1c` from the low end of the physical
arena (retail's `0x12b400` arena of `0x30e4000` bytes at `0x61000`, grown by
`map::arena::GROWTH`, 32 MiB, [map-format.md](../../formats/map/map-format.md#the-tag-arena)) and
fails only when that crosses the arena's high cursor (`0x12296c`). After the
load, `0x12c1e0` gives every page still free to one pool (handed to
`0x13d8b0`, probably the texture and geometry cache, S). Growth comes out of
that pool, so the arena's growth (`map::arena::GROWTH`) is the headroom:
`map::writer::max_metadata_size(cache_type)` is the largest `+0x1c` any
retail map of the type has plus that growth, which keeps the pool at least
retail's worst case. The budget follows the setting: raising `GROWTH` raises
`TagMemory::limit` with it. The runtime reserves the grown arena, so a map
whose `+0x1c` is under that bound loads without a reload step.

The session holds that budget ([`Session::tag_memory`], [`TagMemory`]): the
limit for the map's type, the map's `+0x1c` as opened, and what the edits
append (`Changes::appended_bytes`: a copy of each grown block, tag move and
string, rounded to a page). Growing is on by default and is refused only
when the copy does not fit in what is left:

| Edit | Checked |
|---|---|
| Add, duplicate, paste, scatter, volume add, BSP link | before (`add_refusal`, `kind_growth_refusal`), and after in `Session::apply`, which undoes an op that overran |
| Encounters edits (Fill, order areas, add squad), data resize | after, in `Session::apply` |
| Tag editor, recordings and script growth | the setter puts the old state back when the new one overruns |
| Redo | undone again when other growth has used the room since |

Past the budget the message is `GROWTH_REFUSAL` ("the map is out of tag
memory"); with Edit > Allow growing full blocks turned off by the owner it is
`GROWTH_OFF`. Nothing waits for a reload: a grown block is part of the
edited map's metadata and reaches the game the way every other edit does
(section 5). The save still checks the writer's bound
(`MapEditor::append_metadata`), so a map can never be written past it.

The disc test `disc_add_and_remove_round_trip` (ignored by default) adds
a netgame equipment entry and removes a weapon on every multiplayer map,
saves to memory, and re-reads the result with `map` (checksum valid),
`tags::DecodedTag` (scenario) and this crate; only the header sizes, the
checksum, the patches and the block pair differ from the source. On the
owner's disc 11 maps grew and waterworks was refused at the bound.

Forge's kit ([forge-design.md](../../extensions/forge/forge-design.md), "The kit")
reserves spare entries at build time for the same reason: a block cannot
grow in guest memory after the load.

## 7. Open questions

- Netgame flag type and team, and starting-location team, rest on V and
  C only; an engine read would make them E.
- The placement head beyond scale (`+0x24` onward: transform flags, BSP
  policy, unique ID, editor folder in the public layout) is preserved but
  not typed.
- What the object bits that arm a respawn mode's countdown mean (byte
  `+0x12c` bits 0 and 1 for mode 0, byte `+0x10a` bit 2 for mode 1; where
  each is set is in
  [notes/2026-11-26-forge-loose-ends.md](../../extensions/forge/notes/2026-11-26-forge-loose-ends.md)),
  and what the netgame equipment flags' bit 0 does at spawn.
- The AI, device-group and trigger-volume readers have not been checked
  for placement indices (§6, S).
- The trigger volume, kill trigger and BSP switch layouts rest on this
  repository's writers and the game-side volume view, not on the
  engine's readers (§2, "Trigger volumes, kill triggers and BSP
  switches").
- Whether the pool `0x13d8b0` runs well when a map uses all of the
  growth headroom (§6, "Tag memory"). `memory.tags`' `pool` (`refused`,
  `peak_resident_pages`) on a map at the bound would settle it.
- A campaign checkpoint saved before an edit holds runtime placement
  indices that a removal invalidates; only fresh loads are safe.
