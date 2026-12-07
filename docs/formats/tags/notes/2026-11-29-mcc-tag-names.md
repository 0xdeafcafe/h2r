# MCC tag names adopted into the definitions

Date: 2026-11-29. Script: `scripts/tags-vs-mcc.py`.

The MCC PC tag layouts (a directory of `<tag name>.json` files with a
`_meta.json`, the `halo2_mcc` set of a public definitions dump) name fields,
enum values and flag bits that our Xbox-cache definitions
([tag-definitions.md](../tag-definitions.md)) leave as `unknown` spans or
as empty lists. The script reads them for names only. Nothing of the MCC
files is copied into the repo except the names the script writes into
`crates/formats/tag-defs-data/defs/*.txt`.

## Offsets stay Xbox

The PC layouts differ from the Xbox cache: block, tag reference and data
headers are wider, and PC structs carry padding the cache lacks. No offset,
size or span end of ours changes. The script does not compare offsets. It
lays each MCC struct out with the Xbox widths (a block, tag reference or
data reference is 8 bytes) and aligns it with one of our elements as two
field sequences, in order, by kind and width. Where several versions of an
MCC struct exist it keeps the best-scoring one.

## What is adopted

| Change | Rule |
|---|---|
| Name an `unknown` span | The MCC fields after the last matched field add up to exactly the span's width, and the next field of ours matches again. Only scalars are named (`f32`, `i8/16/32`, enums, flags, `f32[n]`, 32-byte strings). Pieces that stay unnamed remain `unknown` spans. |
| Fill enum and flag names | An empty `values=`/`bits=` list gets the MCC names. A `_` hole or a missing tail is filled. A name of ours is never replaced; a different MCC name is listed as a disagreement. |
| Element must line up | Names are adopted only from an element with at most one conflict per four matched fields. |

Left alone: spans with an evidence text (`-- E ...`), fields with
`runtime=1`, every field that already has a name, placeholder MCC names
(`unused`, `pad ...`, `reserved`), and a name that would repeat one in the
element (a repeat gets `_2`). An MCC field named `type` becomes `kind`,
because sim-tags emits field names as Rust fields; enum and flag value
names are not Rust identifiers and keep keywords such as `static`. `seen=`
on a split span is dropped, since it described the whole span.

The new names appear in `crates/engine/sim-tags/src/generated.rs`, which
`cargo xtask tags-gen` rewrites. No field that Rust code uses was renamed,
since only unnamed spans gained names.

## Disagreements between Xbox and PC

The report's `conflicts` lines list where a field of ours and the aligned
MCC field differ in width or kind. The large ones: the object header
(`obje`, where the PC order and the runtime fields differ), the unit layer,
`bipd`, `vehi`, `weap`, `crea`, `char.perception`, `char.movement`,
`hudg`, `ligh`, `matg` and `phmo` shapes. `blocks` lines list MCC blocks
with a max count that sit inside our unknown spans (for example `matg`
events, `scnr` blocks, `ltmp` palettes). The definition format has no block
max count, so those counts are not recorded.

## Reproduce

```text
python3 scripts/tags-vs-mcc.py <halo2_mcc dir> [--group <fourcc>]          # report
python3 scripts/tags-vs-mcc.py <halo2_mcc dir> --apply                     # rewrite defs
```

Per group the report lists `unnamed` spans MCC names, `enums` it names or
disagrees on, `conflicts`, `typing` (our integer where MCC has an enum or
flags), `blocks`, and the `-skipped` kinds that failed the alignment test.
