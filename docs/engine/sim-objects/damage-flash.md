# The damage flash: what a hit paints over the screen

Status: Built. Not seen in a game run (see "Not verified").
Code: `crates/engine/engine/src/sim_objects/damage_flash.rs` (pick, apply, read), `crates/engine/sim-bridge/src/sim_damage_flash.rs` (the hooks), `crates/hooking/guest-layout/src/points.rs` (`DAMAGE_FLASH`). `crates/engine/render-bridge/src/native_hud/fade.rs` (the draw). Tests: `damage_flash`'s, `sim_objects`' `a_converted_effects_flash_wraps_the_damage_feedback`, `h3_convert`'s `a_damage_responses_classes_come_before_the_effects_own_flashless_responses`.
Switch: none.

A hit to a local player's unit gives that user a full-screen flash from
the damage effect's (`jpt!`) `player_responses`. Halo 2's reader takes
almost nothing from the tag: it paints its own teal or red. A damage
effect in another game's format shows its response as its tag wrote it.
The rule that must hold: the engine tells the two apart by the tag's
extension word, never by asking which game.

```mermaid
flowchart LR
  C[unit contact 0xca0b0] -->|0xca2e0| F[feedback 0x153d10]
  F --> P[pick: first response not the other class]
  P --> G{duration and intensity above 0.05}
  G -->|no| R[rumble, camera, shake only]
  G -->|yes| K[Halo 2's constants]
  K --> W[0x154d70: write the tint]
  W --> S[screen record +0x18..+0x38, +0x7e]
  S --> D[0x154430: the frame's tint, then the fade 0x40890]
  B[before: keep the tint, if the jpt! carries an extension] -.-> F
  F -.-> A[after: put it back, write the response as the tag says]
  A --> S
```

## What Halo 2's reader takes from the tag

`0x00153d10` (stdcall, `ret 1Ch`: user, `jpt!`, two pointers, scale, a word,
a flag byte). E, read with `h2 disasm`:

| Step | Reads | Writes |
|---|---|---|
| Shield test `0x153dac` | the user's unit `+0xf0` above 0 | |
| Pick `0x153dc3` | `player_responses` (`jpt! +0x6c`, `0x4c` each): the first whose `response_type` is not the other class's (`all` serves both) | none picked: no flash, no rumble |
| Gate `0x153df0` | the picked response's `duration` (`+0x8`) and `maximum_intensity` (`+0x10`), each above 0.05 | failed: no flash, rumble and camera still run |
| Copy `0x153e2e` | `+0x4..+0x24` (type, priority, duration, fade, intensity, colour) to a local | |
| Overwrite `0x153e3c..0x153ed3` | the response's duration above 0.5 and the unit's seat `+0x1fc` none (on foot) | everything copied but nothing kept, below |
| Shape `0x153eeb` | the scale argument (report `+0x34`: the damage packet's `+0x5c` times `+0x54`, both 1.0 from `0x000d6660`; the projectile's strength lands in `+0x54`) through transition 2, `x^0.25` | the intensity is times it: 1 for a bullet's hit |
| Write `0x154d70` | the current flash's priority and ticks left | the tint, unless a higher priority flash has longer left than the new one lasts; a type whose mode (`0x468cec`) is 0 writes nothing |

The overwrite, from the image's data:

| | Long (duration above 0.5, on foot) | Short |
|---|---|---|
| Duration | 0.8 s | 0.2 s shielded, 0.3 s unshielded |
| Intensity | 0.6 | 0.3 |
| Fade | 1: `x^0.5` of the ticks left over the duration | linear |
| Type, priority | lighten, medium | lighten, medium |
| Colour (alpha first) | (1, 0, 0.6, 0.8) shielded, (1, 1, 0, 0) unshielded | the same |

So the tag's type, priority, fade, intensity and colour, and its alpha,
never reach the screen. Its duration only picks long or short.

## How the frame draws it

`0x00154430` turns the record into the frame's tint: the mode of the type
(`0x468cec`), the intensity `peak * fade(ticks left / duration ticks)`
clamped to 0..1, and the colour. The fade `0x00040890` draws it over the
view: lighten is source one, destination one less source alpha, so the
colour is ARGB times the intensity, added over the scene darkened by
`alpha * intensity`. Halo 2's alpha 1 makes a 0.6 red a 60% red wash; an
alpha of 0 adds the colour without darkening.

The tables `0x0017ca10` reads (`0x0046bd48`, in the image) are `x^0.5`,
`x^0.25`, `x^2`, `x^4` and a cosine for functions 1 to 5. The native fade
(`render_bridge::native_hud::fade`) draws the same words with the same
blend and combiner constant; the view's fade words (`0x00485870`) are the
ones `0x00154310` leaves at the context's `+0x270`.

## Retail is this strong

A Halo 2 battle rifle bullet on an unshielded Spartan on foot: the
unshielded response lasts 0.75 s, so the long flash; scale 1. It covers
60% of the scene in flat red at the hit and fades by `x^0.5` of the ticks
left over 24 ticks (pixel = `(0.6, 0, 0) * k + scene * (1 - 0.6 k)`, `k`
the fade):

| Ticks after the hit | 0 | 6 | 12 | 18 | 23 | 24 |
|---|---|---|---|---|---|---|
| Cover | 0.60 | 0.52 | 0.42 | 0.30 | 0.12 | 0 |

Shielded, the response lasts 0.5 s, not over 0.5: the short flash, teal
(0, 0.6, 0.8) at 0.3, linear over 6 ticks, covering 30% at the hit. Seated
in a vehicle, every hit takes the short flash. Test:
`a_battle_rifle_hit_without_shields_covers_60_percent_of_the_screen_in_red`.

## A converted effect's own flash

`sim_bridge::sim_damage_flash` puts a `before` and an `after` on
`DAMAGE_FLASH`. For a `jpt!` whose `extension_signature` or
`h1_extension_signature` is `h2ex`:

1. The `before` keeps the user's tint (`Tint::read`).
2. The feedback runs whole: its rumble, camera impulse and shake are the tag's.
3. The `after` puts the tint back (`Tint::write`, bit 0 of `+0x88` only) and
   picks the response as Halo 2 does (`damage_flash::pick`, the shield read
   as `0x153dac` reads it).
4. `damage_flash::apply` writes it by `0x154d70`'s rule with the tag's type,
   priority, duration (times the tick rate), fade, intensity (times the
   scale's very late transition) and colour. A response with no duration,
   intensity or type writes nothing.

A retail `jpt!` keeps Halo 2's flash.

Halo 1 draws its fade as Halo 2 does: Halo 1's `0x0006bf30` (mode
`[0x2fc8f8]`, fraction `[0x2fc8fc]`, colour ARGB `[0x2fc900]`) packs the
colour times the fraction and draws lighten source one, destination one
less source alpha, with the same combiner words (`0x11200000`,
`0x01200000`). So a Halo 1 colour's alpha covers in Halo 1 too, and its
flash shown here as written is the one Halo 1 draws.

| Source | What its converter writes | What shows |
|---|---|---|
| Halo 1 | Halo 1's flash words as they stand into all three responses (`h1_objects::arsenal::damage`, its screen flash paragraph in [rebuild-effects.md](../../games/h1/objects/rebuild-effects.md)) | Halo 1's flash. The pistol bullet: lighten, 0.4 s, fade 3 (`x^2` of the ticks left), 0.8, ARGB (1, 1, 1, 1): white covering 80% of the scene at the hit, 12 ticks |
| Halo 3 | the damage response's classes first, then the effect's own responses with no flash ([weapons.md](../../games/h3/weapons.md), "Damage responses") | the class's full-screen flash, intensity 0 on the disc's maps: none. The hit shows as the HUD's glow ([hud.md](../../games/h3/hud.md), "Damage glow") |
| Halo 2 | | Halo 2's own, the table above |

The read: `hud.damage`'s `flash` (`damage_flash::showing`, with the cover drawn), `feedback` (the last call: scale in, the path, the flash written; `damage_flash::last`, kept for every call by the hook) and `fade_drawn` (`damage_flash::fade_drawn`; [agent-api-host.md](../../extensions/agent/agent-api-host.md), "Damage feedback: `hud.damage`").

## Not verified

- Halo 1's damage feedback (what it takes from the `jpt!` and whether it
  scales the intensity by the hit) is not read; the flash is written with
  the tag's intensity times Halo 2's scale transition.
- The scale for an area hit (its falloff in the packet's `+0x54`) is not
  read in a run.
