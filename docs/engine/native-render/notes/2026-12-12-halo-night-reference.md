# Halo's night levels: reference numbers

Measured 2026-12-12 off the owner's Halo 1, Halo 2 and Halo 3 discs for the night preset ([day-night.md](../lighting/day-night.md), "The night look"). Offline: no game ran.

## Reproduce

```text
python3 -I scripts/night-reference.py h1 > h1.txt    # disc/halo1.iso, every campaign sky
python3 -I scripts/night-reference.py h2 > h2.txt    # disc/halo2.iso, 15 campaign + 12 multiplayer maps
python3 -I scripts/night-reference.py h3 > h3.txt    # disc/halo3.iso, every map's skya atmosphere settings
```

The same through the repo's readers (ignored tests, which need the discs): `night_reference_h1` and `night_reference_h2` in `crates/games/h1-assets/src/sky/night_reference.rs`, `night_reference_h3` in `crates/games/h3-convert/src/night_reference.rs`. The script reads the Halo 2 maps through `scripts/fp-rig/h2map.py` and Halo 1's through the zlib body of each disc map. Colours are the tags' own numbers; `L` is Rec. 709 luminance. Layouts: `crates/formats/map/src/sky.rs` (Halo 2 `sky `), `crates/games/h1-assets/src/sky/h1.rs` (Halo 1), `crates/games/h3-map/src/defs/skya.txt` (Halo 3).

## Which maps are night

| Map | Why |
|---|---|
| Halo 1 `a50` Truth and Reconciliation | `skynight0`, `skynight1` |
| Halo 1 `c10` 343 Guilty Spark | `swamp atmosphere`, the level's one night sky |
| Halo 1 `a30` Halo | `skydusk0`, `skydusk1`, the dusk |
| Halo 1 `d20` Keyes | `sky_exterior`, the night sky's six moon fills |
| Halo 1 `b30` Silent Cartographer | `clear afternoon`, the day control |
| Halo 2 `06a` Sentinel Walls, `06b` | blue sky light (0.173, 0.212, 0.5) over an orange fog |
| Halo 2 `05a` Delta Approach | `sky_bsp_02`, a blue fog (0.133, 0.169, 0.482) |
| Halo 2 Midship | blue-violet fog, violet sun |
| Halo 2 `03b` Metropolis, `04b` | the dusk and storm controls |
| Halo 3 `010_jungle` (and the `005_intro` copy) | `jungle_atmosphere[5]`, the moon setting |
| Halo 3 `040_voi`, `mainmenu`, `snowbound` | the blue dusk and cold settings |

Halo 2 has no true night level; its darkest skies are the Delta Halo and Sentinel levels, whose sky light and fog turn blue. Halo 3's night is one atmosphere setting.

## Halo 1

Sky tag: two ambient colours, fog A (outdoor) and B (indoor), sky lights (colour, power, direction). Light radiance is colour times power.

| Sky | Ambient 1 (L) | Ambient 2 (L) | Fog A: colour (L), density, start to opaque | Lights: colour x power |
|---|---|---|---|---|
| b30 `clear afternoon` (day) | 0.573, 0.553, 0.706 (0.568) | 0.620, 0.635, 0.804 (0.644) | 0.620, 0.635, 0.804 (0.644), 0.5, 5 to 90 | sun 0.906, 0.894, 0.796 x 1.7 at pitch 35; zenith 0.537, 0.580, 0.878 x 0.9 |
| a30 `skydusk0` | 0.357, 0.416, 0.925 (0.440) | 0.373, 0.404, 0.553 (0.408) | 0.373, 0.404, 0.553 (0.408), 0.5, 0 to 160 | sun 0.870, 0.860, 0.820 x 1.1 at pitch 26; zenith 0.540, 0.560, 0.770 x 1.0 |
| a50 `skynight0` | 0.230, 0.280, 0.520 (0.287) | 0.086, 0.086, 0.153 (0.091) | 0.086, 0.086, 0.153 (0.091), 0.1, 0 to 90 | 0.510, 0.510, 0.510 x 0.4 at pitch 15; zenith 0.240, 0.200, 0.600 x 0.35 |
| a50 `skynight1` | 0.230, 0.280, 0.520 | 0.080, 0.086, 0.150 (0.089) | 0.080, 0.086, 0.150 (0.089), 0.1, 0 to 90 | 0.500 x 0.4; zenith 0.240, 0.200, 0.600 x 0.35 |
| c10 `swamp atmosphere` | 0.271, 0.255, 0.588 (0.282) | 0.157, 0.176, 0.275 (0.179) | 0.157, 0.176, 0.275 (0.179), 1.0, 0 to 22; fog B 0.180, 0.184, 0.255, 0.85, 0 to 40 | zenith 0.325, 0.376, 0.835 x 0.35 |
| d20 `sky_exterior` | 0.230, 0.280, 0.520 | 0.086, 0.086, 0.153 | 0.086, 0.086, 0.153 (0.091), 0.1, 0 to 90 | 0.902, 0.694, 0.557 x 0.3 low at -168; six fills 0.240, 0.200, 0.600 x 0.6 at pitch 10 |

Read: the night sky's radiance is a tenth to a third of the day's. The directional light a50 gives the night (0.51 x 0.4 = L 0.204) is 0.135 of the day's sun (0.89 x 1.7 = L 1.51); the zenith fill (0.237 x 0.35 = 0.083) is 0.155 of the day's (0.593 x 0.9 = 0.534); c10's (0.399 x 0.35 = 0.140) is 0.26. The fills are violet-blue: blue-normalised, a50 0.40, 0.33, 1.0 and c10 0.39, 0.45, 1.0. The fog goes to a dark blue-violet (L 0.09 to 0.19) with its blue 1.8 times its red, and stays a fog: density 0.1 over 90 units on a50, 1.0 over 22 on c10.

## Halo 2

Per sky: fallback object-light colour, the two fog blocks (colour, fraction, start to opaque), the lights; the scenario's atmosphere elements give the clusters' fogs.

| Map, sky | Fallback (L) | Fog (colour (L), density, start to opaque) | Light (colour x power) |
|---|---|---|---|
| 03b `bsp1` (dusk control) | 0.518, 0.478, 0.408 (0.482) | 0.208, 0.192, 0.157 (0.193), 0.5, 20 to 60 | 0.780, 0.580, 0.500 x 60 at pitch 35 |
| 03b atmosphere [0] | | 0.310, 0.240, 0.180 (0.251), 0.6, 5 to 200 | |
| 05a `sky_bsp_00` | 0.263, 0.259, 0.318 (0.264) | 0.216, 0.227, 0.349 (0.234), 0.7, 0 to 300 | 0.918, 0.718, 0.100 x 60 at pitch 35 |
| 05a `sky_bsp_02` | 0 | 0.133, 0.169, 0.482 (0.184), 0.5, 0 to 65 | |
| 06a `sentinelhq` | 0.300, 0.300, 0.300 | 0.369, 0.184, 0.000 (0.210), 0.5, 200 to 700 | 0.173, 0.212, 0.500 x 80 at pitch 35 |
| 06a `sentinelhq_bsp2` | 0.300 | 0.200, 0.200, 0.300 (0.207), 0.2, 2 to 30; fog B 0.102, 0.110, 0.133 (0.110), 0.3, 20 to 100 | |
| Midship | 0 | 0.086, 0.118, 0.373 (0.129), 0.15, 0 to 20 | 0.651, 0.424, 0.700 x 50 at pitch 35 |
| Coagulation (day control) | 0.788, 0.835, 0.871 (0.828) | 0.635, 0.514, 0.510 (0.539), 0.4, 10 to 150 | 0.910, 0.875, 0.300 x 60 at pitch 28 |
| Lockout | 0 | 0.510, 0.588, 0.800 (0.587), 0.5, 0 to 40 | 0.612, 0.702, 0.250 x 50 at pitch -25 |

Read: Halo 2's light colours are authored as the sky's cast, so its darkest levels turn the sky light blue (Sentinel Walls, blue-normalised 0.35, 0.42, 1.0) and the fog blue-violet (Delta Approach 0.28, 0.35, 1.0; Midship 0.23, 0.31, 1.0) at luminance 0.13 to 0.18 and a short opaque distance (20 to 65): a fog that stays visible.

## Halo 3

`skya` `atmosphere_settings`: the overriding sun's colour and intensity (colour x intensity is the sun's radiance), pitch from the zenith.

| Map, setting | Colour (L) | Intensity | Note |
|---|---|---|---|
| 010_jungle `[1]`..`[4]` (day) | 0.976, 0.941, 0.812 (0.939) | 0.7 to 2.0 | the day sun |
| 010_jungle `[5]` | 0.090, 0.118, 0.251 (0.121) | 0.012 | pitch 90: the moon, blue-normalised 0.36, 0.47, 1.0 |
| 040_voi `[0]` | 0.125, 0.125, 0.161 (0.128) | 4.0 | the dusk: a grey-blue sun |
| mainmenu | 0.114, 0.118, 0.188 (0.122) | 3.0 | a dusk |
| snowbound | 0.302, 0.337, 0.663 (0.353) | 3.0 | cold blue |
| 030_outskirts `[2]`, `[3]` | 0.133, 0.106, 0.098; 0.086, 0.051, 0.039 | 0.25, 0.75 | the dim fog settings |

Read: the moon setting's radiance (0.121 x 0.012 = 0.0015) is 1/650 of the day sun's (0.939 x 1.0). Halo 3 lets its exposure lift it; the engine's own exposure adaptation is a separate lane.

## From the numbers to the preset

| Value | Derivation | Preset |
|---|---|---|
| Moon colour | blue-normalised means: Halo 1 a50 0.40, 0.33, 1.0 and c10 0.39, 0.45, 1.0; Halo 2 Sentinel Walls 0.35, 0.42, 1.0; Halo 3 jungle 0.36, 0.47, 1.0; mean 0.37, 0.43, 1.0. Green lifted for teal and readable silhouettes | 0.40, 0.52, 1.0 |
| Moon strength | geometric mean of Halo 1's night over day (0.135) and Halo 3's (1/650) is 1/69 | 1/70 on a planet (kept), 1/150 a ring's planet-shine (kept) |
| Sky up | luminance a tenth of a day fallback's 0.45: the geometric mean of Halo 1's fill (0.155) and Halo 3's moon (0.012) is 4.8%, lifted 2x for silhouettes; moon hue | 0.036, 0.045, 0.085 (L 0.046) |
| Ground | 0.47 of the sky's luminance, over Halo 1 a50's ambient 2 over ambient 1 of 0.32 so shadows stay readable; a touch greener | 0.016, 0.022, 0.034 |
| Fog tint | between a50 (L 0.091), c10 (0.179) and Delta Approach (0.184), their mean blue 1.8 times red | 0.095, 0.115, 0.190 (L 0.103) |
| Dusk | Halo 1's `skydusk` keeps its sun at 26 to 35 degrees with 65% of the day's power: Halo's dusk starts while the sun is up; physical twilight ends near -6. The preset starts the night at the golden hour and ends it 2 degrees past civil twilight | night from +8 to full at -8 |
| Dawn | the same, a little later in and sooner out, so the morning is brighter than the evening | night from -10 to gone at +6 |
| Night floor | kept | 0.03 |

Not measured: Halo 1's ambient colours are the sky tag's two, whose use per cluster the engine's lighting reads in ways this note does not establish (see [the sky reference](../../../games/h1/assets/notes/2026-12-05-sky-reference.md)); the ratios above are of authored colours, not of rendered pixels.
