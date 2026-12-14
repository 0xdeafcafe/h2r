# hostfs: the data root's file system

Status: Partly built. `hostfs` and its in-memory file system are written and unit-tested; the readers named below use it. Nothing has run in a browser, and the converters still call `std::fs` (see "Not converted yet").
Code: `crates/formats/hostfs/src/lib.rs` (the facade), `src/fs.rs` (`Fs`, `FileOps`), `src/mem.rs` (`MemFs`), `src/api.rs` (the `std::fs`-shaped functions).
Tests: `crates/formats/hostfs/src/tests.rs`.
Switch: none.

The game keeps what it imports and builds under one data root: the tag
store, map packages, `T:\$c` content. Natively that is a folder read with
`std::fs`. The browser has no folder, and `std::fs` on `wasm32-unknown-unknown`
fails every call. `hostfs` is the one cut between the two.

## The cut

```mermaid
flowchart LR
  conv[converters, readers] -->|hostfs::read, File::open ...| facade
  facade -->|not wasm32| std[std::fs: the same functions]
  facade -->|wasm32| api[api.rs over a Fs]
  api --> mem[MemFs: memory]
  api -.-> opfs[the page's file system: later]
```

- Not `wasm32`: `hostfs::*` is `pub use std::fs::*`. A call site that
  changed from `std::fs::read` to `hostfs::read` is the same code, so host
  behaviour is unchanged.
- `wasm32`: the same names come from `api.rs`, over the installed `Fs`
  (`hostfs::install`; an empty `MemFs` until then). `Fs` is seven
  operations (`open`, `stat`, `list`, `create_dir`, `remove_file`,
  `remove_dir`, `rename`) and `FileOps` a cursor over bytes; everything
  `std::fs` offers on top (`read`, `write`, `create_dir_all`,
  `remove_dir_all`, `copy`, `canonicalize`) is built from those.
- `Path::exists`, `is_dir` and `is_file` go through `std::fs` and find
  nothing in the browser, so readers use `hostfs::PathExt`'s `fs_exists`,
  `fs_is_dir` and `fs_is_file`. Paths are virtual: `.` and `..` resolve
  lexically and a relative path is under the root.
- `hostfs::tmp_id` stands in for `std::process::id()`, which panics there.
- `hostfs::portable` is `api.rs` on every target, so host tests run the
  browser's code.

## Who uses it

`tags::repo` (the store: `store.rs`, `skeleton.rs`, `converted.rs`, which
`vfs::level_map` reads through `StoreFile`), `vfs::content_maps` and
`vfs::types` (a map's base file), and `game-core::new_maps` (the map list
install). A new reader of the data root calls `hostfs`, not `std::fs`.

## Not converted yet

`h3-convert`, `cmd-h1`, the Map Pack install, `content::Library` and
`content::store`. The browser import slices convert them with the same
`use hostfs as fs` change. The Halo 1 import's crates are converted
(`h1-import`, `h1-store`, `h1-convert`'s race variants, `h1-map`,
`h1-campaign`, `level-store`, `weapon-glyph`; the web-runtime's
`halo1`, [web-content.md](../../apps/web-runtime/web-content.md)).

## Limits

`MemFs` holds every byte in the module's linear memory, which a Halo 3
tag store would fill; the file system the page installs for that is the
next piece.

## Related

- [web-content.md](../../apps/web-runtime/web-content.md), "Other discs".
- [wasm32-port.md](../../apps/web-runtime/wasm32-port.md)
