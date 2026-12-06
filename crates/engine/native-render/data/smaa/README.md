# SMAA lookup textures

`AreaTex.bin` (160x560, RG8, row-major, top row first) and `SearchTex.bin`
(64x16, R8) are the precomputed tables of SMAA, copied from
https://github.com/iryoku/smaa (`Textures/AreaTex.h`, `Textures/SearchTex.h`)
as raw bytes. `LICENSE.txt` is the project's MIT-style licence. The shader
`src/smaa.wgsl` is a port of `SMAA.hlsl` from the same project.
