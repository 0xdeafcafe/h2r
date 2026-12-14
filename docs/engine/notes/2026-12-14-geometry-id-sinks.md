# Geometry id sinks in lifted code (2026-12-14)

Evidence for [wide-geometry.md](../wide-geometry.md), "Ids at the guest boundary" and "Not verified": which lifted functions still turn a geometry id into geometry, and what each does with a hit written as `Record::write_extra` writes a live hull's (`crates/engine/sim-collision-bridge/src/queries/query.rs`): type 1, `+0x4c` and `+0x50` -1, plane word `+0x54` 0, flags and breakable 0, and `+0x3c`, `+0x40` left -1 by the query's start.

## 2026-12-14, commit `832a8af9ae`

**Method.** Each function read whole with `h2 disasm` on the retail image; callers from the call graph; the J result record's fields from its Rust writers (`query.rs` `structure_hit`, `queries/instance.rs` `InstanceHit::writes`, `sim_collision/src/queries/model.rs` `write_result`): `+0` type (1 structure, 2 liquid, 3 instance, 4 object), `+0x3c` instance key, `+0x40` object, `+0x48` model key, `+0x4c` leaf, `+0x50` surface, `+0x54` plane word, `+0x58` flags, `+0x59` breakable. No cargo ran.

Reproduce (`$H2_DISC` set, `H` the `h2` binary, `G` the call graph):

```sh
$H disasm 0x10cf80 420     # and 0x17dd80, 0x1822f0, 0x1fa3a0, 0x245850, 0x1f5110, 0x1eff40, 0x1ee820, 0x1eea50
$H disasm 0x10b850 1200    # the item's rest record, written at 0x10bd78..0x10bdcc
$H disasm 0x17fd20 1500    # the decal gather's seed surface, 0x17fd5b
sqlite3 $G "select printf('%x',caller), kind from calls where callee in (1352448, 1959472, 1959632)"
awk -F'\t' '$1=="1697c0" && $5=="lifted"' census-callers.tsv | wc -l
```

| Function | Holds | Reads | Reaches geometry through | With no surface word |
|---|---|---|---|---|
| `0x10cf80`, the item impulse (called by `ITEM_UPDATE`, `DAMAGE_REPORT`, `0xce6b0`) | an item's rest record, copied from a J hit at `0x10bd78` (`0x10b850`): body `+0x132` the instance key (`+0x3c`, low half), `+0x134` the surface (`+0x50`, low half), `+0x136` flags, `+0x137` breakable | the surface `+0x134`, with no test for -1: row `[[0x4e0340]+0x2c] + 8 s` (structure) or the instance definition's row (`+0x70`, `+0x2c`), its half `+0` the plane | `COLLISION_PLANE_FETCH` (Rust); the surface row in lifted code | when body `+0x12c` bit 5 is set, the impulse's squared length reaches `[0x45dbdc]` and `0xb8d30` answers: reads structure surface row -1 (the 8 bytes before the table), fetches that word's plane (`& 0x7fff`), and projects the impulse on it. A live hull's hit does the same today. The rest test `0x184000` is skipped (flags bit 3 clear), so the item stays resting |
| `0x17dd80`, the decal clip (caller `0x17fd20`, under `DECAL_CREATE`) | a surface of the BSP it is passed: the seed is the placement's `+0x50` (`0x17fd5b`); `DECAL_CREATE` passes `[0x4e0340]` for type 1 and the instance definition's BSP for type 3 | the surface row, its plane, edges `+0x34`, vertices `+0x3c` | `COLLISION_PLANE_FETCH`, `COLLISION_GEOMETRY_TEST` (Rust); rows in lifted code | returns at once for surface -1 (`0x17dd8d`): no soup, no decal |
| `0x1822f0`, the cast collector (a Havok callback) | a Havok polygon's tail `+0x08`, not a J record | the tail's type (`0x1824e9`): 0 none, 1 a structure surface row, any other an instance row `key & 0xffff` and surface `key >> 16 & 0x1fff`, unbounded | `COLLISION_PLANE_FETCH` | reads no surface word. A type 7 tail is read as an instance key; a tail of 0 (`structure::LIVE_TAIL`) reads no table |
| `0x1fa3a0`, a pathfinding sector of a hit (callers `0xdfdb0`, `0xf1070`, `0x26d100`) | at `0x26d1bc`, a J record's `+0x3c` (eax), `+0x40` (ecx), `+0x50`, `+0x48` and a point; the other two pass stored copies | the structure's pathfinding block `[[0x4e0348]+0xc4]`; with no instance and no object, the surface: its ref `+0x14` (bounded by `+0x10`), the surface row's plane, then the 2D BSP `0x1fa590` to a sector | `COLLISION_PLANE_FETCH`; the pathfinding and surface rows in lifted code | returns -1, no sector (`0x1fa516`); the callers store it in the actor (`+0x358`, `+0x3c0`) |
| `0x245850`, a face record for the sphere contact (caller `0x245aa0`, from `COLLISION_VOLUME_QUERY`, `0x16a0a0`, `0x1f0230`) | a surface from the volume search's surface list (result `+0`, `+4..`), the BSP in eax, an instance matrix in esi | the surface row, its vertex ring (`0x1ddda0`), plane, flag bytes `+4`, `+5`, half `+6`; writes a `0x6c` record at `+0x4c08` (`0x245270`) | `COLLISION_PLANE_FETCH`; rows in lifted code | reads no J record. It sees only what the volume search lists, which walks the guest structure BSP |
| `0x1f5110`, an actor's clear-path test (callers `0x1a83e0`, `0x1a9760`, `0x1f5390`) | an actor row (`[0x4f55f0]`, `0x888` bytes); R on its own stack | the pathfinding walk `0x26c590`, then entry C on `[0x4e0340]` twice; only AL | `COLLISION_VECTOR_TEST` (Rust) | reads no surface or plane word. Entry C walks the guest BSP only |
| `0x1eff40`, the model ray (only caller `0x169510`, whose callers are J and `COLLISION_OBJECT_QUERY`, both Rust) | an object's collision model parts; R inside its out record (`+8`) | entry D per part; on a hit writes the part key, node and byte at out `+0`, `+4`, `+6`; not R's words | `COLLISION_BSP_SEGMENT` (Rust) | an object model, never the level |
| `0x1ee86c` in the oriented query `0x1ee820`; `0x1eea9c` in the box query `0x1eea50` | the level shape's key list after the MOPP query and `HAVOK_LEVEL_KEYS` | `key & 0xe0000000` against type 2 only: an instance (definition MOPP `+0x98` at most `0x2000`) is queried in its own space, its key removed, its children rewritten as type 5 and filtered by `0x1ef3e0` | the instance's MOPP (vtable `+0x2c`) | a type 7 key is not type 2: it stays in the list unchanged, as types 1, 3, 4 and 6 do |

**The whole query's lifted callers.** `census-callers.tsv` lists 52 direct callers of `0x1697c0`: 40 lifted, 4 dropped, 8 Rust. Of the 40 lifted, the TSV and `guest_layout::points` name three, the same three: `DECAL_CREATE` `0x17e670`, `SEAT_SHOT_AIM` `0x1a4c00`, `AI_LINE_OF_SIGHT` `0x29dd50`. Two more of them (`0x14af40`, `0x14b120`) call `LIGHTING_STRUCTURE_HIT`; `0x10b850` writes the item rest record above, and `0xf1070` and `0x26d100` feed `0x1fa3a0`.

**What this settles in wide-geometry.md's "Not verified".**

- Entries C and D: the lifted direct callers are `0x1f5110` (C) and `0x1eff40` (D). Neither reads R's surface or plane word. `0x221e30` is dropped in the census.
- The key-type sites: a type 7 key passes through both unchanged.
- What a lifted reader loses with no surface word, for the functions above: no decal (known); no pathfinding sector from `0x1fa3a0`; and the item impulse `0x10cf80` reads surface row -1, for a live hull's hit as for a wide one. An item resting on a wide hit needs that read guarded.
- Two readers never see a J record: the cast collector needs tail 0 on a wide child, and the face records `0x245850` see only the guest structure's volume search, so a wide arm of the volume query writes its face records in Rust.

Still open: what the other lifted callers of `0x1697c0` read of `+0x4c`, `+0x50` and `+0x54` (not read here); the cluster section vertices; frame time, collision cost and memory on a Halo 3 level.
