# The visual bible: reference cards that steer original maps and assets

Status: Slices 1 to 4 and 5 built (the card, its checks, the index, `reference.list`, `.read`, `.check`, `.capture`, the orthographic `view.snapshot`, the neutral `shader.preview` rig; `reference.sample`, `geometry.survey`, `reference.measure`; the Library's Art bible, the card page, the Style aside, the `reference` review kind; `reference.brief`, the plan's `references` block, the `brief` param of `image.generate` and `ai.generate`; `reference.sources`; the encyclopedia: `reference.articles`, `.article`, `.articles.check`, `reference.brief`'s `articles`, the Library's Encyclopedia and the article page). Slice 5's generator half (`plan_gen` reading `params` and `bindings`) waits on [blockout.md](blockout.md#slices) slice 6; slice 6 is the first set of cards.
Code: `crates/tools/reference-kit` (card, check, index, join, sample, survey, measure, brief, sources, encyclopedia), `crates/apps/studio/src/api/reference.rs` and `reference/` (measure, briefs, page), `crates/apps/studio/src/app/reference.rs`, `crates/apps/studio/src/ui/reference.rs`, `crates/tools/plan-gen/src/plan.rs` (`References`), `content/reference/` (`sources.md`, `encyclopedia/`; the cards are slice 6). Agent workflow: [the art bible skill](../../../.claude/skills/h2-art-bible/SKILL.md). Stands on `content/blockout/materials.yaml`, `crates/apps/studio/src/api/models.rs` (`model.render`), `crates/apps/studio/src/api/shell_capture.rs` (`shell.capture`), `crates/apps/studio/src/api/review.rs`. Tests: named per slice.
Switch: none.

The visual bible is a catalogue of **reference cards**. A card takes one
thing original Xbox Halo 2 does (a deck corridor, a metal palette, an
intake door), holds the evidence for it, the numbers measured from it and
three to six rules a generator would otherwise get wrong. The rule that
must hold: **retail captures are evidence and never leave the machine; a
brief carries only rules, numbers and verified material ids.**

```text
 installed disc ──capture──> PNGs + receipt ──measure──> measures.json        (local, never committed)
        │                                                    │
        │ tag ids                                            │ keys
        v                                                    v
 public Bungie material ──cite──> <id>.card.json: evidence, rules, bindings   (committed)
                                                    │ review: proposed -> approved
                              ┌─────────────────────┴──────────────────────┐
                              v                                            v
                 brief for plan.generate                     brief for image.generate, ai.generate
            (plan.yaml `references`, material ids)          (rules + numbers, no retail pixel)
                              └─────────────────────┬──────────────────────┘
                                                    v
                              an Application card: the rules on an original piece
```

| Term | Is |
|---|---|
| Card | one JSON file: evidence, a capture list, values, rules, bindings, a state |
| Value | a number or colour with a `source`: `measured`, `estimated` or `authored` |
| Binding | a role (`floor`, `trim`) bound to a material id that resolves on the disc |
| Brief | the text and ids a generator receives, cut from approved cards |
| Index revision | SHA-256 over the committed card files in path order; every brief pins it |

Evidence labels are those of [docs-style.md](../../meta/docs-style.md).
Every figure in an example is an example, not read from a disc. The
method adapts ibelick's `extract-taste` skill (measure, write values and
rules, pick pieces, apply, compare) to tags and a 3D viewport; "Evidence"
has the link.

## How it works

```mermaid
flowchart LR
  A[1 Capture] --> B[2 Measure] --> C[3 Record] --> D[4 Apply] --> E[5 Compare]
  E -->|first difference| C
  E -->|owner accepts| F[approved]
```

| # | Step | Does | Output |
|---|---|---|---|
| 1 | Capture | runs the card's capture list with pinned camera, lighting and size | PNGs and `receipt.json` under the data directory |
| 2 | Measure | reads shader values and geometry from tags first, samples pixels second | `measures.json`: one row a key, each with `source` and `method` |
| 3 | Record | writes `feels`, three to six rules, `avoid`, `swaps` and the bindings | the committed card, state `proposed` |
| 4 | Apply | builds one original piece from the card alone, in Studio | an Application card: a brush group or a bitmap of ours |
| 5 | Compare | sets the Application's neutral and in-context renders beside the evidence | a `review.add` item for the owner |

**Tags beat pixels.** A value a tag holds (`shader.read`, `tag.colours`,
`geometry.read`) is `measured`. A value sampled from a capture is
`measured` only when the capture is orthographic or neutral-lit with its
scale recorded; from any other picture it is `estimated`, and its row
names the capture and the region. A value the card proposes for new work
is `authored`.

**Rules are few and numeric.** A card has three to six rules, one line
each, at most 130 characters, each with a number. A rule earns its place
only if a generator told "make it Forerunner" would get it wrong. Layout
is written as shares and relations ("the opening is 40 % of the wall",
"supports stand outside the clear passage"), never as coordinates.

**Names come from the role.** A card id says what the thing is for
(`forerunner-industrial-intake`), not the retail level it was seen in,
and a value key says its role (`ground`, `accent`, `opening_width`).

## The catalogue on disk

| Path | Holds | Committed |
|---|---|---|
| `content/reference/<faction>/<id>.card.json` | the card: citations, tag ids, capture recipes, rules, bindings, state | yes |
| `content/reference/briefs/<name>.brief.json` | a frozen brief a dataset or test names (`reference.brief {freeze}`) | yes |
| `content/reference/sources.md` | the citation catalogue: public Bungie-era sources, citations and summaries only (`reference.sources`) | yes |
| `<data>/reference/briefs/<sha256>.brief.json` | every brief cut on this machine, the digest a generator's `brief` names | no |
| `<data>/reference/<disc digest>/<id>/captures/*.png` | the retail pictures | no; refused inside a Git checkout |
| `<data>/reference/<disc digest>/<id>/receipt.json` | each capture's method, params, camera, lighting, renderer revision, PNG digest | no |
| `<data>/reference/<disc digest>/<id>/measures.json` | the measured and estimated values | no |
| `<data>/reference/index.json` | cards by faction, kind, state and binding, with the index revision | no; rebuilt from the cards |

`<faction>` is `human`, `covenant`, `forerunner` or `shared`. `<data>` is
Studio's data directory, the one `tag.export` writes bundles under.

`<data>` is `App::data_root`. `<disc digest>` is a fingerprint of the open
source (`api/reference.rs`, `disc_digest`): a disc image's length with its
first and last mebibyte, or a folder's or loose map's names, lengths and
first 2 KiB. `measures.json` is an array of rows; `receipt.json` holds
`disc`, `renderer` (`view::RENDERER`, bumped with any change to what the
viewport draws for a fixed camera) and one row a capture. A row is `stale`
when either differs from this machine's. A tag the card names that its map
cannot be read for here (the map is not the open one) is left out of the
verdict and listed under `skipped`, never guessed.

**What the public repository holds.** The committed card names tags by
path, as `content/blockout/materials.yaml` does, and holds authored
values inline. Measured and estimated values are numbers read from the
disc, so the card holds only their keys; the numbers stay in
`measures.json` and are joined when a brief is cut. A card whose
`measures.json` is missing on this machine still lists and reads, and
its measured rules print with the key in place of the number.

| Card kind | Shows | Captures it needs |
|---|---|---|
| `palette` | a faction's colours with their shares and roles | neutral swatches; one context frame |
| `material` | one surface role: colour, repeat scale, shine, wear | a quad and a sphere swatch; the shader's values |
| `assembly` | how a wall, a joint, an opening and a light meet | an orthographic elevation; an isolated render where a model exists |
| `space` | one location: massing, heights, routes, where accents fall | an overhead with scale; a context frame; a flat-lit frame |
| `application` | the rules on an original piece of ours | neutral and in-context renders of our piece |

## The card

```json
{
  "id": "forerunner-industrial-intake",
  "kind": "assembly",
  "faction": "forerunner",
  "title": "Forerunner industrial intake",
  "applies_to": {"game": "Halo 2", "edition": "Xbox", "use": ["base", "bridge", "tunnel"]},
  "state": "proposed",
  "evidence": [
    {"type": "published", "title": "An Affinity for Art", "author": "Chris Wood, Bungie.net",
     "url": "https://bnetarchive.haloman30.com/news/contentec98.html?cid=12358&type=topnews",
     "section": "Desolation", "observation": "angular metal forms set against an overgrown landscape"},
    {"type": "local", "map": "08a_deltacliffs", "bsp": 0,
     "tags": ["starter/forerunner_floor", "starter/forerunner_wall", "starter/forerunner_trim", "starter/forerunner_light"]}
  ],
  "captures": [
    {"id": "context", "method": "view.snapshot", "params": {"size": [1280, 720], "camera": {"yaw": 35, "pitch": -12, "distance": 18, "target": "pick:door"}}, "lighting": "game"},
    {"id": "elevation", "method": "view.snapshot", "params": {"projection": "ortho", "axis": "-y", "span": 12}, "lighting": "flat"},
    {"id": "swatch-floor", "method": "shader.preview", "params": {"tag": "starter/forerunner_floor", "shape": "quad", "size": 256}}
  ],
  "values": {
    "opening_width": {"value": 1.6, "unit": "wu", "source": "authored"},
    "opening_share": {"key": "elevation.opening_share", "unit": "share", "source": "measured"},
    "accent": {"key": "swatch-light.mean", "unit": "srgb", "source": "measured"},
    "accent_share": {"key": "context.accent_share", "unit": "share", "source": "estimated"}
  },
  "feels": "heavy plate and recessed doors; grey on grey with a few cool lights",
  "rules": [
    {"text": "Recess the door {recess} behind the housing; the opening is {opening_share} of the wall", "uses": ["recess", "opening_share"]},
    {"text": "Cool accent strips only at entrances and joints, under {accent_share} of any view", "uses": ["accent_share"]},
    {"text": "Supports stand outside the clear passage, angled 30 degrees or more off vertical", "uses": []}
  ],
  "avoid": ["warm lights", "accents along a whole wall", "trim that crosses a seam"],
  "swaps": [],
  "bindings": {"floor": "starter/forerunner_floor", "wall": "starter/forerunner_panel", "trim": "starter/forerunner_trim", "light": "starter/forerunner_light"},
  "params": {"base.door_width": "opening_width"},
  "preserve": ["sketch footprint", "route clearance"],
  "check": ["both routes stay walkable", "trim follows the seam", "the lights mark the entrance from 40 wu"],
  "review": {"item": null, "by": null, "application": null},
  "index_revision": null
}
```

| Field | Type | Rule |
|---|---|---|
| `id` | slug | unique; named by role; the file's stem |
| `kind`, `faction` | enum | the tables above |
| `applies_to.use` | tip names | the plan tips of [blockout.md](blockout.md#the-tip-vocabulary) the card may be retrieved for; empty for `palette` and `material` |
| `state` | enum | "Review and approval" |
| `evidence[]` | `published` or `local` | `published`: title, author, URL, section or timestamp, one observation in our words. `local`: map stem, BSP, tags as `starter/<name>` or `<group>:<path>` |
| `captures[]` | recipe | an existing method and its exact params, so a capture repeats; `lighting` is a `view.lighting` mode |
| `values{}` | value | `source` is required. `authored` holds `value`; `measured` and `estimated` hold `key` into `measures.json` |
| `feels` | one line | at most 130 characters |
| `rules[]` | 3 to 6 | one line each, a number or a `{value}` in each, every `uses` key present in `values` |
| `avoid[]`, `swaps[]` | text | `swaps`: a surface the base lacks and the starter id that stands in |
| `bindings{}` | role to material id | `starter/<name>` or `shad:<tag path>`; each resolves on the card's `map` |
| `params{}` | generator knob to value key | knobs are the prefab parameters `plan_gen` exposes (**Design**) |
| `preserve[]`, `check[]` | text | what a generator must leave alone; what the Application is judged on |
| `review` | object | the `review.*` item, who resolved it, the Application card's id |

A row of `measures.json`:

```json
{"key": "elevation.opening_share", "value": 0.4, "unit": "share", "source": "measured",
 "method": "geometry.read", "capture": "elevation", "region": null,
 "note": "opening area over wall area, housing face only"}
```

| `unit` | Means |
|---|---|
| `wu` | world units; `blockout.measure` gives the same length in gauge words (jumps, Chiefs, Warthogs) |
| `share` | 0 to 1 of an area, a view or a palette |
| `srgb` | a colour as `#rrggbb`, with `intensity` when the tag stores one |
| `deg`, `count`, `texels_per_wu` | as named |

## Capturing a card

Every capture is a call on Studio's socket
([agent-api.md](agent-api/agent-api.md)), run with `h2studio --serve`
so `shell.capture` is allowed. Outputs default to the cache directory
and are refused inside a Git checkout (**Code**: `agent-api.md`, "Renders").

| Need | Method (built) | Use |
|---|---|---|
| Find the map | `source.maps`, `doc.open`, `tag.browse {map}` | open a level, or read (and edit) another map's tags |
| Find the tags | `disc.search`, `tag.list {query}`, `tag.uses {tag}`, `tag.refs` | resolve a `local` evidence entry to exact tags; where a shader is used |
| Context frame | `view.camera`, `view.lighting {mode: "game"}`, `view.snapshot {out, size, camera}` | the thing in its level |
| Surface without light | `view.lighting {mode: "flat"}`, then `view.snapshot` | the game renderer's `flat` view: base colour alone; `lightmap` shows the lightmap term alone; the Draft and the game's picture both draw them |
| Swatch | `shader.preview {tag, shape: "quad" \| "sphere", size, out}` | answers `png`, `covered`, `passes_drawn`, `refusals`, `unresolved` |
| Shader values | `shader.read {tag}`, `tag.colours {tag}`, `tag.data {tag, path?}` | bitmaps, colours, vectors, scales: `measured` |
| Pixels of a bitmap | `bitmap.read`, `bitmap.pixels {bitmap, image?, rect}` (at most 65,536 pixels) | palette of a base map, sampled in tiles |
| Isolated object | `model.list {group}`, `model.read {tag}`, `model.render {tag, view: "ground", camera, size, out}` | scenery, machines, crates, weapons on a plain ground |
| Structure dimensions | `geometry.list`, `geometry.read`, `collision.at`, `blockout.measure {from, to}`, `blockout.gauges` | heights, widths, spacing in world units and gauge words |
| Materials of a level | `view.stats` | every material a level draws, by shader |
| The card sheet | `shell.capture {size, scale, out}` | the Reference view as the owner sees it, attached to the review |

A level opened for capture is read-only work: no `tag.set`, no save.
`model.render` covers objects with a model; a structure's wall or door
has none, so an `assembly` or `space` card takes its isolated picture
from `view.snapshot` with layers hidden (`view.layers`).

### Proposed additions

| Method | Kind | Params | Result | Why the built API falls short |
|---|---|---|---|---|
| `view.snapshot` (extended, built) | read | adds `projection: "ortho"`, `axis` (`+x`, `-x`, `+y`, `-y`, `top`), `span` (world units across), `clip?: {near, far}`, `scale_bar?` | adds `units_per_pixel`, `camera` (as resolved), `renderer` (revision), `sha256` | `view.camera` is perspective only; an elevation or overhead with a known scale is what makes a pixel sample `measured` |
| `shader.preview` (extended, built) | read | adds `rig: "neutral"`, `tile?` (world units across the quad) | adds `rig` (the light and exposure used), `texels_per_wu`, `sha256` | a swatch is comparable between cards only on one named rig |
| `geometry.survey` (built) | read | `{map?, bsp?, box?}` | `{bounds, area, materials: [{shader, area, share, triangles}], truncated}` | `view.stats` lists materials; no method gives each one's surface area, the palette share that does not depend on a camera |
| `reference.sample` (built) | read | `{path, regions?: [{id, rect}], palette?: n, picks?: [[x, y]]}` | `{width, height, palette: [{srgb, share}], regions: [{id, mean, palette}], picks}` | colour shares of a capture, local, no GPU and no outside service |
| `reference.list` (built) | read | `{faction?, kind?, state?, use?}` | `{cards: [{id, kind, faction, state, stale, missing}], index_revision}` | the catalogue |
| `reference.read` (built) | read | `{id}` | the card joined with this machine's measures; `missing` names absent keys and captures | one card, resolved |
| `reference.capture` (built) | act | `{id, only?: [capture ids]}` | `{captures: [{id, png, sha256, refusal}], receipt}` | runs the card's recipes with pinned settings and writes the receipt |
| `reference.measure` (built) | act | `{id, key, value, unit, source, method, capture?, region?, note?}` | the row written | one audited door into `measures.json`; `source: "authored"` is `INVALID_PARAMS` |
| `reference.check` (built) | read | `{id?}` | `{ok, problems: [{card, check, text}]}` | the checks of "Rules and limits" |
| `reference.brief` (built) | read | `{for: "plan" \| "image" \| "material" \| "model", cards?: [ids], plan?, budget?, allow_proposed?, faction?, index?, freeze?}` | `{index_revision, cards, proposed, text, bindings, params, dropped: [{id, why}], sha256, path, frozen}` | cuts a brief |
| `reference.sources` (built) | read | `{query?, file?}` | `{sources: [{id, section, retro, line, fields}], total}` | finds a citation in `content/reference/sources.md` |
| `review.add` (extended) | act | `kind: "reference"`, `target: {card}` | `{id, item}` | review kinds are `image`, `screen`, `tag`; opening this one shows the card in the Reference view |
| `image.generate`, `ai.generate` (extended, built) | act | adds `brief: <sha256 of a reference.brief>` | provenance records the brief and its index revision | ties a generated asset to the cards that steered it |

`plan.set` takes the `references` block of the next section as part of
the plan (`plan_gen::References`), refuses one that names a mark or card
the plan does not have, and answers it with `current`: whether its index
revision is the checkout's cards' now.

## Assembling a brief

```mermaid
flowchart LR
  P[plan.yaml or an asset request] --> R[retrieve: faction, use, kind]
  R --> F[filter: state approved, bindings resolve]
  F --> T[trim to the budget]
  T --> B[brief: text + bindings + params, index revision pinned]
```

| Rule | Value | Label |
|---|---|---|
| Cards a brief | at most 4 | **Design** |
| Text budget | 1,600 characters: each card's `feels`, rules and `avoid` | **Design** |
| States allowed | `approved`; `proposed` only with `allow_proposed`, and the brief says so | **Design** |
| Order | `space`, `assembly`, `material`, `palette`; within a kind, most `use` matches first, then id | **Design** |
| Kinds | `plan`: all four; `material`, `image`: `material`, `palette`; `model`: `assembly`, `material`, `palette`. Bindings for all but `image`; `params` for `plan` | **Design** |
| Numbers | measured and estimated values are joined in; an estimate prints with `~`; a card with a key not measured here is dropped | **Code**: `reference_kit::brief::cut` |
| Never in a brief | a retail picture, a path under `<data>/reference`, a tag's bytes; a card whose text names a picture file, a path or a 64-digit digest is dropped | **Code**: `brief::leak` |
| Bytes | the same card files and measures cut the same bytes; `sha256` is over them with `sha256` empty | **Code**: `Brief::to_json`, `Brief::digest` |
| Pinned | `index`, or the plan's `references.index`, other than the cards' revision now is `REFUSED` | **Code**: `api/reference/briefs.rs` |

### For the block-out generator

`plan.generate` is deterministic code and the agent's judgement stops at
`plan.yaml` ([blockout.md](blockout.md#sketch-to-terrain), slice 6). A
brief therefore acts in two places, both recorded in the plan:

```yaml
# sources/quarry/plan.yaml
style: {ground: grass, rock: rock, red: human, blue: forerunner}
references:
  index: 3f9c...                      # the index revision
  cards: [forerunner-industrial-intake, forerunner-metal-ladder]
  by_mark: {r2: [forerunner-industrial-intake]}
```

| Reader | Takes from the brief | Effect |
|---|---|---|
| The agent writing the plan | `text`: feels, rules, avoid | which tips it writes, where accents and openings go; kept as each mark's `note` |
| `plan_gen`, step 5 Structures | `params`: prefab knobs set from card values | a base's door width, a support's angle, within the gauges' limits |
| `plan_gen`, step 9 Materials | `bindings`: role to `starter/<name>` or `shad:<path>` | the materials a mark's brushes take, in place of the set's default |
| `plan.result` | the cards used, dropped and why | the proposal lists them beside its renders |

A binding that does not resolve on the plan's base is dropped and named;
`dev` stands in only when the plan says `fallback: dev`. A knob a card
sets outside a gauge's limit is a refusal naming the card and the mark:
the generator never clamps it silently.

### For AI asset tools

Materials and bitmaps come first, through `image.generate` and
`ai.generate` ([agent-api-media.md](agent-api/agent-api-media.md)).

| Asset | Brief `for` | Carries | References passed |
|---|---|---|---|
| Base map of a material | `material` | the role, the palette as `srgb` with shares, repeat scale in texels per world unit, wear and seam rules, `avoid` | pictures of ours only: an accepted Application, a neutral render of our own piece |
| Icon, decal, sign | `image` | the palette, line and shape rules | the neighbours the owner names |
| Detail or bump map | `material` | scale relative to the base map, direction of grain | our own base map |
| Model (later) | `model` | proportions as shares, joint rules, the bindings for its regions | our own block-out render |

A brief contributes its text and measurements to the prompt. Agents
never send disc pictures by themselves. Studio lets a person pick
pictures and send them by pressing Make. Each reference can use words
and measurements only. The API refuses protected uploads with
`ai.disc_upload`. The job's provenance records the brief's digest and
index revision.

## Review and approval

```mermaid
stateDiagram-v2
  [*] --> draft
  draft --> captured: reference.capture clean
  captured --> measured: every measured key has a row
  measured --> proposed: rules written, reference.check clean
  proposed --> approved: owner accepts, an Application exists
  proposed --> measured: changes asked
  approved --> stale: digest, renderer or binding moved
  stale --> proposed: captured and checked again
  approved --> retired
  proposed --> retired: discarded
```

| State | Means | In a brief |
|---|---|---|
| `draft` | evidence and a capture list; nothing run | no |
| `captured` | every capture has a PNG and a receipt row | no |
| `measured` | every `measured` and `estimated` key has a row with a method | no |
| `proposed` | rules and bindings written; the checks are clean | only with `allow_proposed` |
| `approved` | the owner accepted it against the evidence, and its rules were tried on an original piece | yes |
| `stale` | the disc digest, the renderer revision or a binding changed since approval | no, until checked again |
| `retired` | replaced or wrong; kept so old briefs still resolve | no |

Approval is one `review.add {kind: "reference", target: {card}}` item
whose note names the card sheet (`shell.capture`), the evidence captures
and the Application's renders. `review.resolve` verdicts map as:
`accepted` to `approved`, `changes_asked` to `measured` with the comment
kept, `discarded` to `retired`. Only the owner's verdict moves a card to
`approved`; an agent stops at `proposed`.

### The Reference view

The desktop reader (`ui/reference/reader.rs`) uses the main document and a
right dock. The Library stays available on the left. The two sides scroll
independently. Following a link, a listed article or a cited card adds a
hop to the window history. Back and Forward move through those hops.

A card keeps its actions, local pictures and rules in the document.
**Card details** holds its measurements, sources and applications.
An article keeps its body in the document and its related articles,
backlinks, cited cards and sources in **Links and sources**. The browser
has the Guide but no local reference directory.

| Where | Shows | Code |
|---|---|---|
| Library, **Art bible** (its side **Art**, when cards or notes exist) | cards by faction, each with a state mark (approved, proposed, draft, stale, retired), then **Sources** (the cards' published evidence and `content/reference/sources.md`, titles shown as plain words without Markdown marks) and **Retro notes** (its bullets under a heading with "retro"). While it shows, the empty bench beside it asks for a card (**No card open**), not a tag | `ui/reference.rs` `library`, `lines`; `ui/frame.rs` `bench_body` |
| Card page, `reference:<id>` opened as a tag is (`chain.open`, a click) | head (name, faction, kind, uses, state), **Evidence** (the local captures, drawn from `<data>/reference/<disc digest>/<id>/captures/`), **Measured values** (`~` for an estimate, `<key>` for a measure not here), **Rules** (do, avoid), **Sources**, **Applications** | `ui/reference.rs` `CardUi`, `api/reference/page.rs` |
| Library, **Art bible**, **Encyclopedia** section | the articles by faction then kind, each a row with its summary; the search field narrows cards and articles together | `ui/reference.rs` `article_lines`, `app/reference.rs` `Reference::articles` |
| Article page, `article:<slug>` opened as a card is | the title, faction and kind, the summary, the body drawn as text (headings, lists, tables, bold, italic) with each `[[link]]` clickable (a broken one marked), **See also**, **Linked from**, **Cards** (each opening its card) and **Sources** (title, author, date; the URL as a tooltip) | `ui/reference/article.rs` `ArticleUi`, `words`, `wrap` |

The card page's verbs: **Use in plan** and **Use for asset** pick the card
for the session (`App::reference`); a brief reads the picks from slice 5.
**Capture again** runs `reference.capture` for the card on the open
disc. **Review** adds a `reference` review item for a `proposed` card.
A verdict writes the card's `state` line in its file
(`App::reference_set_state`), and only the owner's verdict in the Review
panel approves: an agent's `review.resolve` with `accepted` is `REFUSED`.

## The encyclopedia

Beside the cards, `content/reference/encyclopedia/` holds short articles on
Halo design: its history, cultures, species, architecture, materials,
typography, brands, vehicles, weapons, places and events. A card says what
to do; an article says why, in words an artist can read before cutting a
brief. Articles are text: they carry no retail picture and cite public
sources only ("Rules and limits").

```text
content/reference/encyclopedia/<faction>/<slug>.md      faction: forerunner | covenant | human | flood
---
title: UNSC aesthetic
faction: human
kind: aesthetic              # history culture species aesthetic architecture material
                             # typography company brand vehicle weapon place technology event
summary: One line, shown in lists.
see_also: [covenant-aesthetic]
cards: [human-concrete-and-metal]      # reference card ids, may be empty
sources:
  - {title: "An Affinity for Art", author: Chris Wood, date: 2004, url: "https://..."}
---
Markdown: ##/### headings, paragraphs, - lists, **bold**, *italic*, tables,
links [[slug]] or [[slug|text]] to any article in any faction.

## Look            (aesthetic articles: the artist rules a brief carries)
- Plain steel plates, hazard stripes, no warm lights.
```

| Rule | |
|---|---|
| Slug | the file name without `.md` (a `slug:` key, if given, must equal it); unique across all factions |
| Faction | the folder; a link is by slug alone and crosses factions |
| `## Look` | an `aesthetic` article has one: a list of rules in plain words, one idea each. `reference.brief` takes the section, not the article |
| Cards | `cards:` names the reference cards that act on the article's subject; an unknown id is a finding |
| Backlinks | not written: the reader lists every article that links to this one in its body or `see_also` |

`reference_kit::encyclopedia` parses (a small YAML reader, no new
dependency), indexes the tree, resolves links, lists backlinks and runs the
check; `markdown` reads the body into blocks and spans the page draws.
`reference.articles`, `.article` and `.articles.check` are its API
([agent-api-media.md](agent-api/agent-api-media.md#reference-cards)), and
`reference.brief`'s `articles: [slug]` adds each article's `## Look` rules
after the cards, in the same 1,600 character budget (an article with no
Look section or no room is in `dropped` as `article:<slug>`). The articles
are not in the index revision: a brief names its articles, and its digest
covers their text.

| Check (`reference.articles.check`) | Fails when |
|---|---|
| `broken-link` | a `[[slug]]` or a `see_also` entry names no article |
| `unknown-kind`, `unknown-faction` | the value is not in the lists above |
| `faction-folder` | the faction is not the folder the file is in |
| `slug-file`, `duplicate-slug` | the slug is not the file name, or two articles share one |
| `missing-title`, `missing-summary` | either is empty |
| `unknown-card` | a `cards` id is no reference card |
| `unknown-field` | a front matter key nothing reads |
| `missing-look` | an `aesthetic` article has no `## Look` |
| `unreadable` | the file has no front matter, or it does not parse |

## Rules and limits

| Check (`reference.check`) | Fails when |
|---|---|
| `source` | a value has no `source`, or an `authored` value has a `key` |
| `measured` | a `measured` row's method is a pixel sample of a perspective or game-lit capture |
| `rules` | fewer than 3 or more than 6; a rule over 130 characters, without a number, or with coordinates |
| `bindings` | a material id that is not in `content/blockout/materials.yaml` and does not resolve as `shad:` on the card's map |
| `evidence` | a `published` entry without author, title and URL; a `local` entry whose tag does not resolve |
| `repo` | a PNG, a `measures.json` or a number under a `measured` value inside the checkout |
| `names` | an id or value key that names a retail level |
| `stale` | a receipt's disc digest or renderer revision differs from this machine's |

- **Original Xbox Halo 2 only.** Evidence comes from the Xbox disc the
  owner installed. A PC or MCC build is never a capture source.
- **Sources.** Published evidence is public Bungie material (interviews,
  talks, papers) with its citation. Leak-derived projects are never a
  source, for a rule or for a number.
- **No training on captures.** A dataset pair holds an original prompt
  and an original plan; a card contributes its brief text and ids.
- **A card describes; it does not copy.** An Application reuses no
  retail layout, and its check is the card's `check` list plus the same
  clearance checks as any block-out (`blockout.check`, `playtest.static`).

## The first set

Thirteen cards, the `material` and `palette` cards first because the
starter sets already bind them. Maps are named by file stem; tags by
their starter id in `content/blockout/materials.yaml`. Each location is
**S** until the capture pass confirms it shows the thing.

| # | Card | Kind | Measure on | Tags | Measures |
|---|---|---|---|---|---|
| H1 | `human-concrete-and-metal` | palette | `03a_oldmombasa`, `03b_newmombasa` | `human_concrete`, `human_metal`, `human_ground`, `human_wall` | colour ladder and area shares; texels per world unit |
| H2 | `human-station-deck` | assembly | `01b_spacestation` | `human_floor`, `human_trim`, `human_light` | panel module, door share of a wall, light spacing |
| H3 | `human-street-block` | space | `03a_oldmombasa`; `headlong` | `human_concrete`, `human_ground`, `human_glass` | storey height in jumps, opening share, street width in Warthogs |
| H4 | `human-base-gate` | assembly | `zanzibar` | `human_metal`, `human_trim`, `human_light` | gate width and height, trim width, where signage colour falls |
| C1 | `covenant-purple-and-blue` | palette | `07a_highcharity`, `midship` | `covenant_wall`, `covenant_panel`, `covenant_metal`, `covenant_trim` | purple to blue share, dark to light ladder, shine |
| C2 | `covenant-corridor-section` | assembly | `07a_highcharity` | `covenant_wall`, `covenant_floor`, `covenant_trim` | section shape as width to height shares, wall lean, floor share |
| C3 | `covenant-light-and-glass` | material | `midship`, `07a_highcharity` | `covenant_light`, `covenant_glass` | lit share of a view, light spacing, glass tint |
| C4 | `covenant-arena-room` | space | `midship` | the C1 bindings | platform heights in jumps, ramp slope, symmetry, sight lengths |
| F1 | `forerunner-metal-ladder` | palette | `08a_deltacliffs`, `06a_sentinelwalls` | `forerunner_metal`, `forerunner_wall`, `forerunner_panel`, `forerunner_tech` | grey ladder, cool accent share, panel repeat |
| F2 | `forerunner-industrial-intake` | assembly | `08a_deltacliffs` | `forerunner_floor`, `forerunner_wall`, `forerunner_trim`, `forerunner_light` | recess depth, opening share, support angle, accent placement |
| F3 | `forerunner-pier-and-bridge` | assembly | `05a_deltaapproach`; `lockout` | `forerunner_floor`, `forerunner_trim`, `forerunner_panel` | deck width in Chiefs, support spacing, rail height |
| F4 | `forerunner-hall` | space | `06a_sentinelwalls`; `colossus` | `forerunner_tech`, `forerunner_glass`, `forerunner_light` | hall width to height, bay spacing, light rhythm |
| F5 | `forerunner-in-landscape` | space | `08a_deltacliffs`; `ascension` | `forerunner_panel`; the level's rock and ground by `view.stats` | structure to terrain share, how a wall meets rock |

| Published evidence to cite | For |
|---|---|
| Chris Wood, *An Affinity for Art*, Bungie.net | F2, F5: metal massing against landscape |
| Bungie's Halo 2 E3 art interview, Bungie.net | H1, C1: early Human and Covenant material direction, checked against the shipped maps |
| Chris Carney's multiplayer map design feature | H3, C4, F3: routes and orientation |

The first Application is the Spillway intake: a recessed door with a
1.6 world unit opening (`authored`), supports outside the clear passage,
`forerunner_floor` underfoot, `forerunner_panel` on the housing and cool
strips at the entrance, with the ford and the high ramp left in place.

## Slices

| # | Slice | Ships | Proof |
|---|---|---|---|
| 1 (built) | Card and check | the schema, `reference.list`, `.read`, `.check`, the index | invented cards: each check fails on its fixture; two index builds are equal (`reference-kit` `src/tests.rs`, `api/tests/reference_tests.rs`) |
| 2 (built) | Capture | `view.snapshot` ortho, `shader.preview` rig, `reference.capture` | an invented map: an ortho frame's `units_per_pixel` against the spawn glyphs' known bounds (`api/tests/reference_tests.rs`, skipped without a GPU adapter; the game's renderer is perspective only, so an ortho picture carries the editor's overlays and not the level) |
| 3 (built) | Measure | `reference.sample`, `geometry.survey`, `reference.measure` | a synthetic PNG's shares; an invented structure's areas; the measure door's refusals (`reference-kit` `src/measure_tests.rs`, `api/tests/reference_tests.rs`) |
| 4 (built) | Review | the Library's Art bible, the card page, the Style aside, `review.add` kind `reference`, the states | the verdict table, the Library's lines over invented cards (`app/reference.rs`, `ui/reference.rs`), a verdict over a card file and a `shell.capture` of the page with no findings (`api/tests/reference_bible_tests.rs`, capture skipped without a GPU adapter) |
| 5 (built but the generator half) | Briefs | `reference.brief`, the plan's `references`, the `brief` param of `image.generate` and `ai.generate`, `reference.sources` | a frozen brief is byte-equal on a second cut; a disc input with a brief is `ai.disc_upload` (`reference-kit` `src/measure_tests.rs`, `plan-gen` `src/tests.rs`, `api/tests/reference_tests.rs`) |
| (built) | The encyclopedia | `reference_kit::encyclopedia`, `reference.articles`, `.article`, `.articles.check`, `reference.brief`'s `articles`, the Library's Encyclopedia, the article page; the articles are written by their own lanes | parse, links, backlinks and each check over invented articles (`reference-kit` `src/encyclopedia/tests.rs`); the methods and a brief with Look rules (`api/tests/reference_articles_tests.rs`); the Library's lines and the page's word layout (`ui/reference.rs`, `ui/reference/article.rs`) |
| 6 | The first set | the thirteen cards and the Spillway Application | each card `approved` by the owner; the report attaches the renders |

Slices 1 to 4 need nothing unbuilt. Slice 5's generator half
(`plan_gen` setting knobs from `params` and materials from `bindings`,
`plan.result` listing the cards) waits on [blockout.md](blockout.md#slices)
slice 6.

## Evidence

| Fact | Label |
|---|---|
| The starter sets, their maps and that every pick resolves on the disc | **Code**: `content/blockout/materials.yaml`, the `--disc` test of `crates/apps/studio/src/viewport/blockout.rs` |
| `model.render` draws through the native object renderer to a PNG outside the checkout | **Code**: [agent-api-models.md](agent-api/agent-api-models.md) |
| `shell.capture` draws the window's own frame in the window and the shell offscreen under `--serve` | **Code**: `crates/apps/studio/src/api/shell_capture.rs` |
| `view.camera` has no orthographic projection | **Code**: [agent-api-methods.md](agent-api/agent-api-methods.md), the `view` row |
| Review kinds and verdicts | **Code**: [agent-api-media.md](agent-api/agent-api-media.md#reviews) |
| The method: measure, values and rules, pieces, application, compare | [extract-taste](https://github.com/ibelick/skills/blob/main/skills/extract-taste/SKILL.md), adapted (**Design**) |
| The citation catalogue: Bungie-era only, 343 excluded, retro notes marked | `content/reference/sources.md` |
| Published sources | [An Affinity for Art](https://bnetarchive.haloman30.com/news/contentec98.html?cid=12358&type=topnews), [Halo 2 E3 art interview](https://bnetarchive.haloman30.com/News/content43cd.html?cid=80), [Carney on multiplayer map design](https://www.jmeiners.com/shamans/papers/art/bungie_map_design.pdf) |

## Not verified

- Each first-set location shows what its card names (**S**; the capture
  pass confirms or picks another map).
- What `shader.preview` lights a swatch with today, and so how far it is
  from a neutral rig.
- That `geometry.survey`'s shader names (the shader tag's path) match
  what `view.stats` lists, on a retail map.
- That the 1,600 character budget holds four cards' rules; set from the
  first set.
- Which prefab knobs `plan_gen` exposes; `params` follows slice 6 of the
  block-out page.
- The observations quoted from the three published sources, line by
  line, against the pages.

## Related

- [blockout.md](blockout.md): the plan, the generator, the starter materials and the checks.
- [agent-api.md](agent-api/agent-api.md), [agent-api-models.md](agent-api/agent-api-models.md), [agent-api-media.md](agent-api/agent-api-media.md): the methods used.
- [rich-editors.md](rich-editors.md): `shader.read`, `shader.preview`, `tag.colours`.
- [ui-quality-gate.md](ui-quality-gate.md): the frames `shell.capture` draws.
- [content-stage.md](content-stage.md): where an Application is seen in the game.
