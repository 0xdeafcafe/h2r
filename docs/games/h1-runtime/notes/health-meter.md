# Health meter: measurements

Evidence for "The health meter in the HUD" in [../health.md](../health.md).

## 2026-12-15: Halo 2's low shield pulse

Base `e958b38349`. Read from a store extracted from the retail disc: the
loose tag `ui\hud\shaders\widget_flash_red_pulse` (`shad`, 1488 bytes,
template `shaders\shader_templates\hud\widget_simple_flash`), which
`ui\hud\masterchief`'s `shield_mask` widget draws `shield_meter` sequences 1
and 3 through on input 22. Method: a hex dump of the tag, its three animated
properties read by the `shad` definition
(`crates/formats/tag-defs-data/defs/shad.txt`, `postprocess.properties`) and
the function layout in `crates/formats/tags/src/effects/function.rs`.

| Property | Input | Function | Values |
|---|---|---|---|
| 0, a colour | `hud_elite` | identity, two colour stops | `#ff0000` at 0, `#ec2863` at 1 |
| 1, a colour | `hud_elite` | identity, two colour stops | `#75baff` at 0, `#eda6ff` at 1 |
| 2, a scalar | `hud_input1` | periodic, wave 2 (cosine), frequency 2.5, phase 0, 0 to 1 | output range 0.9 to 0 |

- Input 22 is the HUD clock in seconds while the shield is under 0.2, else
  0 (`0x13ad48`). The cosine wave is 1 at phase 0, so the scalar is 0 at
  rest and runs 0 to 0.9 and back 2.5 times a second: 0.4 seconds, 12
  ticks.
- The scalar is how far the frame is from colour 1 to colour 0: `#75baff`
  at rest, `#f1131a` at the peak for the Master Chief.

Checked against a run (the v2 build, `c424d43231`, Coagulation on the Halo
2 HUD under Halo 1 gameplay; a frag at the player's feet took the shield
to 0 at tick 336). One frame every 12 ticks from 361 to 445, one pixel of
the frame's outline (alpha `0xaa` over a background of (6, 5, 3)):

| Tick | Outline pixel | Frame colour | Way to `#ff0000` |
|---|---|---|---|
| 310, 323 (shield full) | (81, 127, 171) | (118, 188, 254) | 0 |
| 361, 373, 385, 397, 409, 421, 433, 445 | (120..121, 69, 94) | (178, 101, 139) | 0.457 |

- All eight low-shield frames are one colour: the spacing is the pulse's
  period, so each frame is the same phase.
- 0.457 is the scalar a quarter of the way round the cosine (0.45), three
  ticks into the cycle.
- The interior of the frame is alpha `0x27`: at the same phase it reads
  (29, 17, 22) over the dark ground.

Reproduce: capture 12 consecutive ticks (or any spacing that is not a
multiple of 4 ticks) from the tick the shield reads 0, and read the same
pixel.

## 2026-12-15: the shield plates of the player HUDs

Base `e958b38349`. Read from a store holding the retail Halo 2 tags and the
converted Halo 3 HUDs (Epitaph, `hud=halo3`). Method: Go programs outside
the tree that walk the loose `nhdt` and `bitm` tags, decode the DXT5 alpha
and the linear 32-bit ramps from the store's raw resources, and print each
row's first and last shown texel. Shown is an alpha of 16 or more, plus
the green for a ramp drawn through `ammo_meter`.

| HUD | Border | Shield meter | Plate | Depth: median, least, most |
|---|---|---|---|---|
| `ui\hud\masterchief`, fullscreen | `shield_meter` sequence 1, 128 x 32, one row above the meter | sequence 0, special type 5, anchor 2 at (-1, -98) | rows -1..22, columns 0..82 | 24 |
| `ui\hud\masterchief`, split | sequence 3, 64 x 32 | sequence 2 at (-1, -76) | rows 0..21, columns 0..63 | 22 |
| `halo3\ui\chud\spartan_h3_hud` | `shield_border`, 311 x 28 | `shield_meter_ramp0`, input 16, `ammo_meter`, anchor 1 at (272, -2) | rows 0..27, columns 0..310 | 28 |
| `halo3\ui\chud\elite_h3_hud` | `elite_shield_border`, 320 x 45 | `elite_shield_meter_ramp0` (rows 4..41 shown), at (272, -6) | rows 0..44, columns 0..319 | 33, 2, 37 |
| `halo3\ui\chud\monitor_h3_hud` | `monitor_shield_border`, 311 x 56 | `monitor_shield_meter_ramp0`, at (272, -2) | rows 0..55, columns 0..310 | 30, 4, 34 |

The Elite's border, each row's first and last shown column, rows 0..44:

```text
14-305 13-306 13-306 12-307 11-308 10-309 10-309 9-310 8-311 7-312
6-313 6-313 5-314 4-315 4-315 3-316 2-317 1-318 1-318 0-319
0-319 1-318 5-314 9-310 12-307 16-303 21-298 25-294 29-290 33-286
38-281 42-276 47-272 52-267 57-262 62-257 68-251 74-245 80-239 86-233
93-226 101-218 109-210 119-200 132-187
```

The Monitor's, rows 0..55:

```text
148-162 129-181 118-192 110-200 104-206 97-213 92-218 87-223 83-227 78-232
74-236 71-239 67-243 63-247 60-250 57-253 54-256 51-259 48-262 45-265
42-268 39-271 37-274 34-276 32-278 29-281 27-283 24-286 22-288 20-290
18-292 16-294 13-297 11-299 9-301 7-303 6-304 4-306 2-308 1-309
0-310 0-310 0-310 0-310 0-309 0-309 0-309 0-309 0-309 0-309
0-309 0-309 1-309 1-309 1-309 1-309
```

Two builds of `c424d43231` failed on these:

| Build | Error | Cause |
|---|---|---|
| Epitaph, `hud=halo3 weapons=halo1 gameplay=halo1` | `elite_h3_hud.nhdt: ... the health band does not come apart into 8 segments` | the Elite's outline is 33 edges of which 3 are level or upright, and every cut was moved to one of those |
| `00a_introduction`, `gameplay=halo1` | `ui\hud\masterchief.nhdt: the HUD has no shield meter` | that level's own `ui\hud\masterchief` is 128 bytes with no widget; the shared one has the special type 5 meter, as `ui\hud\dervish` does |
