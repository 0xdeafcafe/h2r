# Typed tag definitions (`tags::defs`)

Status: Built. The disc checks under “Proof” cover the groups in the results table.
Code: `crates/formats/tags/src/defs.rs` (the parser, `install`) and
`crates/formats/tag-defs-data/` (the files, `FILES`, `install_for_tests!`).
Evidence labels are those of [map-format.md](../map/map-format.md): **E** engine
code, **V** checked on the owner's disc, **D** a naming or interpretation
choice made here.

The Halo 1 converter writes scenery, vehicles, bipeds, devices, physics
models, effects, weapons and particles from these definitions. That
behaviour, with its per-section evidence, is in
[../halo1/rebuild.md](../../games/h1/objects/rebuild.md).

[tag-schema.md](tag-schema.md) knows where a group's pointers, references,
string IDs and raw pointers are, and nothing else. A converter that knows
no more has to copy a retail tag (a template) and patch the fields it
knows. Template leftovers caused real bugs:

- lifepods kept the pelican's engine loops;
- a sky model kept NONE materials and crashed the game;
- scenery had zeroed region bytes.

A definition lists **every** field of a group. Each field has an offset, a
type, our own name, and what it means with the evidence. Bytes nobody
understands yet are explicit `unknown` spans, never implicit. A tag
written from a definition has a defined value in every byte.

## Rules

- Names and descriptions are written here, in our words. A name carries
  no source label. A field's type and extent must agree with the local
  layout. The names' reference, permission and the disagreements kept
  are in [the field-name note](../../tools/workspace/notes/tag-field-names.md).
- **A name needs a known role.** A field whose type is known but not its
  role (a reference, a string ID, a block found by the schema) gets a name
  ending in `_<offset in hex>`: `string_1c`, `phys_ref_18`, `block_5c`.
  The coverage report counts those as **typed**. Give a known field
  whose ordinal coincides with its offset an explicit label, as in
  `node_index_0 label="Node index 0"`. The registry and generated
  readers keep its name.
- **Storage has a role too.** Cache headers, inactive descriptors and
  sentinels can have a known position and representation while their
  exact runtime use is uncertain. Give these a storage name and
  `reserved=1`, and describe the evidence. Keep actual gaps explicit.
- **No retail values at length.** Files record offsets, types and names.
  `seen=` summarises an unknown span's retail values as `zero`, `const`,
  a count of distinct values, or `many`. A `default=` holds a small
  constant at most.
- **Agreement with the schema** (unit test
  `builtin_definitions_agree_with_the_schema`): every schema field (block
  with its element size, tagref, datum, string, raw, rawsize, word, bsp)
  is in the definition at the same offset with the same kind.
  - A definition may have pointer fields the schema lacks. Those are null
    or empty in every retail instance of the group, so inference could not
    see them. The disc test checks they hold no retail datum, string index
    or address.
  - Alignment can differ, because the schema keeps the weakest alignment
    seen per group.

## The files

`crates/formats/tag-defs-data/defs/*.txt`, parsed in the order of
`tag_defs_data::FILES` (a struct before the files that embed it):

```text
# comment
struct obje 0xbc                      # a reusable struct
  0x0 enum16 object_type values=bipd|vehi|weap|... -- E 0x000b7b40: ...
  0x4 f32 bounding_radius -- E ...
  0x14 unknown 0x4 seen=many
  0x34 tagref model groups=hlmt -- E ...
  0x64 block functions 0x20 align 4 -- E 0x000bac20 ...
    0x8 string output -- E ...
    0x14 data data_14 align 4
group scen 0xc4                       # a group's root
  0x0 struct object obje -- the object header
  0xbc unknown 0x4
```

A field line is `<offset> <type> <name> [key=value ...] [-- meaning]`.
Fields must tile the element exactly, with no gap and no overlap. The
parser refuses a gap ("every byte needs a field or an unknown span").

An optional `doc="..."` before the evidence gives the editor a single-line
description. Use `\"` for a quotation mark and `\\` for a backslash.

| Type | Bytes | Value |
|---|---|---|
| `u8 i8 u16 i16 u32 i32 f32`, `[n]` for several | 1–4 each | integers, floats (a point is `f32[3]`) |
| `char[n]` | n | fixed text with space for up to n − 1 printable ASCII characters and a terminating NUL. The editor fills the remaining bytes with zeros on write. Converters keep every byte, including any data after the first NUL. |
| `enum8/16/32 values=a\|b\|...` | 1/2/4 | enumeration, value `i` named `values[i]` |
| `flags8/16/32 bits=a\|_\|b` | 1/2/4 | flag bits, bit 0 first |
| `string` | 4 | string ID |
| `tagref groups=a\|b` | 8 | group word, then datum |
| `datum groups=...` | 4 | bare datum: `0xffffffff` null; zero names no tag and is written back as zero (`ZERO_DATUM`, `defs/value.rs`; retail's empty-block address under `obje +0xa8`); any other word in a loose tag must be a reference |
| `raw`, `rawsize of=<offset>` | 4 | raw-resource pointer, and its byte length |
| `word` | 4 | packed data that can look like an address |
| `nodedata` | 4 | The [syntax node](../hs/haloscript.md#syntax-node-wire-record) flags and literal source type select a tag datum, a string ID or plain bits. Loose tags carry the tag key or text for the builder to rebind. |
| `bsp` | 12 | scenario BSP descriptor |
| `block <name> <element size> align <n>` | 8 | count and address; the element's fields follow, indented |
| `data <name> align <n>` | 8 | data reference (bytes) |
| `struct <name> <struct>` | the struct's | an embedded struct |
| `unknown <len> seen=...` | len | not understood; named `unknown_<offset>` |
| `pad <len>` | len | zero in every retail instance and read by nothing found (the disc test checks the zero) |

## Editor attributes

Attributes the field panel reads. Each has a closed word list or a text
check, and the parser refuses a word outside it with the line number
(`defs/attrs.rs`). A unit or a timing written without evidence fails
review, as a name does: the evidence goes in the line's meaning text.

| Attribute | On | Value |
|---|---|---|
| `label="..."` | a field line | The label when the name derived from the field's name is wrong. |
| `unit=<word>` | an integer or float field | One of `seconds`, `ticks`, `world_units`, `world_units_per_second`, `degrees`, `degrees_per_second`, `fraction`, `percent`, `pixels`, `count`, `index`. |
| `min=<n>`, `max=<n>` | an integer or float field | The value's range, inclusive, in the shown unit (degrees for `unit=degrees`). Either may stand alone. Every component of an array shares it. An integer field takes whole numbers inside its storage; `min` above `max` fails the parse. A range is written only where it is certain: a fraction, chance, opacity or colour 0 to 1, a count, distance or radius at least 0, an index whose meaning text gives -1 as none at least -1, a ground slope 0 to 90 degrees. A range that is not obvious from the name cites its source in a `#` comment or the meaning text. Without one, the storage type's range applies. |
| `step=<n>` | an integer or float field | The slider's step, above 0. A hint only: no value is refused for it. |
| `axes=a\|b\|...` | an integer or float array | One word per component, as many as the array has. |
| `title="..."` | a `group` or `struct` line | The kind in words (`Weapon`). |
| `title=<field>` | a `block` line | The element's field whose value titles each element. It names a field with a value: not a block, data reference, struct, `unknown` or `pad`. |
| `view=<word>` | a field line | How a rich editor shows the field: `rgb`, `hdr_rgb` (`f32[3]`), `argb` (`f32[4]`), `rgb8`, `argb8`, `xrgb8` (a 32-bit integer or `word`) or `function` (a `data` reference). A word on another type, or any other word, fails the parse ([rich-editors.md](../../apps/studio/rich-editors.md)). Needs evidence of the stored form in the meaning text. |
| `applies=frame\|use\|creation` | a field, `block`, `struct`, `group` line | When a live write shows. Inherited, below. |
| `beside=<field>` | a field line of a group root | A display group: the field is listed right after the named field of the same element, in Studio's field panel and `h2 object`. Byte order is unchanged. See [Engine extensions](#engine-extensions). |
| `retail=<size>` | a `group` line | The retail root's size, below the group's: the bytes past it are an engine extension. See [Engine extensions](#engine-extensions). |
| `reserved=1` | a numeric or fixed text field without a rich view | Named storage preserved by Studio and the web editor. Includes compiled values, fixed sentinels and inactive descriptors without relocations. Readers omit it from the generated simulation types. A storage name alone does not establish what gameplay uses the value for. |
| `runtime=1` | a field line | The game writes the field while it plays. The generated structs of the simulation's typed tag store leave it out ([tag-store.md](../../engine/sim-tags/tag-store.md)). Needs evidence of the write in the meaning text. |

```text
struct shared 0x8 title="Shared kind" applies=use
  0x0 f32 rate unit=world_units_per_second label="Rate (fast)"
group test 0x1c title="Test thing" applies=frame
  0x0 struct inner shared
  0x8 f32[3] offset axes=x|y|z unit=world_units
  0x14 block parts 0x8 align 4 title=name applies=use
    0x0 string name
    0x4 f32 weight applies=creation
```

A `label` and a `title` are single-line text in our own words: not empty,
no space at either end, no double space, no control character. They use
the same `\"` and `\\` escapes as `doc=`. A group or struct line takes
only `title=` and `applies=`; a group line also takes `retail=`. `label` is refused on `unknown`, `pad` and
embedded `struct` lines; `unit` and `axes` on any other type; `title` on
a field line that is not a `block`.

`degrees` and `degrees_per_second` mean a value stored in radians and shown
in degrees. A field with any `unit` is shown by it: the registry takes
an angle from `degrees` and `degrees_per_second` only, not from a name
that contains `angle`; a field with no `unit` keeps the name match
(`registry::hint`).

**`applies` is inherited.** `registry::Field::applies` is the field's own
`applies=`, else the nearest one declared above it, nearest first:

1. the `struct` or `group` line of the element the field is in;
2. the `block` or `struct` line that embeds that element;
3. the lines that enclose that line, by the same rule.

A field's own value always wins. A field with no `applies` anywhere above
it has `None`, which the editor reads as "not known". The evidence for an
`applies` on a `group`, `struct` or `block` line goes in that line's
meaning text, naming the reader that reads every field below it.

In the registry (`tags::registry`), `Field` carries `label`, `unit`,
`axes` and `view`; `Layout::title` holds a group's or a block's `title`; and
`Layout::section_titles` maps the path of each embedded struct
(`Field::section`) to its `title="..."`.

Schema `word` markers can sit inside integer arrays or straddle adjacent
integers. The registry keeps the named components for static poses,
inline pixel shaders and layer masks. A relocation inside the same range
still conflicts. A script node's `nodedata` keeps its per-element
relocation in the schema and appears as one named word in the editor.

`default=<value>` gives a fresh tag's value: an integer, floats
`a,b,c`, an enum value name, flag names joined by `|`, or hex bytes for
an unknown span. Without it the value is zero, null or empty.

**Shared layers.** The object header is `struct obje` (`0..0xbc`,
[objects.md](objects.md)). `struct unit` (`0..0x1c8`) and `struct item`
(`0..0x12c`) embed it, and the groups embed those. The unit layer stops
at `0x1c8`.

Both seat bodies occupy `0xb0` bytes. Retail Xbox bipeds
only populate single Hunter seats. The inferred `bipd` stride includes
four varying bytes after that body, preserved as read-only storage.
The separate layouts retain the schema's `0xb4` and `0xb0` strides.

## Engine extensions

A group can carry fields retail Halo 2 has no room for, in areas appended
past every retail byte of its root: one area per source format, Halo 3's
from `retail=` and Halo 1's from `h1=`. A tag has only the area of its own
format (its format marker, [source-formats.md](source-formats.md);
`StructDef::extension_area`), so a Halo 3 tag never reads Halo 1's fields
and the reverse. The `group` line names the retail size with `retail=`,
and the first extension field is the signature word:

```text
group vehi 0x3a0 retail=0x300
  ...
  0x2f8 block phantom_shapes 0x2a0 align 16
  0x300 u32 extension_signature -- D engine extension: ...
  0x304 flags32 h3_behaviours bits=vtol|chopper beside=vehicle_type
  0x338 f32[2] vtol_rise_target_lag beside=maximum_forward_speed
```

| Rule | Where |
|---|---|
| `retail=` is below the group's size, no field crosses it, and the area opens with `<retail> u32 extension_signature`. `h1=` (needs `retail=`, at or past it, below the size) starts Halo 1's area, which opens with `<h1> u32 h1_extension_signature`; Halo 3's area is `retail..h1`, and is empty when `h1 == retail` (a group with a Halo 1 area only) | `defs::check_extension` |
| The signature word is written as `h2ex` (`defs::EXTENSION_SIGNATURE`, little-endian), for a person reading the bytes; no reader tests it | `defs.rs` |
| A tag in a format with an area always has the root to the end of that area, the area at its defaults when the record uses none and its signature written: a Halo 3 root ends at `h1` (the size when there is no Halo 1 area), a Halo 1 root at the size with Halo 3's area zero (`defs::encode_as`, `StructDef::extension_end`) | `defs::encode_as`, `defs::to_built_as` |
| Any other tag has the retail root; a record that sets a field of an area its format lacks is an error naming it, so a Halo 3 record cannot set a Halo 1 field (`defs::encode` writes Halo 2's) | `defs::encode_as` |
| A root of a shorter size than the definition (the retail size, or Halo 3's end) decodes as that part of it, the rest at their defaults | `defs::decode`, `defs::from_built` |
| `to_built` has no format: it writes the retail root, or the whole root with the signature when the record uses the extension | `defs::to_built` |
| The schema check and the registry merge use the retail part (`StructDef::retail_part`) | `defs::agree`, `registry::merge` |
| A reader goes by the format marker before it trusts a byte past `retail`, and reads only the area of its own format: past a retail root lies whatever follows it | `StructDef::extension_present(format, root)`; `sim_tags::read::{extended, extended_by}`; `h3_sim::vehicle::Extension::read` |
| An editor lays a root out as far as the tag's format has it: a retail tag may be no longer than its root (`scen` 196 bytes, `weap` 796), and a longer one has its lists right after it | `Registry::root(group, format)`; `Registry::group` goes to the end of the last area |
| A Halo 1 or Halo 3 store refuses a tag of a group with an area for its format whose root is shorter than the area's end | `h1_store::Store::put` |

The groups with an extension include `vehi` ([objects.md](objects.md),
"Engine extension: vehi"), `mach` and `ctrl` ([objects.md](objects.md),
"Engine extension: mach and ctrl"), `bloc` (`0xc0..0x100`: the water values, [objects.md](../../games/h3/objects.md), "Buoyancy"), and `bipd` (`0x314..0x39c`), `hlmt`
(`0xfc..0x104`), which carry the numbers Halo 3's biped step reads.
`matg` (`0x284..0x304` in the globals sheet) carries the player information,
falling damage effects, four grenade slots and the `h3_biped_movement`
block at `+0x2fc`. Players and bot navigation share its 16 movement
values at map load
([h3-bipeds.md](../../games/h3/bipeds.md), "The extension bytes"). `weap`
(`0x31c..0x364`, with the `h3_triggers` and `h3_barrels` sidecar blocks), `proj`
(`0x1a4..0x1ec`) and `matg`'s `h3_grenades` block carry Halo 3's weapon kinds
([h3-weapons.md](../../games/h3/weapon-sim.md), "The extension bytes"). `jpt!`
has both: Halo 3's (`0xc8..0x114`: the same page, and the directional
flash of the damage response it names, [hud.md](../../games/h3/hud.md),
"Damage glow") and Halo 1's
(`0x114..0x120`: `h1_damage_category`, `h1_death_impulse`, written by
`h1-objects` for the dialogue, [source-formats.md](source-formats.md)).
Halo 2's `stun` and `maximum_stun` (`+0x34`, `+0x38`) hold only stun.

### Groups of our own

A group no retail tag has carries data the engine adds whole, where no
retail field could hold it. Its definition is a file like any other, and
its root is ours from the first byte, so it has no `retail=` and no
signature.

| Group | Holds | Definition | Spec |
|---|---|---|---|
| `pgcm` | the shared Pogo chase camera | `defs/pgcm.txt`, `game_core::pogo_camera_tag` | [The camera](../../live/superbounce/pogo-stick.md#the-camera) |
| `clds` | a map's volumetric cloud layer: every `sky_clouds::SkyClouds` field and the painted clouds it stands in for | `defs/clds.txt`, `sky_clouds::tag` | [clouds.md](../../engine/native-render/post/clouds.md), "The cloud tag" |
| `wrld` | a map's world for the day cycle: its kind, its `own_` flags and values | `defs/wrld.txt`, `sky_light::world::tag` | [clouds.md](../../engine/native-render/post/clouds.md), "The cloud tag"; [day-night.md](../../engine/native-render/lighting/day-night.md) |
| `wgeo` | a structure BSP's wide geometry: its `GeoLimits`, one raw resource per block (`render`, `collision`, three reserved) and the scenario structure slot it is for | `defs/wgeo.txt`, `level_geo::wgeo`, `sim_collision::bsp::wide` | [wide-geometry.md](../../engine/wide-geometry.md), "The `wgeo` tag" |
| `wthr` | the weather of a map's sky document, carried whole: its weather and wind, the hour, and what the map has of it as a `weat` tag, as JSON | `defs/wthr.txt`, `level_weather::carried` | [weather.md](../../apps/studio/weather.md), "Two kinds of weather" |

The schema has them as hand-written entries ([tag-schema.md](tag-schema.md),
"The schema"), and each crate's `the_definition_is_the_layout` test holds
the definition to the code's byte layout. A content package adds one as a
`tag` item. The game finds it by group.

For `pgcm`, `clds` and `wrld`, `game_core::map_tags` selects the first
occupied entry of each group in index order before decoding it. A bad
root can be repaired in place. The game reports duplicates and ignores
edits to them.

Edits and undo on the selected entry apply at the next frame. An invalid
edit keeps the last good settings.

### Display groups

`beside=<field>` lists a field right after another field of the same
element. An extension field sits at the end of the root in bytes but
reads beside the retail fields it belongs with: `vtol_drag_coefficient`
after `air_drag_deceleration`, the Chopper's lean after
`anti_gravity_points`. Several fields beside one field keep their byte
order. The parser refuses a name that is not a field of the element,
the field itself, and a target that is itself `beside` another field.

`StructDef::display_order` gives the order over a definition's fields,
and `registry::display_order(layout, def, extension)` over a layout's
top-level fields. With `extension` `None` it leaves the extension areas
out, as for a retail tag; `Some(format)` lists the area of that format
only. Studio's field panel (`fields::row::rows`) lists a tag root in that
order, and `h2 object --entry <image entry>` prints a tag's extension
(its own format's) with the field each one sits beside.

## Installing the files

The files are data in their own crate, `tag-defs-data`, which depends on
nothing. `tags` holds only the parser: `Defs::builtin` (and
`Registry::builtin`, built from it) parses the files a binary installed.
An edit to a definition rebuilds `tag-defs-data` and the binaries, not
every crate that depends on `tags`.

```text
tag-defs-data::FILES ──install──► tags::defs (set once) ──► Defs::builtin ──► Registry::builtin
```

| Who | Installs with |
|---|---|
| `h2`, `h2studio`, a game run (`boot`'s run path) | `boot::install_tag_definitions()` |
| `h2-tools`, `h2-lab`, `studio-web`, `tags_gen`, `web-runtime` (`h2rt_init`), `h2-web` (`registry()`) | `tags::defs::install(tag_defs_data::FILES)` |
| a test binary | `tag_defs_data::install_for_tests!();` once: in the crate root under `#[cfg(test)]`, or in `tests/it.rs`; `tag-defs-data` (and `tags`) as dev-dependencies |
| `tags`' own unit tests | `Defs::builtin` installs the files under `cfg(test)` |

`install_for_tests!` registers a constructor in the test binary's
initialiser section, so it runs before any test. A second `install` with
the same files does nothing; with other files it panics. A read with
nothing installed panics with the fix in its message.

## The API

```rust
use tags::defs::{self, Defs, Val};

let def = Defs::builtin().group(FourCC(*b"scen")).unwrap();
let rec = defs::decode(def, &loose_tag)?;                 // LooseTag -> Record
let back = defs::encode(def, key, &rec, Region::Metadata)?; // Record -> LooseTag
let fresh = defs::default_record(def);                    // every field at its default
let changes = defs::diff(def, &a, &b);                    // field by field, with paths
let block = defs::to_built(def, &rec, &mut resolve)?;     // Record -> map::build::Block
let rec = defs::from_built(def, &block)?;                 // and back
rec.at("object.functions[0].output"); rec.set("object.bounding_radius", Val::Float(1.0))?;
```

- **Values.** A `Record` is the element's `(name, Val)` pairs in
  definition order. A `Val` is an integer, float or list of them, an enum,
  flags, a string ID (`Str`), a reference or datum (`Target`: null, by
  `TagKey`, or by datum in a tag set), a raw pointer, a block (its
  records), data bytes, an embedded struct, or the bytes of an unknown
  span.
- **Unresolved.** A block or data reference with no child is
  `Val::Unresolved`. Retail has some: a count with a null address. A
  builder tree can also keep a pinned map's pointer this way.
- **Sharing.** Retail shares arrays: one node reached twice. Decoding
  records the source node on a block's first element (`Record::share`).
  Encoding shares exactly those arrays, and shares fresh records with
  equal content. `share` is layout, not value: equality and `diff`
  ignore it.
- **Raw bytes into typed fields.** `Record::set` with `Val::Bytes` also
  writes over typed fields: from the field the path names, the bytes fill
  as many consecutive plain fields (integers, floats, enums, flags,
  unknown spans) as they cover, and each field reads them back as its own
  type, bit for bit. The path's last part is a field name, a name and a
  byte offset into it (`pitch_range+0x4`), or a byte offset in the
  element (`@0x38`). Bytes that cover a reference, string or block, or
  run past the element, are an error. `Record::bytes(path, len)` reads
  the same span back. The Halo 1 converter writes its raw words this way,
  so naming a field it writes does not change its output. Records from
  `decode`, `from_built` and `default_record` carry the field offsets for
  this; a `Record::new` has none.
- **Builder trees.** `from_built` reads a reference fixup's group word as
  the builder will write it: null as `0xffffffff`, a target's group as 0.
  The builder fills in the target's group itself, so a template's stale
  group word under a fixup is not a difference. A converter's 8-byte
  reference at `hlmt +0x10` (the definition has a group word and the
  `+0x14` datum) reads into those two fields.

## Proof

```sh
H2_DISC=disc/halo2.iso cargo test --release -p tags --test tag_defs -- --ignored --nocapture
```

The test reads every map on the disc, shared caches first. It takes every
tag of the defined groups through extraction (`MapSource::extract`, the
schema walk) and keeps each distinct content once. For every tag it
checks four things:

- it decodes with its group's definition;
- it holds no datum, string index or address outside a definition field
  the schema also knows;
- it re-encodes **byte-identical** (`defs::canonical`: every array
  written out where it is reached, every element's bytes and field
  values; alignment, which is placement, is left out);
- every `pad` span is zero.

The test also counts tags whose node tree re-encodes exactly, sharing
included (the `nodes` column).

Options:

- `H2_DEFS_GROUPS` and `H2_DEFS_MAPS` pick groups and maps.
- `H2_DEFS_SKELETON=1` prints a starting definition from the schema: every
  free word an `unknown` with `seen=`, zero runs merged. That is how each
  group started.
- `H2_DEFS_ANNOTATE=1` refreshes `seen=`.
- `H2_DEFS_EXTRA=file.txt` checks a draft outside the source tree.

Unit tests (`cargo test -p tags defs`, and `registry` for inheritance
and the merged fields) cover:

- decode/encode on an invented tag;
- a fixup inside a plain field refused;
- defaults, shared arrays, diff paths and builder trees;
- gaps refused and the text form round-tripping, header attributes
  included (`title`, `applies` on a `group` or `struct` line);
- each editor attribute parsed, printed back byte for byte, and refused
  with a wrong word or on the wrong type of field;
- agreement with the schema;
- every built-in definition's default record round-tripping.

**Result, V (2026-11-18), all 30 disc maps:** 122,992 tag instances,
92,538 distinct, 10 aliases (not trees), none refused. **Every distinct
tag of every group decodes, re-encodes byte-identical, and holds no
pinned values**, and no padding is nonzero.

Coverage is weighted by retail bytes: every element of every block
counted, and data-reference contents counted as data.

| Group | Tags | Named | Typed only | Pad | Unknown | Data | Exact node tree |
|---|---|---|---|---|---|---|---|
| `scen` | 505 | 42.9 % | 13.1 % | 0 | 43.7 % | 0.3 % | 505 |
| `bipd` | 242 | 14.2 % | 16.1 % | 0 | 68.1 % | 1.6 % | 125 |
| `vehi` | 71 | 8.1 % | 22.7 % | 0 | 66.2 % | 3.0 % | 26 |
| `weap` | 122 | 10.7 % | 31.0 % | 0 | 57.6 % | 0.7 % | 122 |
| `eqip` | 14 | 29.5 % | 27.3 % | 0 | 43.2 % | 0 | 14 |
| `hlmt` | 927 | 54.9 % | 14.9 % | 14.0 % | 16.3 % | 0 | 927 |
| `mode` | 937 | 42.4 % | 3.1 % | 2.9 % | 51.6 % | 0 | 937 |
| `coll` | 678 | 97.8 % | 0 | 0.2 % | 0.3 % | 1.7 % | 675 |
| `phmo` | 2,243 | 65.2 % | 3.6 % | 1.7 % | 28.8 % | 0.7 % | 2,243 |
| `shad` | 2,288 | 83.8 % | 4.8 % | 3.2 % | 1.8 % | 6.4 % | 2,288 |
| `bitm` | 21,158 | 34.7 % | 2.9 % | 19.1 % | 43.2 % | 0 | 21,158 |
| `jmad` | 858 | 56.2 % | 19.7 % | 0 | 24.1 % | 0 | 857 |
| `snd!` | 62,012 | 50.0 % | 0 | 0 | 50.0 % | 0 | 62,012 |
| `lsnd` | 483 | 86.3 % | 4.6 % | 0 | 9.1 % | 0 | 483 |
| `effe` | 805 | 37.5 % | 1.6 % | 0.4 % | 5.1 % | 55.4 % | 168 |
| `ligh` | 190 | 55.6 % | 10.0 % | 0 | 30.0 % | 4.3 % | 190 |
| `deca` | 157 | 44.2 % | 0 | 53.5 % | 2.3 % | 0 | 157 |

"Exact node tree" below the tag count means some arrays that retail lays
out twice with equal content (data references, which carry no sharing
record) encode as one. The bytes are identical either way.

## Where the names come from

Every named field's meaning text in the files gives its evidence. In
summary:

- **Object family** (`obje`, `scen`, `unit`, `item`, `bipd`, `vehi`,
  `weap`, `eqip`): [objects.md](objects.md).
  - E: object type (indexes the type table at `0x00468630`, `0x000b7b40`),
    bounding sphere (`0x000be075`, `0x000bdfa9`), default variant
    (`0x000ba571`), model, creation effect, functions (`0x000bac20`, with
    `output` the matched ID), attachments (`0x000b8c82`, `0x000bed2a`; the
    marker `0x000b8c40`).
  - V: widgets, change colours, predicted resources (each element's `+4`
    an existing tag), the `weap` magazines and barrels (strides and the
    barrel's `proj` reference, [objects.md](../../games/h1/objects/objects.md) V2).
  - The other object-family names (the `weap` heat, aim-assist, magazine
    and barrel scalars, the `vehi` seats, gears and physics points, the
    `bipd` movement and shapes, `proj`, `jpt!`) match the layouts the
    [field-name note](../../tools/workspace/notes/tag-field-names.md) records. The
    `weap` aim-assist offsets are E (`0x1a50a0`);
    [aim-assist.md](../../extensions/game/aim-assist.md) describes them by those reads.
- **`hlmt`**:
  - E: the model chain (`object_new`), variants (`0x0016d1bb`, region
    map `0x0016d764`), regions (`0x0016d205`).
  - V: the region and permutation collision and physics bytes
    ([collision.md](collision.md), and what the converter writes); nodes
    as the `mode` node's first `0x5c` bytes.
  - Names: the damage information block (`new_damage_info`, `0x60`) and its
    sub-blocks, named from the retail Halo 2 layout in Assembly's plugin tree
    ([tag-field-names.md](../../tools/workspace/notes/tag-field-names.md),
    2026-12-06); the retail round trip (`every_retail_tag_round_trips`,
    `H2_DEFS_GROUPS=hlmt`) checks the layout.
- **`mode`**:
  - V, data checks: compression bounds that contain every decoded
    position, LOD section indices in range, section counts equal to the
    raw block's, node tree links.
  - E: the section raw block info ([structure-bsp.md](structure-bsp.md)),
    section groups and their per-LOD indices (`0x00137650`).
  - D: materials, with the shader at `+8`.
- **`coll`, `phmo`**: [collision.md](collision.md) and
  `tags::collision`: the BSP blocks (E `0x001de6d0`, `0x001ddea0`,
  `0x001de2c0`, ...), the BSP physics (E `0x00246c60`), and the shape
  blocks and rigid bodies (E `0x001ea9c0`, `0x001eaf30`, `0x001ef070`).
- **`shad`**: [shader-instances.md](shader-instances.md) and
  `tags::shader`.
  - E: the template, the postprocess and everything the draw path reads
    (`0x00016bc7` on).
  - V: the root parameters block, a mirror: each of its bitmaps, colours
    and scalars is copied into the postprocess (checked on all 2,288).
    The engine never reads it.
- **`bitm`**: image fields from the repo's own pixel decoder (size,
  format, flags, levels of detail, sizes; the cache handles, E
  `0x0012c9fb`). Root names describe the source processing settings.
  The compressed plate size survives without its source data.
- **`jmad`**: [animation.md](animation.md), E fields of the animation
  record, events, modes, classes and actions (`0x001db170`), and static
  poses (`0x001dd8f0`).
- **`snd!`**: the sample rate, encoding, compression (E `0x0021e421`),
  pitch ranges and the extra-info index (E the engine requests the
  sound's extra-info resource for lip sync, V the index names an `ugh!`
  extra info or is `ffff`; [sounds.md](../../games/h1/assets/sounds.md)). Flags, class
  and playback index follow the Xbox sound header.
- **`lsnd`**: the Halo 2 layout the Halo 1 sound converter writes
  (`h1sounds::looping`), D.

### Editor-name groups

Every retail group has a definition. The registry checks the field
offsets, block strides and relocations against the Xbox schema.

Numeric fields may identify storage whose effect is still uncertain. Studio
counts those marked `reserved=1` separately within the named total.
The following code paths supply evidence for the editor names.

- `bloc`, `ssce`, `crea`: the `obje` header (`crea` also has two `jpt!`
  references, from `tags::object` `CREA`).
- `itmc`, `vehc`: `tags::object` `COLLECTION` (E `0x0019f200..`).
- `stem`, `spas`, `vrtx`: `tags::shader` and
  [shader-instances.md](shader-instances.md); `vrtx` from
  `cli::extract_shaders`.
- `ugh!`: `tags::sound` and [sound.md](sound.md). The playback distances
  and the permutation length come from
  [halo1/sounds.md](../../games/h1/assets/sounds.md) (E). The extra-info names - the
  permutation's descriptor index, the block, its resource, its locators
  and the owner datum - come from the lip-sync read there ("Dialogue
  mouth curves", E and V). The locator header preserves the source field
  offset and resource kind in read-only form.
- `pmov`: `tags::effects::movement`, with the property layout from
  `effects::mem`.
- `MGS2`, `snde`, `fpch`, `fog `: `tags::lighting` and
  [lighting.md](lighting.md). The `snde` names are the reverb API's (I),
  and the reads are E.
- `sbsp`, `ltmp`: `tags::structure`, `geometry`, `collision`,
  `pathfinding` and `lighting`, with
  [structure-bsp.md](structure-bsp.md). The cluster, material and
  instanced-definition elements stay typed-only, because the schema has
  their element sizes smaller than the engine strides.
- `skin`, `wigl`, `wgtz`, `wgit`: `tags::ui` and [ui.md](ui.md).
- `unic`: `tags::localization`.
- `goof`, `sily`: `variants::schema` and
  [community-gametypes.md](../variants/community-gametypes.md) (read from the
  XBE).
- `matg`:
  - aim-assist slowdown and follow ([aim-assist.md](../../extensions/game/aim-assist.md));
  - grenades and player representations (`h1_convert::globals`);
  - the global materials block `+0x150` (`0xb4` each; name, parent, armor names, physics, sweeteners at the offsets `h1_convert::materials::sheet` names), which a Halo 3 build extends with Halo 3's materials ([h3/geometry.md](../../games/h3/geometry.md#global-materials));
  - the UI globals references ([ui.md](ui.md));
  - start levels and level select (`content::campaign_list`);
  - the locale descriptors ([localisation.md](localization.md)).

  Level-select text and map IDs retain the schema's raw pointer and size
  types wherever those fixups occur.

## Open

- **Cache semantics** include the animation graph sentinel, the scenario
  camera cache word and the secondary fog colour. Verify their consumers
  before exposing edits. Padding and unused descriptors are distinct.
- **Physics shapes from Halo 1**: built from the collision BSP's solid
  cells ([rebuild.md](../../games/h1/objects/rebuild.md), "Physics models from Halo 1"). Open: whether a device's bodies need retail's
  `block_30` node pairs, the shape header's material index table, and
  the rigid body words at `+0x18`/`+0x1c`.
- **Rebuilt bipeds**: Halo 1's body and shield vitality in the `hlmt` damage block (the
  counterpart's now), the ground-physics words after `bipd +0x29c` (the
  role's now), and what `BIPED_WORDS` mean.
- **More converter paths**: the other objects (templated vehicles), shaders (`shad` with its postprocess mirrors kept consistent),
  and the sky, each on its definition with its own comparison.
