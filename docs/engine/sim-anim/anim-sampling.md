# Animation sampling (`0x2798a0` and below)

Phase 1a of the [simulation rewrite](../sim-rewrite.md). Native only, no
switch. Code:
[`crates/engine/sim-anim`](../../../crates/engine/sim-anim/src/lib.rs) (clips, codecs,
sampler), [`crates/engine/sim-core`](../../../crates/engine/sim-core/src/lib.rs) (float
rules, lanes, epoch) and the adapter
[`crates/engine/engine/src/sim_anim.rs`](../../../crates/engine/engine/src/sim_anim.rs).

Status: Built, the only path. The stream hook (`SIM_ANIMATION_STREAM`
`0x2798a0`) and the three wrappers (`279d80`, `279e40`, `27a060`, manager
rows) replace their guest bodies outright. The stream interprets the codec
table and runs the evaluators in Rust. The manager also calls the fixed
translation column independently. Run ladder results (A/B, cache-cold arm,
cross-arch, timing) are not in yet.

## Boundary

The wrappers resolve graph elements and build a sampling view before
calling the stream kernel at `0x2798a0`.

| Wrapper | Calls before the sampler |
|---|---|
| `0x279d80` plain frame | `0x1daea0` (graph to element), `0x1ddb40` (builds the 12-byte view; reaches the resource cache through `0x1dd7c0` and `0x1237e0`), a prefetch loop over the blob |
| `0x279e40` positional blend | the same two, then `divss`, CRT `0x321099` and `0x320fc6` on x87 to split a position into two frames and weights |
| `0x27a060` interpolated | the same two |

All three take the graph in `eax` and stdcall stack arguments. They call
`0x2798a0` with `esi` pointing at the view in their frame. The kernel
owns the static and animated stream dispatchers, evaluators and codecs.

The [animation manager](animation-manager.md) owns the three sampling wrappers,
the graph resolver and the sampling view. The manager's pose selection
chooses the override, secondary, primary or secondary-to-primary mix
before these wrappers run. `1dbc80` binds named overlays using the
World's decoded graph names. The positional blend wrapper
calls the CRT to split the vertical position. The resource cache supplies
the clip bytes.

## `0x2798a0` convention

`ret 0x28`. Callee-saved `ebx`, `esi`, `edi`, `ebp`. Clobbers `eax`,
`ecx`, `edx`, EFLAGS, XMM0-7 and, when an int16 codec ran, the MMX/x87
registers (ends with `emms`: TOP 0, every tag empty).

| In | Meaning |
|---|---|
| `esi` | view: `+0` blob pointer, `+4` sizes pointer (`element + 0x3c`), byte `+8` node count |
| `xmm1` low | frame (f32) |
| `xmm4` low | weight (f32) |
| stack 1 | graph (`+0x10` the skeleton nodes; read by `0x27a100` only) |
| stack 2 | element: byte `+0x10` type, byte `+0x13` node count, i16 `+0x14` frame count, `+0x64`/`+0x68` direct-test block |
| stack 3 | node cap |
| stack 4 | skeleton remap (`0` for none; see "Remapped skeletons") |
| stack 5 | node mask words (`0` for none) |
| stack 6 | output records |
| stack 7 (byte) | interpolate |
| stack 8 (byte) | second frame present |
| stack 9 | second frame (f32) |
| stack 10 | second-frame blend (f32) |

Sizes record (first 16 bytes): signed byte `+0` offset of the animated
stream's flag arrays after the static stream's; i16 `+6` static stream
size; u32 `+0xc` animated stream size. The blob is the static stream, the
animated stream, then three flag arrays (rotation, translation, scale)
per stream, `((nodes + 31) >> 3) & ~3` bytes each, one bit per node, LSB
first.

## Setup

In guest order; `SMALL` is `[0x45dbdc]`, `NEAR_ONE` `[0x45dc78]`, `ONE`
`[0x45dbc0]`.

1. Inactive unless `weight > SMALL`: return, nothing written.
2. `i = clamp(cvttss2si(frame), 0, last)`, `last = frames - 1`. Frames
   A = B = `i`, fraction 0, mode weight `ONE`.
3. Second frame: `j = cvttss2si(frame2)`; second A = `clamp(j)`, B =
   `clamp(j + 1)`, fraction `frame2 - float(A2)`. Primary B =
   `clamp(i + 1)`, fraction `frame - float(i)`. The interpolate byte is
   left as passed.
4. Otherwise, interpolating: if `i == last` stop interpolating. Else B =
   `clamp(i + 1)`, `f = frame - float(i)`; if `SMALL > f` the fraction is
   0 and interpolation stops; if `f > NEAR_ONE`, A = `i + 1`, fraction 0,
   interpolation stops; else the fraction is `f`.
5. Kind (`0x504454`): 0 without a remap, else 2 when remap byte
   `+0x1c` bit 0 is set, else 1. Count: kind 0 takes the node cap when it
   is at most the element's node count (signed), else the node count;
   kinds 1 and 2 take the node count and test the cap per target.
6. Mode: type 1 gives 2 (add) when `weight > NEAR_ONE`, else 3 (scaled
   add), mode weight = weight. Otherwise mode 1 (blend) with the weight
   when `weight <= NEAR_ONE`, else mode 0 (replace).
7. Static stream when type is 0 and the static size is nonzero: integer
   codec slots. Animated stream when its size is nonzero: in mode 0 first
   `0x27a100` (see "Direct test (mode 4)"), which returns at once when
   `[element + 0x64] <= 0` and may switch to mode 4 otherwise; then the interpolating slots if still
   interpolating, else the integer ones.

The codec table at `0x47fb24` has 40 bytes per codec (the stream's first
byte): integer rotation, translation, scale functions at `+0`, the
interpolating ones at `+12`.

## Evaluators

Per stream, per channel (rotation, translation, scale), the walk visits
flagged nodes below the count in node order, skipping zero flag bytes.
A node's track is its rank among the stream's flagged nodes for that
channel, counted whether or not the mask lets it through. A masked-out
node is skipped. Records are 32 bytes: rotation `+0`, translation `+0x10`,
scale `+0x1c`.

With a second frame, the codec samples both frames and blends first:
rotations by `nlerp(p, q, blend)`, vectors by `(q - p) * blend + p`.
Then, per mode, with record `r`, sample `s` and mode weight `w`:

| Mode | Rotation | Translation | Scale |
|---|---|---|---|
| 0 | `s` | `s` | `s` |
| 1 | `nlerp(r, s, w)` | `(s - r) * w + r` | same |
| 2 | `r ⊗ s` | `r + s` | `r * s` |
| 3 | `r ⊗ s'` | `w * s + r` | `((s - ONE) * w + ONE) * r` |

`s' = [s0*w, s1*w, s2*w, w*(s3 - c) + c]`, `c = ONE | (s3 & sign)`.

### Remapped skeletons

Kinds 1 and 2 have their own evaluators per mode (`0x27a3c0..0x27a5ec`
pick them; kind 1 at `0x27b1d0..0x27bd60`, `0x27dff0..0x27f160`,
`0x281b60..0x282be0`, `0x285750..0x286a00`, kind 2 at
`0x27bfe0..0x27cb90`, `0x27f530..0x2806e0`, `0x282f60..0x284010`,
`0x286e40..0x288120`). The remap (`0x504478`) sends each source node of
the animation to a record of the caller's skeleton:

| Remap field | Meaning |
|---|---|
| `+0xc` | pointer: i16 target record per source node |
| `+0x14` | pointer: enable bits, one per source node, LSB first |
| `+0x18` | f32 root height scale |
| byte `+0x1c` | bit 0: kind 2 |

```
flagged source n < count ── track = rank (always counted)
   │ enable bit n clear ─────────────────► skip
   │ t = target[n]; t < 0 or t >= cap ───► skip
   │ mask bit t clear (masked variants) ─► skip
   ▼
codec(track) → second-frame blend → n == 0, translation, mode != 0:
z *= [+0x18] → mode combines into record t
```

- Two sources may share a target; the later node combines over the
  earlier one's result.
- The mask is indexed by target, the flag walk and the tracks by source.
- Mode 0 writes the codec's sample without the height scale.
- Kind 2 clamps the count to 1 after the rotations: every node rotates,
  only source node 0 translates and scales.

The evaluators' scalar adds and multiplies take their operands in
different orders between variants (`r + s` or `s + r`). Only the NaN
payload of two NaN operands can tell them apart.

Operation orders (each step one rounding):

- `nlerp(a, b, w)`: `m = a*b` per lane; `d = (m0 + m2) + (m1 + m3)`;
  flip `b` by the sign of `d` (`d & [0x47ffc0]`, XOR into every lane);
  `r = (b - a) * w + a`; `n = (r0² + r2²) + (r1² + r3²)`; `r * rsqrt(n)`.
- `a ⊗ b`: `x = [a3;4] * b`; `x += [b3,b3,b3,b0] * [a0,a1,a2,a0]` with
  lane 3 negated; `x += [b2,b0,b1,b1] * [a1,a2,a0,a1]` with lane 3
  negated; `x - [a2,a0,a1,a2] * [b1,b2,b0,b2]`.
- Codec normalisation: `q²` per lane; `p = q² + [q²2, q²3, q²0, q²1]`;
  `t = p + [p1, p0, p1, p0]`; `q * rsqrt(t)` per lane.

`rsqrt` and `rcp` are the Pentium III estimates (`simd` crate tables).

### Direct test (mode 4)

An element's `+0x64` entries (`+0x68`, `0x1c` bytes each: i16 node, flag
byte `+2`, four i16 quaternion at `+4`, translation `+0xc`, scale `+0x18`)
pin a node's world pose. In mode 0 with an animated stream, after the
static stream and before the animated one, `0x27a100(graph, element,
remap, cap, out)` turns each entry into a local record for the node's
children and the animated stream runs as mode 4.

Per entry, in order:

1. The node is `i16 [entry]`; with a remap its enable bit (`[remap + 0x14]`)
   must be set and the node becomes `i16 [[remap + 0xc] + 2n]`. A node
   outside `0..cap` skips the entry.
2. `L` is the node's record in `out` as the static stream left it, then
   composed with each ancestor's record (`0x11dbb0`, parent first), the
   parents read from the skeleton nodes (`[graph + 0x10]`, `0x20` bytes:
   `+4` next sibling, `+6` first child, `+8` parent, `-1` ends the chain).
3. `M` is the inverse of `L` (`0x11dd80`: conjugate rotation, translation
   carried through it and negated, reciprocal scale).
4. `D` is the entry's pose: the quaternion's lanes as floats normalized
   with `rsqrt`, translation and scale as stored. `R = M ∘ D`.
5. Each child of the node (first child, then the sibling links) below the
   cap takes `R` as its override with the channels the flag byte enables:
   bit 0 rotation, 1 translation, 2 scale. A later entry for the same
   child replaces it.

Mode 4 evaluates the animated stream as mode 0 does (the codec sample
replaces the record), then combines an overridden channel of that node
straight away: rotation `R ⊗ sample` (the product above, `R` as `a`);
translation the three components of `R.t` added in turn to the sample's
x, `((R.x + s.x) + ...)` each step first in the sum, stored back to x alone
(y and z keep the sample's: retail's evaluators write the running sum to
`+0x10` each time); scale `R.s * sample.s`. The kinds, the mask and the node count
select the live nodes as in mode 0. The scratch the test leaves (`0x502430`
records, the masks at `0x55e530`, `0x55e550`, `0x55e570`) is read only by
the same call and is not written. `sim_anim::direct` is the arithmetic,
`engine::sim_anim::read_direct` the walk of the skeleton.

### Broken variants

The mode-0 evaluators with a second frame (`0x27a6e0` masked, `0x27ace0`
unmasked) lose their frame registers to an inline-assembly clobber: the
first live rotation is sampled, a junk blend is computed, the frame
globals are left at the second frame (carrying into the next stream),
and the walk ends; a live translation or scale node runs into padding or
the next function. The kind-1 and kind-2 mode-0 second-frame variants
(`0x27b1d0`, `0x27b920`, `0x27bfe0`, `0x27c750`) jump into the same
broken code at the first node that passes the remap and the mask. The
native body reproduces such a call only when it reaches no live node
(nothing written); otherwise it declines.

## Codec functions

`sim_bridge::sim_native::install_anim_points` marks seven functions as
replaced by the stream. Its rotation slots name `28c470`, `28c960`,
`28c790`, `28c530` and `2c4d60`, its raw scale slots name `2c4de0`, and
its interpolated translation slots use `28cb70` for narrow keys. These
addresses select operations in `engine::sim_anim` without a guest call.

`manager::upper::view` (`1c73a0`) calls through `0x47fb28 + 40 * codec`
for a fixed translation. All five targets (`28c4e0`, `2c4da0`, `28c750`,
`28cf40`, `28d6f0`) retain a dispatch route.

When the image omits a channel callback, boot checks its instructions
before binding the native method. `boot::animation_readers` copies stored
values. `sim_bridge::animation_codecs` searches key times and interpolates
channels. Both read the sampler's current stream, track, frame and output
from guest globals. The bridge tests compare these callbacks to the
original bodies at returns and memory faults, including MMX and SSE state.

Offsets are from the stream start. Header: `+0xc` translation base,
`+0x10` scale base, `+0x14/+0x18/+0x1c` per-track strides (frame codecs)
or key-time bases (keyed codecs), `+0x20/+0x24/+0x28` key-value bases,
`+0x30` the rotation track words. A keyed track word is
`count | first << 12`.

| Function | Channel | Reads | Computes |
|---|---|---|---|
| `28c470` | rotation | int16 ×4 at `0x20 + 8k` | normalise |
| `28c960` | rotation | int16 at `[+0x14]*k + 0x20 + 8A` | normalise |
| `28c790` | rotation | int16 at A and B | `qA*(ONE - w) + qB*w`, normalise |
| `28c710`, `2c4d60` | rotation | f32 ×4 at `[+0x14]*k + 0x20 + 16A` | copy |
| `28c530` | rotation | f32 ×4 at A and B, `movaps` | `(qB - qA)*w + qA`, normalise |
| `28cdb0` / `28d560` | rotation | keyed, u8 / u16 times | key at A: normalise; else `q0*float(t1-A) + q1*float(A-t0)`, normalise (no bound check on key `lo + 1`) |
| `28c9e0` / `28d180` | rotation | keyed, u8 / u16 times | if `lo + 1 < count`: `t = float(A) + w`, `q0*(float(t1) - t) + q1*(t - float(t0))`, normalise; else normalise `q0` |
| `28c4e0` / `28c510` | translation / scale | `[base] + size*k` | copy |
| `28c750`, `2c4da0` / `2c4de0` | translation / scale | `[base] + [stride]*k + size*A` | copy |
| `28c880`, `28c5d0` / `28c6b0` | translation / scale | A and B | `(B - A)*w + A` |
| `28cf40`, `28d6f0` / `28d090`, `28d840` | translation / scale | keyed, u8, u16 | `v0` if last key or on key; else `rcp(float(t1-t0)) * (float(A) - float(t0))` as `s`, `(v1 - v0)*s + v0` |
| `28cb70`, `28d320` / `28ccc0`, `28d470` | translation / scale | keyed, u8, u16 | `v0` if last key; else `s = rcp(float(t1-t0)) * ((float(A) + w) - float(t0))`, same lerp |

Key search: `lo = 0, hi = count`; while `hi > lo + 1`, `mid = (lo + hi)
>> 1`, `lo = mid` if `time[mid] <= A` (unsigned) else `hi = mid`. A
count of 0 still reads key 0. Any other function pointer in a slot the
call reaches makes the native body decline.

## Writes

The original writes, besides the records: the family's globals
`0x504410..0x5044c4` (frames, mode, kind, count, slots, flag pointers,
track counters, output pointer), `0x55e530..0x55e590` (node masks, zeroed
in setup), `0x55ebb8..0x55ebe8` (evaluator scratch), `0x502430` (only
`0x27a100`), its argument slots 7 and 8, and its dead stack. A
cross-reference census of `.text` found no reader of any of these outside
the family; `0x1c73a0` writes `0x504464/68/6c/80` and `0x5044b8/c0`
itself before each codec call. So the native body leaves all of them
unwritten and writes only the record fields the guest writes.

## Native body

`engine::sim_anim::stream` reads everything first, then writes:

1. The call runs under the guest's MXCSR (`sim_core::det::Fp::guest`):
   an operation whose MXCSR passes `sim_core::det::fast_env` and whose
   operands are zero or of magnitude in `[2^-63, 2^63)` takes the host
   binary32 result, which is the guest's and changes no flag; every other
   one (PE not yet sticky, a subnormal, a directed rounding) takes the
   `simd` crate's SSE model, which rounds and raises flags as the
   instruction would. A `cvttss2si` of a fraction raises PE. The body
   writes the MXCSR back.
2. Setup as above.
3. The clip: `ClipStore` keyed by the sizes address, checked against the
   16 sizes bytes and the view's node count, built from the blob the
   first time (`Clip::decode`: the bytes plus per-stream, per-channel
   `(node, track)` lists). `engine::sim_anim::invalidate` moves
   `sim_core::epoch::SIM` and drops the store at once
   (`ClipStore::invalidate`) on map load (`0x1228f0`), checkpoint revert
   (`0x123f60`), full restore (`0x124380`) and snapshot load (the
   feature's empty snapshot section), so a map's clips are not held
   through a main menu that looks none up. A lookup that finds the epoch
   moved drops it too, and so does growth past 256 MiB.
4. `sim_anim::sample` into a copy of the records, no guest access.
5. Write back the touched fields; MMX effects on x87; `ret 0x28`.

It declines, writing nothing, on: an SSE exception the MXCSR leaves
unmasked (the guest's `#XM`); a guest read fault; no frames or a
frame `cvttss2si` cannot take; direct-test entries that name a node the
skeleton's links cannot reach (a loop, a negative index); a shape without a layout (negative sizes,
over 16 MiB); records misaligned or overlapping the inputs (the remap's
fields and the entries read included), stack or scratch; an element node count above the view's; anything the kernel
declines (`sim_anim::Refusal`: an unknown codec function, a key or value
past the blob, a misaligned `movaps` key, the broken variants, each with
its stream, channel, node and track). `stream` returns the `Decline` and
the hook panics with `anim stream: <reason>`, the kernel's refusal
spelled out; no guest runs the
call. `engine::sim_anim::stats()` counts native and inactive calls.

Steps 1 to 4 are `engine::sim_anim::evaluate`, which takes the call as a
`StreamCall` (frame, weight, arguments and view) and the records from
its caller, and writes nothing. `stream` reads the `StreamCall` from the
guest's registers and stack and checks the records' aliasing; the render
setup's speaking-unit overlay builds one in Rust and samples into its
own copy of the records ([native-objects.md](../native-render/objects/native-objects.md),
"Speaking units").

## Deviations

- The boundary is `0x2798a0`, not the wrappers (see "Boundary").
- The family's globals and dead stack slots are not written ("Writes").
- After an MMX codec, x87 TOP and tags match (`emms`), but the contents
  of the (empty) x87 registers are not reproduced.
- The fast-path check covers live lanes. The guest's packed operations
  also compute dead lanes (garbage from `movhlps` shuffles), which could
  set MXCSR status flags the native body does not. MXCSR status is only
  saved and restored around rounding changes elsewhere (46 `stmxcsr`
  sites), never tested.

## Evidence

- `cargo test -p sim-core -p sim-anim`: codecs on synthetic streams
  (int16, float, keyed u8/u16 at, between and past keys), `movaps`
  alignment, every mode, second frames, masks across byte and word
  boundaries, the count limit, broken-variant declines, off-path
  operands, store epoch and rebuild, cold equals warm on both lane paths,
  and remapped skeletons (kind 1 per mode, shared targets, dropped
  sources keeping their tracks, the target's mask bit, the root height
  scale before and after a second frame, kind 2's root-only translation
  and scale, the broken pair).
- `cargo test -p engine --features differential --test
  sim_anim_differential` (`H2_XBE`): 600 random synthetic calls over every
  codec the table holds, one in six through a random remap of either
  kind; the lifted `0x2798a0` subtree runs on the IR
  interpreter with nothing stubbed. Final memory outside the uncompared
  ranges, callee-saved registers, `esp`, return target, MXCSR and x87
  control/status/tag must match, cold on host lanes and warm on the
  scalar loop. Declined calls must write nothing.
- The same file's ignored `every_disc_animation_matches_the_guest`
  (`H2_XBE`, `H2_DISC`): every resource animation on the disc at frame 0,
  middle, last and an interpolated fraction. Aggregate counts only.
- The retired per-function ports (the five rotation codecs, the stream
  call and the additive evaluator `0x280ac0`) remain as oracles in
  `sim_native_differential` and `sim_physics_differential`
  (`sim_physics::ORACLES`). Their switches are deleted; the codecs and the
  stream are not in `sim_native::ENTRIES`.
