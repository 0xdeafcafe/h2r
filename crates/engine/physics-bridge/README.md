# physics-bridge

Havok callbacks that can still be entered from guest code. The solver
and the state it advances live in [sim-havok](../sim-havok/).

| Module | Havok responsibility |
|---|---|
| `listeners` | Notify world listeners, including listeners that remove themselves |
| `islands` | Track simulation island membership, sizes and broad phase pairs |
| `convex` | Convex shape queries and swept shapes |
| `streams` | Buffered reads, skips, marks, seeks and position |
| `world` | World membership, properties and island merges |
| `shapes` | Primitive shape bounds, support points and ray casts |
| `collections` | Class metadata, pointer maps, collision filters and shape lists |
| `constraints` | Ragdoll constraints, contacts and rigid body deactivation |
| `sphere_contacts` | Create and release sphere and welded contact agents and dispatch their queries |
| `world_queries` | Query transformed shapes, bounding volumes and MOPP trees |
| `sphere_geometry` | Sphere contacts, closest points and penetration tests |
| `world_setup` | World construction and removing proxies from the broad phase |
| `havok_io` | Stream output, buffered writes, serializable objects and monitor records |
| `havok_math` | Matrices, rotations and point transforms |
| `havok_memory` | Allocator references, expandable stack areas and sized deletes |
| `havok_stiff_spring` | Stiff spring parameters and Jacobian rows |
| `havok_hinge` | Hinge frames, validation and Jacobian rows |
| `havok_broadphase` | Typed handler setup and embedded null listener lifetime |
| `havok_prismatic` | Sliding joint frames, limits and Jacobian rows |
| `havok_limited_hinge` | Hinge angle limits, friction and Jacobian rows |
| `havok_clock` | Counter reads and system clock calibration |
| `havok_stdio` | Standard I/O factories and stream destruction |
| `havok_console` | Default console lifetime and borrowed streams |
| `havok_debug_writer` | Debug messages and their continuations |

Each module declares the entries it owns, their return addresses and its
external targets. [Boot](../../apps/boot/) selects them by profile.
The [installer](../../runtime/guest-callback/src/site.rs) checks the
selection against the executable before binding it.

Run `scripts/agent-build cargo xtask test --disc -p physics-bridge` for
the package tests and comparisons with the original routines.
