// The GL side: an ES3 context for OpenXR, one external texture the
// decoder renders into, and the floating screen - a world-space quad
// each eye looks at through its own view-projection, sampling its own
// half of the side-by-side frame.
#include "h2quest.h"

#include <EGL/egl.h>
#include <GLES2/gl2ext.h> // the OES external-texture pieces
#include <stdlib.h>
#include <string.h>

#ifndef H2QUEST_GAME
#include <android/data_space.h>
#include <android/imagedecoder.h>
#include "cursor_png.h"
#endif

#include "xrmath.h"

static EGLDisplay g_display;
static EGLContext g_context;


static GLuint g_program;
static GLuint g_vao, g_vbo;
static GLint g_mvp, g_model, g_tex, g_rect, g_fov_x, g_fov_y, g_solid, g_disc;
static GLint g_inset_rect, g_inset_win, g_feather, g_half_texel;
static GLint g_show_cursor;
static GLuint g_cursor[2][2]; // [covenant][pressed]
static GLuint g_package_cursor[2]; // [pressed]
static enum cursor_mode g_cursor_mode;

GLuint g_external; // the decoder's texture (GL_TEXTURE_EXTERNAL_OES)

static const char *VS =
    "#version 300 es\n"
    "in vec2 aPos;\n"
    "in vec2 aUv;\n"
    "uniform mat4 uMvp;\n"
    "uniform mat4 uModel;\n"
    "out vec2 vUv;\n"
    "void main() {\n"
    "  vUv = aUv;\n"
    "  gl_Position = uMvp * uModel * vec4(aPos, 0.0, 1.0);\n"
    "}\n";

// The decoder's texture comes through a SurfaceTexture: its matrix maps
// the quad's [0,1] coordinates onto the image (flipping Y), and the
// side-by-side frame's half for this eye sits in the u range the
// uniforms pick.
static const char *FS =
    "#version 300 es\n"
    "#extension GL_OES_EGL_image_external_essl3 : require\n"
    "precision highp float;\n"
    "in vec2 vUv;\n"
    "uniform samplerExternalOES uTex;\n"
    "uniform sampler2D uCursor;\n"
    "uniform bool uShowCursor;\n"
    "uniform mat4 uTexMatrix;\n"
    "uniform vec4 uRect;\n" // u0 u1 v0 v1 of the sampled region
    // The foveation per axis (record.h, struct fov_axis): scale, centre,
    // edge, ramp; {1, 1, 1, 0} is none. record_fov_forward, in GLSL: the
    // eye as drawn (t) to where the squeezed picture holds it.
    "uniform vec4 uFovX;\n"
    "uniform vec4 uFovY;\n"
    // Inset foveation (record.h, struct eye_inset): the inset's rect in the
    // picture and its window in the eye (u0 u1 v0 v1), and the feather; a
    // rect with u1 <= u0 is none. record_inset_weight, in GLSL. uHalfTexel
    // keeps each sample inside its own rect (no bleed from the next one).
    "uniform vec4 uInsetRect;\n"
    "uniform vec4 uInsetWin;\n"
    "uniform float uFeather;\n"
    "uniform vec2 uHalfTexel;\n"
    // A solid draw (the laser): rgba with alpha above 0
    // replaces the picture; uDisc above 0.5 cuts the quad to a disc.
    "uniform vec4 uSolid;\n"
    "uniform float uDisc;\n"
    "out vec4 o;\n"
    "float fovForward(float x, vec4 a) {\n"
    "  float ax = abs(x);\n"
    "  float y;\n"
    "  if (ax <= a.y) y = a.x * ax;\n"
    "  else if (ax <= a.y + a.w) {\n"
    "    float d = ax - a.y;\n"
    "    float k = (a.x - a.z) / a.w;\n"
    "    y = a.x * a.y + a.x * d - 0.5 * k * d * d;\n"
    "  } else y = a.x * a.y + a.w * (a.x + a.z) * 0.5 + a.z * (ax - a.y - a.w);\n"
    "  return x < 0.0 ? -y : y;\n"
    "}\n"
    "float insetWeight(vec2 s) {\n"
    "  float d = 2.0 * min(min(s.x, 1.0 - s.x), min(s.y, 1.0 - s.y));\n"
    "  if (d < 0.0) return 0.0;\n"
    "  if (uFeather <= 0.0) return 1.0;\n"
    "  float k = min(d / uFeather, 1.0);\n"
    "  return k * k * (3.0 - 2.0 * k);\n"
    "}\n"
    "vec4 fetch(vec4 r, vec2 f) {\n"
    "  vec2 c = vec2(mix(r.x, r.y, f.x), mix(r.z, r.w, f.y));\n"
    "  return texture(uTex, clamp(c, r.xz + uHalfTexel, r.yw - uHalfTexel));\n"
    "}\n"
    "void main() {\n"
    "  if (uShowCursor) {\n"
    "    o = texture(uCursor, vec2(vUv.x, 1.0 - vUv.y));\n"
    "    return;\n"
    "  }\n"
    "  if (uSolid.a > 0.0) {\n"
    "    if (uDisc > 0.5 && length(vUv - 0.5) > 0.5) discard;\n"
    "    o = uSolid;\n"
    "    return;\n"
    "  }\n"
    "  vec2 t = (uTexMatrix * vec4(vUv, 0.0, 1.0)).xy;\n"
    "  vec2 f = vec2(fovForward(2.0 * t.x - 1.0, uFovX), fovForward(2.0 * t.y - 1.0, uFovY)) * 0.5 + 0.5;\n"
    "  vec4 c = fetch(uRect, f);\n"
    // The inset over the periphery's centre: same pose, a window of the
    // eye's field, so its coordinates are the eye's, linearly.
    "  if (uInsetRect.y > uInsetRect.x) {\n"
    "    vec2 s = (t - uInsetWin.xz) / (uInsetWin.yw - uInsetWin.xz);\n"
    "    float w = insetWeight(s);\n"
    "    if (w > 0.0) c = mix(c, fetch(uInsetRect, s), w);\n"
    "  }\n"
    // The picture is sRGB-encoded (the stream's VUI says transfer 13) and
    // the swapchain is GL_SRGB8_ALPHA8: the store encodes, so the shader
    // hands it linear light by the exact sRGB curve (the piecewise
    // function, not pow 2.2: they differ by up to 8 codes in the darks).
    // The decoder has already turned YUV back to RGB with the matrix and
    // range the stream's VUI and the MediaFormat name (BT.709, limited).
    "  vec3 lo = c.rgb / 12.92;\n"
    "  vec3 hi = pow((c.rgb + 0.055) / 1.055, vec3(2.4));\n"
    "  o = vec4(mix(lo, hi, step(vec3(0.04045), c.rgb)), c.a);\n"
    "}\n";

#ifndef H2QUEST_GAME
// Decode once per GL context, in linear light with premultiplied alpha so
// mipmaps preserve the coloured edges against transparent padding.
static GLuint cursor_texture(const uint8_t *png, size_t size) {
    AImageDecoder *decoder;
    if (AImageDecoder_createFromBuffer(png, size, &decoder) != ANDROID_IMAGE_DECODER_SUCCESS)
        return 0;
    const AImageDecoderHeaderInfo *info = AImageDecoder_getHeaderInfo(decoder);
    int w = AImageDecoderHeaderInfo_getWidth(info), h = AImageDecoderHeaderInfo_getHeight(info);
    if (w != 128 || h != 128) {
        AImageDecoder_delete(decoder);
        return 0;
    }
    size_t stride = (size_t)w * 4;
    uint8_t *rgba = malloc(stride * h);
    GLuint texture = 0;
    if (rgba &&
        AImageDecoder_setAndroidBitmapFormat(decoder, ANDROID_BITMAP_FORMAT_RGBA_8888) == 0 &&
        AImageDecoder_setDataSpace(decoder, ADATASPACE_SRGB_LINEAR) == 0 &&
        AImageDecoder_decodeImage(decoder, rgba, stride, stride * h) == 0) {
        glGenTextures(1, &texture);
        glBindTexture(GL_TEXTURE_2D, texture);
        glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, w, h, 0, GL_RGBA, GL_UNSIGNED_BYTE, rgba);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR_MIPMAP_LINEAR);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        glGenerateMipmap(GL_TEXTURE_2D);
    }
    free(rgba);
    AImageDecoder_delete(decoder);
    return texture;
}

// Called before the eye loop, never while holding the pose queue lock.
void gl_update_cursor(const struct cursor_art *art) {
    glDeleteTextures(2, g_package_cursor);
    memset(g_package_cursor, 0, sizeof g_package_cursor);
    g_cursor_mode = art->mode;
    if (art->mode != CURSOR_PICTURE)
        return;
    glActiveTexture(GL_TEXTURE1);
    g_package_cursor[0] = cursor_texture(art->png, art->rest);
    g_package_cursor[1] = cursor_texture(art->png + art->rest, art->pressed);
    glActiveTexture(GL_TEXTURE0);
    if (!g_package_cursor[0] || !g_package_cursor[1]) {
        LOGE("Cannot read the package cursor pictures. Using a dot.");
        g_cursor_mode = CURSOR_DOT;
    }
}
#endif

int gl_init(void) {
    g_display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
    if (!eglInitialize(g_display, NULL, NULL)) {
        LOGE("eglInitialize");
        return -1;
    }
    EGLint cfg_attr[] = {
        EGL_RENDERABLE_TYPE, EGL_OPENGL_ES3_BIT,
        EGL_SURFACE_TYPE, EGL_PBUFFER_BIT,
        EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, 8,
        EGL_NONE};
    EGLConfig cfg;
    EGLint n = 0;
    if (!eglChooseConfig(g_display, cfg_attr, &cfg, 1, &n) || n < 1) {
        LOGE("eglChooseConfig");
        return -1;
    }
    EGLint ctx_attr[] = {EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE};
    g_context = eglCreateContext(g_display, cfg, EGL_NO_CONTEXT, ctx_attr);
    if (!g_context) {
        LOGE("eglCreateContext");
        return -1;
    }
    if (!eglMakeCurrent(g_display, EGL_NO_SURFACE, EGL_NO_SURFACE, g_context)) {
        LOGE("eglMakeCurrent (pbuffer context)");
        return -1;
    }

#ifdef H2QUEST_GAME
    // Only text cards use GL here. The guest draws through Vulkan.
    return 0;
#endif
    // the program
    GLuint vs = glCreateShader(GL_VERTEX_SHADER);
    glShaderSource(vs, 1, &VS, NULL);
    glCompileShader(vs);
    GLuint fs = glCreateShader(GL_FRAGMENT_SHADER);
    glShaderSource(fs, 1, &FS, NULL);
    glCompileShader(fs);
    GLint ok = 0;
    glGetShaderiv(fs, GL_COMPILE_STATUS, &ok);
    if (!ok) {
        char log[512];
        GLsizei len = 0;
        glGetShaderInfoLog(fs, sizeof(log), &len, log);
        LOGE("fragment shader: %.*s", len, log);
        return -1;
    }
    g_program = glCreateProgram();
    glAttachShader(g_program, vs);
    glAttachShader(g_program, fs);
    glLinkProgram(g_program);
    glGetProgramiv(g_program, GL_LINK_STATUS, &ok);
    if (!ok) {
        LOGE("program link");
        return -1;
    }
    glUseProgram(g_program);
    g_mvp = glGetUniformLocation(g_program, "uMvp");
    g_model = glGetUniformLocation(g_program, "uModel");
    g_tex = glGetUniformLocation(g_program, "uTexMatrix");
    g_rect = glGetUniformLocation(g_program, "uRect");
    g_fov_x = glGetUniformLocation(g_program, "uFovX");
    g_fov_y = glGetUniformLocation(g_program, "uFovY");
    g_solid = glGetUniformLocation(g_program, "uSolid");
    g_disc = glGetUniformLocation(g_program, "uDisc");
    g_inset_rect = glGetUniformLocation(g_program, "uInsetRect");
    g_inset_win = glGetUniformLocation(g_program, "uInsetWin");
    g_feather = glGetUniformLocation(g_program, "uFeather");
    g_half_texel = glGetUniformLocation(g_program, "uHalfTexel");

    // A 2D sampler and the decoder's external sampler need distinct units.
    glUniform1i(glGetUniformLocation(g_program, "uCursor"), 1);
    g_show_cursor = glGetUniformLocation(g_program, "uShowCursor");
#ifndef H2QUEST_GAME
    g_cursor_mode = CURSOR_STOCK;
    memset(g_package_cursor, 0, sizeof g_package_cursor);
    glActiveTexture(GL_TEXTURE1);
    g_cursor[0][0] = cursor_texture(dot_human, sizeof dot_human);
    g_cursor[0][1] = cursor_texture(dot_human_pressed, sizeof dot_human_pressed);
    g_cursor[1][0] = cursor_texture(dot_covenant, sizeof dot_covenant);
    g_cursor[1][1] = cursor_texture(dot_covenant_pressed, sizeof dot_covenant_pressed);
    if (!g_cursor[0][0] || !g_cursor[0][1] || !g_cursor[1][0] || !g_cursor[1][1])
        LOGE("menu cursor PNG decode failed, using a disc for missing variants");
    glActiveTexture(GL_TEXTURE0);
#endif

    // the quad: corners and [0,1] uv
    static const float verts[] = {
        -0.5f, -0.5f, 0, 0, // pos uv
        0.5f, -0.5f, 1, 0,
        0.5f, 0.5f, 1, 1,
        -0.5f, -0.5f, 0, 0,
        0.5f, 0.5f, 1, 1,
        -0.5f, 0.5f, 0, 1,
    };
    glGenVertexArrays(1, &g_vao);
    glBindVertexArray(g_vao);
    glGenBuffers(1, &g_vbo);
    glBindBuffer(GL_ARRAY_BUFFER, g_vbo);
    glBufferData(GL_ARRAY_BUFFER, sizeof(verts), verts, GL_STATIC_DRAW);
    GLint a_pos = glGetAttribLocation(g_program, "aPos");
    GLint a_uv = glGetAttribLocation(g_program, "aUv");
    glEnableVertexAttribArray((GLuint)a_pos);
    glVertexAttribPointer((GLuint)a_pos, 2, GL_FLOAT, GL_FALSE, 16, (void *)0);
    glEnableVertexAttribArray((GLuint)a_uv);
    glVertexAttribPointer((GLuint)a_uv, 2, GL_FLOAT, GL_FALSE, 16, (void *)8);

    // the decoder's external texture
    glGenTextures(1, &g_external);
    glActiveTexture(GL_TEXTURE0);
    glBindTexture(GL_TEXTURE_EXTERNAL_OES, g_external);
    glTexParameteri(GL_TEXTURE_EXTERNAL_OES, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
    glTexParameteri(GL_TEXTURE_EXTERNAL_OES, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
    glTexParameteri(GL_TEXTURE_EXTERNAL_OES, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    glTexParameteri(GL_TEXTURE_EXTERNAL_OES, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);

    LOGI("gl: context and screen ready");
    return 0;
}

void gl_teardown(void) {
    if (g_display == EGL_NO_DISPLAY) return;
    eglMakeCurrent(g_display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    if (g_context != EGL_NO_CONTEXT) eglDestroyContext(g_display, g_context);
    eglTerminate(g_display);
    g_context = EGL_NO_CONTEXT;
    g_display = EGL_NO_DISPLAY;
}

EGLDisplay gl_display(void) { return g_display; }
EGLContext gl_context(void) { return g_context; }
GLuint gl_texture(void) { return g_external; }
void gl_use_program(void) { glUseProgram(g_program); }

/// The picture's sampling: the eye's rect (u0 u1 v0 v1 of the picture),
/// the eye's inset over it when it has one, and half a texel of the
/// `pic_w` x `pic_h` picture to keep samples inside their rects.
static void set_picture(const float rect[4], const struct eye_inset *inset, unsigned pic_w,
                        unsigned pic_h) {
    glUniform4f(g_rect, rect[0], rect[1], rect[2], rect[3]);
    if (inset && inset->on) {
        glUniform4f(g_inset_rect, inset->rect[0], inset->rect[1], inset->rect[2], inset->rect[3]);
        glUniform4f(g_inset_win, inset->win[0], inset->win[1], inset->win[2], inset->win[3]);
        glUniform1f(g_feather, inset->feather);
    } else {
        glUniform4f(g_inset_rect, 0, 0, 0, 0);
    }
    glUniform2f(g_half_texel, pic_w ? 0.5f / (float)pic_w : 0.0f, pic_h ? 0.5f / (float)pic_h : 0.0f);
}

/// One eye's pass into `viewport`: the screen quad through this view's
/// projection, sampling `rect` (u0 u1 v0 v1) of the `pic_w` x `pic_h`
/// frame with `inset` over it (NULL: none). `size` is the swapchain
/// image's.
void gl_draw_eye(const int32_t viewport[4], const float pos[3],
                 const float quat[4], const float fov[4], float near_z,
                 float far_z, const float screen_pos[3],
                 const float screen_quat[4], float width, float height,
                 const float rect[4], unsigned pic_w, unsigned pic_h,
                 const float tex_matrix[16], const struct fov_axis warp[2],
                 const struct eye_inset *inset) {
    glViewport(viewport[0], viewport[1], (GLsizei)viewport[2], (GLsizei)viewport[3]);

    mat4 mvp, identity;
    xm_screen_mvp(pos, quat, fov, near_z, far_z, screen_pos, screen_quat,
                  width, height, mvp);
    mat_identity(identity);

    glUniformMatrix4fv(g_mvp, 1, GL_FALSE, mvp);
    glUniformMatrix4fv(g_model, 1, GL_FALSE, identity);
    glUniformMatrix4fv(g_tex, 1, GL_FALSE, tex_matrix);
    set_picture(rect, inset, pic_w, pic_h);
    glUniform4f(g_fov_x, warp[0].scale, warp[0].centre, warp[0].edge, warp[0].ramp);
    glUniform4f(g_fov_y, warp[1].scale, warp[1].centre, warp[1].edge, warp[1].ramp);
    glUniform4f(g_solid, 0, 0, 0, 0);
    glDrawArrays(GL_TRIANGLES, 0, 6);
}

/// An immersive eye: `rect` (x, y, w, h in pixels of the `pic_w` x `pic_h`
/// picture, y from the top) filled into `viewport` of the bound
/// framebuffer. No quad in the world: a full-viewport quad, the rect's
/// texels one to one (scaled) into the eye's swapchain image, un-warped
/// by `fov` (x, y: the record's foveation, record_fov_axis), with the
/// eye's `inset` laid over its centre (NULL: none).
void gl_blit_eye(const int32_t viewport[4], const uint16_t rect[4],
                 unsigned pic_w, unsigned pic_h, const float tex_matrix[16],
                 const struct fov_axis fov[2], const struct eye_inset *inset) {
    glViewport(viewport[0], viewport[1], (GLsizei)viewport[2], (GLsizei)viewport[3]);
    mat4 mvp, model;
    mat_identity(mvp);
    mat_identity(model);
    model[0] = 2.0f; // the unit quad (+-0.5) to the clip square (+-1)
    model[5] = 2.0f;
    glUniformMatrix4fv(g_mvp, 1, GL_FALSE, mvp);
    glUniformMatrix4fv(g_model, 1, GL_FALSE, model);
    glUniformMatrix4fv(g_tex, 1, GL_FALSE, tex_matrix);
    // the quad's v runs bottom up and the SurfaceTexture matrix flips it,
    // so the sampler's t.y is 0 at the picture's top row: v0 is the rect's
    // top edge
    float w = (float)pic_w, h = (float)pic_h;
    float uv[4] = {rect[0] / w, (rect[0] + rect[2]) / w, rect[1] / h, (rect[1] + rect[3]) / h};
    set_picture(uv, inset, pic_w, pic_h);
    glUniform4f(g_fov_x, fov[0].scale, fov[0].centre, fov[0].edge, fov[0].ramp);
    glUniform4f(g_fov_y, fov[1].scale, fov[1].centre, fov[1].edge, fov[1].ramp);
    glUniform4f(g_solid, 0, 0, 0, 0);
    glDrawArrays(GL_TRIANGLES, 0, 6);
}

static void world_quad(const int32_t viewport[4], const float pos[3],
                       const float quat[4], const float fov[4], float near_z,
                       float far_z, const mat4 model) {
    glViewport(viewport[0], viewport[1], (GLsizei)viewport[2], (GLsizei)viewport[3]);
    mat4 proj, view, mvp;
    xm_proj(fov[0], fov[1], fov[2], fov[3], near_z, far_z, proj);
    xm_pose_view(pos, quat, view);
    mat_mul(proj, view, mvp);
    glUniformMatrix4fv(g_mvp, 1, GL_FALSE, mvp);
    glUniformMatrix4fv(g_model, 1, GL_FALSE, model);
}

/// A solid quad in the world through one eye, optionally cut to a disc.
void gl_draw_solid(const int32_t viewport[4], const float pos[3],
                   const float quat[4], const float fov[4], float near_z,
                   float far_z, const mat4 model, const float rgba[4], bool disc) {
    world_quad(viewport, pos, quat, fov, near_z, far_z, model);
    glUniform4f(g_solid, rgba[0], rgba[1], rgba[2], rgba[3]);
    glUniform1f(g_disc, disc ? 1.0f : 0.0f);
    glEnable(GL_BLEND);
    glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
    glDrawArrays(GL_TRIANGLES, 0, 6);
    glDisable(GL_BLEND);
    glUniform4f(g_solid, 0, 0, 0, 0);
}

void gl_draw_cursor(const int32_t viewport[4], const float pos[3],
                    const float quat[4], const float fov[4], const mat4 model,
                    bool covenant, bool pressed) {
    GLuint texture = g_cursor_mode == CURSOR_STOCK ? g_cursor[covenant][pressed]
                   : g_cursor_mode == CURSOR_PICTURE ? g_package_cursor[pressed] : 0;
    if (!texture) {
        static const float white[4] = {1, 1, 1, 1};
        gl_draw_solid(viewport, pos, quat, fov, 0.05f, 100.0f, model, white, true);
        return;
    }
    // Both motifs occupy the central 64 pixels of a 128 square. Scale the
    // canvas about the shared hot spot, keeping the pressed art's inset.
    mat4 canvas;
    memcpy(canvas, model, sizeof canvas);
    for (int i = 0; i < 8; i++) canvas[i] *= 2.0f;
    world_quad(viewport, pos, quat, fov, 0.05f, 100.0f, canvas);
    glActiveTexture(GL_TEXTURE1);
    glBindTexture(GL_TEXTURE_2D, texture);
    glActiveTexture(GL_TEXTURE0);
    glUniform1i(g_show_cursor, 1);
    glEnable(GL_BLEND);
    glBlendFunc(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
    glDrawArrays(GL_TRIANGLES, 0, 6);
    glDisable(GL_BLEND);
    glUniform1i(g_show_cursor, 0);
}
