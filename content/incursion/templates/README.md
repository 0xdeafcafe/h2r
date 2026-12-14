# Incursion place templates

Twenty-five places the Director reads for ideas before it builds one of its
own. A template is a whole place in local coordinates: the ground, the
structures on it, two or three ways through, one order and the squads that
arrive. The full map that shows five places chained is
[`../maps/falls-road.json`](../maps/falls-road.json).

| File | Theme | Ids |
|---|---|---|
| `highlands.json` | canyons, ridge roads, a mesa | `high-*` |
| `coasts.json` | beaches, an island, a harbour, a crater lagoon | `coast-*` |
| `unsc.json` | human bases and roads | `unsc-*` |
| `relics.json` | Covenant and Forerunner sites in open country | `relic-*` |
| `links.json` | joins (tunnel, broken bridge, descent) and two set pieces | `link-*` |

## Style

Halo 2's art style only. A layout or an encounter may borrow what a space in
Halo 1, 2 or 3 does, said in the template's own words under `inspired_by`;
none copies a map. No approved card of the visual bible covers these places:
the faction rules follow the encyclopedia's Look rules (human: chamfered
rectangles, concrete, steel, olive, signs at doors; Covenant: one dominant
curve, violet shell, thin light slits; Forerunner: 90 degree plans with 30 and
60 degree braces, grey-blue stone, one warm inlay).

## Format

A file is `{"format": "incursion-templates/1", "theme", "templates": [...]}`.
Every coordinate is in world units (1 wu is about 3 m), local to the place,
origin at its south-west corner, x east, y north.

| Field | Holds |
|---|---|
| `id`, `name`, `kind` | `kind` is `region` or `join` |
| `inspired_by`, `pitch`, `faction` | where the idea comes from, the place from the driver's seat |
| `footprint` | `cells: [w, h]` in 32 wu cells (at most 48), `relief_wu` |
| `sketch` | an ASCII plan, north up |
| `terrain` | a `director.terrain` spec without `cells`; materials are roles |
| `sites` | `director.site` specs, each with an `id` and a `note` |
| `lines` | the ways through, which meet again |
| `order` | the place's one order: `text`, `kind`, `win`, `result_next` |
| `encounters` | `when` and `squads: [{class, count, arrival: foot, pod or phantom, at}]` |
| `joins` | where the place meets its neighbours: `edge`, `at`, `z`, `kind` |
| `knobs` | what the Director may vary a run |
| `checks` | what must be proved before the place opens |

A material is `starter/<name>` or a role the hub map resolves:
`role:ground.grass`, `ground.dirt`, `ground.sand`, `ground.snow`,
`ground.rock`, `cliff.rock`, `road.dirt`. The hub is the map built from
[`content/new-map/incursion.yaml`](../../new-map/incursion.yaml); its
`multiplayer.roles` names the shader of each role its base has one for.

The terrain and site fields and their limits are in
[the Director page](../../../docs/apps/studio/director.md#terrain).
Studio compiles the bank in: `director.templates` lists, shows and checks it, `director.template` stamps one ([Templates](../../../docs/apps/studio/director.md#templates)).

## Where they came from

Five batches written by a language model from one brief (the art rule, the
scale, the builders' vocabulary), with no picture and no retail asset as
input. Every part passes the builders' documented limits; none has been
built in a game.
