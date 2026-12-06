# Guardian's game start: headless boots

Evidence for [scenario.md](../scenario.md), "The base map's copies" and "Items: the sandbox rows".

## 2026-12-05

Commit: master `9aa9660dc8` (the serve binary and the game image); the store as `h2 import halo3 --map guardian` wrote it on that commit. Method: `H2_OPT=2 H2_LEVEL=guardian h2 serve disc/halo2.iso --out <image> --socket <sock>` headless, then `h2 agent world.count`, `world.query {"kind":["player"]}` and the log, each after 600 to 900 map ticks. The store edits were made by hand to stand for the converter's output (the binary could not be rebuilt in the run) and put back afterwards.

| Store | Built map | Game |
|---|---|---|
| as imported (main files) | builds | `world.count`: `player` 1 only, no biped physics; `rules: idle: this machine is not the game engine's authority`; `hud_kit`: no text widget in `ui\hud\masterchief`, no `ui\hud\scoreboard` |
| entry with all 2,159 of `beavercreek`'s variants | refused: `the sound gestalt: invalid: ugh! block: an extra-info resource pointer`; the game falls back to `mainmenu` | menu |
| entry with `beavercreek`'s variants but `snd!` and `ugh!` (890) | builds | biped spawned with physics; `hud_kit: 142 widgets joined 2 HUDs`; rules start (Slayer, engine 6); no weapon or equipment |
| as above, and the 23 netgame equipment entries naming the collections (`multiplayer\single_weapons\*`, `multiplayer\powerups\*`) | builds | `world.count`: `player` 1, `weapon` 13, `equipment` 10 |

Lockout on the same binary and image, for comparison: `crate` 15, `equipment` 16, `player` 1, `scenery` 5, `weapon` 14; its one starting equipment entry names `multiplayer\single_weapons\smg`.

Reproduce: re-import Guardian with the fixed converter (`h2 import halo3 disc/halo3.iso --map guardian --disc disc/halo2.iso --force`), boot as above, and read `world.count`.
