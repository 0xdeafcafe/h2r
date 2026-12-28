---
name: h2-concepts-look
description: Use when a block-out should get concept paintings (a board of views and candidates) or a material look from a chosen concept. Covers concept.estimate, concept.generate, concept.result, concept.cancel, the concept_set review, look.measure, look.suggest, look.draft, look.generate, look.result and the look_proposal review. Codex is the default image source. Stops at review.add; Key, picks, Keep, Settle and Accept are the owner's.
---

# Concepts and look from a block-out

A concept board paints the block-out from pinned views; the owner picks
the key and the picks; a look turns the chosen key into the level's
default materials. You estimate, generate, measure and stage; the owner
chooses and accepts. Start with the
[Studio agent skill](../h2-studio-agent/SKILL.md) for the socket,
refusals and the owner-only rule. The design is
[concepts.md](../../../docs/apps/studio/concepts.md); the methods are the
[Concepts](../../../docs/apps/studio/agent-api/agent-api-media.md#concepts)
and [Look](../../../docs/apps/studio/agent-api/agent-api-media.md#look)
sections of the media API. The block-out must exist
([block-out skill](../h2-blockout/SKILL.md)).

## Rules of this skill

| Rule | Why |
|---|---|
| Steer with original art direction from Bungie-era Halo 1 to 3 only | the visual bible's cards and `reference.sources` |
| Agents never send disc pictures by themselves | A person who picks one in Studio can send it by pressing Make. Concept generation takes the clay pass alone and a text brief |
| Source is `codex` unless the owner asked for `openai` by name | Codex uses the owner's ChatGPT allowance; no per-image money |
| Never set `confirm: true`, raise a cap or call `concept.settle` | spend and settling are the owner's |
| Pick no key, pick, Keep or Accept | they are the owner's, on the board |
| Mood guidance is not a look field | only `defaults` and `swatches` are editable look fields today |

## 1. Prepare: a brief, then the board

```sh
h2 studio reference.list '{"state":"approved"}'
h2 studio reference.brief '{"for":"image","cards":["<card id>"]}'
```

Pull a brief with the [art bible skill](../h2-art-bible/SKILL.md). With
no approved card for the subject, `concept.estimate` is `REFUSED`
(`concept.unbriefed`) unless you pass `unbriefed: true`; do that only
when the owner said so, and say **Unbriefed** in the report.

A board is a row a view. The default is `top`, `overview` and `world`;
pick the views that settle the question (an eye view per base, the
centre), at most 6 views and 24 images.

```sh
h2 studio concept.estimate '{"map":"quarry","views":[{"name":"top","top":true},{"name":"red-base","eye":[0,-12,3],"look":[0,0,1]}],"candidates":3,"source":"codex","brief":<brief>,"steering":{"mood":"overcast dusk"}}'
```

Read the answer: `images`, `hits`, `calls`, `accounting`
(`chatgpt_allowance` for Codex, with `usd` null), each view's `prompt`.
Over 9 images needs the owner's `confirm`; if so, stop and report the
estimate. A `steering` is bounded text (`biome`, `mood`, `time`).

## 2. Generate

```sh
h2 studio concept.generate '{"estimate":"<estimate>","request_id":"quarry-1"}'
h2 studio concept.result '{"set":"<set>"}'
```

Poll `concept.result` until the set is `ready` or `partial`. Each cell is
`queued`, `running`, `ready`, `failed` (with `reason`: `quota`,
`unauthenticated`) or `cancelled`. On a quota or sign-in failure stop
scheduling and report it; do not switch to `openai` yourself. A retry
with the same `request_id` resumes; an `openai` cell whose `billing` is
`unknown` waits for the owner. `concept.cancel {set}` stops queued work.
Open every painting you cite, beside its clay.

## 3. Offer the typed review

```sh
h2 studio review.add '{"kind":"concept_set","title":"Quarry concepts","note":"red-base/s2 sets the mood; top/s1 keeps the ramp","target":{"concept_set":"<set>"}}'
h2 studio review.wait '{"id":<id>,"timeout_ms":600000}'
```

Say in the note which cells you recommend and why. The owner keeps cells,
chooses one key and at most one pick per other view, and Accepts the set.
You do not. Then `concept.result` reads back `key`, `picks`, `chosen` and
the receipt. No Accept, no look: `look.measure` is `REFUSED`
(`look.no_key`) without an accepted key.

## 4. Measure and suggest a look

```sh
h2 studio look.measure '{"map":"quarry"}'
h2 studio look.suggest '{"map":"quarry"}'
```

`look.measure` ranks materials per role from the key painting's
qualified regions, with `coverage` and each skip (`not registered`,
`occluded`, `tiny`, `texture-heavy`, `shifted`, ...). An unregistered or
unmatched painting guides mood by eye only; it is not evidence for a
material. A region with a skip is reported, not guessed.

## 5. Stage the look and show the proposal

```sh
h2 studio look.draft '{"map":"quarry","look":{"defaults":{"floor":"starter/forerunner_floor","wall":"starter/human_concrete"}}}'
h2 studio look.generate '{"draft":<draft>}'
h2 studio look.result '{"id":<id>}'
```

Take materials from `look.suggest` and the brief's `bindings`. A pick
outside a role's five nearest needs a `reason` and a qualified `region`
(`look.rows`). Fields of a later slice (`overrides`, `mood`, `sun`,
`fill`, `sky`, `fog`, `lights`, `bitmaps`, `props`) are `REFUSED`; mood
stays in the notes and the report. Open `renders` (`before`, `after`,
`painting`, `outlines`) and read `patch`, `conflicts`, `impacts` and
`skipped`. `look.stale` means the block-out changed: re-measure.

```sh
h2 studio review.add '{"kind":"look_proposal","title":"Quarry look","note":"floor and wall from the key","target":{"look_proposal":"<id>"}}'
h2 studio review.wait '{"id":<id>,"timeout_ms":600000}'
```

The owner confirms each outline and Accepts, or asks for changes.
`look.accept` always `REFUSED`s the socket. `look.discard {id}` drops
your own proposal. Written nothing until the owner's Accept.

## 6. Report

- the brief (cards cited, `index_revision`, `sha256`) or **Unbriefed**;
- the estimate (images, hits, source, accounting) and the set id with
  each cell's state;
- the `concept_set` and `look_proposal` review ids and verdicts, or that
  they are pending;
- the owner's key and picks as read back, never as set by you;
- `look.measure` coverage and skips, the draft digest, the proposal's
  `patch`, `conflicts` and render paths, each opened;
- spend: none for Codex; anything else is the owner's decision.
