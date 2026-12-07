// The HUD layer's quad and blend, as numbers the host test pins
// (ship/platform/quest/test/record_test.c); xr.c draws with them and asserts
// the flag values against OpenXR's own enums.
#pragma once

#include "record.h"

#include <math.h>

/// The quad's field of view and distance come with every record (the game's
/// VR tuning, `hud.layer_fov_deg` and `hud.layer_distance_m`: content/vr
/// tuning.vr.yaml). The shipped values: the width of the flat game's HUD
/// canvas, retail's horizontal field of view on the 4:3 frame (70 degrees,
/// the game camera's), so the HUD keeps the angles it has on a flat screen,
/// at 1.2 m: past arm's reach, roomy, easy to focus. The headset sees about
/// 100 degrees across, so the canvas edges, where the HUD's corner pieces
/// sit, stay in view with room to turn the eyes.
/// Whether a record's pair can size a quad.
static inline bool hud_quad_valid(float fov_deg, float distance_m) {
    return isfinite(fov_deg) && isfinite(distance_m) && fov_deg > 0.0f && fov_deg < 180.0f &&
           distance_m > 0.0f;
}

/// The quad's width in metres at `distance_m` for `fov_deg`.
static inline float hud_width_m(float fov_deg, float distance_m) {
    return 2.0f * distance_m * tanf(0.5f * fov_deg * 3.14159265358979f / 180.0f);
}
/// Its height: the canvas keeps its 4:3 shape.
static inline float hud_height_m(float fov_deg, float distance_m) {
    return hud_width_m(fov_deg, distance_m) * (float)HUD_H / (float)HUD_W;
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
