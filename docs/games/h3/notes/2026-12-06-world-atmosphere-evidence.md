# World atmosphere evidence

Evidence for [materials.md](../materials.md), "The atmosphere". Nothing here states what the code does; the design page does.

## 2026-12-06

Method: Valhalla's (`riverworld.map`) glvs `shaders\shader_shared_vertex_shaders` and `skya` read from the owner's `halo3.iso` by scratch Python (a mirror of `h3-map`'s tag reader and the `xenos-ucode` disassembler); Guardian's `guardian_glass_platform` (`rmsh`) and `guardian_light_volume_a` (`rmhg`) by `cargo run -p h3-map --example h3_render_method_text`. Only retail data. Checked by `h3::reference` `atmosphere_tests` and `h3_world_a_surface_takes_its_material_s_atmosphere_on_a_halo_3_fogged_level`. Commit: the one that adds this note.

### The vertex stage

glvs entry points by vertex type (type 0 world, 1 rigid): **V**.

| Vertex type | Entry point | Compiled shader |
|---|---|---|
| 0 world | `static_per_pixel` | 1 |
| 0 world | `static_sh` | 2 |
| 0 world | `static_per_vertex` | 3 |
| 0 world | `vertex_color_lighting` | 10 |
| 1 rigid | `static_per_pixel` | 14 |
| 1 rigid | `vertex_color_lighting` | 23 |

Each of the four read (1, 10, 14, 23) names `v_atmosphere_constant_0..5` at c233 to c238 and `v_atmosphere_constant_extra` at c15, and writes `o6` and `o7` last. **V**.

World `static_per_pixel` (compiled shader 1, 71 slots), against `h3::reference::atmosphere`: **E**.

| Slots | What |
|---|---|
| 15 | `r7 = c7 - p` (`camera_position`) |
| 19 | `setp_ge c234.w`: below 0 jumps to L11, which writes extinction 1 (`sge`, slot 59) and inscatter 0 (`sgt`, slot 60) |
| 20 to 24 | distance, direction; `h_obj = max(p.z - c236.w, 0)`, `h_cam = max(c7.z - c236.w, 0)`, path `max(c233.w + dist, 0)` |
| 25 to 30 | `c255.x = 1.442695` (log2 e); `e^(-h_cam / c237.w)`, `e^(-h_cam / c238.w)`; `dh^2 > c254.z = 0.001`; path `min(.., c234.w)` |
| 31 to 43 | `dh^2 > 0.001`: `H (e^(-h_obj/H) - e^(-h_cam/H)) d / dh` per layer; `tau = D(c237.w) c236.rgb + D(c238.w) c235.rgb`; `exp2(-tau)` |
| 44 to 49 | else `d e^(-h_cam/H)` per layer, the same sum |
| 50 to 58 | `1 + cos^2`; `|cos c15.x + c235.w|^c254.x` (`c254.x = -1.5`); `c234.rgb (Rayleigh c237.rgb + Mie c238.rgb) (1 - extinction)` |
| 68, 69 | `o6` extinction, `o7` inscatter |

### The pixel stage

| Shader | Slot | Op | Label |
|---|---|---|---|
| `guardian_glass_platform` `static_per_pixel` (`rmsh` glass, pre-multiplied alpha) | 195 | `mad r0.xyz, r0, r6, r7`, then `* g_exposure.x`, then times the alpha | **V** |
| `guardian_light_volume_a` `static_per_pixel` (`rmhg`) | 22 | `mul r0.xyz, r0, r6`: extinction, no inscatter | **V** |

### Valhalla's setting 0

`levels\multi\riverworld\sky\riverworld` `atmosphere_settings[0]`, `haze_level`: **V**.

| Field | Value |
|---|---|
| flags | 3 (`enable_atmosphere`, `override_real_sun_values`) |
| pitch, heading | 45, 25 |
| color, intensity | (0.541176, 0.584314, 0.964706), 4 |
| sea level, Rayleigh height, Mie height | 0, 150, 6 |
| g, bias, thickness | 0.2, -15, 65536 |
| `beta_m` | (2.946603e-4, 5.024257e-4, 1.058603e-3) |
| `beta_p` | (1.434321e-3, 1.849472e-3, 2.627869e-3) |
| `beta_m_theta_prefix` | (1.788872e-5, 3.050209e-5, 6.426741e-5) |
| `beta_p_theta_prefix` | (3.334733e-4, 4.336488e-4, 6.244543e-4) |

Its constants, worked by hand (`0x8216ca48`'s table): `c233` (0.640856, 0.298836, 0.707107, -15), `c234` (2077.686, 1649.147, 1737.063, 65536), `c235` (4.251049e-4, 7.24847e-4, 1.527241e-3, 1.2), `c236` (2.069287e-3, 2.668224e-3, 3.791213e-3, 0), `c237` (`beta_m_theta_prefix`, 6), `c238` (3.201344e-4, 4.163029e-4, 5.994762e-4, 150), `c15` 0.4. **D**.

| Path | Extinction | Inscatter |
|---|---|---|
| eye (0, 0, 2) to (200, 100, 2) | (0.75954, 0.68395, 0.54297) | (0.19547, 0.27083, 0.61826) |
| eye (0, 0, 30) to (400, -300, 0) | (0.76474, 0.67046, 0.48682) | (0.14816, 0.21848, 0.53573) |

**D**: a far Valhalla wall keeps about three quarters of its red and half its blue and takes a blue haze, before the exposure.
