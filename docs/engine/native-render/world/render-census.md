# Render census: what the native renderer refuses, found offline

Status: built (BSP layer 3, BSP fog layer 16, particle systems); lights,
water, translucent layers, decorators and object models are not yet asked.

`h2 render-census <map|all> [--disc iso] [--out file] [--jobs N]` runs the
renderer's own acceptance over a map file with no game and no GPU device,
and lists what it would leave to the guest or refuse by name. It exits
non-zero when anything is refused or a step fails.

Code: `crates/apps/cli/src/render_census.rs` (command, report),
`crates/extensions/game-render/src/render_census.rs` (the per-map run),
`crates/extensions/game-render/src/native_world_glue/census.rs` (the BSP half).
It lives in `h2`, not `h2-tools`, because `h2-tools` links no renderer
(docs/apps/h2-tools/cli-tools.md); `h2 shader --all`, `h2 effect --all` and
`h2 lights --all` check that tags decode and resolve, not that the renderer
draws them.

## What is asked, and by which code

| Class | One item | The code that answers |
|---|---|---|
| `bsp-opaque` | a cluster or instanced-geometry part: a layer-3 program | `load::load_world`, `Layer3Materials::group`, `material_programs` (the steps of `load_ready`) |
| `bsp-fog` | a part: the layer-16 passes | `native_fog_glue::load` |
| `bsp-section` | a geometry section that decodes | `load::load_world`'s `failed_sections` |
| `particle` | a `prt3`: the system the walk builds | `native_particle_systems::admit`, the function `Systems::build` calls |

`load_ready` stops where the device starts (the upload, the sun and
relight bakes); the census runs everything before it, so a refusal here is
the game's refusal. `admit` takes the guest memory the walk reads; the
census gives it `TagMemory`, the map's tag data at the addresses the guest
has them, read-only, with the four engine constants the callback reads
(`particle_emission::constant`) set to stand-ins.

## Engine tables

Waves 3, 5 and 7..=11 are baked data at `0x00468d48` of the executable;
the particle definition bakes a function on one only if the tables hold it.
The command installs them from the disc's `default.xbe`
(`Tables::ENGINE_SLAB`, as `install_function_tables` does from the running
image) before any map runs, so `missing_table` means a table index that the
executable's own tables lack.

## What it cannot know

- Stage palettes: a palettized stage bitmap is expanded through the palette
  bound at run time. The census binds one 256-entry ramp to every stage, so
  `no palette` refusals do not appear; the count of materials that sample a
  palettized bitmap is `BspCensus::palettized`.
- The particle's bitmap is the first bitmap its parameters name; the guest's
  draw record (`[draw + 4]`) is written at spawn.
- `texture_streaming` (a texture not yet resident) and the walk's per-frame
  refusals (`held_beyond_the_curve`, the model walk's) depend on a running
  game.
- The engine constants are `TAU`, `PI/2`, `1/255` and `2.0`; they scale the
  baked values and do not decide a refusal.

## Output

Per map: items asked and refused by class, then each reason with its count.
Then one list, most frequent first, `count, class, reason, tag, maps`, and
the steps that failed (a panic in a loader is caught and reported as one).
`--out` writes the same text to a file. `all` is every `.map` of the disc
(or of `--disc`, for example `mappack.iso`); maps run in parallel, `--jobs`
defaults to half the cores.

`cargo xtask test -p cli --disc -E 'test(every_disc_map_runs_the_census)'`
runs the disc and writes the report to `H2_RENDER_CENSUS_OUT`.

## Reading a refusal

| Reason | Meaning |
|---|---|
| `layer 3: AnimationSample(..)` | the pass samples an animated property the program cannot take |
| `layer 3: EngineTexture(n)` | a stage binds an engine texture the world pass does not supply |
| `<what> (program::part_fit; section <bits>, program <bits>) (instance)` | a part whose section lacks a vertex input its program reads (`WorldDraw::inputs` against `MaterialProgram::inputs`), by register |
| `missing_table`, `bitmap_image`, `no_bitmap`, `template_<name>` | `particle_definition::Refused` and `admit`'s refusals by name |
