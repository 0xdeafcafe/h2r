# hostfs

The file system the data root lives on. Natively `hostfs` is `std::fs` (a re-export, so host behaviour is the same code); on `wasm32` it is the same API over an in-memory file system the page can swap for a persistent one. The converters and the readers of the data root (`new_maps`, `ContentMaps`, the tag store) call `hostfs::` where they called `std::fs::`.

## Where it sits

`formats` domain; no dependencies. `src/lib.rs` is the facade, `src/fs.rs` the [`Fs`] trait (the cut), `src/mem.rs` the in-memory `MemFs`, `src/api.rs` the `std::fs`-shaped functions and types over a [`Fs`] (compiled on every target so host tests cover them; the facade uses them on `wasm32`).

## Tests

`cargo xtask test -p hostfs`.

## Docs

- [formats/hostfs/hostfs.md](../../../docs/formats/hostfs/hostfs.md)
