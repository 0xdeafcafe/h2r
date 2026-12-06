# Midship: the floor and the VR own body went dark

Supports [gpu-lightmaps.md](../lighting/gpu-lightmaps.md), "Units". The
floor and the VR own body under the player on midship turned near-black
between build `f2f20ff` (bundle `255f3b46`) and master `937253fd13`,
while the first-person arms stayed bright grey.

## 2026-12-06

How: pixel means (12 x 12 boxes, sRGB 0 to 255) of the VR body session's
captures in `~/Library/Caches/h2recomp/frames/`, eye about (3.70, 8.55,
0.33), 80 degrees down; code read at `937253fd13`. No game was run.

| Spot | `solo-ob0.08-80` (`f2f20ff`, bundle `255f3b46`) | `solo-lm-retail-80` (master, Retail) | `solo-pick-80` (master, Rebaked `93d1e9cf`) |
|---|---|---|---|
| floor, shadow (0.10, 0.50) | 107 105 104 | 27 29 30 | 27 28 27 |
| floor, shadow (0.90, 0.60) | 113 110 112 | 19 17 19 | 21 22 22 |
| floor, lit pool (0.05, 0.35) | 104 103 101 | 91 70 48 | 90 70 47 |
| arm (0.30, 0.70) | 86 91 89 | (the arm is posed elsewhere) | 87 91 89 |

| Finding | Evidence |
|---|---|
| The old floor is one value everywhere: the page term clamped at 1, so the floor is the base map times 2 with no light pool or shadow | `255f3b46` names no `transfer`: baked before page units, its light in stored units (0 to 255) where the arm draws the page's 0 to 1 sample (`a0b2c25786`); the combiners clamp it. The same pre-units light reached the object sample, which `sample.rs` clamps to 1 (`clamp01`), so the own body was lit at full |
| Master's floor is the retail page: Retail and the refit bundle agree within a few levels, the lit pool and the shadow both present | the arm's changes since `f2f20ff` (`d152807321`'s offset select, `a0b2c25786`'s `xps_lm_encode`) sit under `xps_lm.k.w > 0.5`, which the Retail block leaves 0. The one object-lighting change, `7aaececa67`, counts a resident page's texel as a good sample (EDI 0), so an object whose samples all failed before takes the page's light instead of the default grey |
| Darker frames than `f2f20ff` predate both suspects: `solo-a1` (07:44, before `d152807321`) shows the same dark floor and lit pool | the frame's timestamp |
| The arms and the own body read one lighting record: both rows' lighting owner is the unit | `Kind::from_owner` (`hand_pose/placement.rs`), the own body's row owner (`own_body.rs`, `write_row`), the record pointer `+0x44` of the owner's cache record (`sections.rs`, `prepare_model`; `viewmodels.rs`, `private_owner`). The arms' level held across the 255-times change, so it is not set by the record's sample |

Open: what lights the arms. `render.object` on the unit (`first_person`
stage, `same_lighting`) gives both instances' lighting words; the arms'
first-person light passes (`native_lights/chosen/first_person.rs`) are the
other input.
