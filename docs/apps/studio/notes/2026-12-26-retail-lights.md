# The game's own lights by place

Measured 2026-12-26 at `2045191fa3`, for the presets of
[`light.new`](../level-lights.md#new-lights). Numbers only: no tag is kept.

How to repeat it:

```sh
h2 lights 03a_oldmombasa          # one map's light tags, with where each is used
h2 tags extract --maps 03a_oldmombasa --out DIR   # the tags' own bytes, for the flicker and beam functions
```

`h2 lights` ran on 30 map files. Its lengths are world units (3.048 m) and
are given so here.

## What there is

| Kind | Light tags listed |
|---|---:|
| sphere | 1,349 |
| frustum | 245 |
| orthogonal | 2 |
| pyramid | 0 |

A tag in two maps is counted in each. The lights come from 428 scenario
placements, 1,033 object attachments and 834 effect parts.

## By place

Colour is the tag's upper diffuse colour. Cones are `angle × height, near
width, falloff / reach`.

| Preset | Seen in | Colour | Brightness | Shape |
|---|---|---|---:|---|
| `street_lamp` | 03a, 12 placements | 0.73 0.73 0.81 | 1 | 60° × 1.5, 1.5, 4.5 / 6 |
| `failing_tube` | 03a, 6 placements | 1 1 1 | 0.6 | 15° × 1, 1, 1 / 1 |
| `corridor` | 01b, 26 placements | 0.64 0.62 0.71 | 0.6 | sphere 5 |
| `hangar` | 01b | 0.76 0.91 0.99 | 0.5 | 50° × 1, 1.8, 3 / 6 |
| `work_light` | 01b | 1 0.94 0.85 | 0.8 | 20° × 2.5, 8, 18 / 25 |
| `yard_flood` | headlong | 0.83 0.83 0.83 | 0.5 | 60° × 1, 2, 12 / 20 |
| `temple` | 05a, 27 placements | 0.79 0.77 0.55 | 0.6 | sphere 5 |
| `underwater` | 05b, 6 placements | 0.32 0.53 0.63 | 1 | 20° × 1, 4, 8 / 10 |
| `covenant_floodlight` | 05a, on the floodlight scenery | 0.82 0.84 0.91 | 1 | 60° × 1, 1, 1 / 5 |
| `covenant_panel` | 07a's stained glass, 2 placements | 0.45 0.45 0.95 | 1 | 1° × 1, 1, 1 / 1 |
| `forerunner_wall` | 04a and 04b, on a wall fixture | 0.62 0.64 0.76 | 1.2 | 50° × 1, 1, 3 / 4 |
| `forerunner_emergency` | 04b, on an emergency fixture | 0.83 0.71 0.45 | 0.9 | 45° × 1, 0.2, 3 / 4 |
| `warning_beacon` | 08b, on the emergency light scenery | 1 0 0 | 0 to 0.8 | sphere 2 |
| `sparking_cable` | 01b, on the sparks scenery | 0.91 0.90 1 | 0 to 1 | sphere 2 |
| `fire` | 01b, 14 placements | 0.98 0.61 0.20 | 1 to 2 | sphere 3 |
| `embers` | 06b, 23 placements | 0.80 0.49 0.04 | 0.5 | sphere 6 |
| `blue_base` | coagulation, 10 placements | 0.80 0.80 0.91 | 0.9 to 1.2 | sphere 8 |
| `red_base` | coagulation, 4 placements | 0.99 0.65 0.69 | 0.9 to 1.2 | sphere 8 |
| `torch` | the hand torch | 0.72 0.74 0.91 | 1 | 50° × 1, 0.1, 2 / 6 |

A placement can have a shape of its own over its tag's. The table is the
tags' own. A brightness of two numbers is the tag's pair: a light with no
object to drive it uses the second (`sim_objects::lights::record::update`).

## Flicker

The periodic function of `brightness_animation`: its input is seconds, so its
frequency is hertz, and its output is mapped onto the header's range.

| Light | Wave | Hertz | Ends | Range |
|---|---:|---:|---|---|
| failing tube, 03a | 8 | 1 | -1 to 1 | 0 to 1 |
| flickering blue, 05a | 8 | 1 | 0.5 to 1.5 | 0.5 to 1 |
| branding iron, 01b | 8 | 0.5 | 0 to 1 | 0.8 to 1 |
| Forerunner wall fixture, 04b | 2 | 4 | 0 to 1 | 1 to 1.2 |
| Forerunner emergency fixture, 04b | 2 | 1.5 | 0 to 1 | 0 to 2 |
| Sentinel wall alarm, 06b | 2 | 1 | 0 to 1 | 0.3 to 1 |
| sparks, 01b | 11 | 4 | 1 to -2 | 0 to 0.8 |
| stained glass, 07a | 10 | 0.2 | 0 to 1.53 | 1.2 to 2 |
| emergency light scenery, 08b | 2 | 0.5 | 2 to -1 | 0 to 0.8 |
| flashing red | 2 | 0.5 | 2 to -2 | 0 to 0.8 |

The tag's brightness is multiplied by the function's output, so the stained
glass is lit at 1.2 to 2.

## Beams

| Light volume | Length | Radius, start to end | Brightness | Seen to |
|---|---:|---|---:|---|
| hand torch | 2 to 2.5 | 0.02 to 1.0 | 0.06 | 40 to 50 |
| rotating light | 0.8 | 0.025 to 0.4 | 0.18, falling to 0 | 8 to 12 |
| antigravity | 1 | 0.2 to 0.6 | | 90 to 100 |

## What the rest of the tag holds

Read from the 59 light tags of 03a, of which 50 are spheres and 9 cones:

| Field | Spheres | Cones |
|---|---|---|
| gel | none has one | each has one |
| `falloff_geometry` | `spherical` in all | `directional` in all |
| `specular_mask` | `none` in all | `gel_color` in all |
| the word after it | 1.0 in all | 1.0 in all |
| `shadow_tap_bias` | `1_tap` in 47 | `1_tap` in all |

`light.new` writes the same.
