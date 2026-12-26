# zstd-any: zstd with or without a C compiler

Status: Built.
Code: `crates/formats/zstd-any/src/lib.rs` (the choice), `src/pure.rs` (the browser's side). Tests: `crates/formats/zstd-any/src/pure/tests.rs`.
Switch: none. Feature: `c`.

Lightmap bundles, films, start points and snapshots are zstd frames. The
`zstd` crate builds the C library, and a `wasm32-unknown-unknown` build has
no C compiler unless one is set up for it. `zstd-any` gives both the same
calls.

## The choice

| Build | What `zstd::` is | Frames written |
|---|---|---|
| native | the `zstd` crate, re-exported whole | the C library's, at the level asked for |
| `wasm32` | `pure`, over `ruzstd` | one level, about the C library's level 1, with a checksum |
| `wasm32` with feature `c` | the `zstd` crate | as native |

- A user names it in its manifest as
  `zstd = { package = "zstd-any", path = "..." }` and calls it as the real
  crate, so its source is the same on every target.
- Each side reads the other's frames. A bundle packed in the browser opens
  natively and the reverse; it is larger, as `ruzstd` has one compressing
  level.
- `pure` compares a frame's checksum with its contents. `ruzstd` reads the
  checksum and leaves that to its caller.
- `web-runtime`'s `services` turn `c` on: the browser game records films and
  `scripts/game-web.sh` sets a C compiler up for it. Cargo unifies features,
  so one build has one side.

## Limits

- `pure` has the calls our crates make (`bulk`, `stream::read::Decoder`,
  `stream::Encoder`, `decode_all`, `encode_all`, the checksum setting), not
  the whole crate. There are no dictionaries.
- `stream::Encoder` holds the input in memory until `finish`.

## Related

- [hostfs.md](../hostfs/hostfs.md): the same shape for files.
- [web-editor.md](../../apps/studio-web/web-editor.md): what Studio needs in the browser.
