# sim-tags

The simulation's typed tag store: Rust structs generated from the tag definitions, decoded from a byte source and held by tag index. It has no guest dependency.

## Where it sits

`rewrites` domain, guest-free. Depends on `sim-core`; dev-depends on `tags` (the generator). Used by `sim-objects` (`Def`, `GuestTags`) and `sim-bridge`.

## Layout

- `src/lib.rs`: `TagBytes`, `TagRef`, `StringId`, `Decode`, `Record`, `Fault`.
- `src/read.rs`: the little-endian field readers the generated code calls.
- `src/store.rs`: `TagStore`, with its epoch and per-tag invalidation.
- `src/generated.rs`: written by `cargo xtask tags-gen`; never edited.

## Tests

`cargo xtask test -p sim-tags`. No disc needed. `generated_file_is_current` fails when `generated.rs` differs from `tags::rustgen`'s output.

## Docs

- [engine/tag-store.md](../../../docs/engine/sim-tags/tag-store.md)
