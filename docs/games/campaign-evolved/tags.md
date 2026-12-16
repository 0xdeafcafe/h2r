# Halo: Campaign Evolved tags

Status: Reference. The typed decoder is built.
Code: [decode.rs](../../../crates/games/campaign-evolved-tags/src/decode.rs).
Tests: [e10.rs](../../../crates/games/campaign-evolved-tags/tests/e10.rs).
Switch: none.

```text
.utoc + .ucas → .ubulk → layout + data → typed tag
                                              ↑
                                    class definition
```

A tag asset has a mount-relative `.uasset` name and a sibling `.ubulk`
package. The latter supplies the tag payload. `campaign_evolved_tags::read_tag`
selects the tag class from the payload group and decodes it into a typed
tree. Supply the class registry at run time, using the
[`haloce_evolved` registry dump](https://github.com/camden-smallwood/definitions/tree/main/haloce_evolved)
as the source for definitions.

`Definitions::load_dir` rejects a directory with no tag-class JSON files.
The game's Paks folder contains assets rather than schemas. Studio validates
the scenario (`scnr`) and structure BSP (`sbsp`) definitions before saving a
definitions folder.

```sh
h2 campaign-evolved dump CONTAINER.utoc NAME.uasset --definitions DIR
```

## Header and layout tables

The payload uses little-endian numeric fields and stores tag groups in
reverse byte order. The `ylgt` chunk at `0xa4` contains the layout section
chain, starting at `0xb0`. The top-level `tadb` follows `ylgt`.

Each chunk header is four magic bytes and two `u32` words. The second
word is the body length in bytes, excluding the 12-byte header. Chunk
boundaries need no alignment.

| Offset | Field |
|---|---|
| `0x24` | Lead words `1, 2, 0xffffffff` |
| `0x30` | Reversed group |
| `0x34` | Class definition version |
| `0x3c` | `MALB` followed by `!gat` |
| `0x4c` | `yalb` layout header |
| `0x74` | String table byte length |
| `0xa4` | `ylgt` layout chunk header |

| Section | Body |
|---|---|
| `*rts` | NUL-terminated layout names. The layout refers to their byte offsets within this body. |
| `x+zs` | String offsets for enum and flag options |
| `][zs` | Enum and flag lists, each with a name offset, option count and first index into `x+zs` |
| `nbsc` | Name offsets for block search definitions |
| `mntd` | Name offsets for data definitions |
| `!rra` | Array rows of three words: name offset, fixed count, element struct index |
| `tfgt` | Field type rows of three words: name offset, inline byte size, child flag |
| `sarg` | Field rows of three words: name offset, type index, definition parameter |
| `2vlb` | Block rows of three words: name offset, maximum count, element struct index. The last row supplies the root block. |
| `2vcr` | Pageable resource rows of three words: name offset, a word observed as zero and struct index |
| `[==]` | Interop layout table |
| `4vts` | Struct rows of 28 bytes: 16-byte identifier, name offset, first field index, trailing word |
| `tadb` | Tag data containing one root `lbgt` |

A struct's field list ends at its terminator. The field type supplies its
inline width for scalar fields. For a pad the field's definition parameter
supplies the width. Structs and fixed arrays derive their inline widths
from their member layouts.

## Tag data

An `lbgt` body starts with a count and a wrapper flag. The inline bytes
for all elements follow in one contiguous slab.

Flag zero adds one
`tsgt` per element after the slab, including empty wrappers. Flag one
ends the body at the slab. A zero-count block still has an `lbgt` header
and the two body words.

A `tsgt` contains the element's child chunks in field order. Both of
its header words carry its body length. An inline struct uses a nested
`tsgt`, even when empty. An inline fixed array appends each element's
children directly to the containing `tsgt`.

| Field | Child chunk | Body |
|---|---|---|
| Block | `lbgt` | Count, wrapper flag, inline slab and element chunks |
| Inline struct | `tsgt` | Child chunks |
| String ID | `isgt` | Text bytes, with no trailing NUL |
| Tag reference | `frgt` | Reversed group then path bytes, with an empty body for a null reference |
| Data | `adgt` | Data bytes. The field’s first inline word holds the byte count. |
| Pageable resource | `c\0gt` or `crgt` | Empty body or inline resource record and child directory |

The scenario's zero-size effect scenery data struct occupies an unnamed
custom slot in the embedded layout. Its inline width is zero and it
still emits an empty `tsgt`. The external definition identifies the
slot.

The tree preserves both the inline numeric ID and the exact `isgt` text
bytes in `Value::StringIdText { id, bytes }`. `Struct::string_id` reads the
numeric ID from that value or an inline-only `Value::StringId`.
`Struct::string_id_text` exposes the child as text only when it is valid
UTF-8, returns an empty string for an empty child, and returns `None` for
an inline-only ID or an unsupported encoding. No NUL trimming or lossy
replacement is applied. Source node, marker and region names use these
children even when the inline numeric ID is zero. Converters use the
serialized name to match skeletons and retain the bytes when they cannot
interpret the encoding.

Floating-point colours carry three RGB or four ARGB little-endian floats
in channel order. An integer rectangle carries four signed 16-bit
coordinates in stored order. A scalar tag group carries four reversed
bytes. The tree exposes those bytes in display order and preserves
sentinel values.

Zero-width custom metadata and opaque API interop records come through
as raw fields. The dump command limits traversal depth, elements per
collection and total output.

## Pageable resources

The field argument selects a resource layout in `2vcr`. A populated
`crgt` embeds a `tdgt` chunk containing the inline record bytes, then
the record's normal `tsgt` child directory. The decoder returns that
record as a struct. These bytes are in the owning tag's `.ubulk`.

The observed eight-byte inline slot is `ff ff ff ff 00 00 00 00` in
both populated and empty fields. The decoder preserves empty fields
as raw inline bytes plus the twelve-byte empty child header.

All eleven E10 BSPs have empty `api resource`, `tag_resources` and
`cache_file_resources` fields. The E10 generated map packages import
separate Unreal environment meshes. Their bulk packages are found
through the map's imported package names in the shared container.

See [Containers](containers.md) and [E10 tag evidence](notes/2026-12-15-tag-payload-evidence.md).
