# The typed tag store

Status: Partly built. The store, the generator, the guest source, the invalidation, the ratchet and the first read sites exist; `bipd`, `eqip` and `proj` records, the `.map` source and most read sites are open (see Migration).
Code: `crates/engine/sim-tags/src/lib.rs` (`TagBytes`, `TagStore`), `crates/engine/sim-tags/src/formats.rs` (the loaded map's format table), `crates/formats/tags/src/rustgen.rs` (the generator). Tests: `crates/engine/sim-tags/src/tests.rs`, `crates/engine/sim-tags/tests/raw_tag_sites.rs`.
Switch: none.

The simulation reads tag definitions as Rust structs held by tag index, not as offsets into guest memory. The structs are generated from the definition files ([tag-definitions.md](../../formats/tags/tag-definitions.md)), so a field's name and offset live in one place. The store is derived state: dropping it never changes a result.

```text
defs/*.txt ──cargo xtask tags-gen──> sim-tags/src/generated.rs  (structs + decode)
                                              │
 guest memory ──GuestTags : TagBytes──┐       ▼
 .map file   ──(later) : TagBytes─────┴──> TagStore ──get::<T>(tag)──> Arc<T>
                                              ▲
            epoch bump: drop all ─────────────┤
            TagWrite: drop + decode one ──────┘
```

## How it works

| Part | Where | Does |
|---|---|---|
| Definitions | `crates/formats/tag-defs-data/defs/*.txt` | Name every field of a group; mark fields the game writes `runtime=1` |
| Generator | `tags::rustgen::generate`, run by `cargo xtask tags-gen` through `crates/formats/tags/examples/tags_gen.rs` | Writes `sim-tags/src/generated.rs` |
| Structs | `sim_tags::generated` | One struct per group root, shared layer (`Obje`, `Item`, `Unit`), block element and embedded struct, each with `Decode` |
| Source | `sim_tags::TagBytes` | `tag_count`, `locate(index)` (datum, group, address), `read(at, buf)` |
| Guest source | `sim_objects::defs::GuestTags` | Reads the tag index at `[0x4e3b44]` and its header at `[0x547f00]` |
| Store | `sim_tags::TagStore` | Decodes by tag index, one record per type asked for, checks the datum's salt |
| Process store | `sim_bridge::tag_store` | One `TagStore` behind a `Mutex`, keyed to `sim_core::epoch::SIM` |

**Generated types.** A field becomes the type its definition says; blocks become `Vec<T>`, references `TagRef<G>` (`G` the one group in `groups=`, else `AnyGroup`), string IDs `StringId`, flags and enums the integer of their width. Only fields with a role name are generated: `unknown`, `pad`, `raw`, `rawsize`, `bsp` and `data` fields and names ending in `_<offset>` ([tag-definitions.md](../../formats/tags/tag-definitions.md), "Rules") are left out. The mapping table is in the module doc of `rustgen.rs`.

**Records.** A group root (`Weap`) is a record of its group. A shared layer (`Obje`, `Item`, `Unit`) is a record that takes a tag of any group, because every tag of `bipd`, `vehi`, `weap`, `eqip` and `proj` starts with one. A layer's reader asks `TagStore::get::<Unit>(tag)`; it does not need the group's whole record.

**Decode.** `Decode::decode` reads the element in one `TagBytes::read`, then each field little-endian from the buffer. A block reads its count (`i32`) and address, then each element. A count of zero or less, or a null address, is an empty block; a count over `1 << 20` is `Fault::Count`. A read that faults is an error, never a default.

**Engine extensions.** A group with an engine extension (`vehi`, [tag-definitions.md](../../formats/tags/tag-definitions.md), "Engine extensions") decodes through `read::extended`. A tag in Halo 3's format (`TagBytes::format_at`, below) has the whole root and reads it, a fault included; any other reads the retail root and zeros for the extension. A retail root is followed by whatever lies after it, so the bytes there are never read for it.

**Source formats.** A converted Halo 1 or Halo 3 tag keeps its Halo 2 group and carries a format marker ([source-formats.md](../../formats/tags/source-formats.md)). A built map has none: the image a store level is built into keeps a format table by datum in its entry (`ImageEntry::formats`, from `tag_repo_build::build::format_table`). The boot records it with the image (`game_core::sandbox::Built::formats`), and each game start installs the loaded map's table (`game_core::loaded_map::republish` into `sim_tags::formats::install`, through `sim_bridge::tag_store::install_formats`); a map served from its own file installs an empty one. A reader asks `sim_tags::formats::of(datum)`; `TagBytes::format_at(address)` finds the tag the index places at an address and asks the same.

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
| `TagStore::get::<T>(src, epoch, tag)` | `sim_bridge::tag_store::record`, `DefTable::get` | Lazy; `None` for a tag that does not resolve, a stale salt, a slot past the count, no data or the wrong group |
| `TagStore::load_all(src, epoch, groups)` | `sim_bridge::tag_store::load_all` | Eager, for `generated::SIM_GROUPS`; one bad tag is the error. `tags::rustgen::LAZY_GROUPS` (`hlmt`, `jpt!`: the Halo 3 damage extensions and, for `hlmt`, the level-of-detail distances; `mode`, `shad`: a model's materials and shader parameters) have records for `get` and are not in the list |
| `TagStore::written(src, epoch, tag)` | `game::hot_glue::tag_written` through `sim_bridge::tag_store::written` | After `edit.set`, `edit.batch` and a revert |
| `scene_extract::tags::record::<T>(mem, datum)` | `layout::nearby_casters` (`obje` shadow policy, `obje` model, `hlmt` level-of-detail distances) | Reads through the store `GuestRead::with_tag_store` gives (the frame step's is `sim_bridge::tag_store::with_shared`); a memory that gives none decodes afresh per call |
| `sim_bridge::tag_store::record_in::<Mode>` and `::<Shad>` | `render_bridge::native_lights::glow::read_model` | A model's materials and each shader's first parameter, for the glow lights |
| `formats::install(table)`, `formats::of(datum)` | `game_core::loaded_map` (install), `read::extended`, `sim_bridge::sim_vehicle` | The loaded map's format table; a tag it does not hold is Halo 2's |
| `DefTable::get`, `DefTable::written` | tests; no runtime reader yet | `DefTable` is the store's first user: a `Def` is read from `Obje` |

## Rules and limits

- **Invalidation.** An epoch bump (map load, revert `0x123f60`, restore `0x124380`, snapshot load) drops every record on the next call. A `hot_tags::TagWrite` drops that tag's records and decodes its group's record again; its layers decode when next asked for. A write to a tag the store does not hold costs nothing.
- **Runtime fields.** A field the game writes while it plays is marked `runtime=1` in the `.txt` (`FieldDef::runtime`, `tags::defs`), with its evidence in the line's meaning text. The generator skips it, so a decoded copy never holds a stale value. None is marked yet: the migrated fields are tag data the game only reads.
- **Names with evidence.** A field the simulation reads is named in the `.txt` with the disassembly address that reads it, as **E** evidence. The first set is in `unit.txt` and `obje.txt` (`0x000c49b0`, `0x000c5eb0`, `0x000c48f0`, `0x000c6990`, `0x000d1080`, `0x000c60c0`, `0x000bdef0`).
- **Stops by name.** A tag that is not the group a reader needs, or a seat past the block, stops with the tag and the type (`UnitCalls::record`, `vehicle_seat`); retail reads whatever lies there.
- **Generated file.** `generated_file_is_current` fails when `generated.rs` differs from `tags::rustgen`'s output. Run `cargo xtask tags-gen` after changing a definition; `cargo xtask tags-gen --check` only says whether it is stale.
- **Ratchet.** `raw_tag_reads_do_not_grow` counts the lines per crate under `crates/engine` that call `tag_data(`. A separate `tests.rs` declared by a `#[cfg(test)]` module is excluded. `crates/engine/sim-tags/raw-tag-sites.toml` holds each crate's ceiling; a count above it fails, a crate with none left must lose its line.
- **Layer boundaries.** `sim-tags` depends on `sim-core` and `tags` (for `TagFormat` and `FormatTable`), nothing guest-side. The bridge crates implement `TagBytes`.

## Migration

| Step | State |
|---|---|
| `obje`, `item`, `unit` layers, `vehi` seats and powered seats, `weap` flags | Generated |
| `bipd`, `eqip`, `proj` roots | In `SIM_GROUPS`; first read sites open |
| `DefTable` reads through the store | Built |
| `guest_layout::ObjectDefinition` deleted | Built |
| `sim_units.rs`: seat flags, seat control, weapon and unit flags, powered seats, control gains, aim rates | On the store |
| `sim_units.rs`: ramp floats (`bipd` and `vehi` both, so they need the group), idle lines, animation graph | Open |
| `sim_glass.rs`: the damage packet's `jpt!` (bounds, damage names, radius, falloff) | On the store |
| `sim_glass.rs`: the pane effect `bsdt` (health, sound, effect entries) | Open: no `bsdt` record; the shatter hands each effect entry to `0x173fd0` by address |
| `sim_decal_build`: the decal and bitmap tags (`entry.rs`, `world.rs`) | Open |
| `sim-objects` host reads (`biped/update.rs`, `unit_update/anim.rs`, `biped/post/update.rs`) | Open: they go through host traits with test fakes |
| `.map` file `TagBytes` | Open |

Each open read names its field in the `.txt` first, with its address, then moves to the store and lowers its line in `raw-tag-sites.toml`.

## Evidence

| Fact | Source |
|---|---|
| The tag entry is `0x10` bytes: group word, datum, data address, size | Code: `crates/hooking/guest-layout/src/tag.rs` |
| The group word holds the four characters most significant first | Code: `crates/engine/sim-bridge/src/sim_sound/playback.rs` (`SOUND_GROUP`) |
| Seat block at `+0x1c8` of `vehi`, `0xb0` a seat | **E** `0x000c48f0`, `0x000c6990`, `0x000d1080` |
| A bipd seat holder uses the same offsets as a vehicle (`SEAT_HOLDERS`) | Code: `crates/engine/sim-objects/src/kinds/unit.rs` |

## Not verified

- The stand-in `generated.rs` holds only the groups and fields the first sites use. `cargo xtask tags-gen` replaces it with the full output; names, offsets and types do not change.
- Decoding every `bipd`, `vehi`, `weap`, `eqip` and `proj` tag of a retail map without a fault, and the time `load_all` takes on one. Needs a game run or a disc test.
- A biped as a seat holder: `vehicle_seat` stops by name for one, where retail reads the biped's block at the same offset.
- `hot_glue::tag_written` passes the guest to `sim_bridge::tag_store::written` as `&dyn GuestMemory`; compiles only with the `runtime-glue` feature that `game` enables.

## Related

- [tag-definitions.md](../../formats/tags/tag-definitions.md): the definition files and their evidence.
- [sim-rewrite-objects.md](../sim-objects/sim-rewrite-objects.md): `DefTable`, section 4.
- [realtime-edits.md](../../apps/studio/realtime-edits.md): the tag-write notice.
- [guest-layout.md](../../hooking/guest-layout/guest-layout.md): `layout!`, for runtime structures.
- [sim-world.md](../sim-world/sim-world.md), "Typed records": the `untyped-bytes.toml` ratchet this one follows.
