# Writes a tick can make outside the arena

The [sim tier's rollback](../../engine/sim-review.md#42-sim-tier-contract)
restores the arena when a tick hits a rare event. That is only sound if
every byte the tick can write is in the copy. This page lists every store
the tick's code can make, by where it lands, so the state outside the
arena can be named and added to the copy.

## Method

`emit::sim::census` (`crates/recompiler/emit/src/sim/census.rs`) runs over the lifted
IR of a closure: `game_tick` (`0x00137fe0`) and everything it reaches
through direct calls and tail transfers. Each function is interpreted
abstractly, joined at blocks, and every store's address is classified:

| Class | Meaning |
|---|---|
| absolute | a constant address: a global, with its XBE section |
| indexed global | a constant base plus a computed index: a global array |
| field of a root | a known offset from a pointer read once from a global, a stack argument or an entry register |
| reachable from a root | deeper in an object graph that starts at one of those |
| stack | the thread's stack |
| fs | thread-local storage |
| unknown | nothing the pass can name |

After a direct call, the registers the callee's recovered signature may
write become unknown, and ESP moves by the return address and the
callee's `ret n`. Indirect calls and jumps are listed, not followed; their
callees are outside this census, and the list is the coverage gap. The
closure and the signatures are the location analysis's
([locate.md](../locate/locate.md)), which bounds each address instead of
classifying it and gives every site it cannot bound a reason; its residue
on the same closure is in its
[2026-12-01 note](../locate/notes/2026-12-01-p0-p1-residue.md).

The arena is allocated at run time, so whether a "field" or "reachable"
store lands inside it is a run-time question. This page names the roots;
checking each root's target against the arena range is the next step.

## Running it

```sh
H2_XBE=/path/to/default.xbe cargo test -p emit --release --test it sim_tier_writes:: -- --ignored --nocapture
```

## Output

The test prints the census as Markdown and writes it to
`target/tmp/sim-tier-writes.md`. It reports how much of the tick the sim
tier compiles, the reasons for refused functions and the store classes
for the whole image.
