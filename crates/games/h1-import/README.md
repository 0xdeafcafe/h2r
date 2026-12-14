# h1-import

The Halo 1 import into the tag store: assets once, objects, and each level
as a scenario with its BSPs (docs/games/h1/asset-store.md, "Import CLI").
`cmd-h1` runs it from `h2 import halo1`; `web-runtime` runs it on the Halo 1
disc a visitor adds to the page. One implementation: the disc is a
`disc::DiscRef` (a file, or a reader the host gives), files go through
`hostfs`, clocks through `timeline::host_clock`, and on `wasm32` the worker
fan-out runs in order (`workers`).

- `src/import.rs`: the import (`import`, `Request`, `Summary`)
- `src/console.rs`: what the import prints and its log
- `src/disc.rs`: where a disc is read from
- `src/workers.rs`: bounded fan-out, sequential on `wasm32`
