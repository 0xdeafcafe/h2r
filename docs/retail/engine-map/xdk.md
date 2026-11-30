# Engine map: Maths/CRT/XDK

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `Maths/CRT/XDK` (engine maths and strings, the CRT, XAPI start-up, thunks, and the linked libraries: D3D8, DirectSound, WMA, XNet, XOnline, XPP, Bink).
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| Part | Functions | Where | Label |
|---|---:|---|---|
| Engine maths and strings | (in `.text` below) | `0xa0000`, `0x11c470`, `0x11e900`, `0x140000`, `0x141350` real maths, `0x16c000` | owner map H to L |
| XAPI and CRT start-up, threads | | `0x2d0000` to `0x2d8000` | H |
| CRT, XAPI, XDK libraries, transcendentals | | `0x320560` to `0x374000` | H, `0x338000` M |
| Thunks, 21 bytes each | | `0x374000` on | **Code** ([lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md)) |
| `.text` total of the above | 3,423 | | **Graph** |
| `XONLINE` section | 914 | | **Graph** |
| `DSOUND` | 476 | | **Graph** |
| `XNET` | 381 | | **Graph** |
| `XPP` (controllers) | 260 | | **Graph** |
| `BINK*` (13 sections) | 255 | | **Graph** |
| `D3D` | 237 | | **Graph** |
| `WMADEC` | 141 | | **Graph** |
| **All** | 6,087, 977 KB; 4,420 lifted, 3 Rust, 1,664 dropped | | **Graph** |

## Calls in and out

| Other group | Into XDK | Out of XDK |
|---|---:|---:|
| Render front-end | 862 | 56 |
| Network | 543 | 83 |
| UI/HUD | 288 | 22 |
| Objects/units/weapons/vehicles | 264 | 64 |
| Cache/tags/IO/pools/shell | 228 | 40 |
| AI | 189 | 2 |
| Players/input/camera/FP | 187 | 13 |
| Physics/Havok | 161 | 419 |
| Sound | 146 | 0 |
| HaloScript | 63 | 0 |
| Game engine | 48 | 42 |
| Effects | 47 | 44 |
| Collision | 19 | 12 |
| Animation | 12 | 17 |

**Graph.** 3,057 pairs in; 9,487 pairs stay inside the group, the most of
any group (library code calls library code). Calls out are almost all
thunks: 419 land in Havok's virtual methods, and the rest are adjustor
stubs into game classes. Table edges add 646 from Havok and 635 from UI
windows into this group (vtables naming thunks).

## Entry points

585 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---:|---|
| `0x30bf0` | | 202 (AI 82, objects 63) | **Graph**; an owner-map override puts this engine maths helper here (H) |
| `0x3314b0` | | 195 (network 146, shell 26) | **Graph**; XDK library window |
| `0x320560` | | 118 | **Graph**; first CRT function |
| `0x321379` | | 103 (UI 91) | **Graph** |
| `0x3f5cf0` | | 62 (render 56) | **Graph**; D3D section |
| `0x142a60` | `OBJECT_TRANSFORM_COMPOSE` | 56 (objects 25, players 9) | **Graph**; real maths |
| `0x3faae0` | `D3D_MakeRequestedSpace` | 53 (render 48) | **Confirmed** SDK match |
| `0x2d2084` | `SwitchToThread` | 52 (shell 31, players 11) | **Confirmed** SDK match |
| `0x11c9c0` | | 51 (physics 18, network 15) | **Graph**; maths window |
| `0x3f53d0`, `0x3f59b0` | D3D cull mode and Z-bias setters | 48, 44 (render) | **Confirmed** SDK match |
| `0x2b400` | | 37 (AI 30) | **Graph**; owner-map override (M) |
| `0x372d48` | CRT `pow` | 29 | **Likely** ([lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md)) |

## Key functions

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x002d0aee` `mainCRTStartup` | Confirmed | XAPI signature; computes TLS sizing and starts the application thread. It does not directly call game main. |
| `0x002d0a7a` `application_thread_start` | Confirmed | Start address passed by entry; calls process/CRT helpers and calls `0x00012190` at `0x002d0ad6`. Ghidra has no function at this entry; inspect with `h2 disasm`. |
| `0x003f5240` `Direct3D_CreateDevice` | Confirmed | Unique D3D8LTCG match and device construction/body inspection. Custom register ABI; not desktop D3D8's COM signature. |
| `0x003f9d00` `D3DDevice_Swap` | Confirmed | D3D8LTCG signature plus callers. This is the present boundary; no separately established desktop-style `Present` entry. |
| `0x00409b6c` XInputGetState | Confirmed | SDK match; called by input `0x124c00`. |
| `0x0036c47d` XNetGetEthernetLinkStatus | Confirmed | SDK match; reached from the network pump. |
| `0x0037d797` DirectSoundCreate | Confirmed | SDK match; reached from sound initialisation. |

| Library | Analyser starts | Decoded bytes |
|---|---:|---:|
| DSOUND | 476 | 47,892 |
| WMADEC | 144 | 45,803 |
| XONLINE | 913 | 182,012 |
| XNET | 381 | 77,836 |

These are `h2 analyze` discovery and code-byte counts, not API counts;
WMADEC contains substantial undecoded content. Havok is mixed into `.text`,
not a separately named section ([physics.md](physics.md)). Bink has its own
sections; a movie-only display must not be mistaken for the menu-map
renderer.

## Globals and pools

| Global | Writers | Readers outside | Label |
|---|---|---|---|
| `0x480118` | one XDK-window function | physics 264, UI 11, objects 8 | **Graph** |
| `0x407488`, `0x407490`, `0x408648`, `0x4076d4` | render and XDK | XDK and render | **Graph**; see [render.md](render.md#globals-and-pools) |
| `0x54e854` observer default FOV | XDK 1 | players 12 | **Graph** |
| `0x510c6c` `TICK_CLOCK` | XDK 3 of 10 | shell, players, HaloScript | **Graph** |

## Data handed over

| To | What | Label |
|---|---|---|
| Render front-end | the D3D device, state and push buffer | **Confirmed** |
| Sound | DirectSound voices and buffers | **Confirmed** |
| Players | controller state through XPP and XInput | **Confirmed** |
| Network | XNet and XOnline transport and services | **Likely** |

## Not verified

- The library mix of `0x330000` to `0x372000`.
- Which XDK entries kept code still calls.
