# Forge in the browser

Status: Partly built. Firefight's ground, Map Pack bases and Forge's own map builds (AI ground, Rebuild map, Generate nav) are not made on the page.
Code: `crates/apps/web-runtime/src/forge.rs` (`take_ask`, `answer`, `put_files`, `changed_files`, `prepare`, `start`), `crates/apps/web-runtime/src/levels.rs` (`publish`), `crates/extensions/game-core/src/map_variant/elsewhere.rs` (`Elsewhere`), `crates/apps/h2-web/src/forge_maps.rs` (`run`), `web/src/halo2/forgeMaker.ts` (`ForgeMaker`), `web/src/halo2/forgeKeep.ts`, `web/src/halo2/ForgeShelf.tsx`. Tests: the unit tests in those Rust files, `web/test/halo2/forge.test.ts`.
Switch: `forge` (on), listed in [switches.md](../../runtime/switches.md).

The game in the browser plays Forge as the desktop's does: the lobby's mode
row, the kit, the saved maps and a game type on one of them. The game has one
thread, so a map is hashed and built in a worker of its own while the lobby
goes on. Everything is made from the visitor's disc in their browser and stays
there.

## The build

```
lobby pick ── known::hash / Elsewhere::build ──> forge.rs queue
                                                     │ h2rt_forge_ask, between frames
                                                     v
                                    gameWorker.ts ── ForgeMaker ── worker.ts
                                                                     │ h2w_forge_make
                                                                     v
                                                  forge_build::build_in over the disc's maps
                                                     │ says, built, failed
                                                     v
h2rt_forge_answer ── <data>/maps/forge-<id> ── levels::publish ── build_answered ── the lobby can start
```

| Ask | The worker does | Answer |
|---|---|---|
| `hash` | reads the disc's map and hashes it | its SHA-256, or none when the disc has no such map |
| `build` | builds the document's package with the desktop's own builder | what it is at (`says`), then the package's files, or a refusal of the [rules table](../../extensions/forge/forge-map-variants.md) |

The lobby's status line reads "Building Lockout... Adding the pieces (2 of 3)".
A pick the player leaves changes nothing when its answer comes; its package
stays for the next time.

`levels::publish` makes the map list again with the package in it, puts the
offer on the data partition and has the VFS read it (`map_select::publish_with`).
The package's base is a region of the disc, which the data root's file system
has at `/disc/halo2.iso`, read-only.

The cache slots are sized for a map larger than the disc's own while Forge is
on (`Menu::configure_cache`).

## Kept between visits

| What | Where | Bound |
|---|---|---|
| Map variants and prefabs | `h2-forge-files.json` in the origin private file system: each file's text by its path under the data root | none |
| Built maps | `<data>/maps/forge-*`, in the [data root's pack](web-content.md) | 512 MB (`KEPT_MAPS`); one that goes is built again when it is picked |

The page's file is the truth: the runtime's `map-variants` and
`forge/prefabs` folders are emptied and filled from it before each boot
(`h2rt_forge_put`). After a step that saved, renamed or deleted one
(`forge::files::revision`), the worker takes them all (`h2rt_forge_files`) and
writes what changed over what is kept, so two tabs keep each other's maps. A
file that does not read back is said and never written over.

A game ick plays reads and writes the same file.

## To and from the desktop

**Forge maps** in the room's foot lists the saved files. Pressing one downloads
it under its desktop name; **Add a Forge map** takes `.h2mapvariant` and
`.h2prefab` files. On the desktop they go in `<data>/map-variants/<map>/` and
`<data>/forge/prefabs/`.

## A start in Forge

`play=<map> forge=1` starts a level in Forge with no menu
(`PlaySetup.forge`). For a map of the disc the worker first asks for its kit
(`h2rt_forge_prepare`) and answers what Forge asks before the boot, and the
game starts on the built map. A map file the page hands over is edited as it
is: it has the kit only when it was built with one.

## Controls

`services::install_xapi` puts Forge's gate (`game::forge_controls::gate`) before
the game's own pads, as the desktop's boot does. The keys, the captured mouse's
look and buttons, and the wheel go to Forge first (`forge_input.rs`, with the
desktop window's own key table,
[forge-quickstart.md](../../extensions/forge/forge-quickstart.md)); what Forge
does not take goes to the game. Escape lets go of the captured mouse first, and
the game never sees that press: the browser keeps it.

## Not verified

- Any of it run in a browser: the build's time and memory in the worker, a
  start on the built map, a save and its return at the next visit.
- The memory a built map takes while the data root is in memory (a game ick plays, or another tab holding the pack).

## Related

- [web-content.md](web-content.md): the data root and the map list.
- [forge-map-variants.md](../../extensions/forge/forge-map-variants.md): the document, the package and the lobby.
- [web-play.md](../studio-web/web-play.md): Play in ick.
