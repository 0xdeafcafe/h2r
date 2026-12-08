// The Quest app's picture, on the laptop: the floating screen drawn per
// eye with the app's own matrices (../app/src/main/cpp/xrmath.c), from one
// frame of the game's side-by-side eye stream. A CPU rasteriser stands in
// for GL; the geometry, the per-eye half and the texture flip are the app's.
//
//   questsim <frame.ppm> <out.ppm> [head_yaw_deg] [head_pitch_deg] [stream.h264]
//
// The output is the two eye images side by side (left eye left), each the
// size of one eye's swapchain image over two, over a grey "room".
//
// With the Annex-B stream the frame was decoded from, its first render
// record (the app's record.c) decides the picture, as xr.c does: an
// immersive one (mode 1) shows what each eye's swapchain image gets, the
// record's rect blitted over the whole eye (no screen, no head yaw: the
// compositor places it with the record's poses, printed); a floating one,
// or none, is the screen as before.
#include <math.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "../app/src/main/cpp/pose.h"
#include "../app/src/main/cpp/record.h"
#include "../app/src/main/cpp/xrmath.h"

// Quest 3's per-eye fields of view (radians), left eye; the right eye
// mirrors left/right. The app reads the real ones from xrLocateViews.
static const float FOV_L[4] = {-0.942478f, 0.698132f, 0.733038f, -0.837758f};
static const float EYE_HALF_IPD = 0.032f;
static const float SCREEN_DISTANCE = 2.4f, SCREEN_WIDTH = 3.36f; // xr.c
static const int EYE_W = 840, EYE_H = 880;

static unsigned char *read_ppm(const char *path, int *w, int *h) {
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    int max;
    if (fscanf(f, "P6 %d %d %d", w, h, &max) != 3) return NULL;
    fgetc(f);
    unsigned char *px = malloc((size_t)*w * *h * 3);
    if (fread(px, 3, (size_t)*w * *h, f) != (size_t)*w * *h) return NULL;
    fclose(f);
    return px;
}

static void quat_yaw_pitch(float yaw, float pitch, float q[4]) {
    // yaw about +Y then pitch about +X (OpenXR: -Z forward, +Y up)
    float cy = cosf(yaw / 2), sy = sinf(yaw / 2), cp = cosf(pitch / 2), sp = sinf(pitch / 2);
    q[0] = cy * sp;
    q[1] = sy * cp;
    q[2] = -sy * sp;
    q[3] = cy * cp;
}

static void rotate(const float q[4], const float v[3], float out[3]) {
    mat4 m;
    float zero[3] = {0, 0, 0};
    xm_pose_model(zero, q, m);
    for (int r = 0; r < 3; r++)
        out[r] = m[r] * v[0] + m[4 + r] * v[1] + m[8 + r] * v[2];
}

static void draw_eye(unsigned char *out, int stride, int x0, const mat4 mvp,
                     const unsigned char *frame, int fw, int fh, float half) {
    // quad corners: pos (+-0.5) and uv, two triangles as the app's
    static const float v[6][4] = {{-0.5f, -0.5f, 0, 0}, {0.5f, -0.5f, 1, 0}, {0.5f, 0.5f, 1, 1},
                                  {-0.5f, -0.5f, 0, 0}, {0.5f, 0.5f, 1, 1}, {-0.5f, 0.5f, 0, 1}};
    for (int t = 0; t < 2; t++) {
        float sx[3], sy[3], iw[3], u[3], vv[3];
        for (int k = 0; k < 3; k++) {
            const float *p = v[t * 3 + k];
            float c[4];
            for (int r = 0; r < 4; r++)
                c[r] = mvp[r] * p[0] + mvp[4 + r] * p[1] + mvp[12 + r];
            if (c[3] <= 0.01f) return; // behind the eye
            iw[k] = 1 / c[3];
            sx[k] = (c[0] * iw[k] * 0.5f + 0.5f) * EYE_W;
            sy[k] = (1 - (c[1] * iw[k] * 0.5f + 0.5f)) * EYE_H;
            u[k] = p[2] * iw[k];
            vv[k] = p[3] * iw[k];
        }
        float area = (sx[1] - sx[0]) * (sy[2] - sy[0]) - (sx[2] - sx[0]) * (sy[1] - sy[0]);
        if (fabsf(area) < 1e-6f) continue;
        int minx = (int)fmaxf(0, floorf(fminf(sx[0], fminf(sx[1], sx[2]))));
        int maxx = (int)fminf(EYE_W - 1, ceilf(fmaxf(sx[0], fmaxf(sx[1], sx[2]))));
        int miny = (int)fmaxf(0, floorf(fminf(sy[0], fminf(sy[1], sy[2]))));
        int maxy = (int)fminf(EYE_H - 1, ceilf(fmaxf(sy[0], fmaxf(sy[1], sy[2]))));
        for (int y = miny; y <= maxy; y++)
            for (int x = minx; x <= maxx; x++) {
                float px = x + 0.5f, py = y + 0.5f;
                float b0 = ((sx[1] - px) * (sy[2] - py) - (sx[2] - px) * (sy[1] - py)) / area;
                float b1 = ((sx[2] - px) * (sy[0] - py) - (sx[0] - px) * (sy[2] - py)) / area;
                float b2 = 1 - b0 - b1;
                if (b0 < 0 || b1 < 0 || b2 < 0) continue;
                float w = b0 * iw[0] + b1 * iw[1] + b2 * iw[2];
                float uu = (b0 * u[0] + b1 * u[1] + b2 * u[2]) / w;
                float vq = (b0 * vv[0] + b1 * vv[1] + b2 * vv[2]) / w;
                // the shader: u into this eye's half; the SurfaceTexture
                // matrix flips v (image rows run top down)
                float tu = half + uu * 0.5f, tv = 1 - vq;
                int fx = (int)fminf(fw - 1, tu * fw), fy = (int)fminf(fh - 1, tv * fh);
                memcpy(out + ((size_t)y * stride + x0 + x) * 3, frame + ((size_t)fy * fw + fx) * 3, 3);
            }
    }
}

static unsigned char *read_all(const char *path, size_t *n) {
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    fseek(f, 0, SEEK_END);
    long len = ftell(f);
    fseek(f, 0, SEEK_SET);
    unsigned char *buf = malloc((size_t)len);
    if (!buf || fread(buf, 1, (size_t)len, f) != (size_t)len) return NULL;
    fclose(f);
    *n = (size_t)len;
    return buf;
}

/// xr.c's gl_blit_eye on the CPU: the record's rect of the picture over
/// the whole eye image, scaled (the shader's linear filter is a nearest
/// here). Rect y runs from the picture's top. The picture is un-warped with
/// the record's foveation, as the shader does, and the eye's inset (inset
/// foveation) is blended over its centre by record_inset_weight.
static void blit_eye(unsigned char *out, int stride, int x0, const unsigned char *frame,
                     int fw, int fh, const uint16_t rect[4], const struct fov_axis fov[2],
                     const struct eye_inset *inset) {
    for (int y = 0; y < EYE_H; y++)
        for (int x = 0; x < EYE_W; x++) {
            float tu = (x + 0.5f) / EYE_W, tv = (y + 0.5f) / EYE_H;
            float u = record_fov_forward(&fov[0], 2.0f * tu - 1.0f) * 0.5f + 0.5f;
            float v = record_fov_forward(&fov[1], 2.0f * tv - 1.0f) * 0.5f + 0.5f;
            int fx = rect[0] + (int)(u * rect[2]);
            int fy = rect[1] + (int)(v * rect[3]);
            if (fx >= fw) fx = fw - 1;
            if (fy >= fh) fy = fh - 1;
            unsigned char *px = out + ((size_t)y * stride + x0 + x) * 3;
            memcpy(px, frame + ((size_t)fy * fw + fx) * 3, 3);
            float w = record_inset_weight(inset, tu, tv);
            if (w <= 0.0f)
                continue;
            float s = (tu - inset->win[0]) / (inset->win[1] - inset->win[0]);
            float t = (tv - inset->win[2]) / (inset->win[3] - inset->win[2]);
            int ix = (int)((inset->rect[0] + s * (inset->rect[1] - inset->rect[0])) * fw);
            int iy = (int)((inset->rect[2] + t * (inset->rect[3] - inset->rect[2])) * fh);
            if (ix >= fw) ix = fw - 1;
            if (iy >= fh) iy = fh - 1;
            const unsigned char *in = frame + ((size_t)iy * fw + ix) * 3;
            for (int c = 0; c < 3; c++)
                px[c] = (unsigned char)(px[c] + (in[c] - px[c]) * w + 0.5f);
        }
}

/// `questsim hands`: the immersive post's body for a sample with both hands
/// tracked, the right trigger half pulled and A pressed, as the app writes it.
static int print_hands(void) {
    struct h2_immersive s = {0};
    s.head_q[3] = 1;
    s.eye_q[0][3] = s.eye_q[1][3] = 1;
    s.hands[0] = (struct h2_hand){.grip_q = {0, 0, 0, 1}, .grip_p = {-0.2f, 1.1f, -0.3f},
        .aim_q = {0, 0, 0, 1}, .aim_p = {-0.2f, 1.1f, -0.3f}, .ok = 3};
    s.hands[1] = (struct h2_hand){.grip_q = {0, 0, 0, 1}, .grip_p = {0.2f, 1.1f, -0.3f},
        .aim_q = {0, 0, 0, 1}, .aim_p = {0.2f, 1.1f, -0.3f}, .v = {0, 0, -0.5f}, .ok = 3};
    struct pad_state st = {0};
    struct pad_in in = {.a = true, .rt = 0.5f, .ly = 1};
    pad_step(&st, &in, 0, &s.pad);
    char body[2048];
    if (pose_json(&s, body, sizeof body) < 0) return 1;
    puts(body);
    return 0;
}

int main(int argc, char **argv) {
    if (argc == 2 && strcmp(argv[1], "hands") == 0)
        return print_hands();
    if (argc < 3) {
        fprintf(stderr, "usage: questsim <frame.ppm> <out.ppm> [yaw_deg] [pitch_deg]\n");
        return 2;
    }
    int fw, fh;
    unsigned char *frame = read_ppm(argv[1], &fw, &fh);
    if (!frame) { fprintf(stderr, "can't read %s\n", argv[1]); return 1; }
    float yaw = argc > 3 ? atof(argv[3]) * (float)M_PI / 180 : 0;
    float pitch = argc > 4 ? atof(argv[4]) * (float)M_PI / 180 : 0;

    // the screen as screen_ahead places it at the first pose (yaw 0)
    float screen_pos[3] = {0, 1.6f, -SCREEN_DISTANCE}, screen_quat[4] = {0, 0, 0, 1};
    float screen_h = SCREEN_WIDTH * (float)fh / (float)fw; // xr.c: the frame's aspect

    struct render_record rec = {0};
    bool have_rec = false;
    unsigned char *stream_bytes = NULL;
    size_t stream_len = 0;
    if (argc > 5) {
        unsigned char *stream = read_all(argv[5], &stream_len);
        size_t n = stream_len;
        stream_bytes = stream;
        have_rec = stream && record_parse(stream, n, &rec);
        if (have_rec)
            fprintf(stderr, "record: mode %u epoch %u frame %llu pose %llu\n", rec.mode, rec.epoch,
                    (unsigned long long)rec.frame_id, (unsigned long long)rec.pose_id);
        else
            fprintf(stderr, "no render record in %s (floating)\n", argv[5]);
    }
    bool immersive = have_rec && rec.mode == 1;

    int W = EYE_W * 2;
    unsigned char *out = malloc((size_t)W * EYE_H * 3);
    memset(out, 60, (size_t)W * EYE_H * 3);
    float head[4];
    quat_yaw_pitch(yaw, pitch, head);
    struct fov_axis fov[2];
    for (int a = 0; a < 2; a++)
        record_fov_axis(rec.fov_scale[a], rec.fov_centre, rec.fov_edge_ratio, &fov[a]);
    for (int e = 0; e < 2 && immersive; e++) {
        struct eye_inset inset;
        record_eye_inset(&rec, e, (unsigned)fw, (unsigned)fh, &inset);
        blit_eye(out, W, e * EYE_W, frame, fw, fh, rec.rect[e], fov, &inset);
        fprintf(stderr, "eye %d: rect %u,%u %ux%u  pos %.3f %.3f %.3f  fov %.3f %.3f %.3f %.3f\n", e,
                rec.rect[e][0], rec.rect[e][1], rec.rect[e][2], rec.rect[e][3], rec.eye[e].pose.pos[0],
                rec.eye[e].pose.pos[1], rec.eye[e].pose.pos[2], rec.eye[e].fov[0], rec.eye[e].fov[1],
                rec.eye[e].fov[2], rec.eye[e].fov[3]);
    }
    for (int e = 0; e < 2 && !immersive; e++) {
        float off[3] = {e == 0 ? -EYE_HALF_IPD : EYE_HALF_IPD, 0, 0}, d[3];
        rotate(head, off, d);
        float pos[3] = {d[0], 1.6f + d[1], d[2]};
        float fov[4] = {FOV_L[0], FOV_L[1], FOV_L[2], FOV_L[3]};
        if (e == 1) { fov[0] = -FOV_L[1]; fov[1] = -FOV_L[0]; }
        mat4 mvp;
        xm_screen_mvp(pos, head, fov, 0.05f, 100.0f, screen_pos, screen_quat, SCREEN_WIDTH,
                      screen_h, mvp);
        draw_eye(out, W, e * EYE_W, mvp, frame, fw, fh, e == 0 ? 0.0f : 0.5f);
    }
    // The HUD layer, when the record's flag says the stream carries one:
    // the first unit's payload (a key unit's is the whole HUD) through the
    // app's canvas, written beside the eye images as <out>-hud.pam (RGBA,
    // premultiplied as the headset's swapchain holds it). The quad itself
    // is the headset's: VIEW space, 1.6 x 1.2 m, 2 m ahead (xr.c).
    if (have_rec && (rec.flags & RECORD_FLAG_HUD) && stream_bytes) {
        size_t pn = 0;
        uint8_t *payload = record_hud_payload(stream_bytes, stream_len, &pn);
        struct hud_canvas *canvas = calloc(1, sizeof *canvas);
        if (payload && canvas && hud_apply(canvas, payload, pn)) {
            char path[1024];
            size_t base = strlen(argv[2]);
            if (base > 4 && strcmp(argv[2] + base - 4, ".ppm") == 0)
                base -= 4;
            snprintf(path, sizeof path, "%.*s-hud.pam", (int)base, argv[2]);
            FILE *hf = fopen(path, "wb");
            if (hf) {
                fprintf(hf, "P7\nWIDTH %d\nHEIGHT %d\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
                        HUD_W, HUD_H);
                fwrite(canvas->px, 4, (size_t)HUD_W * HUD_H, hf);
                fclose(hf);
                fprintf(stderr, "hud: %s, quad 1.6 x 1.2 m at (0, 0, -2) in VIEW space\n", path);
            }
        } else {
            fprintf(stderr, "hud: flag set but no usable payload in %s\n", argv[5]);
        }
        free(payload);
        free(canvas);
    }
    FILE *f = fopen(argv[2], "wb");
    fprintf(f, "P6 %d %d 255\n", W, EYE_H);
    fwrite(out, 3, (size_t)W * EYE_H, f);
    fclose(f);
    return 0;
}
