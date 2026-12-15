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
| B2 | the other 126 readers of `[0x51e9b8]` | one count, `0x1c3930` | read in the lifted C (stamp 12-14), which hides `0x1c3930`'s `cmp dword ptr [eax], 0x200` (`0x1c3964`) in a flag helper; see "Physics limit sites". Otherwise none has `0x200`, `0x1ff`, `0x1fe`, `0x201`, `0x27f`, `0x280` or a size from 512 as an instruction operand, except `lea eax, [ecx+0x280]` in `0x182b90` (`0x182ce2`), a field offset. The list: [havok-runtime.md](../../sim-havok/havok-runtime.md), "Readers of the array" |
| B3 | `0x146b30` | confirmed | `push 0x106470` (`0x146b38`) with `0x101000` and `4` to `0x3312cc`, result at `[0x479888]` (`0x146b4e`) |
| E | Havok broadphase | 16-bit node and endpoint indices, arrays grow | a three-axis sweep: node index and endpoint slot are `u16` (`sim-havok/src/broadphase.rs`, `Endpoint`, `Node`). The constructor `0x2e1d10` reserves `0x100` nodes and `0x202` endpoints per axis; the world builder grows them to `0x400` and `0x800` ([world-teardown.md](../../engine/world-teardown.md), "The world builder", row 4); an insert grows by doubling (`0x2e0f80`: needed `count + 2`, `cap * 2`, `0x2d9160`). Ceiling: 65,535 endpoints per axis, about 32,766 boxes. Not a limit at 2,048 components |

### Still open

| Row | What the run must show |
|---|---|
| A13, A4, A5, **run** | `cargo xtask census-slots --limit-sites` exits 0: every row the census finds is one read in "Limit sites" below |
| B4, B5, **run** | the "Physics limit sites" rows below, and no other, among `--limit-sites`' heap and component rows |
| A11 | whether anything indexes the `0x800`-byte block by cluster index (the 512-cluster reading) |

## 2026-12-15: limit sites for a pool of 4,096

Commit: base `742c5a09dd`, the gather port `e5b88903bb`; statuses as of `e62bece0a7` with `304cd566c0` (`1a54a0`) and `15cd948588` (the native walk `bf380`). Image: the retail
`disc/default.xbe`.

Method. The 1,411 lifted functions that name an object global (`0x4e0300`,
`0x4de2ec`, `0x4de2d0`, the reference lists `0x4de2d4..0x4de2e8`) or the
marks (`0x4de2f8..0x4e0300`) were disassembled whole, as above, and every
`0x800`, `0x7ff`, `0x802`, `0x2000` and `0x100000` in them read. The lifted
C alone misses compares: the lifter folds a `cmp` or `test` immediate into
its lazy-flag helpers. `or` sites are flags set, not counts, and the census
does not count them (`d74e0`, `dbfb0`, `18a7b0`, `1d5940`, `1e4290`,
`bc100`, `11a770`).

`cargo xtask census-slots --limit-sites` prints the same rows with the
status kept in `LIMIT_SITES` (`crates/tools/xtask/src/census_slots.rs`),
and exits 1 on a row nobody read. It has not been run here (no cargo in
this lane); its snapshot is `crates/tools/xtask/testdata/census-limit-sites.tsv`
once `H2_UPDATE_SNAPSHOTS=1` writes it.

| Site | Instruction | At 4,096 | Status |
|---|---|---|---|
| `0x9d4f7`, `0x9d5dc` (`9d450`) | `test edi, 0x800`, `test edi, 0x2000` | update flag bits of the argument | harmless |
| `0xa1fa0` (`a1f70`) | `and eax, 0x7ff` | flags argument mask | harmless |
| `0xa2163`, `0xa21a6` (`a2140`) | `and ebx, 0x7ff`, `and eax, 0x800` | flags | harmless |
| `0xa3e59` (`a3df0`) | `test edi, 0x800` | a flag | harmless |
| `0xb67e1`, `0xb67f5`, `0xb684f`, marks `0xb6854` (`b67c0`) | `mov eax, 0x800`, `mov eax, 0x100000`, `mov ecx, 0x802` | the pool, the heap, the marks clear | ported (`object_storage::initialize` at `ObjectLimits`, larger marks installed) |
| `0xbdf4b` (`bdef0`) | `test edi, 0x800` | `1 << 11`, object type 11 | harmless |
| `0xbf272` (`bf240`) | `cmp edi, 0x800; jae` | the collector's root gather stops at 2,048: roots past them are never collected | ported (`collect_gather`, `e5b88903bb`) |
| `0xbf3ee` (`bf380`) | `mov edx, 0x800` | free-slot test | ported (`collect`, `ObjectLimits`) |
| `0xcea5c` (`cea00`), `0xfff22` (`ffc60`) | `push 0x2000` | network update flag to `b58c0` | harmless |
| `0xea41e` (`ea1f0`), `0xea9f2` (`ea8e0`), `0x107323` (`1071e0`) | `push 0x800` | network update flag to `b58c0`, ORed into the entity's flags | harmless |
| `0x191cb2` (`19188c`) | `add eax, 0x800` | `0x800 + object index` is a HUD prompt key; retail's key ranges (`0x10+`, `0x800+`, `0x1000+`, `0x8000+`, `0x10000+`) overlap already, and a clash only skips a prompt's fade and sound restart (`24ca1d`, `+0x448`) | harmless |
| `0x1a5595` and marks (`1a54a0`) | `push 0x800` | `bb430`'s capacity into a stack array at `esp+0x420`: past 2,048 listed objects the players' roots overflowed it | ported (`mark_walks::aim_candidates`, a list of `aim_object_capacity(marks)`, `304cd566c0`) |
| marks (`14b6a0`) | | a marks reader, no count of its own | ported (`mark_walks::players_bsp_switch`) |
| `0x1cabdb` (`1cabc0`) | `mov ebx, 0x800` | the cluster reference lists | harmless: the objects' two tables are made in Rust by `object_storage` at `slots`; the lifted body serves the lights' table alone (`sim_pool_setup`), which is the lights' limit, not the pool's |
| `0x1d7137` (`1d70d0`) | `mov esi, 0x802` | collision flags for `1d8d60` | harmless |
| marks (`bb050`, `bb430`, `bec70`, `13c5a0`) | | marks readers | ported (typed entries over `sim_objects::marks`) |
| marks (`263210`, `269250`, `269580`, `269870`, `269e60`, `26a740`) | | marks readers | ported (sim-ai over `sim_objects::marks`) |

Ruled out besides:

- `18e340` resizes a heap block from the heap's header (`+0x28`, `+0x2c`):
  it scales with the heap.
- The `0x100000` outside `b67c0` are `or` flags (`bc100`, `11a770`).
- The only static array indexed by an object index is the marks. `23de50`
  indexes `0x4e61cc`, `0x4e61dc` by player. The `& 0xffff`-indexed arrays
  `0x4c8798` (`43820`, `17cfa0`), `0x4e9b38` (`162fd0`, below 16),
  `0x4b62b0` and `0x51f0f0` (`1c7f0`) take indices from other data.
- The stack bitsets of `e1b60`, `113980`, `1d3920`, `1d5940` and `275380`
  index model or cluster data. The lifted callers of `bb050` (`109580`,
  `11c5f0`, `1508e0`, `151110`, `1ac610`, `2c0d60`) pass small query
  capacities into small frames. The decal passes `1c8700` and `1c88c0` cap
  at `0x100` decals.
- `bf2c0`, the root pass's `main`, takes one handle a call from the end of
  the gathered list and needs no count; no pass reads the scratch size.

No reviewed site is open. The register-level `bf380` of the native walk
table (`engine::sim_objects::callouts`) takes its frame, scratch size and
thresholds from `ObjectLimits` too (`15cd948588`), so no Rust body keeps
retail's `0x2a04`.

## 2026-12-15: physics limit sites

Commit: base `3abfa7b989` (the heap lane merged). Image: the retail
`disc/default.xbe`.

Method. The `.text` section was wrapped in a hand-built ELF object and
listed whole with `objdump -d --x86-asm-syntax=intel` (a linear sweep).
Every instruction holding one of the Havok heap's values was taken from
it: `0x76`, `0x75`, `0xf0340`, `0xf03d0`, `0x105470` or `0x106470` as an
immediate, as a `lea` displacement, or (`0xf0340`, `0xf03d0`) as a memory
displacement, over the whole image. `0x200` and `0x1ff` (also `shl 9`,
`add -0x200`, a `lea` displacement) were taken in the functions that name
`[0x51e9b8]` or `[0x51e9a0]`, with function extents from the lifted C, and
within `0x600` bytes of any `[0x51e9b8]` access. Each hit was read in
context. `cargo xtask census-slots --limit-sites` lists the same rows
(`HEAP_IMMEDIATES` anywhere, `COMPONENT_IMMEDIATES` beside the components,
use `disp` for the offsets) with the verdicts in `LIMIT_SITES`. It has not
been run here (no cargo in this lane).

| Site | Instruction | Under a raised limit | Status |
|---|---|---|---|
| `0x146b38`, `0x146b66` (`146b30`) | `push 0x106470`, `mov [ecx-8], 0x105470` | the reservation and usable size | ported (`heap_entry`) |
| `0x147009` (`146fd0`) | `cvtsi2ss xmm0, [eax+0xf0340]` | pressure at 0.8 of retail's pages | ported (`pressure_level_entry`) |
| `0x147179`, `0x147259`, `0x147339` (`147160`, `147240`, `147320`) | `lea eax, [ecx+0xf0340]` | a block past the counters goes to the overflow pool | ported (the dispatcher frees) |
| `0x22c472` (`22c3e0`) | `mov [esi+0xf0340], ebp` | the page count's place, which stays | harmless |
| `0x22c8b2`..`0x22c98a` (`22c830`) | page count reads, writes, `cmp 0x76` | no page past `0x75` | ported (`class_allocate_entry`) |
| `0x22cb00`, `0x22cb06`, `0x22cb0d` (`22cb00`) | `mov [edx], 0xf03d0`, `mov [edx+4], 0x76`, the page count | the report names retail's sizes | ported (`class_report_entry`) |
| `0x1c3964` (`1c3930`) | `cmp dword ptr [eax], 0x200` | marked objects stop at 512 | ported (`tag_ready_entry`) |
| `0x1cec5b` (`1cec30`) | `mov ebx, 0x200` | the array's count | ported (`components_entry`) |
| `0x124a1d`, `0x215f8e`, `0x216c81`, `0x216cf7`, `0x23697c`, `0x236995`, `0x2369a6`, `0x2394e0` | `0x75` written, masked in or pushed | a value, an argument | harmless |
| `0x14855c`, `0x148563` | `mov [ebp-0xc], 0x75`, `mov [ebp-8], 0x76` | entries of a table of values | harmless |
| `0x1340f4`, `0x2b561d`, `0x2b625a` | `lea` with `+0x75`, `+0x76` | a field offset, a local's address | harmless |
| `0x2d11c5`, `0x32332e`, `0x323c19` | `cmp` with `0x75` | the character `u` | harmless |

No reviewed physics site is open. What the run must show:
`--limit-sites` exits 0 with these rows among its own, and
`H2_UPDATE_SNAPSHOTS=1` writes `testdata/census-limit-sites.tsv` from it.
A row it finds that this table lacks is a site the linear sweep missed;
it prints as `open`, unreviewed.
