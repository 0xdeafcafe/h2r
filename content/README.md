# Our content packages

Each folder here that holds a `package.toml` is one of our packages
(docs/apps/studio/studio-redesign.md, "Packages"). `boot`'s build script bakes
every file of each into `h2` (`crates/apps/boot/build.rs`,
`boot::packages`), and the game loads them before the user's own under
`<data>/packages/`.

`h2 package check content/` reports what is wrong with them;
`h2 package build content/ --base <map> -o <out.map>` writes the map a game
would read.

A package holds our own sources and data, never bytes from a disc.

`core` holds the scripts of the seven retail game types (`rules` items) and
`modes` holds our built-in list entries (`variant` items), the example and
matchmaking scripts (`rules` items) and the default hopper's playlists
(`playlist`, `playlists/default.toml`). The `.rules` files are also what
`rules::builtin` compiles in, so editing one changes the constants and the
package together.

`vr` holds how the right hand holds a weapon in VR (`vr-grip` items, one YAML a
weapon, the 20 of the measured table; docs/extensions/game/vr-head-look.md,
"Editing the grip live"). It changes no map: the game reads it loose from
`content/vr` at each map load, as the stock grips.

`lighting` holds the lightmap recipe every map's BSPs bake by (a
`lightmap` item for `all` maps; docs/engine/native-render/lighting/gpu-lightmaps.md,
"Install"). It changes no map: `h2 lighting lightmaps` and the game's
loader read it loose from `content/lighting`, and the packages under the
data root are laid over it. The bundles it bakes stay on the machine that baked them.

`halo1`, `halo2-vista` and `map-pack` hold recipes (`convert` items), not
maps: the converters read the user's own Halo 1 disc, Halo 2 Vista maps and
Map Pack disc at prepare time and write under the data root (`h2 package prepare`;
docs/apps/studio/studio-redesign.md, "Conversions").

`map-images` is not a package (no `package.toml`, nothing baked): the
official pictures of maps whose own files carry none, one folder a game
(`map-images/halo3/<stem>.jpg`, the Halo 3 DLC maps), with `SOURCES.tsv`
naming each one's URL and fetch date. Studio's Open level picker reads
them from the checkout (`h3_map::level_info::FALLBACK_PICTURES`;
docs/apps/studio/editor-scenario.md, "The Maps list's cards").
