# Fold AI ground survey

Run the [Fold helper](README.md) on the final triangulated Studio
`geometry.read` mesh, matching landscape rules and reopened `scenario.list`
scenery. Use the same files for the base search.

```sh
"$TMPDIR/fold" ai finished-mesh.json rules-73.json finished-trees.json posts.json
```

The planner checks saved scenery indices and positions against the rules,
then runs the road and placement audit. It tries five approaches on each
side of every main road segment. Each starts six metres off the road and
fans out to a grid of posts spaced four metres apart. The best approach
per side survives if six or more posts pass, enough positions to consider
the smallest [native roster](../../../docs/apps/studio/incursion-encounters.md).
Sites are alternatives. Their search areas can overlap.

| Output | Meaning |
|---|---|
| `Seed`, `Sites[].ID` | Rule seed and a key including road, segment and side |
| `Road`, `Approach` | Index in `drives` (0 south, 1 north) and common foot position, metres with Z up |
| `Posts[i]`, `Paths[i]` | Candidate position and ground samples from the approach to it. Divide XYZ by 3.048 for Studio |
| `Pursuit[i]` | Optional south ford legs in order. Each array holds ground samples from the previous post to a new firing position at its last sample |
| `Rejected` | First failed check per rejected path across the search, including discarded approaches |

The [planner](ai.go) indexes the saved faces. Every 0.75 m or less it
checks the centre and both sides of a 0.55 world unit radius strip.
The highest upward terrain face must support each sample. Slope and
changes in grade across or along the strip must stay within 15°. The
route must clear surface water, jump and pod reservations, rock and
fixture bounds and a continuous one-metre setback from scenery origins
beyond the walking radius. The sampled terrain must leave the line
between the two eye heights clear. Guard posts stay at least nine metres
from road centrelines. The base planner shares the ground and walk tests.

The south ford survey starts at the closest of its six guard posts to
the crossing. It tries up to three four-metre legs toward the south bank,
turning up to 60° to clear obstacles. Each leg passes the same walk tests,
keeps sampled centres at least 5.4 m from every drive and gains at least
one metre toward the crossing. If no direction passes, the route ends
there. The planner leaves scenery in place. These checks measure clearance
and terrain visibility along each leg. Protection from incoming fire needs
a separate cover check.

The [navigation stage](README.md#play-the-south-ford) adds the endpoints
to a separate area on the same primary order. The native AI chooses
whether to use them. A survey without `Pursuit` keeps the six-post layout.

## Optional Grunt squad

Export an unfiltered `encounters.list` and `tag.list` including the
map's `char` tags. For a saved south ford with one guard squad, generate
an overlay and replay its edits once with block growth enabled.

```sh
"$TMPDIR/fold" grunts encounters.json tags.json grunts-stage.json
```

The stage resolves the map's Grunt character by path and the plasma
pistol by weapon palette entry. If the character needs a palette entry,
check that the returned `character` matches the following squad edit.
Squad 1, `ford_grunts`, uses the existing primary order, zone 0 and
guard post 1. The squad has one starting location. The host chooses
when to place it. Check with `encounters.list` and `encounters.check`
before saving. Navigation stays in place.

For a fresh campaign starter, provide the same exports from that
starter. The generated stage uses the surveyed position of post 1
and includes the squad before the startup script and navigation export.
Without the two export arguments the original stage stays unchanged.

```sh
"$TMPDIR/fold" ford posts.json stage.json incursion_fold_patrol encounters.json tags.json
```

To reproduce the saved-map check, put the three named inputs in one
directory and run from this directory.

```sh
go test *.go -v -args -fold-survey "$RUSH_KEEP/basin"
```

The survey uses render triangles and conservative obstacle bounds. Thin
gaps between samples can escape detection. It does not create actors,
modify the map or establish live pathfinding. After adding a building,
resurvey the finished collision, bind sectors and posts to the same map
generation and verify [native movement](encounters.md#prove-the-routes).
