// The GL side: an ES3 context for OpenXR, one external texture the
// decoder renders into, and the floating screen - a world-space quad
// each eye looks at through its own view-projection, sampling its own
// half of the side-by-side frame.
#include "h2quest.h"

#include <EGL/egl.h>
#include <GLES2/gl2ext.h> // the OES external-texture pieces
#include <string.h>

static EGLDisplay g_display;
static EGLContext g_context;
static EGLSurface g_surface;

static GLuint g_program;
static GLuint g_vao, g_vbo;
static GLint g_mvp, g_model, g_tex, g_half;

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
    "precision mediump float;\n"
    "in vec2 vUv;\n"
    "uniform samplerExternalOES uTex;\n"
    "uniform mat4 uTexMatrix;\n"
    "uniform vec2 uHalf;\n"
    "out vec4 o;\n"
    "void main() {\n"
    "  vec2 t = (uTexMatrix * vec4(vUv, 0.0, 1.0)).xy;\n"
    "  o = texture(uTex, vec2(mix(uHalf.x, uHalf.y, t.x), t.y));\n"
    "}\n";

// Minimal column-major mat4 helpers; the array layout is OpenGL's.
typedef float mat4[16];

static void mat_identity(mat4 m) { memset(m, 0, sizeof(mat4)); m[0] = m[5] = m[10] = m[15] = 1.0f; }

static void mat_mul(const mat4 a, const mat4 b, mat4 out) {
    for (int c = 0; c < 4; c++)
        for (int r = 0; r < 4; r++) {
            float v = 0;
            for (int k = 0; k < 4; k++)
                v += a[k * 4 + r] * b[c * 4 + k];
            out[c * 4 + r] = v;
        }
}

/// The OpenXR projection for a view's fov, [0,1] depth like the spec.
void gl_proj(float l, float r, float t, float b, float n, float f, mat4 out) {
    memset(out, 0, sizeof(mat4));
    out[0] = 2 * n / (r - l);
    out[5] = 2 * n / (t - b);
    out[8] = (r + l) / (r - l);
    out[9] = (t + b) / (t - b);
    out[10] = f / (n - f);
    out[11] = -1;
    out[14] = f * n / (n - f);
}

/// A pose (x,y,z + x,y,z,w quaternion) as its model matrix.
void gl_pose_model(const float pos[3], const float quat[4], mat4 out) {
    float x = quat[0], y = quat[1], z = quat[2], w = quat[3];
    out[0] = 1 - 2 * (y * y + z * z);
    out[1] = 2 * (x * y + w * z);
    out[2] = 2 * (x * z - w * y);
    out[3] = 0;
    out[4] = 2 * (x * y - w * z);
    out[5] = 1 - 2 * (x * x + z * z);
    out[6] = 2 * (y * z + w * x);
    out[7] = 0;
    out[8] = 2 * (x * z + w * y);
    out[9] = 2 * (y * z - w * x);
    out[10] = 1 - 2 * (x * x + y * y);
    out[11] = 0;
    out[12] = pos[0];
    out[13] = pos[1];
    out[14] = pos[2];
    out[15] = 1;
}

/// The view matrix of a camera pose: the inverse of its model (rigid).
void gl_pose_view(const float pos[3], const float quat[4], mat4 out) {
    float x = quat[0], y = quat[1], z = quat[2], w = quat[3];
    float r[9] = {
        1 - 2 * (y * y + z * z), 2 * (x * y + w * z), 2 * (x * z - w * y),
        2 * (x * y - w * z), 1 - 2 * (x * x + z * z), 2 * (y * z + w * x),
        2 * (x * z + w * y), 2 * (y * z - w * x), 1 - 2 * (x * x + y * y)};
    // transpose (inverse rotation)
    float rt[9] = {r[0], r[3], r[6], r[1], r[4], r[7], r[2], r[5], r[8]};
    float t[3] = {
        -(rt[0] * pos[0] + rt[1] * pos[1] + rt[2] * pos[2]),
        -(rt[3] * pos[0] + rt[4] * pos[1] + rt[5] * pos[2]),
        -(rt[6] * pos[0] + rt[7] * pos[1] + rt[8] * pos[2])};
    out[0] = rt[0]; out[1] = rt[3]; out[2] = rt[6]; out[3] = 0;
    out[4] = rt[1]; out[5] = rt[4]; out[6] = rt[7]; out[7] = 0;
    out[8] = rt[2]; out[9] = rt[5]; out[10] = rt[8]; out[11] = 0;
    out[12] = t[0]; out[13] = t[1]; out[14] = t[2]; out[15] = 1;
}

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
    g_half = glGetUniformLocation(g_program, "uHalf");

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

EGLDisplay gl_display(void) { return g_display; }
EGLContext gl_context(void) { return g_context; }
GLuint gl_texture(void) { return g_external; }
void gl_use_program(void) { glUseProgram(g_program); }

/// One eye's pass into `viewport`: the screen quad through this view's
/// projection, sampling `half` (0 or 0.5) of the frame. `size` is the
/// swapchain image's.
void gl_draw_eye(const int32_t viewport[4], const float pos[3],
                 const float quat[4], const float fov[4], float near_z,
                 float far_z, const float screen_pos[3],
                 const float screen_quat[4], float width, float height,
                 float half, const float tex_matrix[16]) {
    glViewport(viewport[0], viewport[1], (GLsizei)viewport[2], (GLsizei)viewport[3]);

    mat4 proj, view, vp, model, scaled, scale, mvp, identity;
    gl_proj(fov[0], fov[1], fov[2], fov[3], near_z, far_z, proj);
    gl_pose_view(pos, quat, view);
    mat_mul(proj, view, vp);
    gl_pose_model(screen_pos, screen_quat, model);
    mat_identity(scale);
    scale[0] = width;
    scale[5] = height;
    mat_mul(model, scale, scaled);
    mat_mul(vp, scaled, mvp);
    mat_identity(identity);

    glUniformMatrix4fv(g_mvp, 1, GL_FALSE, mvp);
    glUniformMatrix4fv(g_model, 1, GL_FALSE, identity);
    glUniformMatrix4fv(g_tex, 1, GL_FALSE, tex_matrix);
    glUniform2f(g_half, half, half + 0.5f);
    glDrawArrays(GL_TRIANGLES, 0, 6);
}
