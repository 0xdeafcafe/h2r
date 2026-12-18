# Incursion environment preferences

[The seven defaults](environment-preferences.json) rank solved destinations for
the [offline scorer](../../crates/apps/studio-director/src/director/live/place/neural.rs).
The targets and weights are original design judgments for Incursion. The
studies suggest spatial relationships. They supply no measured dimensions,
native AI behaviour, player preferences or approved visual bible rules.

The study covers 42 Halo 2 files, 67 Halo 3 files and 177 images from
*The Art of Halo*. H2 and H3 numbers follow the respective gallery inventories.
Mobile numbers are image filenames and differ from printed folios. The links
below identify the evidence for each decision. Related drafts count together.
Each axis gets one vote regardless of how often an idea appears.

The scorer clamps each feature to a 0–1 scale. It averages
`1 − |feature − target|` using the listed weights and uses the resulting
order to label pairs of destinations at the same slot. The network sees
geometry features only. IDs connect the labels to this ledger. Agreement on
the held-out landing family tests how well the network recovers these
preferences. Check sightlines, clearance and two-way access independently.

## split-around-ground

**`fork_span` · target 0.70 · weight 1.0**

[H2 33](https://www.halopedia.org/File:H2_Multiplayer_DesignDoc_7.png)
proposes a common start followed by branches that end near the same goal.
[H3 50](https://www.halopedia.org/File:H3_OutskirtsPaperSketch.jpeg)
gives the high line and riverbank different ground to follow.

Give the fork the strongest vote per world unit. Aim for 33.6 units of peak lateral
separation before the yard on the 0–48 scale. Leave room for a shoulder
between routes while keeping the same destination in view. Two lanes can
reach that separation on a bare apron and offer identical views. From the
fork, look for a preview of the far crossing on one side and bank access
on the other.

## reveal-on-approach

**`road_bend` · target 0.55 · weight 0.8**

[Mobile 87, upper study](https://online.anyflip.com/fdzxs/esbz/files/mobile/87.webp)
shows the track turning around uneven ground.
[H3 49](https://www.halopedia.org/File:H3_OutskirtsDesignDoc.jpeg)
relates a turn to a distant view.

Allow 26.4 of 48 world units of total sideways travel on the primary
approach. A moderate sweep can expose the foot of a landmark that was
already visible above a shoulder. Several small swerves along a blank wall
can spend the same distance. Check what comes into view on the turn and
what disappears on reversing. The indirect link to visibility limits the weight.

## dispatch-beside-traffic

**`deck_offset` · target 0.50 · weight 0.75**

[H2 42](https://www.halopedia.org/File:H2_Zanzibar_Layout.jpg)
distinguishes a walking approach from a drive.
[Mobile 108, middle right](https://online.anyflip.com/fdzxs/esbz/files/mobile/108.webp)
puts the scale of the bay in the context of vehicle movement.

Place dispatch to one side of the yard. Half of the 48 world unit range
allows a distinct work area within sight of the parking place. Offset has
less weight than the fork because it describes endpoints alone. A deck
24 units away can still put the ramp across the turning lane. Trace the
walk back to the parked vehicle with both gates shut.

## walk-with-a-view

**`walk_stretch` · target 0.25 · weight 0.5**

[H2 26](https://www.halopedia.org/File:H2_Midship_Layout_3.jpg)
sets a curving ascent beside a direct crossing.
[H3 39](https://www.halopedia.org/File:H3_Journey_ideation_notes.jpeg)
weighs the appeal of a new setting against the risk of losing narrative
urgency. By analogy, keep a reminder of the goal visible on a detour.

On the 1–4 scale, prefer a front walk 1.75 times the straight 3D distance
from yard to deck. Allow a turn to look back over the yard while keeping
the return short. A switchback against a solid wall can have exactly that
ratio. Check for a useful view before the top landing. Give length a light
vote since it cannot tell whether the detour earns its time.

## broken-skyline

**`rim_relief` · target 0.375 · weight 1.6**

[H3 15](https://www.halopedia.org/File:H3_FleeJungleToBaseWhiteboard.jpeg)
connects a high watershed to lower crossings.
[Mobile 93, lower study](https://online.anyflip.com/fdzxs/esbz/files/mobile/93.webp)
places a tiny figure beneath a vast opening in the cliff, giving the rock
a sense of scale.

Aim for 36 world units of relief across the outer terrain samples.
On the fixed 0–96 scale, 36 / 96 gives a target of 0.375. Doubling the
weight preserves the relative penalty per world unit within the unclamped
range (`1.6 / 96 = 0.8 / 48`).

Give the ridge room to rise above a cut and conceal the depth of the works.
One stray peak on a flat rim can supply the entire range. Check that the
cut still reads against the ridge from several points on the drive.

## open-flank

**`rim_asymmetry` · target 0.30 · weight 0.5**

[H3 64](https://www.halopedia.org/File:H3_Valhalla_Sketch.jpg)
gives opposite valley edges different visual densities.
[Mobile 83](https://online.anyflip.com/fdzxs/esbz/files/mobile/83.webp)
shows how an uneven cluster can leave a clear view beyond it.

Try that framing with terrain. Aim for a mean absolute height difference
of 14.4 of 48 world units between opposite rim samples. A moderate bias
leaves room for both sides to rise near a crossing. This is a weak proxy
for framing. Alternating high banks can achieve the same mean while
closing every long view. Check for a sustained opening from driver height.

## sheltered-crossing

**`overhead` · target 0.25 · weight 0.6**

[Mobile 107, upper study](https://online.anyflip.com/fdzxs/esbz/files/mobile/107.webp)
shows overhead ties interrupting a sunlit lane.
[H3 62](https://www.halopedia.org/File:H3_TheStorm_Concept_Sheet.jpg)
uses daylight entering a hall to distinguish the threshold.

Prefer a solid above a quarter of primary road samples beyond the yard,
excluding the removable gate. This gives a crossing some depth while
leaving most of the road open to sky. The share earns a modest vote
because scattered narrow beams can match a continuous roof. Check for a
legible exit in both directions. The preference sets no sequence of indoor
and outdoor places.
