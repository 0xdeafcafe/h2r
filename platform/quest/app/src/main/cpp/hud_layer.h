// The HUD layer's quad and blend, as numbers the host test pins
// (platform/quest/test/record_test.c); xr.c draws with them and asserts
// the flag values against OpenXR's own enums.
#pragma once

#include "record.h"

#include <math.h>

/// The quad is as wide as the flat game's HUD canvas: retail's horizontal
/// field of view on the 4:3 frame (70 degrees, the game camera's;
/// crates/rewrites/native-render/src/immersive.rs), so the HUD keeps the
/// angles it has on a flat screen. The headset sees about 100 degrees
/// across, so the canvas edges, where the HUD's corner pieces sit, stay in
/// view with room to turn the eyes. 1.2 m: past arm.s reach, roomy, easy to focus
/// (nearer strains focus and doubles it when looking past it); the angles,
/// not the distance, set its size, so this is the one number to tune.
#define HUD_FOV_DEG 70.0f
#define HUD_DISTANCE_M 1.2f

/// The quad's width in metres at HUD_DISTANCE_M for HUD_FOV_DEG.
static inline float hud_width_m(void) {
    return 2.0f * HUD_DISTANCE_M * tanf(0.5f * HUD_FOV_DEG * 3.14159265358979f / 180.0f);
}
/// Its height: the canvas keeps its 4:3 shape.
static inline float hud_height_m(void) {
    return hud_width_m() * (float)HUD_H / (float)HUD_W;
}

/// XrCompositionLayerFlags (xr.c asserts these against openxr.h): the layer
/// blends by the texture's alpha and the texels are PREMULTIPLIED (the
/// unpremultiplied bit is absent), so the compositor makes
/// src + dst * (1 - alpha): colour with alpha 0 adds light, as the flat
/// HUD's (ONE, INVSRCALPHA) passes do.
#define HUD_LAYER_BLEND_SOURCE_ALPHA 0x2
#define HUD_LAYER_UNPREMULTIPLIED 0x4
#define HUD_LAYER_FLAGS HUD_LAYER_BLEND_SOURCE_ALPHA
/// The swapchain's GL format: GL_SRGB8_ALPHA8, which the compositor
/// decodes to linear before it blends.
#define HUD_SWAPCHAIN_GL_FORMAT 0x8C43
