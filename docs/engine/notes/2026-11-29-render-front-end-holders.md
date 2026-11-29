# Who holds the render front-end in the lift

2026-11-29, base `76554dfcb`. The prune report on that master drops 536 of
18,647 functions, and 36 of the 748 in the front-end's three ranges
(`0x12000..0x52000`, `0x12e900..0x137bd0`, `0x223000..0x224800`). This note
records why, from `h2 analyze --prune-report` over the retail XBE, and what
the branch changed. The design is [lift-pruning.md](../../lifter/lift-pruning.md);
the group is [the map's "Render front-end"](../lifted-to-rust-map.md#render-front-end).

## What held it

| Holder | Count in `0x12000..0x52000` | Cause |
|---|---:|---|
| a stored word landing inside the function | 140 roots | numbers that equal an instruction start: a table of random numbers in `.rdata` (`0x43b300` to `0x43dc00`), the Dolby tables and struct fields. None of them enters a function from outside |
| a table of function entries (lifecycle rows, widget and effect tables) | 85 roots found by a data pointer | real holders, listed below |
| gap-scan finds | 31 functions | no known referrer |
| a direct caller outside the range | 0 as the first reason | the shortest chain always ends at a root first |
| GPU-stage entries replaced in the window only | about 40 entries | the host installs no GPU stage, and an entry is left out only when every profile replaces it |

The chains come from `--why` over every kept function of the first range
(552 kept, 31 dropped).

## What the branch changed

| Change | Effect on the report |
|---|---|
| `render_unreached::ENTRIES` replaced with `replaces_guest_at` where `render_hooks` is below `Gpu` | with the 40 addresses added to the replaced list: 536 to 615 dropped functions, 36 to 98 in the three ranges, 176,063 to 206,583 bytes |
| a stored word is a root only when it equals a function entry, and a jump table slot is not a stored word | not in the line above. A model over the clang shards' direct calls, which reproduces the 552 kept of the first range, puts it at about 100 more functions image-wide and 12 more in the range |

## What is left

With every data root inside the ranges ignored, the model keeps 491 of the
583 functions of the first range. 459 of them are reached from sim, AI,
network, input and other non-render code. They are shared helpers that sit
in the range, not render (`0x30bf0` has 339 callers, `0x20670` 161,
`0x1ba00` 106, `0x318d0` 72, `0x2b400` 61), so the group is not all
droppable by replacing render entries: the range boundary needs splitting
first. The 32 that only UI, render, effect and object code reach:

| Holder | Entries |
|---|---|
| UI draws | `0x1bbd0`, `0x1d6d0`, `0x1eb00`, `0x1ed70`, `0x1ee50`, `0x1fa30` (`HUD_TEXT_DRAW`), `0x1fb10`, `0x2b460`, `0x131b20`, `0x1358c0` |
| UI loading, kept by the host | `0x28950`, `0x28980` (`UI_LOADING_CLOSE`, `UI_LOADING_START`) |
| effect render callbacks | `0x15d00`, `0x1c1a0`, `0x25ca0`, `0x3eb20`, `0x3eb70`, `0x43890`, `0x43990` |
| object render callbacks | `0x2e1e0`, `0x47870` (the antenna draw) |
| render callers | `0x2b5d0`, `0x2cbf0`, `0x358d0`, `0x461c0`, `0x4b5d0` |
| initialize and dispose tables | the pairs at `0x441234..0x441264` (`0x22590`, `0x226a0`, `0x226b0`, `0x226c0`, `0x2b4a0`, `0x2b540`, `0x2b5a0`, `0x2b5c0`) and `0x46e364`, `0x46e368` (`0x43970`, `0x3d380`) |

Each of these needs its own replacement, which means Rust that does the
work or a named gap. None is declared here.

## How to repeat it

`H2_REPLACED_OUT=<file> cargo xtask test --disc -p boot -- --ignored the_replaced_list_is_written_for_the_prune_report`
writes the replaced list. Then:

```text
h2 analyze --prune-report --replaced <file> > report.tsv
h2 analyze --prune-report --replaced <file> --why 0x1f070 --why 0x2b790 --why 0x20bb0
```

The report leaves out `Plan::calls_guest` and the unreplaced chain points,
which the build adds as roots, so the build keeps at least what the report
keeps.
