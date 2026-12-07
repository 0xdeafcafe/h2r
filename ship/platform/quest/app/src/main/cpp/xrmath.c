#include "xrmath.h"

#include <math.h>
#include <stdbool.h>
#include <string.h>

void mat_identity(mat4 m) {
    memset(m, 0, sizeof(mat4));
    m[0] = m[5] = m[10] = m[15] = 1.0f;
}

void mat_mul(const mat4 a, const mat4 b, mat4 out) {
    mat4 r;
    for (int c = 0; c < 4; c++)
        for (int row = 0; row < 4; row++) {
            float v = 0;
            for (int k = 0; k < 4; k++)
                v += a[k * 4 + row] * b[c * 4 + k];
            r[c * 4 + row] = v;
        }
    memcpy(out, r, sizeof(mat4));
}

void xm_proj(float left, float right, float up, float down, float near_z,
             float far_z, mat4 out) {
    // OpenXR gives angles; the frustum wants their tangents.
    float l = tanf(left), r = tanf(right), u = tanf(up), d = tanf(down);
    float w = r - l, h = u - d;
    memset(out, 0, sizeof(mat4));
    out[0] = 2 / w;
    out[5] = 2 / h;
    out[8] = (r + l) / w;
    out[9] = (u + d) / h;
    out[10] = -(far_z + near_z) / (far_z - near_z);
    out[11] = -1;
    out[14] = -2 * far_z * near_z / (far_z - near_z);
}

void xm_pose_model(const float pos[3], const float quat[4], mat4 out) {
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

void xm_pose_view(const float pos[3], const float quat[4], mat4 out) {
    mat4 m;
    xm_pose_model(pos, quat, m);
    // rigid inverse: transpose the rotation, rotate the negated position
    float t[3] = {-(m[0] * pos[0] + m[1] * pos[1] + m[2] * pos[2]),
                  -(m[4] * pos[0] + m[5] * pos[1] + m[6] * pos[2]),
                  -(m[8] * pos[0] + m[9] * pos[1] + m[10] * pos[2])};
    out[0] = m[0]; out[1] = m[4]; out[2] = m[8]; out[3] = 0;
    out[4] = m[1]; out[5] = m[5]; out[6] = m[9]; out[7] = 0;
    out[8] = m[2]; out[9] = m[6]; out[10] = m[10]; out[11] = 0;
    out[12] = t[0]; out[13] = t[1]; out[14] = t[2]; out[15] = 1;
}

void xm_screen_ahead(const float view_pos[3], const float view_quat[4],
                     float distance, float screen_pos[3], float screen_quat[4]) {
    mat4 view_model;
    xm_pose_model(view_pos, view_quat, view_model);
    // The negative third column is the view's -Z forward. If looking
    // straight up or down, use the horizontal right axis for heading.
    float fx = -view_model[8], fz = -view_model[10];
    float yaw = hypotf(fx, fz) > 1e-5f
        ? atan2f(-fx, -fz)
        : atan2f(-view_model[2], view_model[0]);
    screen_pos[0] = view_pos[0] - sinf(yaw) * distance;
    screen_pos[1] = view_pos[1];
    screen_pos[2] = view_pos[2] - cosf(yaw) * distance;
    screen_quat[0] = 0;
    screen_quat[1] = sinf(yaw * 0.5f);
    screen_quat[2] = 0;
    screen_quat[3] = cosf(yaw * 0.5f);
}

void xm_screen_mvp(const float eye_pos[3], const float eye_quat[4],
                   const float fov[4], float near_z, float far_z,
                   const float screen_pos[3], const float screen_quat[4],
                   float width, float height, mat4 out) {
    mat4 proj, view, model, scale;
    xm_proj(fov[0], fov[1], fov[2], fov[3], near_z, far_z, proj);
    xm_pose_view(eye_pos, eye_quat, view);
    xm_pose_model(screen_pos, screen_quat, model);
    mat_identity(scale);
    scale[0] = width;
    scale[5] = height;
    mat_mul(model, scale, model);
    mat_mul(view, model, model);
    mat_mul(proj, model, out);
}

void xm_panel_ray(const float aim_p[3], const float aim_q[4],
                  const float spos[3], const float squat[4], float w, float h,
                  float a[3], float b[3], float hit[3], bool *on_panel,
                  float uv[2]) {
    *on_panel = false;
    uv[0] = uv[1] = 0;
    mat4 aim, scr;
    xm_pose_model(aim_p, aim_q, aim);
    xm_pose_model(spos, squat, scr);
    float d[3] = {-aim[8], -aim[9], -aim[10]};
    float n[3] = {scr[8], scr[9], scr[10]};
    float denom = d[0] * n[0] + d[1] * n[1] + d[2] * n[2];
    float len = 1.5f;
    for (int i = 0; i < 3; i++) hit[i] = aim_p[i];
    if (denom < -1e-6f) {
        float numer = 0;
        for (int i = 0; i < 3; i++) numer += (spos[i] - aim_p[i]) * n[i];
        float t = numer / denom;
        if (isfinite(t) && t > 0) {
            len = t < 6.0f ? t : 6.0f;
            float x = 0, y = 0;
            for (int i = 0; i < 3; i++) {
                hit[i] = aim_p[i] + d[i] * t;
                x += (hit[i] - spos[i]) * scr[i];
                y += (hit[i] - spos[i]) * scr[4 + i];
            }
            uv[0] = 0.5f + x / w;
            uv[1] = 0.5f - y / h;
            *on_panel = fabsf(x) <= w * 0.5f && fabsf(y) <= h * 0.5f;
        }
    }
    for (int i = 0; i < 3; i++) {
        a[i] = aim_p[i];
        b[i] = aim_p[i] + d[i] * len;
    }
}
