# Halo 1's object function evaluator against Halo 2's (2026-12-07)

Base commit `7fbaad2969`. Method: H1 XBE read with `h2 disasm` at the
addresses below; tag values read from a50's and d20's maps (`obje +0x15c`
elements); Halo 1's tables rebuilt by `h1_sim::functions::build` and compared
byte for byte with Halo 2's (`0x00468d48` waves, `0x0046bd48` maps).

| Finding | Evidence | Consequence |
|---|---|---|
| The element's inverses (`+0x138` bounds, `+0x13c` sawtooth, `+0x140` step, `+0x144` period) are in the map; no game code writes them | **V** a50, d20 elements | `Record` carries them; the evaluator reads them as stored |
| Halo 1 builds its twelve waves and six maps at boot (`0x00174350`: waves `0x00174090` with the warp `0x00173d10`, maps `0x00173c10`) | **E** | `h1_sim::functions::tables` builds them once, at the first decode |
| Maps 0 to 4 and waves 0, 1, 2 and 8 equal Halo 2's; waves 4, 6 and 10 differ in a few bytes; waves 3, 5, 7, 9 and 11 differ throughout | **E**, rebuilt tables | Halo 1's carried functions read Halo 1's tables; waves 3, 5, 7, 9 and 11 are always carried (`h1_objects::functions::HALO2_WAVES`). Halo 1's tables are not in its image, so the check is `h1-sim`'s `h1_wave_tables_disc` (rebuilt tables against Halo 2's) |
| Halo 1's wave reads 25.6 entries a second of phase (`0x00173f20`, scale at `0x001f0c88`); Halo 2's reads its table about 1/0.7 as fast | **E** | a Halo 2 periodic blob runs at frequency `0.7 / period` (`h1_objects::functions::frequency`); at `1 / period` it ran about 1.43 times as fast as Halo 1's wave |
| Halo 2's turn-off name (`ba8c0`, element `+0xc`) is read through the import handlers (`import_or_zero`), not the exports | **E** `0x000ba8c0` | the converter names the switching function's input instead (`h1_objects::functions::turn_off_import`); a switch no handler can answer is carried for Halo 1's evaluator (`functions::carry`) |

## Retail values the tests use

| Object | Output | Record |
|---|---|---|
| small door (a50, d20) | B | one, times input C (device delay), sawtooth 4, map 1, clip 0 to 1 |
| small door | C | one, times input A (position), add output B, scale to fit 0.35 to 1 |
| holo control sphere (a50) | C | wave 5, period 0.4, times input B (power), six steps of 0.2, clip 0 to 1 |
