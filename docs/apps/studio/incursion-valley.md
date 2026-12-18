# Incursion valley survey

Status: Offline through the [Studio Director](director.md#incursion-api).
Code: `crates/apps/studio-director/src/director/live/place/check/valley.rs`, `crates/apps/studio-director/src/director/live/place/check/valley/mesh.rs` and `web/incursion/survey.mjs`.
Tests: `crates/apps/studio/src/api/director.rs`, `crates/apps/studio-director/src/director/live/place/check/valley/mesh.rs` and `web/incursion/valley-bsp.test.mjs`.
Switch: none.

Choose **Structures → Save survey** in the [valley preview](../../../web/incursion/README.md#check-walking-routes).
Studio reports how the paths fit an existing destination and whether the
exported floor connects all seven sites. Neither check publishes to a game.

## Request

Send the JSON exported by `web/incursion/survey.mjs` as the params of
`director.incursion`. The request has `action: "survey"`, an optional destination
`index` (1–4, default 1) and a `survey` object. Coordinates are web metres
`[x,y,z]`, Y up, within ±250 m.

| Survey field | Input |
|---|---|
| `format`, `seed` | `"incursion.valley/1"` and the unsigned 32-bit web seed. The seed identifies the input. Studio uses the supplied coordinates. |
| `places` | Seven `{id,at}` records, one each for `intake`, `relay`, `gauge`, `reserve`, `uplink`, `vault` and `ruin`. |
| `routes` | Six `{to,points}` records. Two banks run from the middle of the level intake–relay crossing to the gauge. Each other site has a spur from a bank vertex. Endpoints must join in plan within 5 cm. Each route has 2–256 points and up to 512 m of horizontal travel. |
| `walk_cells` | Optional array of 1–4000 unique one-metre squares `[x,z,h00,h10,h11,h01]`. Supply integer origins, then heights going around each square from its minimum X and Z. Neighbours must agree on shared corners. |

## Fit to the reference gorge

`live/place/check/valley.rs` solves the opening, intervening default destinations
and a north gorge with a zeroed shape. `base` reports its checked seam,
reservation and native corridor. `counts` includes the whole prefix and gates.
Studio anchors the intake at the corridor start and maps downstream +Z to
world +X and the relay side to +Y at 3.048 m per world unit. It preserves
relative heights. `sites` reports terrain height, footing and clearance errors,
and binding to the start's navigation island. `routes` checks both directions
against terrain and solid hulls, with a 15° grade limit. `summary` gives the
counts. The top-level `status` is `samples_match` only if all these site and
route checks pass, otherwise `conflicts`.

## Local walking surface

With cells, `valley/mesh.rs` also builds an independent `walk_mesh` in local
`[x,-z,y]` axes. Each square splits along 00–11 into two triangles, each
represented by three planar quads. The native sector generator joins
matching edges. The report counts components and gives the nearest floor
sector centre distance per site, binding within 0.6 m in 3D. Its own `status`
is `connected`, `disconnected`, `missing_sites` or `error` with the generator
error.

This measures floor connectivity only. Actor passage, structure
collision, render cost and live streaming still need separate checks.
