# hostfs: the data root's file system

Status: The browser import, the level build and Studio's documents use `hostfs`. The package resolver and some converter paths use the native file system.
Code: `crates/formats/hostfs/src/lib.rs` (the facade), `src/fs.rs` (`Fs`, `FileOps`), `src/mem.rs` (`MemFs`), `src/pack.rs` (`PackFs`), `src/api.rs` (the `std::fs`-shaped functions), `src/overlay.rs` (`Overlay`).
Tests: `crates/formats/hostfs/src/tests.rs`, `crates/tools/workspace/src/level_sandbox_tests.rs` (`level_sandbox_reopens_a_qualified_level_through_the_vfs`).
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
- `Path::exists`, `is_dir`, `is_file` and `canonicalize` go through
  `std::fs` and find nothing in the browser, so readers use
  `hostfs::PathExt`'s `fs_exists`, `fs_is_dir`, `fs_is_file` and
  `fs_canonicalize`. Paths are virtual: `.` and `..` resolve
  lexically and a relative path is under the root.
- `hostfs::tmp_id` stands in for `std::process::id()`, which panics there.
- `hostfs::portable` is `api.rs` on every target, so host tests run the
  browser's code.

## Who uses it

The Halo 1 import reads the supplied disc through a stream and stores the
converted levels under the data root. Its readers and writers include
`h1-import`, `h1-store`, the race variants in `h1-convert`, `h1-map`,
`h1-campaign`, `level-store` and `weapon-glyph`. See
[web-content.md](../../apps/web-runtime/web-content.md) for the browser route.

The level build uses the same file system throughout.

1. `tags::repo` and `tag-repo-build` store the loose tags, manifests,
   catalogue and locale keys. `game-core::new_maps` installs the map list.
2. `workspace::sandbox` checks the tags named by each sandbox.
   `workspace::level_sandbox` includes the extraction record in the image
   identity and reads the locale keys while assembling the level.
3. `content::store::write_atomic` creates a temporary sibling, closes it
   and renames it. The image metadata, skeleton and extents use this
   writer. `vfs::raw_store` writes new raw files the same way, without a
   full flush of the drive for each
   ([asset-store.md](../../tools/workspace/asset-store.md#runtime-assembly)).
4. `workspace::level` checks the cached image. `vfs::store_map::open_image`
   opens the skeleton and extents, and `StoreFile` reads the raw files.
   Only native cache hits update the extent table's modification time.
   The browser pack has no file timestamps.

Studio's documents (`workspace`, `editor-core`, `scenario-edit`,
`hopper-edit`, `hud-edit`, `content-kit`, `anim-edit`) and the format crates
under them read and write through it too, `map::Map::open` and
`assets::ResourceFiles` included
([studio-crates.md](../../apps/studio-web/studio-crates.md)).

## Not converted yet

The native disc compiler in `tag-repo-build::compile` uses the host file
system; the page assembles imported levels directly from the store. In
`vfs`, the disc, the host partitions, a map override and a film's pinned map
(`film_map`) are host files: they need a mapping or positional reads. Map
packages (`content::Library`, `vfs::content_maps`, `vfs::packages`) go
through `hostfs`, and a film over one reads through the backend in the
browser.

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

## The overlay

`Overlay` (`src/overlay.rs`) lays read-only files over another `Fs`:
web-runtime's loose map folders at `/sources` over the data root
(`src/sources.rs`). `hostfs::installed` gives the installed `Fs` to wrap.

| Path | Read | Write, create, remove, rename |
|---|---|---|
| a given file | its `ReadOnly` (`size`, `read_at`), a cursor per open | `PermissionDenied` |
| a folder above one (not the root) | the given entries and the base's | `PermissionDenied`, and for all under it |
| anything else | the base | the base |

A file where the overlay has a folder, or the reverse, is refused by
`Overlay::add`. `hostfs::read` sizes its buffer by the file's length, so
a file read whole is one large read of its source.

## Limits

`MemFs::changes` goes up with every write, new file, removal and rename, so a
copy of the files is made again only when one changed (Studio's page keeps its
packages by it: [web-editor.md](../../apps/studio-web/web-editor.md#what-is-kept)).

`MemFs` holds every byte in the module's linear memory, which a Halo 3
tag store would fill; the pack file system keeps it in the page's private files instead.

## Related

- [web-content.md](../../apps/web-runtime/web-content.md), "Other discs".
- [wasm32-port.md](../../apps/web-runtime/wasm32-port.md)
