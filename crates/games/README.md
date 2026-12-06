# crates/games

Every crate for one game other than Halo 2: Halo 1, Halo 3 and later. A crate here is named `<game>-<role>` (`h1-render`, `h3-convert`) and plugs into the engine through the seams the engine crates define. A games crate may use every domain but `apps`; only `apps` uses it, and no engine crate may. See [multi-game.md](../../docs/dev/multi-game.md); the layering is checked by `scripts/crate-graph.py layers --check`.

| Crate | What it is |
|---|---|
<<<<<<< HEAD
| `h1-render` | Halo 1's side of the render seams: the live-cube claim of a converted level ([h1-live-reflections.md](../../docs/rewrites/native-render/h1-live-reflections.md)) |
=======
| `h3-sim` | Halo 3 biped movement, shields and damage behind `sim-objects`'s `MovementStep` seam ([h3-bipeds.md](../../docs/rewrites/h3-bipeds.md)) |
>>>>>>> rush/cf441f71
