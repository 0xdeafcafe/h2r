# physics-bridge

Havok callbacks that can still be entered from guest code. The solver
and the state it advances live in [sim-havok](../sim-havok/).

| Module | Havok responsibility |
|---|---|
| `listeners` | Notify world listeners, including listeners that remove themselves |
| `islands` | Track simulation island membership, sizes and broad phase pairs |
| `convex` | Convex shape queries and swept shapes |
| `streams` | Buffered reads, skips, marks, seeks and position |

Each module declares the entries it owns, their return addresses and its
external targets. [Boot](../../apps/boot/) selects them by profile.
The [installer](../../runtime/guest-callback/src/site.rs) checks the
selection against the executable before binding it.

Run `scripts/agent-build cargo xtask test --disc -p physics-bridge` for
the package tests and comparisons with the original routines.
