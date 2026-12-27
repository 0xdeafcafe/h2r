# The typed tag store

Status: Partly built. The store, the generator, the guest source, the invalidation, the ratchet and the first read sites exist; `bipd`, `eqip` and `proj` records, the `.map` source and most read sites are open (see Migration).
Code: `crates/engine/sim-tags/src/lib.rs` (`TagBytes`, `TagStore`), `crates/engine/sim-tags/src/formats.rs` (the loaded map's format table), `crates/formats/tags/src/rustgen.rs` (the generator). Tests: `crates/engine/sim-tags/src/tests.rs`, `crates/engine/sim-tags/tests/raw_tag_sites.rs`.
Switch: none.

The [tag definitions](../../formats/tags/tag-definitions.md) supply field
names and offsets for both decoded records and live guest views. The
store caches records by tag index. Dropping it leaves results unchanged.
Kernels that need guest addresses or depend on read order use live views.

```text
defs/*.txt ──cargo xtask tags-gen──> sim-tags/src/generated.rs  (records + views)
                                              │
 guest memory ──GuestTags : TagBytes──┐       ▼
 .map file   ──(later) : TagBytes─────┴──> TagStore ──get::<T>(tag)──> Arc<T>
                                              ▲
            epoch bump: drop all ─────────────┤
            TagWrite: drop + decode one ──────┘
```

## How it works

`sim_tags::generated::layout` gives kernels typed offsets inside the
retail record. A reference gives its datum and a block gives its count
and first-element address. `rustgen::GUEST_VIEWS` adds views of tag groups
and shared layers such as `devi` without decoders or store dispatch.
`GUEST_BLOCKS` selects which of their block elements get views of their own.

A named `data` field in a live-only
view exposes the byte length and the address of the payload. For example,
`VrtxPrograms::COMPILED_SHADER_SIZE` and `COMPILED_SHADER` come from
one field in `vrtx.txt`. A `raw` field exposes a 32-bit resource word
in a live view. The streaming request uses the address of
`SbspClusters::BLOCK_RAW`.

The two binocular sound references in `matg` stay reserved in the
editor. The executable reads their datum words at `0xc5bd9` and
`0xc5bd1` even though the cache leaves them null. The generator checks
the eight-byte storage of each `GUEST_RESERVED_REFERENCES` entry before
exposing its datum to the live view.

`GUEST_RESERVED_WORDS` exposes
the compiled `spas` implementation flags at `0x3c4c8` and the runtime
BSP pointer in `sbsp` instance physics. It also exposes the two `effe`
emitter masks and the `PRTM` mesh cache state. These fields stay
read-only in the editor.

The generator flattens embedded records at their byte offsets. When a
record embeds the same type several times, each instance keeps its field
name as a prefix, as in `MULTISPHERE_2_NUMBER_OF_SPHERES`. A group field
that shares a name with an inherited field takes the group prefix,
as in `Proj::PROJ_FLAGS` alongside `Proj::FLAGS`.

If two definitions share an offset, the first one supplies the accessor.
A name that still identifies two distinct offsets stops generation.

| Part | Where | Does |
|---|---|---|
| Definitions | `crates/formats/tag-defs-data/defs/*.txt` | Name every field of a group; mark fields the game writes `runtime=1` |
| Generator | `tags::rustgen::generate`, run by `cargo xtask tags-gen` through `crates/formats/tags/examples/tags_gen.rs` | Writes `sim-tags/src/generated.rs` |
| Structs | `sim_tags::generated` | One struct per group root, shared layer (`Obje`, `Item`, `Unit`), block element and embedded struct, each with `Decode` |
| Guest views | `sim_tags::generated::layout` | One `guest_layout::layout!` per struct, the fields inside the retail tag only: a reference is its datum, a block its `X_COUNT` and first-element address `X`, an embedded struct's fields at their place. Kernels that read a definition where the game left it name its fields through these ([kernel-style.md](../sim-objects/kernel-style.md)) |
| Source | `sim_tags::TagBytes` | `tag_count`, `locate(index)` (datum, group, address), `read(at, buf)` |
| Guest source | `sim_objects::defs::GuestTags` | Reads the tag index at `[0x4e3b44]` and its header at `[0x547f00]` |
| Store | `sim_tags::TagStore` | Decodes by tag index, one record per type asked for, checks the datum's salt |
| Process store | `sim_bridge::tag_store` | One `TagStore` behind a `Mutex`, keyed to `sim_core::epoch::SIM` |

**Generated types.** Blocks become `Vec<T>`, references `TagRef<G>` and
string IDs `StringId`. A reference with one group uses that group as
`G`, otherwise it uses `AnyGroup`. Flags and enums retain their integer
width.

The decoded records omit `unknown`, `pad`, `raw`, `rawsize`, `bsp` and `data` fields and names ending in `_<offset>` ([tag-definitions.md](../../formats/tags/tag-definitions.md), "Rules"). The mapping table is in the module doc of `rustgen.rs`.

**Records.** A group root (`Weap`) is a record of its group. A shared layer (`Obje`, `Item`, `Unit`) is a record that takes a tag of any group, because every tag of `bipd`, `vehi`, `weap`, `eqip` and `proj` starts with one. A layer's reader asks `TagStore::get::<Unit>(tag)`; it does not need the group's whole record.

**Decode.** `Decode::decode` reads the element in one `TagBytes::read`, then each field little-endian from the buffer. A block reads its count (`i32`) and address, then each element. A count of zero or less, or a null address, is an empty block; a count over `1 << 20` is `Fault::Count`. A read that faults is an error, never a default.

**Engine extensions.** A group with an engine extension (`vehi`, [tag-definitions.md](../../formats/tags/tag-definitions.md), "Engine extensions") decodes through `read::extended`. A tag in Halo 3's format (`TagBytes::format_at`, below) has the whole root and reads it, a fault included; any other reads the retail root and zeros for the extension. A retail root is followed by whatever lies after it, so the bytes there are never read for it.

**Source formats.** A converted Halo 1 or Halo 3 tag keeps its Halo 2 group and carries a format marker ([source-formats.md](../../formats/tags/source-formats.md)). A built map has none: the image a store level is built into keeps a format table by datum in its entry (`ImageEntry::formats`, from `tag_repo_build::build::format_table`). The boot records it with the image (`game_core::sandbox::Built::formats`), and each game start installs the loaded map's table (`game_core::loaded_map::republish` into `sim_tags::formats::install`, through `sim_bridge::tag_store::install_formats`); a map served from its own file has a tag under `halo1\` or `halo3\` in that game's format, by its path (`loaded_map::carry`), and every other in Halo 2's. A reader asks `sim_tags::formats::of(datum)`; `TagBytes::format_at(address)` finds the tag the index places at an address and asks the same.

```text
store tag (H2TG flags: format) ──build──> image + entry.formats {datum: halo3}
                                                    │ on_served
                                                    ▼
                         game start ──> sim_tags::formats::install(table)
                                                    │
        read::extended, sim_vehicle::game_behaviour ──┴── formats::of(datum)
```

## Interfaces

| Call | Used by | Notes |
|---|---|---|
| `TagStore::get::<T>(src, epoch, tag)` | `sim_bridge::tag_store::record` | Lazy; `None` for a tag that does not resolve, a stale salt, a slot past the count, no data or the wrong group |
| `TagStore::load_all(src, epoch, groups)` | `sim_bridge::tag_store::load_all` | Eager, for `generated::SIM_GROUPS`; one bad tag is the error. `tags::rustgen::LAZY_GROUPS` (`hlmt`, `jpt!`: the Halo 3 damage extensions and, for `hlmt`, the level-of-detail distances; `mode`, `shad`: a model's materials and shader parameters) have records for `get` and are not in the list |
| `TagStore::written(src, epoch, tag)` | `game::hot_glue::tag_written` through `sim_bridge::tag_store::written` | After `edit.set`, `edit.batch` and a revert |
| `scene_extract::tags::tag_view::<T>(read, datum)` | HUD, fog and effect materials | Uses the unsigned low slot, rejects address overflow and leaves null handling to the caller |
| `scene_extract::tags::bitmap_element(read, datum, index)` | Fog ramp | Mirrors `0x00137550`, including the signed index and wrapping image address |
| `scene_extract::tags::record::<T>(mem, datum)` | `layout::nearby_casters` (`obje` shadow policy, `obje` model, `hlmt` level-of-detail distances) | Reads through the store `GuestRead::with_tag_store` gives (the frame step's is `sim_bridge::tag_store::with_shared`); a memory that gives none decodes afresh per call |
| `sim_bridge::tag_store::record_in::<Mode>` and `::<Shad>` | `render_bridge::native_lights::glow::read_model` | A model's materials and each shader's first parameter, for the glow lights |
| `formats::install(table)`, `formats::of(datum)` | `game_core::loaded_map` (install), `read::extended`, `sim_bridge::sim_vehicle` | The loaded map's format table; a tag it does not hold is Halo 2's |
| `sim_objects::Def::live` | `bounds::update` | Reads the unsigned slot's `layout::Obje` view directly, preserving the guest lookup and conditional field reads |

## Rules and limits

- **Invalidation.** An epoch bump (map load, revert `0x123f60`, restore `0x124380`, snapshot load) drops every record on the next call. A `hot_tags::TagWrite` drops that tag's records and decodes its group's record again; its layers decode when next asked for. A write to a tag the store does not hold costs nothing.
- **Runtime fields.** A field the game writes while it plays is marked `runtime=1` in the `.txt` (`FieldDef::runtime`, `tags::defs`), with its evidence in the line's meaning text. The generator skips it, so a decoded copy never holds a stale value. None is marked yet: the migrated fields are tag data the game only reads.
- **Names with evidence.** A field the simulation reads is named in the `.txt` with the disassembly address that reads it, as **E** evidence. The first set is in `unit.txt` and `obje.txt` (`0x000c49b0`, `0x000c5eb0`, `0x000c48f0`, `0x000c6990`, `0x000d1080`, `0x000c60c0`, `0x000bdef0`).
- **Stops by name.** A tag that is not the group a reader needs, or a seat past the block, stops with the tag and the type (`UnitCalls::record`, `vehicle_seat`); retail reads whatever lies there.
- **Generated file.** `generated_file_is_current` fails when `generated.rs` differs from `tags::rustgen`'s output. Run `cargo xtask tags-gen` after changing a definition; `cargo xtask tags-gen --check` only says whether it is stale.
- **Ratchet.** `raw_tag_reads_do_not_grow` reports the file and line of any `tag_data(` call under `crates/engine/*/src`, excluding `sim-tags` and `tests.rs` modules gated on `#[cfg(test)]`. This checks the old helper only. Live views still use guest addresses and `entry_layout::data_field`.
- **Layer boundaries.** `sim-tags` uses `sim-core` for epochs, `tags` for `TagFormat` and `FormatTable`, and `guest-layout` for typed field offsets. The bridge crates implement `TagBytes`.

## Migration

| Step | State |
|---|---|
| `obje`, `item`, `unit` layers, `vehi` seats and powered seats, `weap` flags | Generated |
| `bipd`, `eqip`, `proj` roots | In `SIM_GROUPS`; first read sites open |
| Object bounds | Live `Obje` fields |
| `guest_layout::ObjectDefinition` deleted | Built |
| `sim_units.rs`: seat flags, seat control, weapon and unit flags, powered seats, control gains, aim rates | On the store |
| `sim_units.rs`: boost ramp | Live fields shared by `Bipd` and `Vehi`, with compile-time checks that all four offsets agree |
| `sim_units.rs`: zoom | `read_zoom_sound` reads the requested sound from `Weap` or the globals' `MatgPlayerInformation` |
| `sim_units.rs` animation markers | `Jmad` supplies the graph address. `JmadAnimations` supplies the event list. The first matching `JmadAnimationsFrameEvents` row gives the signed frame. |
| `sim_glass.rs`: the damage packet's `jpt!` (bounds, damage names, radius, falloff) | On the store |
| `sim_glass.rs` | `Bsdt` and `BsdtParticleEffects` keep the entry address that shatter passes to `0x173fd0` |
| `sim_decal_build` | `Deca` and `Bitm` views read the root and sprite fields one guest word at a time |
| `sim_objects::creature` | The host resolves the body's definition as a live `Crea` view |
| `render_bridge::pass_setup` | `0x0001c2e0` takes the function pointer from the live `VrtxPrograms` element. Program -1 selects the built-in table. |
| `native_render::effect_material` | The material reader validates the group, datum, program index and byte count. It reads input streams from the same validated element. |
| `render_bridge::water_end::ocean` | Live `Shad`, `Prt3`, `PRTM`, `Stem` and `Spas` views select the pass. `Bitm` supplies the image array as the cache stamps it. |
| `scene_extract::hud` | `Weap` gives the two scope fractions and `Nhdt` gives the widget blocks. `GuestBitmap::from_tag` resolves the live `Bitm` for the sprite walk. Emblems read `MatgProfileColors`. |
| `render_bridge::native_hud::ui_overlay` | `Scnr` selects the `MatgInterface` reference. `Wgtz` and `Wigl` supply the shared UI settings, `Unic` the language ranges and `MatgRasterizerData` the meter bitmap. |
| `sim-objects` biped jump, airborne movement, state 3, ground probe and physics input | Live `Bipd` fields. Jump uses `MatgPlayerInformation::STUN_TURNING_PENALTY` at `0xe47fe` |
| `biped/post/update.rs` object contacts | The contact key uses the collision bytes of the `Hlmt` region and permutation selected by the packed hit |
| `biped/update.rs`, `unit_update/anim.rs` | `Unit`, `Bipd`, `VehiSeats` and `JmadAnimations` keep fields live across animation and seat calls. |
| `biped/local_pose.rs` | `Obje` selects the model. `HlmtNodes` supplies the parent of each selected node. |
| Biped ground probes and item contacts | `MatgFallingDamage` supplies the damage and velocity. `Sbsp` views resolve the instance physics, surface flags and material. |
| `sim_item.rs` | `item::Definition::read` reads the flags, predicted bitmap count and detonation references from the shared `Item` layer. |
| `engine::sim_native` marker, unit layers and object functions | `Obje` selects the model and exposes the function list. `Hlmt` supplies the render model and variant count. Each lookup keeps the table loaded by its caller. |
| `engine::graph_clips` and `sim_native::graph` | `JmadInheritance` and `JmadAnimations` supply the signed parent and clip lookups. The preload reads the low byte of `JmadDataResources::LOAD_FLAG` on each request. |
| `engine::tick_poses` | `Hlmt` supplies the render-only mask. The pose walk reads live `ModeNodes` parent indices. The overlay collects all three clip words before publishing any for that unit. |
| HaloScript host leaves | `Obje` and `Hlmt` resolve the model for damage, target and track queries. `Mode` supplies live marker groups and permutations. AI and occupancy queries share the `VehiSeats` walk, and scenery uses `graph_clips::element_of`. |
| `engine::render::light_gather::first_person_items` | `ModeSections` and `ModeMaterials` locate resident parts and their shaders. The sorted list reads the low byte of `Shad::SHADER_FLAGS` for the selected shader. |
| `engine::fog_layers` and `fog_fans` | `Fpch` supplies the wind, projection and bitmap. `Bitm` supplies the live image count. |
| `engine::particle_walk` | The walk follows `Effe`, `Bsdt`, `Prt3` and `PRTM` records. `ScnrSkies` selects the sky for `Sky::MODEL_SCALE`. |
| `engine::players_phases` | First-person slots, poses and predictions read `MatgPlayerRepresentations`, `Weap`, `ModeNodes`, `BitmImages`, `SbspClusters` and `Effe`. `events::tag_event` reloads the list after each request. Bitmap requests leave the accumulated result unchanged (`0x16e67b`). |
| `sim_sound::scalars` | `Matg`, `MatgSoundGlobals` and `Sncl` locate the sound class row, `Snd` its class, flags and row indices. `Lsnd` tracks, `Sfx` labels and the `Snmx` fade-out are read in place, each from the instance table its caller loaded. |
| `engine::animation_manager` | `Jmad` views supply graph nodes, modes, preloads and clip events. The dispatcher rereads each event array pointer inside the loop because callbacks can replace it. |
| `.map` file `TagBytes` | Open |

Name each field in the `.txt` with the address of the read. Use the store for decoded records and a live view for fields that must follow guest writes.

## Evidence

| Fact | Source |
|---|---|
| The tag entry is `0x10` bytes: group word, datum, data address, size | Code: `crates/hooking/guest-layout/src/tag.rs` |
| The group word holds the four characters most significant first | Code: `crates/engine/sim-bridge/src/sim_sound/playback.rs` (`SOUND_GROUP`) |
| Seat block at `+0x1c8` of `vehi`, `0xb0` a seat | **E** `0x000c48f0`, `0x000c6990`, `0x000d1080` |
| A bipd seat holder uses the same offsets as a vehicle (`SEAT_HOLDERS`) | Code: `crates/engine/sim-objects/src/kinds/unit.rs` |

## Not verified

- Decoding every `bipd`, `vehi`, `weap`, `eqip` and `proj` tag of a retail map without a fault, and the time `load_all` takes on one. Needs a game run or a disc test.
- A biped as a seat holder: `vehicle_seat` stops by name for one, where retail reads the biped's block at the same offset.
- `hot_glue::tag_written` passes the guest to `sim_bridge::tag_store::written` as `&dyn GuestMemory`; compiles only with the `runtime-glue` feature that `game` enables.

## Related

- [tag-definitions.md](../../formats/tags/tag-definitions.md): the definition files and their evidence.
- [sim-rewrite-objects.md](../sim-objects/sim-rewrite-objects.md): object definitions, section 4.
- [realtime-edits.md](../../apps/studio/realtime-edits.md): the tag-write notice.
- [guest-layout.md](../../hooking/guest-layout/guest-layout.md): `layout!`, for runtime structures.
- [sim-world.md](../sim-world/sim-world.md), "Typed records": the `untyped-bytes.toml` ratchet this one follows.
