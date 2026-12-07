# Coagulation rebaked: the base interiors near black

Supports [gpu-lightmaps.md](../lighting/gpu-lightmaps.md), "The bake"
(step 5b) and "Units" (the placed light row). The owner: base A's
corridor under the blue ceiling light is lit in retail and black in ours,
Rebaked and Dynamic alike (the lab's `frames-12-06/coag-interiors-crop.jpg`,
views `base A lower inside` [39,-75,-1.6] yaw 5.50 and `base A upper
floor` [40,-72,1.2] yaw 4.71). Outdoors matched retail within 0.86 to 0.98
after the fill (`434c6d876b`).

## 2026-12-07

What lights the corridor, read from the map (the scenario's light
placements, `+0xe8` rows of `0x6c`, palette `+0xf0`, decoded with a
throwaway script over the cached `coagulation.map`; `h2 lights
coagulation` for the definitions):

| Placement | Definition | Position | Shape |
|---|---|---|---|
| 0, 1, 2 | `mp_sphere_blue` (colour 0.80 0.80 0.91, brightness 0.9 to 1.2) | (40.0, -79.1, 0.6), (40.2, -76.3, 0.2), (40.1, -81.8, 0.5): down the corridor the upper-floor view looks along | custom sphere, radius 2.2 to 2.9, lightmap mode 2 (baked) |
| 6, 15, 16, 17 | `mp_sphere_blue` | (40.6, -79.0, -1.2), (37.1, -79.1, 0.3 / -0.8 / -2.7): base A's lower floor | spheres, radius 0.4 to 2.9 |
| 3, 4, 5, 7, 18, 19, 20 | `mp_sphere_red` | base B, the same layout | spheres |

The panel's own shader is not a light: `ch_centre_lights` has no
lightmap emission (no self-illumination map, colour 0, power 0), and the
glowing `coag_light_bands_blue` and `_red` (colour 0.47 0.69 0.95 and
1.0 0.29 0.41, power 0.1) do reach the bake as glow groups.

| Candidate | Verdict | Evidence |
|---|---|---|
| Placed lights reach only the solve | **The cause** | `bsp::bake` built the paths' `Sources` and `Lights` with no lights (`lights: Vec::new()`), and `BspInput` had no field for them; `cache::Baseline::group_scales` kept the suns' and glows' fitted scales and dropped `Group::Light`. A texel took a placed light only through the surfel tail at a path's third hit: two bounces of albedo (about 0.1 to 0.3 each) on a 0.3-unit surfel's light. The fit counts the same lights' direct light at each receiver (`solve::Direct::of`, `Group::Light`), so its model explains the corridor and its fill there is about 0: nothing else could put the light back |
| Glow missing or tiny | Not this corridor | the panel's shader has no lightmap emission (above); the light bands' glow is carried, at its fitted scale, at every path hit |
| The fill zeroes interiors | Not the cause | the fill is retail less the fitted model; the model holds the placed lights' direct light, so the fill is small exactly where the lights are |
| A units factor | Not the cause | a light's scale is irradiance at a share of 1, as a sun's (`transport::light_share`, `point_share`); it takes the same `/255` as a sun's `k` |

The fix bakes each placed light at its definition's fitted scale (cache
version 12 keeps them, `Baseline::lights`): at the paths' two hits, and
at each texel directly and exactly (`light_bake::placed`), `BAKE_VERSION`
12. The invented-room proof is
`light_bake::tests::bundle::a_closed_room_lit_only_by_a_placed_light_bakes_its_direct_light`
(and `placed::tests`): a closed black room lit by one sphere bakes its
floor at the strength times facing times the linear falloff, and black
without it.

To confirm on the lab: re-bake Coagulation BSP 0 at Standard (the cache
is fitted again, not traced), then at both views above `lightmap.view`'s
terms and a frame under Rebaked against Retail; the corridor and the
lower floor should come up to retail's grey, and the outdoor patches of
[2026-12-07-coagulation-sunlit-dark.md](2026-12-07-coagulation-sunlit-dark.md)
stay where they were. `fit.json`'s `Light` scales for `mp_sphere_blue`
and `mp_sphere_red` should be above zero (with `h2 lighting bake`).
