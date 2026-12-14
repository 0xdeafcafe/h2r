# Agent API: reloading the game in another sandbox

Status: Built; not yet run on a game (see "Not verified"). Part of the [agent API](agent-api.md), which holds the wire, the method index and the rules.
Code: `crates/extensions/agent/src/sim/edits.rs` (`Sim::apply_sandbox`), `crates/apps/boot/src/sandbox_apply.rs` (`sandbox_refresh`), `crates/extensions/game-core/src/map_slots.rs` (`refresh_keys`), `crates/runtime/vfs/src/level_map.rs` (`LevelBuilds::build_job`), names in `crates/extensions/agent-proto/src/sim/mod.rs` (`SANDBOX_APPLY`).
Switch: none. Offered when the game serves store levels and the `map-slots` feature is on.

`sandbox.apply {}` reloads the running level in the sandbox the
`game.sandbox.*` settings put in force
([asset-store.md](../../games/h1/asset-store.md#applying-to-the-game-in-play)).
The debug menu's **Apply to this game** calls it
([debug-menu.md](../debug-menu/debug-menu.md#sandbox)). It takes no
parameters: the sandbox is the settings'.

## Sandbox reload

| Step | Where | What |
|---|---|---|
| 1 | `Sim::apply_sandbox` | the session checks `map.reload` makes; a multiplayer host with other people in the game refuses (they would keep the old sandbox's map), bots do not count; the game transition is held |
| 2 | `sandbox_refresh` | the copier is idle and the active slot names the running level (`map_slots::can_refresh`); the level the VFS serves that slot as (`sandbox::level_of_slot`) is built for the sandbox in force on a worker (`LevelBuilds::build_job`), off the backend's lock |
| 3 | a build that fails | the call answers `REFUSED` with the store's reason in `data.why`; nothing was queued and the game goes on as it was |
| 4 | the tick boundary | the sandbox and the active slot are still the ones built for; each slot holding the level gives up its key (`map_slots::refresh_keys`, as a file reload's); the active options are replayed through retail's options queue, as `map.reload {}` |
| 5 | the load | the slot lookup misses, the copier opens the level through the VFS, whose level backend serves the image just built ([Build on load](../../games/h1/asset-store.md#build-on-load)) |

The transition is retail's own (**E**):

| Address | What |
|---|---|
| `0x18e790` (`OPTIONS_QUEUE`) | queues an options block; the main menu's campaign start (`0x23643f`) and `request_mainmenu` start games through it |
| `0x18f000` (`GAME_ACTIVATE`) | publishes the active options block the reload replays: the map, mode, game variant, difficulty and players in play |
| `0x18e810` | the pending transition: tears the game down, loads the cache, activates it ([level-boot.md](../../apps/app/level-boot.md#how-the-game-starts-its-first-map)) |
| `0x214a60` | the slot lookup, by path alone: without the retired key the level would come back in its old sandbox ([cache-slots.md](../../runtime/cache-slots.md#changed-maps)) |

The answer is `map.reload`'s with the sandbox, and no file or checksum:
`{queued, map, activation, sandbox}`. Wait for the activation as after a
reload. The build runs in wall time under the agent's 60 s deadline; a
longer build answers `TIMEOUT` with the game unchanged, finishes in the
background, and the next call is a hit.

| Refusal | `data.why` or error |
|---|---|
| no store levels on this host, the `map-slots` feature off | the method is not listed in `session.methods` |
| a film or input log plays or records | the reload's refusal reason, as `map.reload` |
| the main menu, a co-op session, a client | `map.reload`'s |
| other people on a multiplayer host | `N other people are in the game: a sandbox reload would leave them on the old sandbox's map (bots do not count)` |
| the copier busy, the slot changed | at once, or at the tick boundary |
| the sandbox can't build the level | `<map> cannot load in sandbox <id>: <the store's reason>` |
| the sandbox changed during the build | `the sandbox changed while the level was built; apply it again` |

```sh
h2 agent settings.set '{"key":"game.sandbox","value":"halo1"}'
h2 agent sandbox.apply '{}'
# -> {"queued":true,"map":"lockout","activation":4,"sandbox":"halo1"}
h2 agent session.wait '{"until":{"activation":4,"map":"lockout","phase":"gameplay","map_ticks":1}}'
```

## A headless run

`h2 serve --settings DIR` and `h2 run --settings DIR` put the sandbox in
force as `h2 play` does. The boot reads it from the run's own store
(`sandbox::boot_id_of`, `crates/apps/boot/src/lib.rs`), before the first
level opens; `sandbox::install` then keeps it in step with the settings.
A preset the file names alone (`h2 settings --data DIR set game.sandbox
halo3`, which writes no axis) sets the six multiplayer options and the campaign preset for the run, so
`[game] sandbox = "halo3"` loads every level under `halo3`.
The file is not rewritten.

A file that names axes keeps them, and the preset follows
(`custom` when they differ). Without `--settings` the run has no store:
levels load native and neither `settings.*` nor the flow above is offered.

With a store the session lists `settings.list` and `settings.set`
(`debug_menu_glue::install`), so the two calls above work on a serve:
`settings.set` moves the sandbox in force at once, `sandbox.apply`
reloads the running level in it.

## Tests


| What | Where |
|---|---|
| builds first, then replays the active options with the slot retired; the answer names the sandbox | `sandbox_apply_builds_first_then_replays_the_options_with_the_slot_retired` (`crates/extensions/agent/src/sim/tests.rs`) |
| a build refusal, a copier refusal, co-op and playback leave nothing queued | `sandbox_apply_refusals_leave_the_game_as_it_was` (same file) |
| other people refuse it, bots do not | `a_sandbox_reload_is_refused_with_other_people_but_not_with_bots` (`sim/edits.rs`) |
| a disc or content level's key retired and restored | `a_sandbox_refresh_retires_the_active_level_disc_or_content` (`game-core/src/map_slots.rs`) |
| a slot path names the level the backend serves | `a_slot_source_names_the_level_the_backend_serves` (`game-core/src/sandbox.rs`) |
| the build ahead writes the image the open hits, tells no one | `level_sandbox_a_build_job_makes_the_image_the_open_hits` (`workspace/src/level_sandbox_tests.rs`) |
| a preset the file names alone is the sandbox in force, from the boot's read on | `a_preset_the_file_names_alone_is_the_sandbox_in_force` (`game-core/src/sandbox.rs`) |
| a menu-less host with a store lists `settings.set`, and it moves the sandbox | `a_menuless_host_with_settings_offers_settings_set_and_it_moves_the_sandbox` (`game-core/src/debug_menu_glue.rs`) |
| the menu's action, its greying and its toast | `the_sandbox_page_*`, `the_apply_action_*` (`debug-menu/src/sources/settings.rs`) |

## Not verified

- A reload on a running game: that the retired key makes the copier
  reopen the level and the backend serve the new image.
- Whether phantom bots stay seated across the options replay.
- The build time of the largest campaign level against the 60 s deadline.
