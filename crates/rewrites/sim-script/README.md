# sim-script

HaloScript on the native simulation's world. The `hs` VM's persistent state (threads and their frames, the thread pool's allocation cursor, global cells, host strings) is the world's scripts section; `ScriptRuntime` updates it each tick. `natives` holds the engine builtins' Rust bodies, one function per evaluator in the module of its area (`object`, `unit`, `ai`, `camera`, `cinematic`, `sound`, `game`), written against that area's host trait so the crate stays guest-free; the rest go to the guest engine adapter.

[hs_vm.md](../../../docs/formats/hs/hs_vm.md) · [sim-world.md](../../../docs/rewrites/sim-world/sim-world.md)
