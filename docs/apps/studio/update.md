# Out of date, and restart

Status: Built.
Code: `crates/apps/studio/src/update.rs` (`Watch`, `Update`, `relaunch`), `src/app/restore.rs` (the level and chain a restart keeps), `src/play.rs` (`launched_h2`), `src/ui/bar.rs` (the bar items), `src/api/update.rs` (`studio.update`, `studio.restart`), `src/main.rs` (the relaunch and `--restore`). Tests: `src/update.rs`, `src/app/restore.rs`, `src/api/tests/update_tests.rs`.
Switch: none.

Studio says when it, or the game it started, is older than the binary on
disk, and restarts either from one click. The state is `App::update`
(`update::Update`); the bar, `studio.update` and `studio.restart` read and
act on the same state.

## What is watched

| Item | Watched | Out of date when | Bar item |
|---|---|---|---|
| Studio | the running executable's path (`Watch::from_current_exe`), by the window only | the file there has another length, modified time, device or inode, and held still for a second | **Update ready · Restart** |
| The game | the `h2` the editor launched (`Launch::h2`), while its child runs | the same test on that path | **Game out of date · Restart game** |
| Settings | whatever calls `Update::require_restart(reason)` | always, until Studio restarts | **Restart needed** |

`Watch` looks once a second and fires once. A write in progress, or a
rename that leaves no file for a moment, does not fire. A game Studio
connected to (not launched) has no watch: Studio does not know which
binary it runs. When Studio is also out of date, **Update ready** replaces
**Restart needed** and its tooltip lists the reasons.

## The bar

The items sit left of the game link in the global bar (`ui::bar::draw`)
and give way to the link when the window is narrow. A click on a Studio
item dispatches `Action::RestartStudio`; a click on the game item asks the
launched game to stop and start again on the open document (the same
requests as Stop and Play).

**Rebuild the game**, with the toolbar's run commands and in **Game** (⌘B),
builds the game's `h2` first and
restarts it only once the build has worked: [engine-loop.md](engine-loop.md).

## Restarting Studio

On normal launch, Studio restores the last closed workspace from its data
directory. The snapshot holds the open source and scenario, active editor,
navigation chain, the panes round each screen, and whether Home or the Tag
Repository was in front. An explicit document on the command line opens
directly.


Quit and Restart Studio check the same unsaved work (`src/app.rs`).
After the tool save prompts, Studio lists remaining drafts, including
inactive Pixels layers, fonts, animations, VR poses, shader overrides,
rules, variants, skulls, campaigns and mode layouts. Cancel to save them
in their editors. Only an explicit discard continues with these drafts
unsaved.

Once the window has closed,
`main` writes the source, level (or package entry) and the chain to
`<temp>/h2studio-restore-<pid>.json` and starts `current_exe` with the
arguments this Studio had, in place of any `--restore`, plus
`--restore <file>`. The new Studio reads and deletes the file after its own
arguments have opened their source, then opens the level and sets the
chain (`App::apply_restore`). A level or link that cannot be restored logs
the reason; the rest still applies. Nothing else of the session (selection,
camera, game link) is kept.

## Agent API

| Method | Does |
|---|---|
| `studio.update` | `{studio:{update_ready, watching, can_restart}, game:{out_of_date}, restart_needed:[...], items:[{restart, label, tip}]}` |
| `studio.restart {what}` | `studio`: `RestartStudio`; answers `{requested, held}` (`held`: the save prompt is waiting). Refused in `h2studio --serve`: there is no window to restart. `game`: Stop then Start, as `game.stop` and `game.start`; refused with no game Studio started |

See [agent-api.md](agent-api/agent-api.md).
