# locate

Where every memory operand, indirect call, jump, switch and return of the lifted image can point: a value-set analysis per function over the IR, with call summaries built callees first, then values bound from callers and global words, and no calling convention assumed. A site it cannot bound gets a reason. Design: [locate.md](../../../docs/recompiler/locate/locate.md).

## Where it sits

`recompiler` domain. Depends on `ir` and `xbe` (dev: `analyze`, `lift`, `kernel`, `iced-x86`). Used by `emit` (the closure and register liveness), `cli` (`h2 graph build`'s `locations` and `live_in` tables) and `boot`'s guest-callee live-in test.

## Layout

- `src/closure.rs`: the closure of functions under direct calls, and each function's edges.
- `src/effect.rs`: register, flag, XMM and x87 liveness and signatures.
- `src/domain.rs`: strided intervals, bases, roots, values and the residue reasons.
- `src/walk.rs`: the per-function walk and how a call applies a callee.
- `src/summary.rs`: summaries and the driver, `analyse`.
- `src/bind.rs`: the binding rounds: entries joined from callers, global words' value sets.
- `src/report.rs`: verdicts, the residue tally and markdown, and live in.

## Tests

- `cargo xtask test -p locate -E 'all()'`: synthetic functions assembled with iced and lifted.
- `H2_XBE=<path>/default.xbe cargo xtask test -p locate --disc -E 'binary(residue)'`: the residue report over the retail image and the game tick, and the live-in fixtures; with `LOCATE_BASELINE`, the check against an earlier run's resolved sites.
