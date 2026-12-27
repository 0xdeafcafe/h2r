# The lab: lightmap bakes

Status: The lab refuses bake jobs. Studio runs the offline baker locally for custom maps.
Code: `bake_cmd` in `crates/apps/h2-lab-client/src/client.rs`.
Switch: [Lighting commands](../../runtime/switches.md).

Use Studio’s Generate Lightmaps job or `h2 lighting lightmaps MAP --all`
to bake every BSP of a named custom map. The bundle stays on the machine
that bakes it. [Map origin](../../engine/native-render/lighting/gpu-lightmaps.md#who-bakes)
determines eligibility. Disc maps and converted levels use their shipped lighting.
