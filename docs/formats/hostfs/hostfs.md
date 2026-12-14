# hostfs: the data root's file system

Status: Partly built. `hostfs`, its in-memory file system and the pack file system are written and unit-tested; the readers named below use it. Nothing has run in a browser, and the converters still call `std::fs` (see "Not converted yet").
Code: `crates/formats/hostfs/src/lib.rs` (the facade), `src/fs.rs` (`Fs`, `FileOps`), `src/mem.rs` (`MemFs`), `src/pack.rs` (`PackFs`), `src/api.rs` (the `std::fs`-shaped functions).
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
  api --> pack[PackFs: a pack file and an index in the page's private files]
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

## The pack

The origin private file system gives a worker synchronous reads and
writes of a file it has opened, but opening or creating a file is
asynchronous, which wasm cannot wait for. `PackFs` (`src/pack.rs`) is the
`Fs` that needs only two files opened beforehand: a pack and an index
(`Backing`; web-runtime's `data_root` over `h2rt` sync access handles).

- The tree (names, extents) is in memory. A file's bytes are read whole from
  the pack when it is opened and written whole, as a new extent at the pack's
  tail, when its last handle drops; the closed file is not held.
- A rewritten, replaced or removed file leaves its old extent as garbage
  (`Synced::garbage`); nothing compacts the pack.
- `PackFs::sync` writes changed files, then the index (names, extents, tail,
  garbage, a checksum), and every `AUTO_SYNC` (64 MiB) written does too. An
  index that does not read back (torn write, extent beyond the pack) is an
  empty tree with the reason (`Opened::Damaged`), said to the visitor.
- A file is limited by memory: its whole contents are resident while open.
  The tag store's files are kilobytes to a few megabytes.

## Limits

`MemFs` holds every byte in the module's linear memory, which a Halo 3
tag store would fill; the pack file system keeps it in the page's private files instead.

## Related

- [web-content.md](../../apps/web-runtime/web-content.md), "Other discs".
- [wasm32-port.md](../../apps/web-runtime/wasm32-port.md)
