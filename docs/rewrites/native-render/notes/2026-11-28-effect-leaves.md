# Effect leaves: what the image shows

Supports [native-particles.md](../objects/native-particles.md). Evidence is the lifted
image (`h2 disasm <address> <count>`) at base `b7e087ea6`.

## 2026-11-28

| Question | Finding |
|---|---|
| Who makes an effect quad (builder `0x00052020`)? | One site passes it: `0x00052cd3` in `0x00052040`, returning to `0x00052ce7`. `0x00052040`'s callers are `0x0013e895`, `0x0013c1d6` and `0x00236870`, all UI. No effect has a quad of its own. |
| Where does a blend mode 8 or 9 get its colour? | `0x000142f0` writes the enable, source, destination and operation only. The blend colour (game word `0x004b8328`, device word `0x004075c4`) is whatever the last setter left; `0x00025c..0x00040a` setters write it (planar fog writes white with alpha 0). |
| Does a contrail tag carry a blend colour, or take mode 8 or 9? | No. The setup's material block is the `cont` root at `+0x3c` (kind `+0x24`, flags `+0x28`, blend `+0x2a`, map flags `+0x2e` of it); it has no colour field. Of the disc's 562 contrails (every map, `h2 effect <map> <tag> cont`, the root's `+0x66`), 510 take mode 3 and 52 mode 0. |
| Three-stage combiner (block `+0x28` bit 1) | Stage 0 rgb `T0*T0`, stage 1 `R0*R0`, stage 2 `(1-V1)*R0 + V1*T0`; alpha as the two-stage combiner. |
| Light-name resolver `0x000c38e0` (EBX the scenario object-name index, below 640) | The first used slot of the live lights array (`[0x004e030c]`: element size `+0x24`, data `+0x44`, count `+0x38`, used bitmap `+0x48`) whose `+8` (a scenario light index, not -1) selects a `0x6c` block at scenario `+0xec` with the half word at `+2` equal to the name. Returns salt (element's first half word) then slot. |
| Where do the widget's lights go? | `0x002b0dd5` calls `0x00165bc0` with the light and object lists, which copy them into the scene at `[0x004c0b80]` (`0x00547f88`); `0x0002cbc0` then runs `0x00133390`, `0x00133520` and `0x00133720` over that scene, and the nested view call `0x0002c560` draws. The list holds at most 8 lights (the frame's slots end at `ebp+0x24`). |
| The billboard leaf `0x000480a0` (`ret 0x18`; END `0x00048497`) | Returns at once when either size argument is not above zero; calls `0x00048b00` (a cull; false returns), `0x0001cf50`, then pushes one 4-vertex immediate strip (primitive 9): position, `0x00101a00` registers, rotated by the cosine and sine arguments. Its material is the guest device's state, set by the caller. Callers: `0x0004fddd` (light volumes, `0x0004f010`) and `0x0002f24c` (the lens flare reflection loop in `0x0002f1f0`). The depth variant `0x000484b0` ends at `0x00048aeb`. |

What a native port of the leaves needs: each caller's material setup in Rust
(the volume's and the reflection's bitmap, blend and combiner from their
tags), the leaf's geometry as an `EffectQuad` item, and the weather and
material-strip leaves (`0x00038336`, `0x000396f7`, `0x0019fc3e`) the same way.
Until then each arm panics by name (`native_particles_admission`).
