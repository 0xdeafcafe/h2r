# Slot-count census: where retail hard-codes 2,048 objects and 512 components

Evidence for [sim-rewrite-objects.md](../sim-rewrite-objects.md): which
retail functions fix the object pool (2,048 slots) or the physics
components (512) in their code, and which only look like they do, before
either cap is raised.

## 2026-12-15: reading the retail code; the census command

Commit: base `1190438de0`. Image: the retail `disc/default.xbe`.

Method. Each row below was read from the retail instructions, not the
lifted C. The bytes at the address were assembled as `.byte` lines with
`clang -target i386-unknown-linux-gnu -c` and listed with
`objdump -d --x86-asm-syntax=intel --adjust-vma=<va>` (`h2 disasm <va> <n>`
gives the same where it is installed). Function extents came from the lifted
C (`/Volumes/Builds/h2recomp/image/src/shard_*.c`, stamp 12-14).

The command, `cargo xtask census-slots` (`crates/tools/xtask/src/census_slots.rs`),
has not been run yet: no cargo was allowed in this lane. Rows marked
**run** below still need its table.

```sh
cargo xtask census-slots --pruned /Volumes/Builds/h2recomp/image/src \
  --function 0x1cabc0 --md census.md > census.tsv
```

### Why the earlier candidates were wrong

The lifted C writes the guest flags with `0x800u` (OF, bit 11) and `0x200u`
(IF, bit 9) masks, and its lazy-flag helpers end in lines like
`t1 = t0 - 0x800u` or `t0 - 0x7ffu`. A `git grep` of the shards for those
numbers finds them in nearly every function with flag code. Most of the
candidates in the scout's A8, A13 and B2 rows came from that. The census
decodes the real instructions with iced-x86, so the flag masks never count.

### Rows settled by reading

| Row | Function | Finding | Evidence |
|---|---|---|---|
| A13 | `0xa23f0` | no count | `test esi, 0x800` (`0xa241e`) and `test esi, 0x2000` (`0xa2442`) test flag bits of the word at `[[esp+0xc]]`; each set bit clamps a value to `0xc`, `0x12`, `0x13` or `0x28`. Nothing names `0x4e0300` |
| A13 | `0xadab0` | no count | no instruction uses `0x800` or `0x7ff`; the only `0x200` is the struct offset in `mov [eax+0x200], dl` (`0xadce5`). The hits were flag code |
| A13 | `0x140440` | no count | no listed immediate (`cmp al, -0x80`, `cmp edi, 0x7f` only). The hits were flag code |
| A13 | `0x1c2a10` | no count | reads `[0x4e0300]` (`0x1c2a42`, `0x1c2ad4`) through the header; no listed immediate |
| A13 | `0x121b00` | no count | `mov esi, 0x800` (`0x121c3f`) is a file buffer's byte size for `0x121a40`: open `0x1a0a70`, read `0x1a0f10` into `edi`, NUL at `min(read, esi - 1)`. Nothing names `0x4e0300` |
| A13 | `0x9dfc0` | a network field, not the pool | `cmp edi, 0x800` (`0x9e37d`) bounds the word at `[ebx+2]`, then writes it in 11 bits (`push 0xb`, the bit writer `0x195720`). It is one field of the unit weapon-state encoder (strings `weapon-state-exists`, `%u exceeds max value of %u`); the word before it goes in 8 bits. Nothing names `0x4e0300` |
| A8 | `0xbf1c0` | no `0x800`; four fixed thresholds instead | the gate reads the pool's max from the header: `[[0x4e0300]+0x20] - [[0x4e0300]+0x38]` against `0xcc` and `0x33`, and the body pool's free bytes from `[0x4de2ec]` (`+0x2c`, `+0x28`, `+0x38`) against `0x19999` and `0x6666`. Those are 10% and 2.5% of the RETAIL caps (2,048 / 10, 2,048 / 40, 1 MiB / 10, 1 MiB / 40), so a raised cap leaves the gate firing at retail's absolute counts unless a port scales them |
| A7 | `0xbf380` | a real hard-coded count | retail's collector (Rust in `object_callouts.rs`, replaced) does `mov edx, 0x800` (`0xbf3ee`), subtracts `[[0x4e0300]+0x3c]` and compares with `0x66` (`0xbf3f5`); the free body bytes against `0xcccc` (`0xbf3de`). Both are 5% of the RETAIL caps. The census lists it as a `mov` beside `objects` |
| A11 | `0x1cabc0` | `0x800` sizes three things | `mov ebx, 0x800` (`0x1cabdb`). (1) `0x800` bytes from the game-state arena: cursor `add eax, ebx` (`0x1cabe3`), size CRC `0x163ba0`, pointer at `[out]`. (2, 3) `ebx` stays live (callee-saved) into `0x296270` twice, which makes a data array with `count = ebx` through `data_new` `0x16b570` from `[0x510c2c]`: `cluster <name>`, element `arg + 0xc` = `0x20` bytes (the caller's `0x14`), at `[out+4]`; `<name> cluster`, element `0xc` bytes, at `[out+8]`. `objects_initialize` calls it for `0x4de2e0` (`collideable object`) and `0x4de2d4` (`noncollideable object`). So each kind has 2,048 references in each direction: they run out before the pool does once objects span several clusters, and scale with the object cap. The `0x800`-byte block is 512 words; that it is one head per cluster (512 clusters) is likely, not traced |
| A12 | `[0x4de2d0]` | bound by scenario object names, not the pool | 640 words (`0xa00` bytes, `0xb6881`). Index: a placement's name index (word at `+2`), also kept in the object at `+0xac`. Value: the object's handle. `0xbb760` reads it (bounds `0..0x27f`); `0xbf050` sets it when `-1`; `0xbf090` clears an object's entry, walking `[[0x4e0350]+0x48]` names; `0xbf0f0` refuses to create a placement whose name is already mapped. Leave it at 640 |
| A3 | marks | layout confirmed | `0x4de2f8` is an in-use byte (`mov byte [0x4de2f8], 1` at `0xbb456`, `0` at `0xbb653`), `0x4de2fc` a generation (`inc` at `0xbb449`), `[0x4de300 + 4 * (handle & 0xffff)]` the mark, compared with and set to the generation (`0xbb4ef`, `0xbb4fd`). No bound check: the index is the handle's low 16 bits. `objects_initialize` clears all `0x802` words from `0x4de2f8` (`0xb684f`, `0xb6854`) |
| B1 | `0x1cec30` | confirmed | `mov ebx, 0x200` (`0x1cec5b`), `mov edx, 0xa0`, allocation `0x1409b` from `[0x468758]`, stored at `[0x51e9b8]` (`0x1cec6b`) |
| B2 | `0x1c38a0` | no count | no `0x200` compare. It reads `[0x51e9b8]` (`0x1c3909`) through the header (`+0x44`, element `0xa0`: `lea edx, [eax+4*eax]; shl edx, 5`) and tests bit 17 of the element's `+4`. The `- 0x200` was flag code |
| B2 | the other 126 readers of `[0x51e9b8]` | no count | read in the lifted C (stamp 12-14): none has `0x200`, `0x1ff`, `0x1fe`, `0x201`, `0x27f`, `0x280` or a size from 512 as an instruction operand, except `lea eax, [ecx+0x280]` in `0x182b90` (`0x182ce2`), a field offset. The list: [havok-runtime.md](../../sim-havok/havok-runtime.md), "Readers of the array" |
| B3 | `0x146b30` | confirmed | `push 0x106470` (`0x146b38`) with `0x101000` and `4` to `0x3312cc`, result at `[0x479888]` (`0x146b4e`) |
| E | Havok broadphase | 16-bit node and endpoint indices, arrays grow | a three-axis sweep: node index and endpoint slot are `u16` (`sim-havok/src/broadphase.rs`, `Endpoint`, `Node`). The constructor `0x2e1d10` reserves `0x100` nodes and `0x202` endpoints per axis; the world builder grows them to `0x400` and `0x800` ([world-teardown.md](../../engine/world-teardown.md), "The world builder", row 4); an insert grows by doubling (`0x2e0f80`: needed `count + 2`, `cap * 2`, `0x2d9160`). Ceiling: 65,535 endpoints per axis, about 32,766 boxes. Not a limit at 2,048 components |

### Still open

| Row | What the run must show |
|---|---|
| A13, **run** | every other listed immediate in the ~1,300 functions that name `0x4e0300`; only the six candidates above were read |
| A4, A5, **run** | the complete list of functions that name an address in `0x4de2f8..0x4e0300`, against the five unported and seven ported readers |
| B4, B5, **run** | `0x76` and `0x106470` outside `0x22c830` and `0x146b30` |
| A11 | whether anything indexes the `0x800`-byte block by cluster index (the 512-cluster reading) |
