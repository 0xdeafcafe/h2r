# `jmad` PC form checked on file

Supports [animation.md](../animation.md), "Vista/MCC form".

## 2026-12-14

Commit: the branch's base, `6b215e7d6b`. Method: `xxd` and `awk` over
`disc/h2pc/mainmenu.map` (Vista) and `disc/h2x/derelict.map` (Xbox),
read-only. Offsets came from the public MCC definitions laid out at cache
widths (`halo2_mcc/model_animation_graph.json` at `0b21715e`: the
current animation struct for the PC form, its version 4 for the Xbox form);
nothing of them is in the repository.

Locating a tag's root:

```sh
# Vista: index header at +0x10, the mask at +0x20 (0 here); entries of 16 bytes
idx=$(od -An -t u4 -j 16 -N 4 mainmenu.map); file_offset = idx + address - mask
# Xbox: map-format.md, "Index, root tags and address translation"
xxd -p -c 96  -s <animation block> -l <count * 0x60> mainmenu.map   # PC elements
xxd -p -c 108 -s <animation block> -l <count * 0x6c> derelict.map   # Xbox elements
```

| Check | Result |
|---|---|
| Vista root ends at `+0xac` | one graph: the bytes after it belong to another array |
| Root `+0x00..+0xac`, one graph pair, words other than addresses | equal but for `+0x9` bit `0x10` |
| `+0x9` bit `0x10` | set on 63 of 63 Xbox graphs, clear on 11 of 11 Vista graphs |
| Xbox root `+0x9c..+0xac` | zero on 63 of 63 |
| Elements of 4 graph pairs mapped by the move table and compared field by field (name and addresses aside) | 108 of 109 equal; the other differs only in its weight value |
| PC data length equal to the sum of the seven data sizes | 493 of 493 Vista animations |
| PC data address 16-byte aligned | 493 of 493 |
| PC element `+0x16` | bit `0x10` clear on 493 of 493 |
| PC `+0x26` padding | zero on 493 of 493 |
| Xbox element `+0x16` bit `0x10` set, inline data at `+0x34` zero | 2,447 of 2,447 |
| Xbox group offset plus summed sizes within the group | 2,447 of 2,447 |
| Xbox group offsets 16-byte aligned | 2,447 of 2,447 |
| Xbox element `+0x20` | -1 on 60 graphs, 0 on 3 |
| Xbox group element `+0xc`, `+0x10` | -1 and 1 on 333 of 333 groups |
| Largest Xbox group; largest Vista animation | both about 40 KB |
| Weapon type precache lists | empty on 11 of 11 Vista graphs; group indices on Xbox |

Not checked: the codec bytes themselves. The Xbox groups of these graphs
point into the shared `mainmenu.map` of the Xbox disc, which is not in
`disc/h2x`.
