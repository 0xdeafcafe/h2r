# Halo's night levels: reference numbers

Measured 2026-12-12 off the owner's Halo 1, Halo 2 and Halo 3 discs for the night preset ([day-night.md](../lighting/day-night.md), "The night look"). Offline: no game ran.

## Reproduce

```text
python3 -I scripts/night-reference.py h1 > h1.txt    # disc/halo1.iso, every campaign sky
python3 -I scripts/night-reference.py h2 > h2.txt    # disc/halo2.iso, 15 campaign + 12 multiplayer maps
python3 -I scripts/night-reference.py h3 > h3.txt    # disc/halo3.iso, every map's skya atmosphere settings
```

The same through the repo's readers (ignored tests, which need the discs): `night_reference_h1` and `night_reference_h2` in `crates/games/h1-assets/src/sky/night_reference.rs`, `night_reference_h3` in `crates/games/h3-convert/src/night_reference.rs`. Colours are the tags' own numbers; `L` is Rec. 709 luminance. Layouts: `crates/formats/map/src/sky.rs` (Halo 2 `sky `), `crates/games/h1-assets/src/sky/h1.rs` (Halo 1), `crates/games/h3-map/src/defs/skya.txt` (Halo 3).

## Which levels count

Only campaign levels set at night. The test is the level's own sky: a moon or no sun up, a dark sky colour and a dark fog. Every multiplayer map in all three games is daytime and is out (Snowbound, Midship, Lockout, Burial Mounds and the rest), as are the menu (`mainmenu`, a blue filter) and the dusks whose sun is up with a bright fog.

| Level | Sky | Kept |
|---|---|---|
| Halo 1 `a50` Truth and Reconciliation | `skynight0`, `skynight1`: no sun, a dim grey light and a violet-blue zenith fill; fog L 0.09 | yes |
| Halo 1 `c10` 343 Guilty Spark | `swamp atmosphere`: a zenith fill only; fog L 0.18 | yes |
| Halo 1 `d20` Keyes | `sky_exterior`: six zenith fills, a low warm light; fog L 0.09 | yes |
| Halo 2 `07a`, `07b` High Charity | `high_charity_0`, `_3`: fallback L 0.15, a dim light, fog L 0.13 and 0.04; no sun | yes (the one Halo 2 sky that passes) |
| Halo 3 `005_intro`, `010_jungle` Sierra 117's opening | `jungle_atmosphere[5]`: a moon straight overhead | yes |
| Halo 3 `050_floodvoi` Floodgate | `floodvoi`: a dim green-yellow light, 10 degrees up, in a thick fog | yes |
| Halo 1 `a30` Halo | `skydusk0`: sun at 26 degrees, fog L 0.41 | no: the sun is up and the fog bright |
| Halo 2 `03a`, `03b` Mombasa, `05a` Delta Approach, `06a` Sentinel Walls | a sun at 20 to 35 degrees, fallback 0.26 to 0.48, fog L 0.18 to 0.45 | no |
| Halo 3 `040_voi`, `mainmenu` | the sun 65 degrees up (`040_voi`); a blue filter (`mainmenu`) | no |
| Halo 1 `b30` Silent Cartographer | `clear afternoon` | the day control only |

## Halo 1

Sky tag: two ambient colours, fog A (outdoor) and B (indoor), sky lights (colour, power, direction). Light radiance is colour times power.

| Sky | Ambient 1 (L) | Ambient 2 (L) | Fog A: colour (L), density, start to opaque | Lights: colour x power |
|---|---|---|---|---|
| b30 `clear afternoon` (day) | 0.573, 0.553, 0.706 (0.568) | 0.620, 0.635, 0.804 (0.644) | 0.620, 0.635, 0.804 (0.644), 0.5, 5 to 90 | sun 0.906, 0.894, 0.796 x 1.7 at pitch 35; zenith 0.537, 0.580, 0.878 x 0.9 |
| a50 `skynight0` | 0.230, 0.280, 0.520 (0.287) | 0.086, 0.086, 0.153 (0.091) | 0.086, 0.086, 0.153 (0.091), 0.1, 0 to 90 | 0.510 grey x 0.4 at pitch 15; zenith 0.240, 0.200, 0.600 x 0.35 |
| a50 `skynight1` | 0.230, 0.280, 0.520 | 0.080, 0.086, 0.150 (0.089) | 0.080, 0.086, 0.150 (0.089), 0.1, 0 to 90 | 0.500 x 0.4; zenith 0.240, 0.200, 0.600 x 0.35 |
| c10 `swamp atmosphere` | 0.271, 0.255, 0.588 (0.282) | 0.157, 0.176, 0.275 (0.179) | 0.157, 0.176, 0.275 (0.179), 1.0, 0 to 22; fog B 0.180, 0.184, 0.255, 0.85, 0 to 40 | zenith 0.325, 0.376, 0.835 x 0.35 |
| d20 `sky_exterior` | 0.230, 0.280, 0.520 (0.287) | 0.086, 0.086, 0.153 (0.091) | 0.086, 0.086, 0.153 (0.091), 0.1, 0 to 90 | 0.902, 0.694, 0.557 x 0.3 low at -168; six fills 0.240, 0.200, 0.600 x 0.6 at pitch 10 |

Read: the directional light a50 gives the night (0.51 x 0.4 = L 0.204) is 0.135 of the day's sun (0.89 x 1.7 = L 1.51); c10's zenith fill (0.399 x 0.35 = 0.140) is 0.093 of it. The zenith fills are 0.155 (a50: 0.083 over the day's 0.534) and 0.26 (c10) of the day's. The fills are violet-blue: blue-normalised, a50 0.40, 0.33, 1.0 and c10 0.39, 0.45, 1.0. The fog is a dark blue-violet (L 0.09 to 0.18), its blue 1.8 times its red. Ambient 2 over ambient 1: a50 0.32, c10 0.63.

## Halo 2

| Sky | Fallback (L) | Fog (colour (L), density, start to opaque) | Light (colour x power) |
|---|---|---|---|
| 07a `high_charity_0` | 0.149, 0.149, 0.200 (0.153) | 0.082, 0.145, 0.169 (0.133), 0.2, 0 to 200; second 0.035, 0.035, 0.051 (0.036), 0.8, 200 to 700 | 0.420, 0.420, 0.300 x 80 at pitch 18 |
| 07a `high_charity_3` | as above | as above | 0.678, 0.678, 0.400 x 80 at pitch 18 |

Read: Halo 2 has no night level in the Halo 1 or 3 sense. High Charity is its darkest outdoor sky: no sun, a dark blue fallback and a teal-blue fog (blue-normalised 0.49, 0.86, 1.0) at L 0.13. The Mombasa, Delta Halo and Sentinel skies all carry a sun and a brighter fog and are out.

## Halo 3

`skya` `atmosphere_settings`: the overriding sun's colour and intensity (colour x intensity is the radiance), pitch from the zenith.

| Level, setting | Colour (L) | Intensity | Radiance | Note |
|---|---|---|---|---|
| 010_jungle `[1]` to `[4]` (day) | 0.976, 0.941, 0.812 (0.939) | 0.7 to 2.0 | 0.66 to 1.9 | the day sun |
| 010_jungle `[5]` | 0.090, 0.118, 0.251 (0.121) | 0.012 | 0.0015 | pitch 90: the moon; blue-normalised 0.36, 0.47, 1.0 |
| 050_floodvoi `[0]`, `[1]`, `[2]`, `[5]` | 0.408, 0.494, 0.294 (0.461) | 0.5 | 0.23 | pitch 80: 10 degrees up; max fog thickness 15 to 50 (a thick fog) |
| 050_floodvoi `[4]` | 0.125, 0.125, 0.161 (0.128) | 1.0 | 0.128 | pitch 25 |

Read: Floodgate's light is 0.23 (0.09 to 0.15 of the day's ~1.5, by setting) in a green flood cast, so it gives a strength and no moon hue; the thick fog is set by its density, not a colour in this tag. Sierra 117's moon is 1/650 of the day sun.

## From the numbers to the preset

| Value | Derivation | Preset |
|---|---|---|
| Moon colour | blue-normalised: a50 0.40, 0.33, 1.0; c10 0.39, 0.45, 1.0; Sierra 117 0.36, 0.47, 1.0; mean 0.38, 0.42, 1.0. Green lifted for teal and readable silhouettes | 0.40, 0.52, 1.0 |
| Moon strength | night over day: a50 0.135, c10 0.093, Floodgate about 0.12, Sierra 117 1/650; geometric mean 0.039 | 1/25 on a planet; a ring's planet-shine stays 1/150 |
| Sky up | a day fallback's 0.45 times the geometric mean of the zenith fills (a50 0.155, c10 0.26, Sierra 117 0.012) 7.9%, lifted 1.3x; moon hue | 0.036, 0.045, 0.085 (L 0.046) |
| Ground | the mean of ambient 2 over ambient 1 (a50 0.32, c10 0.63) is 0.47 of the sky | 0.016, 0.022, 0.034 |
| Fog tint | mean L of a50 0.091, c10 0.179, High Charity 0.133 is 0.134, kept near 0.12; blue-normalised mean 0.54, 0.69, 1.0 | 0.095, 0.120, 0.180 (L 0.119) |
| Dusk, dawn | no surviving level sets a dusk (Halo 1's `a30`, the one, has a sun at 26 degrees and a bright fog). Physical twilight: night from the golden hour to two degrees past civil twilight's end at -6; the morning a little later in and sooner out | dusk +8 to -8, dawn -10 to +6 |
| Night floor | kept | 0.03 |

Not measured: how the engines read Halo 1's two ambient colours per cluster (see [the sky reference](../../../games/h1/assets/notes/2026-12-05-sky-reference.md)); the ratios are of authored colours, not of rendered pixels.
