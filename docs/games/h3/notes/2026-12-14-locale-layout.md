# Halo 3 locale layout evidence

Evidence for [map-format.md](../map-format.md#locale) and [import.md](../import.md#strings). Nothing here states what the code does; the design pages do.

## 2026-12-14

Method: byte reads of `maps/salvation.map` on the owner's `halo3.iso` with `dd` and `xxd`, at commit `829c073ec5`. No tool of the repository ran. The hypothesis tested was the community description of Halo 3's language tables. Each number below is from the bytes.

### Reproduce

```sh
ISO=disc/halo3.iso; P=$((0x0FD90000))            # xiso::PARTITION_OFFSETS[2], MICROSOFT*XBOX*MEDIA there
# root dir sector 0x1b387f -> maps/ at sector 0x1b1020 -> salvation.map sector 0x10a738, 0x04f38000 bytes
D=$(mktemp -d); dd if=$ISO of=$D/salvation.map bs=2048 skip=$((P/2048+0x10a738)) count=$((0x04f38000/2048))
xxd -s 0x46c -l 0x30 $D/salvation.map           # masks, then sections (vaddr, size)
```

| Header word | Value | Meaning |
|---|---|---|
| `+0x46c` masks | `fbdb0000 000d1000 ffcc1000 00ce5000` | debug, resource, tag, locale |
| `+0x47c` sections | locale `0412d000`, size `00126000` | locale file start `0x0412d000 + 0x00ce5000 = 0x04e12000` |
| `+0x10`, `+0x2e8` | index `bef25b68`, meta base `bedd0000` | tag file start `0x04321000 + 0xffcc1000 = 0x03fe2000` |
| `+0x158` | `3fa7 4984e 04253000 04263000` | string ids: count, data size, index, data |

### The globals' tables

The tag index names `matg` as group 87. Tag 4 (`globals\globals`) is at `befafe10`. Its bytes from `+0x1bc` hold twelve records of `0x44` bytes. The thirteenth starts at `+0x4ec`, where a `rasg` tag reference begins.

```
+0x1bc  00000000 00000000 00000b24 0001351e 0412d000 04133000  741d9dc7... (20 bytes) ... (20 bytes) 00000000
```

| Language | Rows | Data | Index | Data address |
|---|---|---|---|---|
| 0 en | `0xb24` | `0x1351e` | `0412d000` | `04133000` |
| 1 ja | `0xb20` | `0x19e19` | `04147000` | `0414d000` |
| 2 de | `0xb21` | `0x184b8` | `04167000` | `0416d000` |
| 3 to 8 | `0xb21` or `0xb24` | | | |
| 9 zh-cn | 3 | `0x1e` | `04232000` | `04233000` |
| 10 pt | `0xb21` | `0x16075` | `04234000` | `0423a000` |
| 11 pl | 3 | `0x1e` | `04251000` | `04252000` |

The addresses are locale-section virtual addresses. English's index is at section offset 0 and ends at `0x5920` (`0xb24 x 8`). Its data starts at `0x6000`: `Mustard\0Sleepy\0...`, which matches rows 0 and 1 (`00000138 00000000`, `00000139 00000008`). Index and data are big-endian `u32` pairs. Language 1's text is Japanese, and language 2's is German (`...ckt halten, um Mongoose zu fahren.`). That is `h3_map::level_info::LANGUAGES` order.

### A prompt, end to end

| Step | Bytes |
|---|---|
| Text in the English data | locale `0x15819`: `486f6c6420 ee9185 20746f206472697665204d6f6e676f6f736500` "Hold U+E445 to drive Mongoose" (data offset `0xf819`) |
| Its index row | row 2290: `000007af 0000f819`; row 2292: `000007bd 0000f856` (flip) |
| The ids' names | `0x7af` -> `string_index` `0xf09` -> `mongoose_enter_driver`; `0x7bd` -> `mongoose_flip`; `0x7b4` -> `mongoose_enter_passenger` |
| The vehicle | `vehi` group 159, tag 310 `objects\vehicles\mongoose\mongoose` at `bf3eb5bc`: `+0x408` flip `000007bd`; seats (`+0x2a0`, 2 at `bf3eb1b8`, `0xe4` each) `+0xb0`: `000007af`, `000007b4` |
| The list | `unic` group 156; tag 5754 `ui\hud\hud_messages` at `bfa2b118`: `+0x20` `079f 01b5` (English rows 1951 to 2387) and `+0x24` `079c 01b4` (Japanese) |
| Japanese | row 2286 of language 1: `000007af 00015069` -> "U+E445 を押し続けてマングースを運転" |

Salvation's 35 `unic` tags are `0x50` bytes apart. Their English ranges tile rows 0 to `0xb24` with no gap: `0+83`, `83+3`, `86+363`, ..., `2535+317`. A language with no rows in a list has count 0 and its start at 0, 3 or another list's start.

### Button codes

These are the private-use codes in the English data, as UTF-8 `ee xx xx`. The controls screen rows pair each action code with its name: `U+E449 Fire Secondary`, `U+E45E Reload/Swap Left Weapon`, `U+E454 Look`, `U+E453 Move`, `U+E44E Zoom Scope`, `U+E448 Team Broadcast`, `U+E44A Use Right Weapon`, `U+E45D Action/Reload Right Weapon`, `U+E443 Jump`, `U+E447 Melee Attack`, `U+E102 Use Equipment`, `U+E446 Swap Weapons`.

U+E445 is in 108 rows, all of them interaction prompts: "Hold U+E445 to drive / flip / board enemy / enter passenger seat / open door / arm bomb / access terminal". No controls row names it. The menu legends use U+E100 and U+E101: "U+E100 Select    U+E101 Back". Other codes seen: U+E066, U+E068, U+E069, U+E070..U+E073, U+E083, U+E100..U+E132, U+E425 ("Picked up U+E425 rounds for Carbine"), U+E430..U+E433, U+E444, U+E44D, U+E455, U+E45B, U+E460.
