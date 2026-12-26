# Memory a level's documents need

Evidence for [studio-crates.md](../studio-crates.md), "Memory".

## 26 December 2026

Commit `30afdcd607` for the sources; the scenario documents ran in an `h2` built on 17 December. Apple silicon, Darwin 27.2, native 64-bit. Nothing here ran in a browser.

### Method

| Number | How |
|---|---|
| bytes the tag document's load reads | from each map's header on the retail disc: 0x800, the tag index (`+0x14`), the strings (`+0x164` × 4, `+0x168`), the names (`+0x2C0` × 4, `+0x2C8`) and the metadata (`+0x18`) |
| the scenario document's peak | `/usr/bin/time -l h2 testmap <level>`, "peak memory footprint": `scenario_edit::Session::open`, no scene, then a save. About 7 MiB of it is the program |
| BSP regions and their geometry | the scenario's structure BSP table and each region's cluster, instance and lightmap blocks |

### Tag document

| Maps | Bytes sent, MiB |
|---|---|
| retail, multiplayer | 4.6 to 5.3 |
| retail, largest (`01b_spacestation`) | 8.5, metadata 7.6 |
| built and imported, largest in the data folder | 9.6, metadata 8.7 |

The document keeps the sent file and one copy of the metadata. While a map opens, the buffer from the page is there too.

### Scenario document

Peak, MiB.

| Level | Open | Open and save | | Level | Open | Open and save |
|---|---|---|---|---|---|---|
| lockout | 18 | 18 | | 03b | 85 | 91 |
| zanzibar | 25 | 27 | | 04a | 95 | 97 |
| headlong | 28 | 29 | | 04b | 161 | 163 |
| waterworks | 28 | 29 | | 05a | 76 | 73 |
| burial_mounds | 20 | 23 | | 05b | 91 | 97 |
| coagulation | 22 | 21 | | 06a | 131 | 130 |
| 00a | 39 | 42 | | 06b | 131 | 137 |
| 01a | 55 | 55 | | 07a | 188 | 188 |
| 01b | 113 | 110 | | 07b | 107 | 111 |
| 03a | 125 | 122 | | 08a, 08b | 88, 114 | 88, 115 |

Built maps in the data folder: 40 to 83, the largest `incursion_overlook`.

### The largest level in the browser

Derived for `07a_highcharity`, not run.

| Part | MiB |
|---|---|
| below the provider's `GLOBAL_BASE` | 64 |
| its file: metadata and tables 7.3, eight BSP regions 28.2, their raw geometry 29.8 | 65 |
| the document, 188 less the program's 7 | 181 |
| the buffer from the page, while it opens | 65 |
| total, without Dear ImGui's own heap | 375 |

A multiplayer level's file is about 8 MiB, so its total is about 100.
