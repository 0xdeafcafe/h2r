# mappack-layout

The Multiplayer Map Pack disc's layout: the content packages it holds (`Plan`) and the package each map becomes (`layout`: a signed `ContentMeta.xbx`, a version 2 `patch.lvl`, the map's entry on the disc). Shared by `h2 import-mappack` and the browser's install; it reads the disc and makes only small files.

## Where it sits

`formats` domain. Depends on `content`, `xiso` and `anyhow`. `src/lib.rs` only. Signing is passed in (`Signer`), so the crate has no kernel dependency.

## Tests

`cargo xtask test -p mappack-layout`; the layout is also exercised by `cmd-live`'s `mappack_cmd` tests.

## Docs

- [formats/content/map-pack.md](../../../docs/formats/content/map-pack.md)
