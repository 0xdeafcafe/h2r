# Material looks

Status: Partly built. Objects' lit pass (layer 3) takes the gains; the world's passes, the first-person models and the other layers do not.
Code: `crates/platform/material-look/src/lib.rs` (`MaterialLooks`, `glob_matches`), `crates/engine/native-render/src/material_look.rs` (`add_look`, `shine_scope`, `weight_lane`), `crates/formats/shaders/src/psh/wgsl.rs` (`PixelOptions::shine`, `Shine`), `crates/engine/level-light/src/material_look_package.rs` (`ensure_in`, `register`, `glow_scale`), `crates/extensions/game-render/src/material_look_package.rs` (`ensure`, `glow_scale_of_datum`), `crates/tools/workspace/src/material_look.rs` (the builder). Tests: `material_look::tests`, `native_render::material_look::tests`, `shaders::psh::wgsl::tests::a_shine_scales_the_specular_term_by_the_frames_weight_and_none_is_retails_program`, `material_look_package::tests`.
Switch: none. Lighting Retail ignores the item.

A `material-look` content item names shader tags by path glob and gives dials: how much more specular, reflective or glowing they draw under Lighting Evolved and Dynamic. It is per-material data, not a code change: a new look is a YAML file and an item line.

```
content/sky/package.toml  kind = "material-look"   maps = ["coagulation"]
        |
        v  game_render::material_look_package::ensure (once a map load)
   dials per shader tag path  <-- MaterialLooks::dials_for (last look that takes it)
        |
        +-- specular, gloss, reflection --> native_render::material_look::add_look(shader tag)
        |        lit_model: shine_scope(shine_of(shader)) --> PixelOptions::shine (in the module)
        |        draw: frame_pixel sets tex_scale[0].z = 1 - weight  (weight 0 under Retail)
        |
        +-- glow --> native_glow_lights: the material's glow colour x dial
```

## The item

```yaml
format: 1
looks:
  - shaders: ["*teleporter*"]   # path globs: * any run, ? one character, / = \, case ignored
    specular: 1.5
    reflection: 1.3
    gloss: 1.0
    glow: 1.0
```

| Dial (default 1, range 0 to 4) | What it scales | Where |
|---|---|---|
| `specular` | the final combiner's `E * F` product; the vertex specular `v1` where the pass has the default final combiner | `psh::wgsl` final combiner |
| `gloss` | the exponent on that product (above 1 narrows and dims it; must be above 0) | the same |
| `reflection` | the colour of each cube reflection stage (`ssr::is_reflection`) | `psh::wgsl` stage loop |
| `glow` | the material's glow light colour | `native_glow_lights::Known::model` |

The last look whose glob takes a shader's path gives its dials, whole: a later look replaces an earlier one, it does not stack. Every field is known by name; a dial out of range, a look with no glob or an unknown key refuses the file (`MaterialLooks::parse`, and the builder at `h2 build`).

## How it works

1. `ensure` (from the same call as the clouds', `native_world_glue::load_bsp`) reads every item of `content/sky` whose `maps` take the map and clears the renderer's looks.
2. The object loader meets each material of a model (`native_objects_glue::load_model_tinted`) and hands `register` its shader tag's path. A path a look takes gives the shader's tag its gains (`Shine`, thousandths) in the renderer.
3. `lit_model` compiles each material's layer-3 passes under `shine_scope(shine_of(shader))`. The gains are in the compiled program (`PixelOptions::shine`), and in the pass memo's key, so the same pass of an unlooked shader keeps its own program.
4. Each walk notes its Lighting (`frame_graph`, `material_look::note_lighting`). `frame_pixel` writes `1 - weight` into `tex_scale[0][2]` for every pass: the uniform's default 1 is weight 0, so a program draws as the shader authored unless the frame is Evolved or Dynamic. The WGSL reads `mix(1.0, gain, 1.0 - xps.tex_scale[0].z)`.

A program with no look has `shine: None`: its module is retail's byte for byte and its key is unchanged.

## Rules and limits

- Retail, and the relight review values, draw nothing of it (`material_look::applies` is `glow_lights::emits`).
- A look with `gloss` other than 1 compiles a `pow`, which at weight 0 is `pow(x, 1.0)`: Retail's colour to rounding, not bit for bit. A look with only `specular`, `reflection` or `glow` is exact.
- A Lighting change recompiles nothing: the gains are compiled in, the weight is a uniform.
- The dials reach a program only through the final combiner's specular term and cube reflection stages. A shader that gets its shine another way (a lit stage's own gloss map) changes only by `glow`.
- `tex_scale[0][2]` is the weight lane. A stage 0 that binds an engine texture rewrites it to 1 when the pass is built (`object_program_gpu`), and `frame_pixel` sets it again per draw.
- The world's passes (`native_world_glue`), the first-person models and layers other than 3 do not take gains.
- `render.clouds` carries `material_look`: the files read, the shaders a look took with their dials, and what did not read.

## Not verified

- The shader tag paths of Coagulation's teleporters: `content/sky/coagulation.looks.yaml` globs `*teleporter*` on the path. Confirm with `h2 tags coagulation` and narrow the glob if it takes more than the teleporters.
- That the teleporter's ring and pad draw their highlight through the final combiner's `E * F` or a cube stage. A capture under Evolved against Retail (below) shows it; if the pair is identical, the shader's shine is elsewhere.
- The generated WGSL compiles and the weight lane reaches the object pass: the shader tests assert the text, no GPU test draws a looked material yet.

## Related

[glow-lights.md](lighting/glow-lights.md) (the glow dial's light), [graphics-options.md](post/graphics-options.md) (Lighting rows), [h1-live-reflections.md](h1-live-reflections.md) (the cube stages' march), `content/sky/package.toml`.
