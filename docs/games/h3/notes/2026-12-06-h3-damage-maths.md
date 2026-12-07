# Halo 3 damage maths, from the XEX

Supports [h3-bipeds.md](../bipeds.md), "Shields and damage". Read from the
retail Halo 3 executable in Ghidra (`h3` project, read-only), 2026-12-06,
branch `worktree-agent-ad6c7be4b0f2eb47b`: decompile and disassemble
`0x820f43c8`, `0x8233a1f0`, `0x823396b8`, `0x82339060`, `0x823394d0`,
`0x820f5778`, `0x820f58b0`, `0x820dd9f0` and their callees with the probe
and runner in `$RUSH_KEEP/ghidra` (the research note's "Reproduce" paragraph
gives the healing steps; a routine split by a register-save stub has its
body just past the stub, `0x82339060` for `0x82339050`). Each routine's
runtime offsets are Halo 3's; the port reads the same fields from the
converted tags by name (`h3_sim::damage::numbers`, since removed: Halo 2's
own damage runs on the converted numbers, [bipeds.md](../bipeds.md#shields-and-damage)).

```text
amount(dd, jpt):                                         0x8233a1f0, 2 fused
  u = jpt.upper_bound[0]; when [0] != [1] (NaN counts): x = x * 0x19660d + 0x3c6ef35f
      u = fma(f32(x >> 16) * 0x37800080, [1] - [0], [0])     fused 0x8233a278
  a = fma(1 - dd.+54, jpt.lower_bound, dd.+54 * u)          fused 0x8233a2a0
  if dd.+68: a = jpt.+74 + a;  a = dd.+5c * a
  then the owner's modifier 0x820f4f78 (unless dd flag 0x100), the relation
  scale 0x8220a038 (clears dd.+69 when 0) or the difficulty 0x8221a048,
  and 0 when 0x820a15c0

apply(obj, dd):                                          0x820f43c8, up the parent chain
  impulse; kill when the conditions call for it
  if !(dd flags 0x20) and !(jpt skips_shields) and max_shield > 0: shield   0x823396b8
  if !(jpt only_hurts_shields): body                       0x82339060
  aftermath

shield:                                                  0x823396b8, 2 fused
  s = max(0, obj.shield), stored; spill = 0 when s = 0, else max(0, amount)
  obj flag 5: remainder 0, done; obj flag 8: remainder = amount, done
  M0 = max_shield x difficulty(2) (not for falling; 0x820f56d8)
  M = max(M0, s); inv = 1/M when M > 0
  k = 1/trait when 0.0001 < trait < 1000, 0 at or above 1000, else 1;
      1 when jpt ignores_damage_resistance (jpt flags 0x100000)
  if spill > 0 and the shield material exists: k = table(general, specific,
      material general_armor, specific_armor) * k
  left = amount - spill, unless dd.+69 (then left = amount)
  pts = k * spill; removed = inv * pts (frame +20); obj.shield = s - removed
  if obj.shield <= 0:
    if < 0: o = -obj.shield * M0
            if o > 0 and k > 0.0001: left = fma(1 / k, o, left)    fused 0x82339ab8
            obj.shield = 0
    depletion 0x823367c0 unless obj flag 3 (sets flag 3; flag 4 when
    h3 flag 0)
  stun when shield_minimum_stun_damage (+84) < pts, or (obj.shield = 0 and
    left > 0.0001), or (side_effect EMP and dd.+69), and obj.+110 != 0x7fff:
    t = block.+48 or shield_stun_time (+88), / recharge trait when > 0
    obj.+110 = int(fma(ticks, t, 0.5))                           fused 0x82339c4c (double)
  remainder = left

body:                                                    0x82339060, 1 fused
  pts = 0x823394d0: amount, 0 for a match rule (vehicles, mode 2), flag 8,
        or an only_damaged_by_explosives (info 0x20) body hit by a jpt
        without flag 5; material = dd.+80, else info.+de; when the dd flag
        0x100 is clear and the material exists:
        pts = trait factor * (table(...) * amount), else trait factor * amount
  if pts > 0:
    M0 = max_body x difficulty(1) (not for falling; 0x820f5a58); inv = 1/M0
    hit = inv * pts (frame +24)
    a section with flag 1 (absorbs_body_damage): pts = 0
    removed = pts * inv (frame +28); obj.body -= removed;
    floor 0.0001 when cannot_die_from_damage (info 0x80) or obj flag 16
  if min_stun (+2c) < pts: obj.+112 = int(fma(ticks, block.+40 or stun_time (+30), 0.5))   fused 0x823393ec (double)
  kill when !(dd flag 0x8000) and max_body x difficulty(1) x obj.body <= 0
  remainder = amount - pts

update:                                                  0x820dd9f0, 1 fused at 0x820de594
  cap = 1 (player shield vitality trait in mode 2), over = 2 cap
  shield (not dead, not flag 4, max_shield > 0):
    flag 5 (overshield charging): s += over / (ticks * 2); at over + 1: s = over + 1, flag 5 off
    s <= cap or not mode 2, and (flag 10 or s < cap or negative recharge trait):
      stun > 0: count down unless held (and 0x7fff stays); flag 10 off
      else s += difficulty(3) * ((rate * recharge trait) * dt)   rate: block.+6c or +e0
           effect when gain > 0, not flag 10, (s = 0 or not h3 flag 4)
           s >= cap: s = cap; flag 10 stays only when held with flag 11
    s > cap (mode 2): s -= over / (ticks * 90), to cap
  body (max_body > 0; dead only with h3 flag 3):
    ceil = block.+14 or recharge_fraction (+38); rate = block.+68 or +e4;
    skipped when ceil <= body or rate <= 0
    stun > 0: count down unless held; else
    body += difficulty(3) * (dt * rate), to ceil; flag 9 while gaining
  section levels: n = int(fma(dt * rate(+38), 255, 0.5)); level -= n, to 0   fused 0x820de594
```

`table` is `matg damage_table` element 0, or element 1 when the game
variant's `+0x154` bit 7 is set in game mode 1 (**E**, `0x820f5778`):
for each of the jpt's `general_damage` and `specific_damage` it searches the
element's groups by halving (the `i32` difference of the ids, `0x82337698`,
`0x820f58b0`), and for each found group does the same over its armour modifiers with the
material's two armour names, multiplying the found multipliers from one in
`f32`. The element is `0xc` bytes (a block), a group `0x10` (name, block),
a modifier `0x8` (name, multiplier).


## What the port reads from Halo 2's record and body

The hit goes through `sim_objects::damage::instance` on Halo 2's record and
body, so each Halo 3 input is the nearest Halo 2 field (2026-12-07).

| Halo 3 input | Read from | Note |
|---|---|---|
| hit material (`dd.+80`) | the record's word `+7c`, set by the chain loop from the section's (`info +ce`) or the marker's (`+10`) material word; `0xffff` is none, and the information's indirect material is used | the same index space only when the converter writes the matg material index there |
| object flag bit 3 (depletion handled) | the body's shield-effect flag (`+10a` bit 3), which `d6a70` sets and the recharge clears | |
| the shield lock a permanent depletion asks for (flag 4, `0x823367c0`) | written to the shield stun timer `+104` as `0x7fff` (`SHIELD_LOCK`) | the step's stun countdown and a new stun both leave `0x7fff` alone, so the recharge never resumes; Halo 2's own stun cap is the same word |
| record flags `0x100`, `0x8000`; byte `+0x69` | not read | Halo 2's record bit 8 is the section apply and `+0x68` the spike; they stay clear |
