# How uniform the games are: a field count (2026-12-07)

Commit: `48fe145b62`. Reproduce: recount the converters' field tables and loss lines named below. Read by [cross-game-data.md](../cross-game-data.md) decision 1.


Counted from the converters' field tables (`h1-objects` `rebuild.rs`, `arsenal.rs`, `globals_sheet.rs`; `h3-convert` `arsenal.rs`, `vehicles.rs`, `player_globals.rs`, `hud.rs`), the defs (`defs/{unit,item,proj,matg,nhdt}.txt`) and the loss lines of [bipeds](../../games/h3/bipeds.md), [weapons](../../games/h3/weapons.md), [vehicles](../../games/h3/vehicles.md), [hud](../../games/h3/hud.md), [h1 physics](../../games/h1/physics.md), [h1 objects](../../games/h1/objects/rebuild-vehicles.md) and [h1 hud](../../games/h1-runtime/hud.md). One field is one named word, reference or flag word; a HUD part counts as one.

**same** is a copy or a unit change into a Halo 2 field, **conv** a formula, enum or flag remap, **ext** a field kept in an `h1_`/`h3_` area, record or step, **lost** a named drop. Sounds, effects and art are not counted. A cell is `same / conv / ext / lost`.

| Facet | Halo 1 | Halo 3 |
|---|---|---|
| `unit.hud` | 1 / 0 / 0 / 0 | 1 / 0 / 0 / 0 |
| `unit.movement` | 35 / 2 / 1 / unknown | 37 / 1 / 18 / 3 |
| `unit.vitality` | 2 / 0 / 1 / unknown | 19 / 0 / 1 / 4 |
| `unit.melee` | 1 / 0 / 0 / unknown | 3 / 0 / 0 / 0 |
| `weapon.hud` | 5 / 3 / 4 / 4 | 1 / 3 / 1 / 1 |
| `weapon.triggers` | 33 / 0 / 0 / 1 | 54 / 12 / 9 / 7 |
| `weapon.aim` | 5 / 0 / 0 / 0 | 6 / 0 / 4 / 0 |
| `vehicle.drive` | 3 / 0 / 48 words + `phys` / 0 | 108 / 3 / 34 / 6 (+3 types) |
| `hud.parts` | 7 / 2 / 1 / 1 | 0 / 13 / 3 / 19 |
| `hud.sensor` | 0 / 0 / 1 / 3 | 0 / 0 / 1 / 3 |
| `globals.*` | 17 / 0 / about 37 / 1 | 20 / 0 / 29 / 0 |
| Total | 109 / 7 / about 93 / 10 | 249 / 32 / 100 / 43 |

Where a cell says `unknown`, the repo does not say: `unit.vitality` for Halo 1 disagrees between [objects.md](../../games/h1/objects/objects.md) ("stays out") and the role audit ("uses H1 vitality"), so only the two maxima the sandbox sets are counted; Halo 1's unmapped biped flag bits, trigger flags and `unit` melee fields are not listed anywhere. Not counted for want of a source: `globals.water`, `.announcer` and `.materials` in either game, `unit.grenades`, `unit.camera`, `unit.body`, `vehicle.behaviour`, `vehicle.seats`, `weapon.melee`, `hud.alarms`. Halo 3's 18 `unit.movement` extension fields include 12 foot, root and pivot numbers the step does not read; its leap block (11 words) is not carried and not counted.

What it means:

- **Same dominates where the games share a body of rules.** Movement, triggers and barrels, aim, melee and vitality are 70 to 95 percent same or conv in both games (Halo 3: 249 same and 32 conv of 424 fields; Halo 1: 116 of about 219). The Halo 2 fields already are the facet there, so a fill that copies them is sound. Same names are not same behaviour: Halo 3's `vehicle.drive` fields copy into Halo 2's drive types, which run Halo 2's laws.
- **Mostly extension: `vehicle.drive` and `globals.*` for Halo 1, `hud.parts`, `hud.sensor` and `vehicle.drive`'s Hornet and Chopper for Halo 3.** Halo 1 keeps its whole drive and player rows verbatim in the `h1mv` record, in Halo 1's layout and units, for `h1-sim`. Halo 3's HUD is a planner, not a field map: 13 of 35 parts convert and 19 are named losses. These stay bound or per game.
- **The extensions do not meet.** Of about 193 extension fields, one meaning is in both games (gravity: Halo 1's constant in `h1_sim::gravity`, Halo 3's `gravity_scale`). Halo 3's extension fields are already named by meaning (`climb_inflection_angle`, `ground_adhesion_velocity_scale`); Halo 1's are an opaque record.
- **Verdict on decision 1: it favours c.** What is shared is Halo 2's own fields, which both options keep. The leftover is one game's, and a facet area under option a would hold one game's fields per facet and be empty for the other. Option a pays off per facet, once a second game fills the same extension field; `unit.movement`, `weapon.triggers` and `weapon.aim` are the first candidates, since Halo 3's extension there is already meaning-named. Under c, a fill still copies the Halo 2 fields and leaves a donor's per-game area off the object.

