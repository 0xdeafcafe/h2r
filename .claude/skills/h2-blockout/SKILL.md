---
name: h2-blockout
description: Use when starting a new map from a committed sketch, a plan or a list of tips, or refining a block-out (terrain, brushes, cover, base textures). Covers map.new, plan.underlay, plan.sketch, plan.draft, the plan_read review, plan.generate and plan.result, blockout.build, the checks, renders and play-test a block-out lane's report attaches. Stops at review.add; Accept is the owner's.
---

# Block out a map from a sketch

The sketch is the owner's, the plan is the map's source, and the
block-out is what the generator makes of it. You read, stage and check;
the owner approves the read and accepts the geometry. Start with the
[Studio agent skill](../h2-studio-agent/SKILL.md) for the socket,
refusals and the owner-only rule. The design is
[blockout.md](../../../docs/apps/studio/blockout.md#sketch-to-terrain) and
[concepts.md](../../../docs/apps/studio/concepts.md#flow-1-sketch-to-block-out);
the method shapes are in the
[plan and block-out API](../../../docs/apps/studio/agent-api/agent-api-extensions.md#plan).

Before original geometry, pull a brief with the
[art bible skill](../h2-art-bible/SKILL.md) (`reference.brief {for:
"plan"}`). Use Bungie-era Halo 1 to 3 references only. Send no retail
picture to any generator.

## 1. Find Studio and a source

```sh
h2 studio status
h2 studio session.methods
```

Check the methods below are ready, and that a source with the Halo 2
base map is open. Name the sketch's path and its git revision
(`git log -1 --format=%h -- <sketch>`): it must be a committed, original
drawing.

## 2. Make or open the map

```sh
h2 studio map.new '{"name":"Boarding Lock","kind":"multiplayer","template":"empty"}'
```

`map.templates` lists the starters and what each holds (every one has its
spawns, so the map plays as built); `map.new` answers `holds` and `next`.
`map.new` is `REFUSED` for a name in use (pass `replace` only if the
owner asked), no source, a running build or a data directory inside a
Git checkout. It opens the map and answers `map_id`. For an existing
map, `doc.open {map}`.

## 3. Calibrate and read the sketch

```sh
h2 studio plan.underlay '{"map":"boarding-lock","image":"<sketch.png>","scale":{"from":[0,129],"to":[199,129],"is":19.9},"origin":[-10,-6.5]}'
h2 studio plan.sketch '{"draft":1,"grid":1}'
```

`scale` is two distinct pixel centres (row 0 at the top) and the world
units between them. A picture over 4096 pixels a side, or a pixel outside
it, is `INVALID_PARAMS`. Open the sheet `plan.sketch` wrote and read the
marks off it in world units. A tip the
[vocabulary](../../../docs/apps/studio/blockout.md#the-tip-vocabulary)
lacks goes in the report as unread; do not invent one.

Stage the marks as plan text, or one at a time:

```sh
h2 studio plan.check '{"plan":"<plan.yaml text>"}'
h2 studio plan.draft '{"draft":1,"plan":"<plan.yaml text>"}'
h2 studio plan.place '{"draft":1,"op":"add","kind":"region","tip":"cover","from":[1,2],"to":[3,4]}'
```

`plan.check` keeps nothing and, on a refusal, names the mark and field.
`plan.draft` answers `makes`, `unsupported` and `unread`. Change the plan
first, never a file by hand. `plan.set` writes `plan.yaml` directly: use
it for a hand-made plan, not for a read of the owner's sketch.

## 4. Put the read up for review, and wait

```sh
h2 studio review.add '{"kind":"plan_read","title":"Sketch read","note":"<n> marks, <m> unread","target":{"draft":1}}'
h2 studio review.wait '{"id":<id>,"timeout_ms":600000}'
```

Stop until the owner approves. `plan.generate {draft}` is `REFUSED` until
the owner has approved the draft's digest, and any edit of the draft
(yours included) takes the approval away. `review.resolve` cannot give
it. A timeout, `changes_asked` or `discarded` ends the run with nothing
generated: report that.

## 5. Generate and inspect the proposal

```sh
h2 studio plan.generate '{"draft":1}'
h2 studio plan.result '{"id":<id>}'
```

Read `changed`, `brushes`, `unsupported`, `unread`, `conflicts`,
`receipt`, `check` and `will_write`. A `refused` result or a failing
`check` is fixed in the plan, then regenerated (the plan changes the
draft, so the read goes back to review); at most 5 rounds. Open every
render the result names.

## 6. Leave the proposal for the owner

`plan.accept {id}` writes `blockout.yaml`, `plan.yaml`, `sketch.png`,
`sketch.yaml` and the receipt as one undo step. For an agent's read it is
the owner's step, and outside Studio there is no binding token to stop
you, so do not call it. Report the proposal id, `will_write` and what the
owner opens it with; there is no typed review kind for a proposal yet
(`blockout_proposal` is proposed). `plan.discard {id}` drops your own
stale proposal.

Only an owner Accept you have observed, with its `receipt` in
`plan.result` (`state: accepted`), counts as acceptance. A pending or
denied review is "not accepted".

## 7. After the owner's Accept: build, check, look

```sh
h2 studio blockout.build '{}'
h2 studio playtest.static '{"wait":true}'
h2 studio view.snapshot '{"projection":"ortho","axis":"top","span":60,"scale_bar":true,"out":"/tmp/<map>-top.png"}'
```

`blockout.build` answers the report (faces, buried faces, problems).
`playtest.static` lists `off_mesh`, `unreachable`, `island`, `one_way`
and `in_sight` problems and a `ready` row per game type. Fix a problem in
the plan, or with `blockout.set {id, ...}` / `blockout.remove`, rebuild
and check again. `blockout.check` is planned: use it only when
`session.methods` lists it ready.

To see it in a game the owner already has running: `game.list`,
`game.connect`, then the game's `maps.load {map_id}`
([agent API skill](../h2-agent-api/SKILL.md)). Start no game beside the
owner's.

## 8. Report

- the sketch path and revision, the plan, the `plan.underlay` scale;
- the `plan_read` review id and its verdict, the proposal id, `receipt`,
  `changed`, `unsupported` and `unread`;
- each render path, opened, and what it shows;
- the `blockout.build` and `playtest.static` results, each problem fixed
  or why it stands;
- what is pending or denied, and that the Accept was the owner's.
