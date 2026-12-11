# Beam and effect scenery evidence

Evidence for [weapons.md](../weapons.md), "Beams", and [objects.md](../objects.md), "Effect scenery". Nothing here states what the code does; the design pages do.

## 2026-12-11

Method: reads of `guardian.map` on the owner's `halo3.iso` by script (read-only, `python3 -I`, scripts outside the repo); field names from Assembly's Halo 3 `beam.xml` and `efsc.xml` plugins, each offset checked against the retail bytes. Nothing was run in the game. Reproduce by opening Guardian's `beam` and `efsc` tags with the `h3_map` readers and dumping the spans named below, or run the `#[ignore]` disc tests (`$H3_ISO`) in `h3-map` (`disc_every_typed_tag_of_guardian_reads_and_writes_back_to_its_bytes`), `h3-convert` `effect_scenery_tests.rs` and `arsenal_tests.rs`.

### Beam (`defs/beam.txt`)

| Fact | Label | Source |
|---|---|---|
| The spartan laser's `firing` (0.45 s) and `firing_tracer` (0.04 s) effects each name beams in a third-person and a first-person part; the first-person twin has `camera_mode` 1 | V | Guardian `effe` parts |
| The beam length function is 120 on all six Guardian beams | V | `length` function range |
| `max_profile_count` equals length times profile density | V | every Guardian beam |
| A function's output range is the big-endian floats at `+4` and `+8`; a colour function's first colour word is at `+4` | V | Guardian functions |
| The render method reads as a `decs` one (`definition`, `options`, `postprocess`, `parameters`) | V | `shader::read_method` on the beam's element |
| Bitmap is `fx\contrails\_bitmaps\beam`; the laser's colour is the palette gradient's red | V | stored bitmap path, `particles::palette_tint` |
| The def tiles the 0x208-byte beam system and round-trips every Guardian `beam` | V | disc round-trip test |

### Effect scenery (`defs/efsc.txt`)

| Fact | Label | Source |
|---|---|---|
| `efsc` is `0xf8` bytes: the object header, a null model (`null_up`), one `effe` attachment at the marker `marker`, `creation_effect` at `+0x70`, the attachments block at `+0xbc` | V | Guardian's `mancannon`, `holy_light_lift`, `gravlift`, `jump_pad` |
| Guardian's two effect sceneries start their `looping` event at index 0 and have only light volumes | V | `effect_scenery_tests.rs` |
| Campaign effects (smoke, steam, bugs, waterfalls) have loop start -1 or 0, events of 1 to 20 s | V | `005_intro` and `010_jungle` effect dumps |

### Not checked

| Open point | Why |
|---|---|
| Halo 2's `cont` offsets `+0x60` and `+0x66` | taken from Assembly's Halo 2 plugin; not read on a retail Halo 2 contrail |
| A carrier projectile hitting the shooter or a wall at the muzzle | not run in the game |
| Whether Halo 2 replays an attached effect when its events end | not run in the game |
| The contrail scroll rate against Halo 3's | not measured |
