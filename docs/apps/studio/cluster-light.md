# Cluster light

Status: Built. Not run against a game yet (see "Not verified").
Code: `crates/apps/studio/src/app/environment/clusters.rs` (`Clusters`, `gate`, `check`, `validate`, `load`, `save`), the band `crates/apps/studio/src/ui/screens/world/light/room.rs` (`draw`), the pump `crates/apps/studio/src/play/light_tools.rs` (`Play::clusters_pump`), the socket calls `crates/apps/studio/src/api/environment/clusters.rs` (`set`). Tests: in each of those files.
Switch: none.

The Light tool's **The light of a room** is cluster light: Lighting
Dynamic's record of one cluster (its ambient hemisphere, bounce and up to
four lights) as the paired game holds it, and a hand edit of it. Studio
reads and writes the record only through the game's `render.cluster.*`
calls ([agent-api-render.md](../../extensions/agent/agent-api-render.md),
"render.cluster"); it keeps the edits a map in a file and puts them back on
the game at each map load. Edits go only to the game Studio started.

## How it works

```
section drawn / env.get ──> Clusters.wanted
                                 │
 once a frame: Play::clusters_pump ── gate(Game) ──┐ off: note why
                                 │                 │
                     Clusters::next ── at most one call in flight
                                 │
        render.cluster.file {get}      revision + the game's overrides
        render.cluster.file {apply}    Load, Reapply, Clear all, reapply at load
        render.cluster.override        one pending edit: set or clear
        render.cluster.info {at|index} the cluster(s) at the target
                                 │
          Clusters::answer ── pair and map checked; MISMATCH reads again
```

1. **Gate** (`gate`). The section is live only when a game is paired, not
   loading, has the same map loaded as the level open in Studio, offers
   `render.cluster.info` and draws Lighting Dynamic. Otherwise it says
   which of these is missing and Studio sends nothing.
2. **Scope.** State belongs to one link (`pairing_id`) and map. A new link
   or map drops the last one's state (unsent edits are dropped with a
   note) and reads afresh. An answer from another link or map is ignored.
3. **Reads on demand.** The section sets `wanted` each frame it is drawn;
   `env.get` sets it once. Only then is `render.cluster.info` asked, at
   most once a second (`EVERY`), sooner when the target changes or the
   camera moves more than half a world unit. Nothing polls while no one
   looks.
4. **Target.** *Where the camera is* asks `{at: eye}` with the World camera's eye
   (the World is the game's picture); where clusters overlap, the section
   lists each and one is chosen. *By its number* asks `{index}`.
5. **Writes.** An edit goes into `pending` (per cluster: an override, or a
   clear). The pump sends one at a time with the revision last read. A
   stale revision (`MISMATCH`) reads the file again and sends again; an
   `INVALID_PARAMS` refusal drops the edit and says why; `UNAVAILABLE`
   keeps it and waits a second.
6. **Reapply.** On a new link or map with a saved file, the pump reads the
   game's overrides and, when they differ, applies the saved file whole.
   This happens even with the section closed. When the same map rebuilds
   its light data, the next inspection restores saved edits to a fresh set
   if they matched the last live state. A concurrent change cancels the
   whole-file replacement. Review the edits before applying again.

## Interfaces

### The section

| Row | What it shows and does |
|---|---|
| Room | *Where the camera is*, or *By its number* and the number |
| Overlapping here | each room the camera stands in, when more than one |
| From above, From below | the hemisphere's upper and ground swatches. A change of either sets both; the mark puts them back as built |
| Bounce | 0 to 4 × the built bounce; the mark puts it back |
| Its lights | every candidate, ticked while it is one of the at most four held; the tooltip says why it is held (among the strongest, or by the change) or left out (weaker than the four held, left out by the change, too weak). A fifth cannot be ticked. **Put the room back** drops the list |
| Put the room back | this room as it was built |
| Save the rooms, As saved, Put every room back | the file of the map: written, read again and put in the game, or every room as built |

The tooltip of a row says where its value is: as it was built, changed and
saved, changed in the game and not saved, or on its way to the game. On a game
Studio did not start, every control is off and the band says why.

### `env.get`

`clusters`: `{map, revision, count, target, chosen, clusters, live,
pending, saved, saved_differs, busy, read_only, note, said}`. Each of
`clusters` is the game's cluster record (`index, openness, upper, ground,
bounce, lights, spare, override`) with Studio's `pending` (an override,
`"clear"` or null), the saved `source` and `spare_why`. `live`, `pending`
and `saved` are `[index, override]` lists. Asking reads the game once.

### `env.set {clusters}`

Alone in the call. Applied in this order:

| Field | Effect |
|---|---|
| `at` | `"camera"` or a cluster index |
| `load` / `reapply` / `clear: "all"` | one of: the map's file read again and applied, the file read last applied, every override cleared |
| `set {index, override}` or `clear: index` | one cluster's whole override (`{hemi?, bounce?, lights?}`), or none |
| `save` | last: the game's overrides with the pending ones over them, written as the map's file |

```sh
h2studio call env.set '{"clusters": {"at": "camera"}}'
h2studio call env.set '{"clusters": {"set": {"index": 12, "override": {"bounce": 1.5, "lights": [40, 41]}}}}'
h2studio call env.set '{"clusters": {"save": true}}'
# {"clusters": {...,"pending":[[12,{"bounce":1.5,"lights":[40,41]}]]}, "said": null, "saved_to": ".../environment/lockout.clusters.json"}
```

Answers `{clusters, said, saved_to}`. Edits land over the next frames:
read `env.get` until `pending` is empty. Send Save separately after
Load, Reapply or Clear all, once `busy` is false. A combined whole-file
change and save is refused before either runs.

REFUSED with no matched game, on
a game Studio did not start, and for an edit the checks refuse;
INVALID_PARAMS for a malformed field.

### The file

`<data root>/environment/<map>.clusters.json` (`clusters::path`), beside
the map's time of day. Its shape is the game's own override file:

```json
{ "map": "lockout", "clusters": [[3, { "bounce": 2.0 }], [7, { "lights": [] }]] }
```

## Rules and limits

- Checked before anything is sent (`check`, `validate`), as the game checks:
  an override sets at least one part; `hemi` colours finite and 0 or more;
  `bounce` 0 to 4; at most four lights, each once and, when the cluster is
  read, one of its candidates; a file is this map's, indices ascending,
  each once and below the map's count. Unknown fields are refused. A file
  that fails is not loaded.
- Saving no edits removes the file.
- Writes need the revision: the first edit after a map load waits for one
  file read.

## Not verified

- No game yet publishes a cluster set (`native_render::cluster_light` and
  the source registration are another lane's), so the pump and section
  have run only in unit tests.
- Whether a rebuilt set (a relight) keeps the game's overrides: Studio
  reads the file again when the revision moves but reapplies only on a new
  link or map.

## Related

- [agent-api-render.md](../../extensions/agent/agent-api-render.md), "render.cluster": the game's calls.
- [light-lens.md](light-lens.md): the Sky and Light tools' bands.
- [environment-state.md](environment-state.md): where the tool's other values live.
