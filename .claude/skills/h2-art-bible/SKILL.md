---
name: h2-art-bible
description: Use before making original geometry, a block-out plan, a material, a bitmap, an icon, a decal or a model that should look like original Xbox Halo 2 (Human, Covenant or Forerunner). Covers the visual bible's reference cards (reference.list, .read, .check, .capture), measuring them (reference.sample, geometry.survey, reference.measure), cutting a brief (reference.brief) for plan.set, image.generate and ai.generate, citing the cards used, the proposed-to-approved rule, keeping generated inputs under the Studio owner’s control, looking up Bungie-era sources (reference.sources), and reading the encyclopedia of Halo design before a brief (reference.articles, .article, reference.brief articles).
---

# Steer original art with the visual bible

The visual bible is a catalogue of reference cards under
`content/reference/<faction>/<id>.card.json`. A card holds the rules,
numbers and material ids for one thing Halo 2 does (a deck corridor, a
metal palette, an intake door). A generator gets a **brief** cut from the
cards. Agents never send disc pictures by themselves. The design
is [visual-bible.md](../../../docs/apps/studio/visual-bible.md); the
method shapes are in [agent-api-media.md](../../../docs/apps/studio/agent-api/agent-api-media.md#reference-cards).
Studio work in general follows the [Studio content skill](../h2-studio-content/SKILL.md).

All calls go to Studio's socket (`h2 studio <method> '<json>'`); captures
need `h2studio --serve`. Check `h2 studio session.methods` first.

## When to use it

| You are about to | Pull a brief `for` |
|---|---|
| write a block-out `plan.yaml` (`plan.set`) | `plan` |
| generate a base, detail or bump map (`image.generate`, `ai.generate`) | `material` |
| make an icon, a decal or a sign | `image` |
| model a prop or a structure piece | `model` |

Pull the brief **before** the geometry or the asset, not after. If no
approved card covers what you make, say so in the report and do the work
without one; do not write rules of your own into the prompt.

## Read the encyclopedia first

Cards say what to do; the encyclopedia (`content/reference/encyclopedia/<faction>/<slug>.md`)
says why, with Halo's history, cultures, species, architecture, materials,
typography, brands, vehicles, weapons and places. Before a brief, read the
articles near your subject, then follow their `see_also` and `[[links]]`:

```sh
h2 studio reference.articles '{"query":"sangheili armour"}'          # filter by faction, kind, words
h2 studio reference.article '{"slug":"sangheili"}'                    # body, links, backlinks, cards, look
h2 studio reference.articles.check                                    # broken links, kinds, slugs, summaries
```

An aesthetic article's `## Look` section is its artist rules. Pass the
articles you read to the brief and their Look rules follow the cards in
`text` (same 1,600 characters; `cards: []` for a brief of articles only):

```sh
h2 studio reference.brief '{"for":"model","cards":["human-station-deck"],"articles":["unsc-aesthetic"]}'
```

The report cites the articles beside the cards (`articles a, b; dropped c
(why)`). An article is background, not approval: it needs no owner verdict,
and what it says is no card's rule until a card carries it. Write no
article text from a retail picture, and cite only public sources.

## Pull a brief

```sh
h2 studio reference.list '{"faction":"forerunner","state":"approved"}'
h2 studio reference.brief '{"for":"material","cards":["forerunner-metal-ladder"]}'
h2 studio reference.brief '{"for":"plan","plan":{...the plan...}}'
```

The answer holds `text` (each card's feels, rules with this machine's
numbers, avoid), `bindings` (role to material id), `params` (generator
knobs), `dropped` (each card left out, and why), `index_revision` and
`sha256`. The rules it keeps: at most 4 cards, 1,600 characters,
approved cards only.

- **A plan:** copy the brief into the plan's `references` block
  (`index` is `index_revision`, `cards`, and `by_mark` for the marks each
  card steers), write the marks from `text`, and take materials from
  `bindings`. `plan.set` answers `references.current`: false means the
  cards moved since the brief; cut it again.
- **A picture or a model:** pass the digest. The brief's text opens the
  prompt and the provenance records the digest and index revision.

```sh
h2 studio image.generate '{"prompt":"a floor plate base map","references":[],"bitmap":"floor","brief":"<sha256>"}'
h2 studio ai.generate '{"kind":"image","provider":"...","prompt":"a floor plate","brief":"<sha256>"}'
```

## Cite the cards used

Every report, commit message and review note for briefed work names the
cards and the brief: `brief <sha256> (index <revision>): cards a, b;
dropped c (why)`. A frozen brief that a dataset or test names is written
with `freeze` into `content/reference/briefs/<name>.brief.json` and
committed; a second cut of the same cards gives the same bytes.

## Stop at `proposed`

A card goes `draft`, `captured`, `measured`, `proposed`, `approved`.
An agent takes a card as far as `proposed` (rules written,
`reference.check` clean) and stops. **Only the owner approves**, through a
`review.add` item. Do not edit `state` to `approved`, and do not brief a
proposed card unless the task says so: `allow_proposed` takes it, and the
brief marks it `proposed` in its text and `proposed` list. Say so in the
report.

## Sending a picture from the disc

- Agents never send disc pictures by themselves. A person who picks a
  picture in Studio can send it by pressing Make. A reference can also
  use words and measurements only. The API refuses protected picture
  uploads with `ai.disc_upload`. Calling a capture `user` does not change
  where it came from.
- Our own accepted Application renders, block-out renders and base maps
  can be attached directly. A brief carries card text and measurements.
- Captures and `measures.json` stay under `<data>/reference/<disc>/`,
  outside the checkout. Never commit a PNG, a measures row or a number
  under a `measured` value; `reference.check` fails on each.

## Measure a card

```sh
h2 studio reference.capture '{"id":"forerunner-industrial-intake"}'
h2 studio reference.sample '{"path":"<capture png>","palette":6,"regions":[{"id":"door","rect":[40,20,30,60]}]}'
h2 studio geometry.survey '{"bsp":0}'
h2 studio reference.measure '{"id":"forerunner-industrial-intake","key":"elevation.opening_share","value":0.4,"unit":"share","source":"measured","method":"geometry.survey"}'
h2 studio reference.check '{"id":"forerunner-industrial-intake"}'
```

Tags beat pixels: read a value from `shader.read`, `tag.colours` or
`geometry.survey` first. A pixel sample is `measured` only from an
orthographic or neutral-rig capture; from any other picture it is
`estimated`. `reference.measure` is the only door into `measures.json`
and refuses what breaks those rules.

## Look up sources

```sh
h2 studio reference.sources '{"query":"forerunner"}'
h2 studio reference.sources '{"query":"halo 2 map design"}'
```

The catalogue (`content/reference/sources.md`) holds Bungie-era public
material only: no 343 Industries material, no leak-derived project. Rows
marked `retro` are recollections written later: a hint to check against
the game, never evidence on their own. A card's `published` evidence
cites title, author and URL from it, with one observation in our words.
Check a row's status (`OPENED`, `LOADS`, `BLOCKED`, `DEAD`) before
quoting it.

## Report

Attach: the brief digest and index revision, the articles read, the cards used and dropped,
the cards you moved to `proposed` (with the `reference.check` output),
and the renders of what you made from the brief.

## Make one like an existing asset

`make.like` and `make.code.*` ([asset makers](../../../docs/apps/studio/asset-makers.md)) cut the brief for you from the asset's measured traits: Halo 2 assets get the approved image cards, other games' assets get none unless you name cards, and the answer's `source`/`cite` says which. Report that line. Stop at the sheet or the run's preview; Keep is the owner's.
