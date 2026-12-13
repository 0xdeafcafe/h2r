// Small text panels shared by the streaming and local game activities.
// Include after openxr_platform.h with the GLES bindings enabled.
#ifndef H2QUEST_UI_SURFACE_H
#define H2QUEST_UI_SURFACE_H

/// The swapchain format: sRGB bytes, straight alpha (the layer says so).
#define UI_FORMAT 0x8C43 // GL_SRGB8_ALPHA8
#define UI_LAYER_FLAGS (XR_COMPOSITION_LAYER_BLEND_TEXTURE_SOURCE_ALPHA_BIT | \
                        XR_COMPOSITION_LAYER_UNPREMULTIPLIED_ALPHA_BIT)
#define UI_IMAGES 4

struct surface {
    XrSwapchain sc;
    GLuint tex[UI_IMAGES];
    unsigned image_gen[UI_IMAGES]; // the content generation each image holds
    uint32_t n;
    int w, h;
    uint8_t *px;      // the bitmap, rows from the top
    uint8_t *flipped; // as GL wants it
    unsigned gen;     // bumped when the bitmap changes
};

static int surface_make(struct surface *s, XrSession session, int w, int h) {
    XrSwapchainCreateInfo sci = {
        .type = XR_TYPE_SWAPCHAIN_CREATE_INFO,
        .usageFlags = XR_SWAPCHAIN_USAGE_SAMPLED_BIT,
        .format = UI_FORMAT,
        .sampleCount = 1,
        .width = (uint32_t)w,
        .height = (uint32_t)h,
        .faceCount = 1,
        .arraySize = 1,
        .mipCount = 1,
    };
    if (XR_FAILED(xrCreateSwapchain(session, &sci, &s->sc)))
        return -1;
    XrSwapchainImageOpenGLESKHR images[UI_IMAGES];
    for (int i = 0; i < UI_IMAGES; i++)
        images[i] = (XrSwapchainImageOpenGLESKHR){.type = XR_TYPE_SWAPCHAIN_IMAGE_OPENGL_ES_KHR};
    if (XR_FAILED(xrEnumerateSwapchainImages(s->sc, UI_IMAGES, &s->n,
                                             (XrSwapchainImageBaseHeader *)images)))
        return -1;
    for (uint32_t i = 0; i < s->n; i++)
        s->tex[i] = images[i].image;
    s->w = w;
    s->h = h;
    s->px = calloc((size_t)w * h, 4);
    s->flipped = malloc((size_t)w * h * 4);
    s->gen = 1;
    memset(s->image_gen, 0, sizeof s->image_gen);
    return s->px && s->flipped ? 0 : -1;
}

static void surface_free(struct surface *s) {
    free(s->px);
    free(s->flipped);
    *s = (struct surface){0};
}

/// Brings the swapchain's next image up to the bitmap and releases it.
static bool surface_submit(struct surface *s) {
    uint32_t index;
    if (!s->sc || XR_FAILED(xrAcquireSwapchainImage(s->sc, NULL, &index)))
        return false;
    if (XR_FAILED(xrWaitSwapchainImage(s->sc,
            &(XrSwapchainImageWaitInfo){.type = XR_TYPE_SWAPCHAIN_IMAGE_WAIT_INFO,
                                        .timeout = XR_INFINITE_DURATION}))) {
        xrReleaseSwapchainImage(s->sc, NULL);
        return false;
    }
    if (index < UI_IMAGES && s->image_gen[index] != s->gen) {
        size_t row = (size_t)s->w * 4;
        for (int y = 0; y < s->h; y++)
            memcpy(s->flipped + (size_t)y * row, s->px + (size_t)(s->h - 1 - y) * row, row);
        glBindTexture(GL_TEXTURE_2D, s->tex[index]);
        glTexSubImage2D(GL_TEXTURE_2D, 0, 0, 0, s->w, s->h, GL_RGBA, GL_UNSIGNED_BYTE, s->flipped);
        glBindTexture(GL_TEXTURE_2D, 0);
        s->image_gen[index] = s->gen;
    }
    xrReleaseSwapchainImage(s->sc, NULL);
    return true;
}

#endif
