# crates/formats

Disc, tag and file formats, ours and the game's: parsers, writers and
codecs that are plain data in and plain data out. A crate here has no guest
memory and no host window, device or thread. It may not depend on any other
domain (`scripts/crate-domains.toml`, checked by `cargo xtask crate-graph
layers --check`), so every other domain can use it. Where one format
crate needs another it depends on it directly (`tags` on `map`, `asf` on
`xiso`). The rules are in
[docs/dev/crate-structure.md](../../docs/dev/crate-structure.md).

| Crate | What |
|---|---|
| [asf](asf/) | Bounded ASF container demuxer for the game's WMA streams |
| [content](content/) | Map packages: manifest, `MapId`, patch readers and the resolver |
| [content-hash](content-hash/) | SHA-256 digests as lowercase hex (`Sha256`, `Hasher`) |
| [font](font/) | Packed bitmap font parser, encoder and CPU text rasteriser |
| [forge-doc](forge-doc/) | Forge documents, portable ops and the host-stamped edit log |
| [game-markers](game-markers/) | Game type markers: the shapes Forge and Studio draw, and the area a hill or a site covers |
| [host-dirs](host-dirs/) | The per-user data, cache and config directories under each host's convention |
| [host-log](host-log/) | Canonical hash-chained host commands for Forge and Firefight |
| [hs](hs/) | Compiled HaloScript: decode, check, cast, and the script VM |
| [jma](jma/) | JMA animation source text, and a camera's frames as `trak` control points |
| [key-curves](key-curves/) | Keys on a value over time and the curve between them, for anything with a timeline |
| [level-packs](level-packs/) | The per-level files our bakes write: lightmap bundle, texture and water packs, relight pages |
| [map](map/) | Cache v8 `.map` reader and writer |
| [mopp](mopp/) | Havok MOPP code for structure BSPs: query model, validator, compiler |
| [movies](movies/) | Transcoded movie manifest, lookup and resumable installer |
| [pathfind](pathfind/) | AI pathfinding data: decode, generate, compare, emit |
| [rules](rules/) | Scripted game types: the rules language, verified IR, capabilities and VM |
| [settings](settings/) | Host settings as a schema, one store, one writer for `settings.toml` |
| [shader-program](shader-program/) | A compiled shader of our own as plain data, for its editor and the renderer |
| [shaders](shaders/) | NV2A vertex microcode and register combiners to WGSL |
| [tag-defs-data](tag-defs-data/) | The checked-in tag definition files, installed into `tags` at startup |
| [tags](tags/) | Tag definitions, codecs, repository and owned domain types |
| [tags-material](tags-material/) | Materials resolved from `shad` tags into ready-to-draw passes |
| [ui-raster](ui-raster/) | The UI preview's canvas and dialog blur |
| [variants](variants/) | Game variants: the 0x130-byte record, schema, saved files, editor state |
| [vr-grip](vr-grip/) | The VR grip document and the `vr.grip` calls' wire types |
| [xbe](xbe/) | Parser for Xbox executables |
| [xiso](xiso/) | Reader for the Xbox DVD filesystem (XDVDFS) |
