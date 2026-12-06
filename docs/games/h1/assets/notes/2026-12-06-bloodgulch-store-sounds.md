# Blood Gulch from the store: which sounds reach the map

Census for [sounds](../sounds.md) and [asset-store.md](../../asset-store.md),
2026-12-06. Store imported at master `3fdbecc45f` (`h2 import halo1`, store
revision `18f524ac…`); fixes at `39fa09601d` and the commit after.

## Method

1. The owner's built image for (`bloodgulch`, `halo1`) is the one whose
   `.entry` names the store's revision (`<data>/store/images/1e57ff28….entry`);
   its skeleton and extent table give the map file back
   (`tags::repo::skeleton`).
2. Every `snd!` of the image is followed as the engine does: header
   `+6` playback, `+8`/`+0xa` pitch ranges into the image's `ugh!`, then
   permutations (`+0xc`/`+0xe`) and chunks (pointer selector, offset, size).
3. Every reference in Halo 1's `bloodgulch.map` (decompressed from the disc)
   to a `snd!`, `lsnd` or `effe` is found by its 16-byte form inside each
   tag's data, and each target missing from the image is put with the tag
   that names it and the offset.

## The image

| | Count |
|---|---|
| tags | 5,938 |
| `snd!`: Halo 1 / Halo 2 (from `shared`) | 149 / 1,264 |
| gestalt pitch ranges: `shared`'s, then Halo 1's | 1,351 + 156 |
| sounds whose ranges, permutations or chunks fall outside the gestalt or file | 0 |
| Halo 1 sounds with a permutation of non-zero local Xbox ADPCM chunks | 149 of 149 (143 mono, 6 stereo) |

Every Halo 1 sound the image holds plays; the silent ones are sounds the
image does not hold.

## Halo 1 sounds the image lacks, by cause

`bloodgulch.map` holds 315 `snd!`, 14 `lsnd` and 318 `effe`, every one
named by some tag. 142 `snd!`, 7 `lsnd` and 273 `effe` reach the image.

| Class | Missing references | Cause | State |
|---|---|---|---|
| first-person reload, ready, melee, posing, fire (assault rifle, pistol, needler, plasma pistol and rifle, rocket launcher, shotgun, sniper rifle) | 40 | `graph_to_store` dropped the graph's sound references (`antr +0x54`) and events | fixed: `models::store::add_graph_sounds` |
| cyborg body falls and other cyborg graph sounds | 23 | same | fixed |
| weapon dropped on a surface (`material_effects\weapon`, impacts by material) | 12 | `foot` kind 8 not written (only kinds 0 to 5 were) | fixed: kind 8 at Halo 2's 10 |
| vehicle tire skid, water driving, chassis impact (`vehicles\vehicle`) | 46 | `foot` kinds 9, 10 not written | fixed: at Halo 2's 11, 12 |
| shell casings landing (`ar_casings`, `shotgun_casings` and the shell sounds they chain to) | 26 | casing `foot` kind 8 not written; the casings' particles do not reach the image | kind fixed; casings open |
| multiplayer announcer (`sound\dialog\multiplayer1\*`), water entry, falling, Halo 1 globals' effects | 57 + 22 | named by Halo 1's `globals`; the build's globals are Halo 2's | Halo 2's announcer and globals sounds play instead |
| shield charge, low, depleted, hit, low health heartbeat | 4 `lsnd`, 5 `snd!` | named by Halo 1's unit HUD (`unhi`), which no stored tag reaches | Halo 2's globals' shield sounds play instead |
| thrown frag and plasma grenade bounces, armed hiss, throw | 2 `proj` (97 responses), 1 `lsnd`, 3 `effe` | the globals' grenade rows name Halo 2's projectiles; Halo 1's `proj` is not in the build | Halo 2's grenades sound |
| a bullet's `impact metal thin reflect` | 6 `effe` | Halo 1's "metal (hollow)" and "metal (thin)" both map to `hard_metal_thin`; the first wins (`arsenal::responses_from`) | hollow's reflect plays |
| flamethrower, ball, flag, double speed, glass, sniper night vision | the rest | not placed on the level | none |
