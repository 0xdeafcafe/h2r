# Halo 1 sources for rebuilt object tags

The converter starts from a Halo 2 tag definition and writes the Halo 1
object and its dependencies into it. A field with no source mapping keeps
the definition default; the role audit reports those. The disc tests are
ignored tests that read both discs ("Running the audit"); this page records
what they check, not a pass count or a play result.

```mermaid
flowchart LR
    H1[Halo 1 tag] --> C[h1-objects / h1-convert]
    D[Halo 2 definition] --> C
    C --> T[rebuilt H2 tag]
    T --> A[role_audit_disc]
    A -->|value still from base| F[fail unless classified]
```

## What each area takes from Halo 1

Items and weapons, the weapon HUD, projectiles and damage, object
functions and attachments, bipeds, vitality and shields, vehicles, and
lights, decals and particles each take their fields from the Halo 1 tag. The
per-area field list: [reference](notes/2026-12-05-role-audit-reference.md#what-each-area-takes-from-halo-1).

## Native engine fields

Some fields have no Halo 1 source and come from the Halo 2 engine's own
model:

- A vehicle's seat prompts, HUD, AI role, built-in gunner and entry speed are
  the matching Halo 2 vehicle's seats': `rebuild::SEAT_COUNTERPARTS` names the
  counterpart. Its drive is none: Halo 1's step moves it ([physics.md](../physics.md)).
- The banshee flies on H2's flier controller; a scripted flier keeps H1's
  speeds and turn limits.
- Every vehicle gets equal AI ram rank.
- Biped models other than the H1 player keep the native damage sections and
  overshield shaders.
- The paired HUD's H2 side, HUD and particle shader programs, the scope
  effect's vertex shader and the player emblem's program and atlas are native.

Gear format, impulse gains, seat-entry limits and the addresses behind each:
[reference](notes/2026-12-05-role-audit-reference.md#native-engine-fields).

## Models that used the marine head shader

A model with an H1 `soso` whose base, detail and reflection datums are null
gets its own H2 `shad`. On the campaign disc, 15 of the 21 model records
that referenced `objects\characters\marine\marine_female\shaders\head_female`
on 05a_deltaapproach meet this condition; 14 have all four bitmaps null and
the shield charger has a multipurpose bitmap.

The per-slot defaults, emission rules, the affected
`mode` tags, and the shield charger, small door and sentinel cases:
[reference](notes/2026-12-05-role-audit-reference.md#models-that-used-the-marine-head-shader).

### Conversion errors

- Model materials require a rebuilt shader.
- An unsupported source fails with its map, group and tag path; a missing datum names the referring object, material slot and datum.
- The object tree keeps its first material error so a caller that collects placement errors cannot install an incomplete map.
- The campaign lean ladder keeps model materials at every step.
- The audit accepts the native player emblem only in an appended slot; every original slot must name its converted H1 shader or a permutation-specific numeric shader in the same tree.

## Retail fallback inventory

The survey read the ten campaign and thirteen multiplayer maps on the Halo 1
disc and three Halo 2 maps: 35,510 rows, each a place where a word-matching
fallback would have picked a Halo 2 tag. Every row is built. Per-site counts
and handling: [reference](notes/2026-12-05-role-audit-reference.md#retail-fallback-inventory).

### Sky clouds, unit voices, sounds and fixtures
Sky clouds, unit voices, `udlg` slots, script sounds, the player emblem,
impulse promotion, fixture lighting and donor promotions:
[reference](notes/2026-12-05-role-audit-reference.md#sky-clouds-unit-voices-sounds-and-fixtures).

### Dependencies kept from Halo 2

- The base map supplies engine globals, global material indices, the sound gestalt and native scenario infrastructure; the conversion writes H1 entries into these containers.
- Material and HUD rendering need native shader programs, vertex shaders and default inputs, which H1 has no tags for.
- The HUD's optional H2 view and the multiplayer player emblem are explicit features.
- The generic AI behaviour parent and the Sentinel behaviour style supply H2 engine behaviour;
- H1 actor variants supply the character.
- H2 asset mode keeps its native units, weapons and vehicles, including donor-map assets.

`h1-map` and the `h1-assets` modules `bitmaps`, `models` and `sky` read source
data or write caller-supplied datums. `h1_assets::text` extends the
destination locale table to keep IDs engine tags already reference. The HUD
converter is `h1_objects::h1hud` (it builds the primary `nhdt` and binds the
drawing programs). `h1_campaign::scripts` emits relocation requests that
campaign resolves against the selected sandbox before installing the scenario.

### Rebuilt surface and particle draws

Textureless environment and glass, maximum-blend particles, premultiplied ice
and model bitmap permutations are rebuilt with their own layouts. The
rules, addresses and survey totals: [reference](notes/2026-12-05-role-audit-reference.md#rebuilt-surface-and-particle-draws).

### Retail gaps that stop conversion

No retail gap is open: the sky cloud and `udlg` rows
([above](#sky-clouds-unit-voices-sounds-and-fixtures)), the textureless and
glass draws, maximum-blend particles and source widgets are all built. The
survey reads input data and does not establish a pass.

## Running the audit

`role_audit_disc.rs` walks built records and their references. A value taken
from the base is recorded by field path and reported when still present in
the output; an unclassified entry fails the test. The campaign scan covers
all supported object roots and their rebuilt dependencies on
05a_deltaapproach, including objects reachable only by script.

```sh
H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso H1_MAPS=all \
  cargo xtask test --disc -p h1-objects -- role_audit_disc::
```

| Variable | Meaning |
| --- | --- |
| `H1_MAPS` | `multiplayer`, `campaign` (a10 to d40), `all`, or comma-separated map names; default `bloodgulch` |
| `ROLE_AUDIT_OUT` | optional Markdown output file |

The test is `role_audit_disc` in `crates/games/h1-objects/tests/it.rs`. The
shader regressions (combiner equations, named conversion errors, all 21
affected slots, the a10 charger's scrolls and power colours) are the
`weapon_counter` and ignored `model_shaders_disc` modules of the same `it`
binary plus the `h1-assets` and `h1-convert` library tests:
`cargo xtask test -p h1-assets -p h1-convert -p h1-objects`.

## What's left

| Item | State | Where |
| --- | --- | --- |
| Single test converting all 23 maps in both sandboxes | no named test exists; `role_audit_disc` with `H1_MAPS=all` is the nearest | `crates/games/h1-objects/tests/role_audit_disc.rs` |
| Drive fields `+0x258`, `+0x2e4` | keep definition defaults; no read found in the drive equations | [Native engine fields](#native-engine-fields) |
| Vehicle ram priority | every vehicle has equal rank | H2 `0x1ab48a` |
| Multi-endpoint varying-wave emission | conversion error, not rebuilt | [marine head shader](#models-that-used-the-marine-head-shader) |
