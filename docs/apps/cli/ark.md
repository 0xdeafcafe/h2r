# h2 ark

Status: Partly built. Detection (`cmd_ark::scan`) is built; the `h2 ark` command and its TUI are not built.
Code: `crates/apps/cmd-ark/src/lib.rs` (`scan`, `Scan::fingerprint`). Tests: `crates/apps/cmd-ark/src/tests.rs`.
Switch: none.

`h2 ark` imports what is in the disc folder. `scan(dir)` lists every source in
`dir` and its immediate subfolders by contents, never by file name, so a disc
renamed `halo3.iso` is still the Halo 1 disc. `Scan::fingerprint()` hashes each
source's kind, path, size and mtime (FNV-1a, stable across runs), so `h2 play`
can ask only when the folder changed.

## How it works

| Source | Found by | Kind | Status |
|---|---|---|---|
| `.iso`, Map Pack layout | `/demos/dlc/<8 hex>/` packages with `ContentMeta.xbx` and maps (`xiso::mappack::is_map_pack`), checked first | `MapPack` | Supported |
| `.iso`, XBE title `4D530064` | `default.xbe` certificate | `Halo2Xbox` | Supported |
| `.iso`, XBE title `4D530004` | `default.xbe` certificate | `Halo1Xbox` | Supported |
| `.iso`, `default.xex` | first `/maps/*.map` reads `head`, cache version 11 | `Halo3Xbox` | Supported |
| folder of `.map`, `daeh` v`7` | cache version (`h1map::PC_RETAIL_VERSION`) | `Halo1Pc` | Supported |
| folder of `.map`, `daeh` v`0x261` | cache version (`h1map::CE_VERSION`) | `Halo1Ce` | Supported |
| folder of `.map`, `daeh` v`8`, build `02.09.27.09809` | `map::build::BUILD_STRING` at `0x120` | `Halo2XboxDlc` | Supported |
| folder of `.map`, `daeh` v`8`, other build | build string differs | `Halo2Pc` (Vista) | Unsupported |

A folder holding maps of two kinds gives one `Source` per kind. A source's
`maps` are lower-case file stems; a map folder's `bytes` is the maps' total
and its `mtime` the newest map's.

## Rules and limits

- `.iso` and `.map` files that match no row go in `Scan::unknown` with the
  reason (not an Xbox image, other title ID, unknown cache version, a Halo 1
  Xbox or Halo 3 map outside its disc). Other file types are ignored.
- The Halo 3 disc is found by layout and map header; its XEX title ID is not read.
- Unknown files are not in the fingerprint.

## Related

[Halo 1 import](../../tools/h1/assets/map-format.md) · [Halo 2 map header](../../formats/map/map-format.md)
