# Space generator

Status: Design. Nothing here is built; the hand-written skeleton ([layout](../studio/incursion-layout.md)) still makes every destination.
Code: none. Planned homes are in [Interfaces](#interfaces). It builds on [`pathfind::interior`](../../../crates/formats/pathfind/src/interior.rs), [`pathfind::terrain`](../../../crates/formats/pathfind/src/terrain.rs), [`pathfind::metrics`](../../../crates/formats/pathfind/src/metrics.rs) and [`retail_disc`](../../../crates/apps/studio-director/src/director/live/place/region/retail_disc.rs).
Switch: none.

Retail Forerunner complexes are cut into pieces with sockets, and each
complex is rewritten as a graph of piece tokens: a record of how Bungie
assembled it. A network trained on those graphs writes new complexes. The
ground gets the same treatment with terrain tiles. Samples are made by the
hundred with no game running, scored, shown to the owner as a sheet of the
best, and the picks train the next round. The rule that must hold: every
surface is retail geometry, the networks only choose which piece joins
which, and the checks only accept or refuse.

```mermaid
flowchart LR
  disc[owner's disc] -->|h2 playspace kit| lib[library: piece types, sockets, ground tiles]
  lib -->|re-express retail| corpus[corpus: socket graphs, tile grids, layouts]
  corpus -->|space-train, Burn| nets[layout, building and ground networks]
  story[ring story: stages and connectors] --> gen
  nets --> gen[generate: constrained decoding]
  gen --> real[realise offline: soup + views]
  lib --> real
  real --> score[score: validity, metrics, copy, judge]
  score --> sheet[top 24 sheet]
  sheet -->|owner's picks| nets
  score -->|accepted samples| nets
  sheet -->|a picked space| game[the game: patches, hulls, objects]
```

| What fails today | What replaces it |
|---|---|
| canyon, yard, deck and roads from rules | a layout sampled per stage, then filled by the piece networks |
| structures are boxes | retail pieces joined socket to socket as retail joined them |
| interiors are chunks stitched by door size, across styles | interiors are pieces of the same complex language, one family a complex |
| a result is judged one slow game run at a time | hundreds an hour scored offline, the owner sees the best 24 |
| checks press and bend the layout | decoding only allows valid moves; checks refuse; nothing is bent |

## End state

Three learned parts make a fully dynamic mode: generators make every kind
of space, a critic knows which are best, and a composer orders them into
a run and adapts it to the player.

```mermaid
flowchart TB
  subgraph Generators
    L[layout] --> B[building: exteriors, complexes, interiors]
    L --> G[ground]
  end
  subgraph Critic
    J[judge on views] --> W[reward model]
    A[automatic scores] --> W
  end
  subgraph Composer
    D[neural Director: non-language net]
  end
  play[player: watched signals] --> D
  story[ring story] --> D
  D -->|Brief| L
  B -->|Sample| W
  G -->|Sample| W
  W -->|Verdict: rank among candidates| D
  D -->|the chosen Place| game[the game]
  owner[owner's picks] --> W
  W -->|accepted samples| Generators
  game --> play
```

| Part | Covers | Learns from | Step 0 form | End form |
|---|---|---|---|---|
| generators | buildings, interiors, ground and layout, for every family and archetype, as one pooled model each with family and archetype as inputs | the retail corpus, then accepted samples | one building transformer on one Delta complex | the three networks over both games |
| critic | which sample is best | the owner's picks and the automatic scores | fixed gates and rank weights | judge and reward model; ranks candidates live |
| composer | which stage comes next, in which family and archetype, joined by which connector | the ring story's order, then play | a fixed list of briefs | the neural Director (`creative::policy`), revising the chain from what the player does |

The three meet at three types, fixed from step 0 so each part is
replaced behind them and nothing is thrown away.

| Interface | From → to | Holds |
|---|---|---|
| `Brief` | composer → generators | stage, family, archetype, size, entry and exit ports, the previous stage's edge, the next stage's landmark, seed |
| `Sample` | generators → critic, realise | the socket graph, the tile grid, the layout, and the source of every piece and tile |
| `Verdict` | critic → composer, trainer | gates passed or the reason refused, each score, one rank value, and the feature vector the reward model reads |

| Built at step 0 | Still used at the end as |
|---|---|
| cutter, library, language | the same, with more families cut |
| constrained decoder | the decoder of every building sample, offline and live |
| offline realise and scores | the critic's automatic half, and the gate before any `Place` reaches a run |
| `h2 playspace round` | the offline trainer's loop; the live path is the same generate, score, rank with a few candidates a stage |
| the owner's marks | the reward model's training set |

Live, the composer asks for a stage ahead of the player, the generators
return several candidates, the critic ranks them, and the best that
passes the playability checks is placed. What the player does (route
taken, pace, fights won or avoided) changes the next `Brief`.

## Pieces

A piece is a part of a retail complex between natural seams. Cutting is
the hardest part of this design: a bad seam gives sockets nothing fits.

```
structure BSP ─▶ built surfaces ─▶ complexes ─▶ seams ─▶ pieces ─▶ dedupe ─▶ types
                                                  │                  │
                                                  └──▶ sockets ──────┴─▶ socket classes
```

| Seam, in order of trust | Source | Gives |
|---|---|---|
| instanced geometry | each placement of a definition (`sbsp+0x140` rows) | a ready piece and its type: the artists' own module, already repeated |
| doorway | a portal that passes `interior::socket` (0.8 to 6 wu wide, 0.9 to 4 high) | a door socket between two rooms |
| open plane | a level portal 6 to 48 wu wide between clusters | a hall-to-hall or hall-to-outside socket |
| bay line | peaks in the offsets of wall planes along the complex's two wall axes, where the cross-section on the plane repeats | repeated bays of a hall, wall or colonnade |
| floor level | peaks in the heights of upward surfaces | storeys, decks over rooms |
| material change | a closed loop of edges where the shader family changes (built to rock) | where a complex meets its cliff |

| Step | What |
|---|---|
| built | collision surfaces of the structure and its instances with a built shader (`metrics::ground_of`); natural rock goes to the ground language |
| complex | surfaces joined by shared edges or by a doorway; one complex is one sentence |
| cut | planes and portals above split the complex; a surface crossing a plane is clipped; a cell under 1 wu merges into its largest neighbour |
| socket | each cut face: outline polygon, centre at its lowest edge, outward normal, and the cross-section of geometry on the plane (the profile) |
| socket class | sockets grouped by kind (door, open plane, bay, floor), width and height within 5%, and profile match within 0.1 wu; a class is a symbol of the language |
| type | pieces with the same geometry: centred, tried at 4 turns and a mirror, corners quantised to 0.05 wu, hashed; near misses (under 2% of area differing) join the type and keep their own surfaces as variants |
| kind | deck, ramp or stair (walkable at 15 to 45°), pillar, facade, door facade, roof, bridge span, room, hall bay, relic (a whole complex up to 16 wu), cap |
| footing | per piece: ground height around its base, share buried, sides that stood against rock |
| cap | per socket class, the retail pieces that end it: a closed door, a wall bay, a rock face |

A cut is clean when both sides of every seam carry the same socket class
and putting the pieces back rebuilds the complex within 0.05 wu. The
cutter reports, per complex, the share of built area in clean pieces, the
type count and the reuse (pieces per type). Only clean pieces enter the
language; the rest of a complex is kept whole as one set piece type.

Pieces are retail geometry: they live in `$RUSH_KEEP` and the player's
data folder. The repo holds the cutter and counts.

## The language

A complex is a graph: nodes are placed pieces, edges are joined sockets.
It is written breadth first from a root piece, one statement per open
socket, oldest socket first.

```
<family> <archetype> <size bin> <root type>
  socket 0 of root:   <type 41> <its socket 2> <turn 1>     join a piece
  socket 1 of root:   <cap 7>                               end it
  socket 2 of root:   <exit>                                a way out to the ground
  socket 0 of #1:     <type 12> <its socket 0> <turn 0>
  ...
<end>      when no socket is open
```

| Token | Count | Meaning |
|---|---|---|
| family, archetype, size bin | about 10, 14, 8 | conditioning |
| piece type | per pooled corpus, **S**: 300 to 800 | which piece |
| own socket, turn | up to 12, 4 with a mirror bit | how it attaches; the position follows from the two sockets |
| cap | one per socket class | close this socket |
| exit | 1 | this socket opens on the ground; the layout wants one where the route enters |

A join needs no position tokens and loops need no tokens: when a placed
piece leaves a socket facing an open socket of the same class within
0.1 wu, the two are joined. Each retail complex is written once from each
of its pieces as root, so a complex of 200 pieces gives 200 sentences.

## Networks

| Network | Writes | Form | Conditioned on |
|---|---|---|---|
| layout | per stage: route, landmark cells, complex footprints, ground archetype, on a 16 wu grid of 16 × 12 | masked-token transformer, under 1 M weights, started from a masked retail layout of the family | stage of the ring story, family, ports |
| building | a complex as the sentence above | autoregressive transformer; width and depth chosen by loss on a held-out complex, starting at 0.5 M weights, a few million at most | family, archetype, size, the footprint and entry sockets from the layout |
| ground | a grid of ground tile tokens | transformer over the tile grid | family, the layout's route and footprints |

All three train in one Burn crate (wgpu backend) and run in the game as
plain forward passes, as `region/mlp.rs` and `neural/network.rs` do.

### Constrained decoding

At each step the decoder masks every token that cannot be placed, so a
finished sample is valid by construction.

| Mask | Rule |
|---|---|
| class | the piece's chosen socket is of the open socket's class, and that pairing of types occurs in retail (or the pair passes same-socket substitution) |
| overlap | the piece's volume, on a 0.5 wu occupancy grid, shares under 2% with what is placed |
| footprint | the piece stays in the layout's footprint and under its height |
| budget | pieces and surfaces left for the complex |
| ending | once the size is reached only caps, exits and loop-closing pieces remain |
| dead end | a socket with nothing allowed takes its cap; a class with no cap backtracks up to 16 statements, then the sample is dropped and counted |

### Small data

| Measure | What |
|---|---|
| pooling | all Forerunner architecture in one model with the family as an input: Delta, Regret, the Sentinel wall, the Quarantine Zone, the cliffs levels, and Halo 1's island, control room and swamp facility through `h2 h1 playspace`'s reader |
| every root | each piece as root, a new sentence each |
| mirror and turn | the whole complex mirrored; turns are free because joins are relative |
| same-socket substitution | a piece swapped for another type with the same socket classes in the same places and a bounding box within 10% |
| sub-graphs | connected parts of a complex with the cut sockets capped |
| baseline | socket-conditional counts (which type follows on this class, given the parent type) run through the same decoder; the network must beat it on held-out loss and on the scores below to be kept |

| Unit | Count | Evidence |
|---|---|---|
| maps on the Halo 2 disc | 27: 15 campaign scenarios (13 playable), 12 multiplayer | **S**, `h2 playspace kit --count` |
| 05b_deltatowers, BSPs 0 to 2 | 101 clusters, 178 portals, 75,398 surfaces, 45 doorway sockets | [retail interiors](notes/2026-12-20-retail-interiors.md) |
| 06a_sentinelwalls | 552 clusters, 819 portals, 134,613 surfaces, 96 doorway sockets | same note |
| Forerunner complexes, both games | 40 to 80 | **S**, the cutter's report |
| pieces a complex, types a family | 100 to 400; 100 to 300 | **S**, the cutter's report |
| raw statements | 10,000 to 30,000 before the measures above | **S** |
| 32 wu play spaces | 8,448 over 25 levels | [region fit](notes/2026-12-19-region-fit.md) |
| 64 wu outdoor ground windows | 208 (05a), 175 (05b): about 6,100 tiles of 16 wu | [retail ground](notes/2026-12-20-retail-ground.md) |

At 10,000 to 30,000 raw statements a transformer of a few million weights
memorises the corpus. The size is therefore set by held-out loss, the
count baseline stays beside it, and the copy score below decides whether
a model is used.

### Ground

The ground language is a codebook of retail terrain tiles.

| Part | What |
|---|---|
| tile | 16 wu, 33 × 33 heights at 0.5 wu with a 4 wu overlap margin, less its mean plane; ground label per sample; the scenery that stood on it |
| codebook | 256 codes by vector quantisation of the tiles; a code decodes to a retail tile of that code, never to an average |
| token | code, mean height bin (2 wu), tilt bin |
| adjacency | the height profile along each tile edge is the ground's socket: neighbours must agree within 1 wu before blending |
| network | writes the 16 × 12 grid given family, route cells (held to a walkable grade) and footprints (held to each complex's footing) |
| seams | neighbours blend across the overlap along the cut of least height difference |
| objects | each tile brings its own scenery classes; positions follow the family's spacing statistics (`retail_ground::place_in`) |

Complexes meet the ground through footing: the ground under and around a
piece takes the height the piece stood at in retail, a buried share is
buried, and a side that stood against rock gets rock tiles behind it.

## The loop

One round makes hundreds of spaces, scores them all, shows 24.

```mermaid
flowchart LR
  G[generate 500] --> R[realise offline]
  R --> V{validity}
  V -->|fail: counted by reason| X[dropped]
  V --> M[metrics, copy, judge]
  M --> K[rank, drop near-duplicates]
  K --> S[sheet: top 24 beside retail]
  S --> O[owner picks]
  O --> T[retrain: retail + accepted, picks weighted]
  M --> T
  T --> G
```

### Offline realisation

No game runs. A sample becomes a polygon soup with shader labels (pieces
at their transforms, ground tiles as triangles), the same form
`metrics::tiles` and `place::playspace::polygons` use. A software
z-buffer in the tool draws six views of it: four obliques, a top view and
one at eye height from the entry. Each view is drawn twice: depth and
normals for the judge, and flat shading tinted by shader for the sheet.

### Scores

| Score | Gate or rank | Measure | Pass |
|---|---|---|---|
| sockets closed | gate | every socket joined, capped or an exit | all |
| overlap | gate | occupancy shared between pieces | under 2% |
| walkable | gate | reach from the entry over 1 wu cells at up to 45° with 1.6 wu headroom (as `region` `Reach`) | every exit reached; 90% of walkable floor reached |
| stands | gate | each lowest piece's footing meets ground within 0.35 wu (`check/footing.rs` `SEAT`) | all |
| budget | gate | surfaces | under 8,000 a destination: a run holds 16,384 hulls (1024 instances of 16), one a surface, and two destinations stand at once |
| play space | rank | `metrics::distance` of each 32 wu space to the target archetype | at or under that archetype's retail baseline ([region fit](notes/2026-12-19-region-fit.md)) |
| language | rank | type frequencies, joins per piece, storeys, piece count against the family's retail complexes | within the retail range |
| copy | gate and rank | share of the sample's connected 4-piece sub-graphs found in a retail complex; largest sub-graph shared with one retail complex | under 60%; under 25% of its pieces |
| judge | rank | a small conv net on the depth and normal views, trained to tell retail views from generated ones; the score is its retail probability | ranks only |
| spread | rank, over the round | near-duplicates (over 80% of 4-piece sub-graphs shared) keep their best | |

Every joined pair already occurs in retail, so the copy score starts at
4 pieces. The judge sees depth and normals only: it compares shape and
massing, not textures or light, and no retail picture reaches a
generator.

### The owner's part

| Step | What |
|---|---|
| sheet | the top 24, each an oblique and an eye view, the retail original of the family first; each view is also its own image |
| pick | the owner marks good and bad; no reason needed |
| accepted set | passes every gate, and is a pick or in the judge's top tenth |
| retrain | retail sentences keep at least half the weight; picks count 5 times an unpicked accepted sample; bad marks leave the set |
| reward model | after about 200 marks, a small net from scores and judge features to pick probability replaces the fixed rank weights |
| drift | each round reports type coverage and copy against the first round; a round that loses a fifth of its types is not trained on |

### Throughput

| Stage | Cost a sample | Evidence |
|---|---|---|
| decode with masks | under 0.1 s | **S** |
| metrics | about 0.25 s a thread | `region-train` built and measured about 27,000 regions in 26 minutes on 4 threads ([region fit](notes/2026-12-19-region-fit.md)) |
| six views at 256 × 256, twice | under 0.5 s | **S** |
| round of 500 on 4 threads | under 5 minutes | **S**; target: 500 or more an hour with retraining |

## A run

The ring story orders the stages. Each stage is generated in its own
level's language; styles change only in a connector.

| Stage | Ground language | Complex language | Leaves by |
|---|---|---|---|
| beach with a relic in its cliff | beach | `delta-stone` relic | cliff path |
| meadows, ravines, bridge pieces | `delta-stone` | `delta-stone` bridge spans | cave mouth |
| cave network | `cliffs` caves | none | doorway facade in rock |
| research facility | none (inside) | `wall` | tunnel |
| machinery cavern | `wall` cavern floor | `wall`, `quarantine` | lift |
| cliff valley, temple out at sea | `cliffs` | `regret-lake` or `cliffs` temple | end |

| Family | Levels |
|---|---|
| `delta-stone` | 05a |
| `regret-lake` | 05b |
| `wall`, `quarantine` | 06a and 06b inside; 06b outside |
| `cliffs` | 08a, 08b |
| `mine-inside` | 04a, 04b interiors only |
| `beach` | coagulation, zanzibar, beavercreek, 03a |
| Halo 1 | the island, the control room and the swamp facility, each its own family |

`retail_disc::family_of` groups 05a to 08b as one `delta`; it is split as
above.

| Flow rule | How |
|---|---|
| a connector belongs to both sides | connectors are pieces too: cut from the retail places where one kind of space gives way to another (a door facade in a cliff, a cave mouth, a bridge abutment, a lift shaft), with sockets of both languages |
| a pair needs a precedent | the allowed (family, connector, family) table comes from the order of spaces along each campaign route; cave and lift join any two |
| ground continues | the next stage's first tile column is fixed to the previous stage's last; ports are compared by `check::seam` |
| the next space is foreshadowed | the next stage's layout is sampled first and its tallest landmark is given to this stage's layout as a fixed far cell on the exit side |
| one family a complex | the building network never mixes families in a sentence |

## Realisation in the game

| Sample part | Becomes | Through |
|---|---|---|
| ground tiles | 48 patches of 65 × 65 heights, paint by label and slope | `world.patch.set` |
| pieces | one slab hull a surface with its retail shader (`interior::slab`) | `world.instance.set` |
| scenery, crates | objects | `sim.spawn` |
| route, exits | the `Place`'s entry, exit, waypoints and stops | |

What stays hand-written:

| Kept | Why |
|---|---|
| playability checks | reach, grade, headroom, footing, reservation (48 patches, instance and Havok face limits), seams; they refuse a `Place`, and the Director takes the next sample |
| encounter posts | chosen by rule from cover and sight of the route |
| drops, extraction, native navigation strips | they bind to engine behaviour (`place/native.rs`) |

## Interfaces

| Today | Becomes |
|---|---|
| `place::Design` (kind, side, approach, scale, exit, shape, section, biome, environment) | `space::Brief { stage, family, archetype, entry, exit, seed }` |
| `place::build`, `opening`, `canyon` (`Layout::solve`, `assemble`) | `space::generate(&Brief, &Weights) -> Sample`, then `space::realise(&Sample, &Library) -> Place` |
| `place::ground::*`, `kit::structures` | ground tiles and pieces |
| `Place` (patches, instances, entry, exit, waypoints, arrivals, report) | kept; `yard` and `deck` come from the widest open stop and the objective stop, `gate`, `webs` and `side_room` stay empty |
| `check::verify` | generic checks kept; the skeleton's own (veranda, crosslink, stores, sea drive, island camp) go with the skeleton |
| `creative::policy` design heads | brief heads |
| `incursion-live` callers of `place::build` | unchanged while `Place` keeps its fields |

| New piece | Planned home |
|---|---|
| cutter, sockets, types, the language | `crates/formats/pathfind/src/kit.rs` |
| `h2 playspace kit`, `h2 playspace round` (generate, realise, score, sheet) | `crates/apps/h2-tools/src/` |
| decoder, realise | `crates/apps/studio-director/src/director/live/space/` |
| trainer and judge (the only crate that depends on Burn) | `crates/tools/space-train` |

## Steps

The first step is one Delta complex, end to end.

| Order | Work | Seen |
|---|---|---|
| 1 | cut 05b_deltatowers BSPs 0 to 2 (the temples; counts above) | the cutter's report; BSP 1's temple drawn offline, each piece type in its own colour |
| 2 | the language: sentences for the three, rebuilt from their sentences | the rebuilt temple beside the original, identical within 0.05 wu |
| 3 | count baseline and a first Burn transformer, constrained decoding | held-out loss of both |
| 4 | one round: 500 complexes, validity, language, copy and play-space scores | the sheet of the best 24 beside the retail temple; counts of what failed and why |

| Step | Adds | Observable result | Cost |
|---|---|---|---|
| 0 | above | the sheet | 1 to 2 days: the cutter is most of it |
| 1 | views, judge, picks, retrain | a second sheet after one round of picks, beside the first | 2 days |
| 2 | pooled Forerunner corpus, both games | sheets per family; held-out loss against step 0 | 3 days |
| 3 | ground language and network | sheets of ground with a complex seated in it | 3 days |
| 4 | one picked space in the game | a walk through it; hull and face counts | 2 days |
| 5 | layout network, checks, posts, a forced run | one stage played with an encounter | 3 days |
| 6 | connectors, three stages of the ring story | beach relic, cliff path, meadow played end to end | 3 days |
| 7 | the remaining stages, brief heads; the skeleton is deleted | a full run | open |

## Risks

| Risk | Shows at | Proves the approach wrong if | Then |
|---|---|---|---|
| the cut is not clean | step 0, order 1 | under half of the temple's built area lands in clean pieces, or types average under 2 pieces each | cut coarser: rooms and whole wings at doorways and open planes only, with instanced geometry |
| too few sentences: samples copy or fall apart | step 0, order 4 | no setting gives copy under 60% with over 10% of samples passing the gates | step 2's pooling first; else larger set pieces with fewer joins |
| valid is not good: scores rank ugly samples first | step 1 | the owner's picks don't sit above the median rank after two rounds | the reward model replaces the rank weights early; more of the owner's marks a round |
| retraining on picks narrows the output | step 1 onward | type coverage falls a fifth in a round | retail weight up, that round left out |
| hull budget and look in the game | step 4 | a complex costs over half of a destination's 8,000 surfaces, or planar UVs without lightmaps read as fake | merge coplanar surfaces; else placing structure geometry as a piece ([option b](retail-interiors.md#placing-a-chunk-in-a-run-option-a)) comes first |
| pieces don't seat in ground they never stood on | step 3 | under half of seated complexes pass `stands` without a visible skirt of rock | the ground network conditions on footing harder; complexes keep their retail rock collar as pieces |
| Delta's dressing is instanced geometry `sim.spawn` can't place | step 3 | sampled Delta ground is bare beside retail | boulders, roots and rock faces become pieces |

## Not verified

- Every count marked **S**.
- That bay lines and floor levels give clean seams on Delta's broken ruins.
- AI walking on joined pieces.
- Frame time with a destination's full hull count drawn.
- Whether trained weights may be committed. They derive from retail
  geometry; until the owner rules, they stay beside the library.
- Lifts and gondolas as moving connectors: `sim.spawn` places scenery, and
  a moving machine is untested.
- Reading Halo 1 structure into the same cutter.

## Related

[Retail interiors](retail-interiors.md) (the doorway cut this extends),
[retail-ground places](retail-ground.md),
[Incursion regions](incursion-regions.md) (the primitive fit this
replaces),
[play-space metrics](../../formats/pathfind/play-space-metrics.md),
[layout](../studio/incursion-layout.md).
