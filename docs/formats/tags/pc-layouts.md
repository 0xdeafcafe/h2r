# Halo 2 PC tag layouts (`pc-tags`)

Status: Partly built. The table, the PC schemas and element conversion are built; walking whole tag trees with them is not.
Code: `crates/formats/pc-tags/src/lib.rs` (`schema`, `Table`, `convert_element`, `revert_element`), table `crates/formats/pc-tags/src/edits.txt`. Tests: `crates/formats/pc-tags/src/tests.rs`.
Switch: none.

Halo 2 Vista and Halo 2 in MCC keep most Xbox tag layouts. `pc-tags` writes
each difference as an edit over the Xbox layouts of
[tag-schema.md](tag-schema.md), so one table serves reading PC tags
(`schema(PcKind)`) and moving tag bytes either way (`convert_element`,
`revert_element`). A group with no entry is the same on all three.

```text
layouts.txt (Xbox) --vista edits--> Vista schema --mcc edits--> MCC schema
   Xbox element  <-- revert_element --  -- convert_element -->  PC element
```

## The table

`src/edits.txt` holds two kinds of entry. Paths are block offsets from the
root, `/`-separated, in the source layout's offsets (`vista` edits name Xbox
offsets, `mcc` edits name Vista offsets).

```text
edit <vista|mcc> <group> <path|root> <source size> -> <new size>
  copy <source offset> <length> -> <new offset>
  <field lines in layouts.txt syntax: fields the PC side adds>
replace <vista|mcc> <group> <root size> align <n>
  <the whole PC layout in layouts.txt syntax, for reading only>
```

| Rule | Meaning |
|---|---|
| Spans | ordered; each inside both element sizes; no two overlap on either side (`Table::parse` refuses otherwise) |
| Uncovered bytes | zero in the new element; a runtime pointer that widens to 8 bytes on MCC is not copied |
| Fields | a field moves with the span that holds all of it; a field in no span is dropped; a raw size follows its raw pointer |
| Order | `schema(Vista)` applies `vista` entries to `Schema::builtin()`; `schema(Mcc)` applies `vista`, then `mcc`. Edits apply innermost block first; `replace` entries apply last |
| Size check | an edit whose source size differs from the schema's element is an error |
| Missing block | an edit whose block the Xbox layouts lack (no retail map fills it) is left out of the schema and listed by `unplaced(kind)` |

## Edits

Evidence: **V** the note's row was checked on file on the owner's Vista maps
under `disc/h2pc/` (Vista tags walked with the candidate layouts);
**S** taken from Assembly's plugins and the `halo2_mcc` definitions, not
checked on any file.

### Xbox to Vista

| Group | Path | Size | Edit | Evidence |
|---|---|---|---|---|
| `bitm` | root | 4c → 50 | 4 bytes appended (compression and subsampling settings) | V |
| `shad` | root | 54 → 5c | 8 bytes appended (two depth bias floats) | V |
| `wgit` | root | 68 → 70 | tag reference appended at `+0x68` (mouse cursor) | V |
| `DECR` | root | 6c → 70 | 4 bytes appended | S |
| `PRTM` | root | dc → e0 | 4 bytes appended | V |
| `hudg` | `0x420` | 14 → 1c | two string IDs inserted at `+4`; the rest moves by 8 | V |
| `sbsp` | `0x234/0x10` | 2c → 34 | 8 bytes appended per decorator cache block | V |
| `scnr` | `0x360/0x10` | 2c → 34 | the same struct as `sbsp`'s (unplaced: no Xbox layout) | S |
| `jmad` | replace | bc → ac | animation bytes inline in a data reference per animation | V |
| `spas` | replace | 24 | postprocess implementations 132 → 14a, with a pixel shader block | V |
| `vrtx` | replace | c → 10 | classifications 1c → 14, output swizzles added | V |

### Vista to MCC

| Group | Path | Size | Edit | Evidence |
|---|---|---|---|---|
| `bitm` | `0x44` | 74 → a8 | owner datum to `+0x1c`, native mipmap info block at `+0x20`, LOD words to `+0x38`, six pointers widen | S |
| `bipd`, `crea` | sphere and pill shapes (`bipd 0x284 0x28c 0x294`, `crea 0xf4 0xfc 0x104`) | 80, 50 → a0, 60 | havok headers widen; values 16-aligned | S |
| `phmo` | rigid bodies, spheres, multi spheres, pills, boxes, triangles, polyhedra, lists, list shapes, mopps, phantoms | per block, see `edits.txt` | as above (multi spheres `0x50` and triangles `0x68` unplaced) | S |
| `phys` | root | 74 → 80 | pointer at `+0x34` widens to `+0x38` | S |
| `coll`, `sbsp` | collision BSP physics (`coll 0x1c/0x4/0xc`, `sbsp 0x138/0xb0`) | 70 → a0 | seven pointers widen | S |
| `ltmp`, `sbsp` | geometry sections (`ltmp 0x80/0x20/0x4c`, `0x80/0x30/0x4c`; `sbsp 0x9c/0x4c`, `0x138/0x4c`, `0x214/0x8`) | 44 → 48 | index buffer pointer widens (`sbsp 0x214/0x8` unplaced) | S |
| `char` | root | ec → 104 | three blocks appended | S |
| `lsnd` | root | 2c → 34 | tag reference inserted at `+0`; the rest moves by 8 | S |
| `matg` | `0xc0`; root | 24 → 2c | tag reference inserted at `+0`; a block at root `+0xd8` | S |
| `sncl` | `0x0` | 5c → 78 | data reference at `+0x68`, block at `+0x70` | S |
| `scnr` | root | 3e0 | block at `+0x288` | S |
| `spas` | replace | 24 | pixel shader 2c → 38 | S |
| `vrtx` | replace | 10 → 24 | three classification blocks of 0x18 | S |
| `snd!` | replace | 14 → 1c | codec index into `ugh!` | S |
| `ugh!` | replace | 58 → 78 | codecs and per-language chunk tables | S |

## Rules and limits

- A `replace` layout lists blocks, data references, tag references and
  string IDs only, every block at align 4. It is for reading; there is no
  conversion for those groups.
- MCC havok shape headers keep their size and count words. Code pointers,
  user data and other runtime pointers are not copied, so `revert_element`
  gives zero there.
- `convert_element` and `revert_element` panic on an element of the wrong
  size.

## Left out

| Row | Why |
|---|---|
| `coll`, `sbsp` BSP physics, Xbox to Vista | the same 0x70 on both (checked on file); Assembly's 0x74 is not used |
| `vehi +0x2f8` phantom shapes (Vista and MCC) | no Vista `vehi` on file; Assembly's 0xf0 is suspect |
| `bipd +0x1c8` seats | our 0xb4 is likely an inference error; no biped with seats on file |
| `ltmp +0x80/+0x50/+0x4` section offsets | element width unresolved (4 or 2); Vista tags walk with both |
| `hlmt +0x9c` | likely an inference false positive in our layouts |
| `hmt ` | no Vista or MCC layout to compare |

## Not verified

- Every MCC edit: no MCC map has been read.
- `DECR` and the `scnr` decorator cache blocks on Vista.
- Whether the havok size and count words hold the same values on MCC.

## Related

- [tag-schema.md](tag-schema.md): the Xbox layouts and their syntax.
- [pc-container.md](../map/pc-container.md): the PC cache containers (`map-pc`).
