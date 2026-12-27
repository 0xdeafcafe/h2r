# Source formats: `bipd·h3`

Status: Built. A built map carries no marker of its own: its format table lives beside the image, and only the image's entry has one.
Code: `crates/formats/tags/src/repo.rs` (`TagFormat`, `FormatTable`), `crates/formats/tags/src/repo/format.rs` (`peek`, the header's flags), `crates/engine/sim-tags/src/formats.rs` (the loaded map's table). Tests: `crates/formats/tags/src/repo/format_tests.rs`, `crates/games/h1-store/tests/it.rs` (`a_stored_tag_carries_its_games_format_marker`), `crates/engine/sim-tags/src/tests.rs`.
Switch: none.

A converted Halo 1 or Halo 3 tag keeps its Halo 2 group: a Halo 3 biped
is a `bipd`, usable anywhere a `bipd` is. It also says which game's
format it is in, so tools can show it and the native simulation can pick
that game's behaviour. The marker is `Tree::format` (`tags::repo::TagFormat`).

## How it works

```text
converter ─► Built::new_in / defs::encode_as ─► Store::put (stamps the game's format)
   ─► <store>/tags/<path>.<group>   H2TG flags bits 8..16 = code
   ─► image build: repo::build::format_table(set, closure) ─► <id>.entry "formats": {datum: "halo3"}
   ─► boot on_served ─► game_core::sandbox::Built::formats
   ─► game start: loaded_map::republish ─► sim_tags::formats::install
   ─► readers: sim_tags::formats::of(datum), TagBytes::format_at(address)

a map with takes ─► its tags' paths, read at game start ─► loaded_map::carry ─► the same table
```

A Halo 2 map that took a converted tag has no entry. The tag keeps its key,
under `halo1\` or `halo3\`, and a game's store holds every tag in that
game's format, so `game_core::loaded_map::carry` reads the format from the
path. What an entry says wins.

| Code | `TagFormat` | Written by | Listed as |
|---|---|---|---|
| 0 | `Halo2` | extraction, Studio, packages | `bipd` |
| 1 | `Halo1` | `h2 import halo1`: `h1_store::Built::new`, `Store::put` | `bipd·h1` |
| 2 | `Halo3` | `h2 import halo3`: `Built::new_in`, `defs::encode_as`, `Store::put` | `bipd·h3` |

`h1_store::Store::put` sets its game's format (`Game::format`) on a tag a
converter left as Halo 2's, keeps one already marked as the game's, and
refuses one marked as another game's (`Error::Format`). It also refuses a
tag of a group that has an engine extension for the store's format whose
root stops short of that area's end (write it with `defs::encode_as` or
`defs::to_built_as` in the store's format).

## Interfaces

| Where | What it shows or does |
|---|---|
| `format::peek`, `TagRepo::format_of`, `TagRepo::group_label` | the format from the 16-byte header alone |
| `TagFormat::label`, `LooseTag::group_label` | the listing form: `bipd`, `bipd·h1`, `bipd·h3` |
| Studio `asset.list` rows | `format` (`halo2`, `halo1`, `halo3`) and `label`, for the rows returned |
| Studio tag pickers, `TagEntry::format` | the suffix after the tag's name; Halo 2's unless `TagDoc::set_formats` gives a table |
| `h2 object --entry <id>.entry` | the label on the header line; the tag's own format's engine extension |
| `h2 h1 store status` | keys per group with the store's format (`sky ·h1`) |
| `workspace::edits::apply`, `SandboxSource::tag_of` | an edit or a swap re-encodes a tag in its own format |
| `sim_tags::read::{extended, extended_by}`, `sim_bridge::sim_vehicle` | the `vehi`, `bipd`, `hlmt`, `weap`, `proj` and `jpt!` Halo 3 engine extensions (and `matg`'s grenade slots, `sim_tags::grenade::Grenades`) for a Halo 3 tag only, and `jpt!`'s Halo 1 extension (`h1_damage_category`, `h1_death_impulse`) for a Halo 1 tag only ([tag-definitions.md](tag-definitions.md), "Engine extensions") |
| `defs::encode_as`, `defs::to_built_as`, `StructDef::extension_area` | a group may carry one extension per source format: a tag has the area of its own format and no other, and a record that sets another format's field is refused (a Halo 1 `jpt!` holds the whole root with Halo 3's area zero; a Halo 3 one stops before Halo 1's) |
| `sim_tags::device::{Machine, Control}` | the `mach` and `ctrl` extension and Halo 3's machine flag bits for a Halo 3 tag only ([devices.md](../../engine/sim-objects/devices.md)) |

## Rules and limits

- A code no format has, or a flag bit no field names, is refused
  (`format::decode`, `format::peek`).
- An alias writes 0: it has no bytes of its own; its owner says.
- A Halo 2 tag's header is the one written before the marker (flags 0
  or 1), so the Halo 2 store's files are unchanged.
- A format table holds only the tags that are not Halo 2's. A map served
  from its own file (a disc map) installs an empty table.
- A word in an entry's `formats` that no format has is logged by the
  boot and the table is left empty; never guessed.
- Each import's converter version moved with the marker (Halo 3: 62,
  Halo 1 level step: 18), and `SANDBOX_BUILD_VERSION` was 7 then, so no stored
  tag or image from before is reused.
