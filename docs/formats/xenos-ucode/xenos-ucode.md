# Xenos shader microcode

Status: Built. Decodes and prints every instruction kind; the literal-constant table is read only in its one-entry form. Open items are in [import.md](../../games/h3/import.md), "What's left".
Code: `crates/formats/xenos-ucode/src/lib.rs` (`Program::decode`, `Program`'s `Display`), `container.rs` (`Container`). Tests: `crates/formats/xenos-ucode/src/tests.rs`; disc tier in `crates/games/h3-map/src/shader_tests.rs`.
Switch: none.

`xenos-ucode` turns Xbox 360 GPU (Xenos) shader microcode into readable text. Halo 3's materials are ported by hand to WGSL ([materials.md](../../games/h3/materials.md)); the compiled shaders are part of the spec, so they must read as code. The decoder never panics on data: an encoding it does not know comes back as an `Unknown`.

```
words (big-endian u32)
  slot 0..k   control flow, two instructions in three words
              exec @addr xN ──┐  sequence bits: fetch or ALU, serialise
  slot addr.. ◄───────────────┘
              ALU pair (vector + scalar) | vertex fetch | texture fetch
```

The bit layouts follow the field names of Xenia's `src/xenia/gpu/ucode.h` (BSD licence, after freedreno, MIT), read as reference and credited in the crate doc. The code is our own.

## How it works

| Step | Code | Rule |
|---|---|---|
| Control flow | `cf::unpack`, `cf::Raw::decode` | Three words hold two 48-bit instructions. Opcode in the top 4 bits; all 16 opcodes have a meaning |
| Where control flow ends | `Program::decode` | At the lowest slot any `exec` names |
| Clauses | `Program::decode` | An `exec` runs `count` (0 to 6) slots from `address`; two sequence bits a slot: fetch or ALU, and serialise |
| ALU | `alu::Alu` | A vector op (32 numbers, 30 named) and a scalar op (64 numbers, 50 named) issued together, each with its own destination and write mask |
| Fetch | `fetch::Fetch` | Vertex fetch, texture fetch and the texture query and set ops (opcodes 0, 1, 16 to 19, 24 to 26) |
| Unknowns | `Program::unknowns` | An unnamed vector op with a live result, an unnamed scalar op, an unnamed fetch opcode, an export register the stage does not have |

### ALU operands

| Field | Meaning |
|---|---|
| Source swizzle | Two bits a component, relative to the component: component `i` reads `((swz >> 2i) + i) & 3` |
| Temporary register byte | index (6 bits), `0x40` indexed by `aL`, `0x80` absolute value |
| Constant source | `c0..c255`; the first constant source uses the `const0` relative bit, a later one `const1`; `a0` or `aL` by a third bit |
| Scalar operands | Source 3: one component (its `w` slot), two (`w` then `x`), or a constant and a temporary whose index is spread over the opcode's low bit, `sel3` and the swizzle (`mulsc`, `addsc`, `subsc`) |
| Export | Vector and scalar both write the vector destination. Where both masks are set the export writes `1`; where neither is and the scalar destination's relative bit is set, `0` |

## The text

| Line | Example | Meaning |
|---|---|---|
| Control flow | `   3.1  exec b7 @61 x6` | pair 3, second half; gated by bool constant 7; slots 61 to 66 |
| Slot | `        63 | mad r15.__zw, -r3.xxxz, c250.wwww, r1.zzzx` | slot 63, serialises (`|`); write mask with `_` for unwritten |
| Co-issue | `               + mulsc r2.___w, c211.x, r0.y` | the scalar half of the same slot |
| Fetch | `tfetch3D r8, r0.zxy, tf13, offset_z=0.5` | destination swizzle, source components by dimension, fetch constant, overrides that differ from "use the fetch constant" |
| Labels | `L19:` | a loop, call or jump target (control-flow index) |

Names: `r` temporaries, `c` float constants, `b` and `i` the bool and loop constants as the microcode names them, `tf0..31` texture fetch constants, `vf0..95` vertex fetch constants, `oC0..3`, `oDepth`, `o0..15`, `oPos`, `oPts`, `eA`, `eM0..4` exports. A pair with nothing live prints `nop`. `max rN, rX, rX` is a move.

## The container

`container::Container` reads the XDK's compiled-shader header that sits beside the microcode in a game's data (layout in the module doc). It gives the literal-constant and microcode sizes and, when the literal table has one entry, the registers the literals load (`literal_registers`).

## Rules and limits

- The decoder takes words, not bytes: the caller reads them big-endian.
- `b` and `i` operands in a pixel shader are the unified file's numbers: Halo 3's tables name pixel bool `n` as microcode `b(n+128)` and loop constant `n` as `i(n+16)` (**V**, by a script against the file: every bool operand of Guardian's pixel shaders, and all but 4 of 1,858 loop operands, land on a constant the table names).
- A literal table with more than one entry (38 of Guardian's 1,998 pixel shaders) leaves `literals` as `None`; the text then says the registers were not read.

## Evidence

| Claim | Label | Where |
|---|---|---|
| Control flow, ALU, fetch and export decoding on hand-built words | Test | `crates/formats/xenos-ucode/src/tests.rs` |
| Every pixel and vertex shader of Guardian (2,122) decodes with no unknown encoding | V (script mirror of the decoder, against the file) | `disc_every_guardian_shader_disassembles_with_no_unknown_opcodes` |
| A shader's sampler register `s<n>` is the texture fetch constant `tf<n>` | V (2 of all Guardian's texture fetches name no table sampler) | the same test prints the count |

## Not verified

- The disc tests have run only as a script mirror of the decoder against the file, not as the Rust tests.
- The literal table's multi-entry form and the rest of the code-info block (program control, interpolator list).
- Vertex shaders' loop operands: 8 of their 16 match no table entry.
- The meaning of vector opcodes 30 and 31 and scalar opcodes 41 and 51 to 63; none occurs in Guardian.
