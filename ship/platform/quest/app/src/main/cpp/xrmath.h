// The floating screen's matrices, free of GL and OpenXR so the laptop
// simulator (ship/platform/quest/sim) runs the very same code the headset does.
#pragma once

#include <stdbool.h>

typedef float mat4[16]; // column-major, OpenGL's layout

void mat_identity(mat4 m);
void mat_mul(const mat4 a, const mat4 b, mat4 out);
/// The projection for an OpenXR view's field of view: the four angles in
/// radians (left and down negative), GL clip depth [-1, 1].
void xm_proj(float left, float right, float up, float down, float near_z,
             float far_z, mat4 out);
/// A pose (position + x,y,z,w quaternion) as its model matrix.
void xm_pose_model(const float pos[3], const float quat[4], mat4 out);
/// The view matrix of a camera pose: the inverse of its model.
void xm_pose_view(const float pos[3], const float quat[4], mat4 out);
/// Place a level screen at `distance` along the view's horizontal forward
/// direction (OpenXR -Z), with its front and local right facing the viewer.
void xm_screen_ahead(const float view_pos[3], const float view_quat[4],
                     float distance, float screen_pos[3], float screen_quat[4]);
/// The screen quad's model-view-projection for one eye: the unit quad
/// (corners at +-0.5) scaled to `width` x `height` metres at the screen's
/// pose, seen through the eye's pose and field of view.
void xm_screen_mvp(const float eye_pos[3], const float eye_quat[4],
                   const float fov[4], float near_z, float far_z,
                   const float screen_pos[3], const float screen_quat[4],
                   float width, float height, mat4 out);
/// A controller's aim ray (`aim_p`, `aim_q`, along its -Z) against the panel
/// at (`spos`, `squat`) of `w` x `h` metres, the panel's front being its +Z.
/// Fills `a` (the ray's start), `b` (where the laser ends: the panel's plane,
/// at most 6 m out, or 1.5 m when the ray points away) and `hit` (on the
/// plane). `*on_panel` is whether the hit is inside the panel; `uv` is the
/// place in the frame, 0..1 from the top left: the position the game
/// computes for the same ray (menu_panel.rs `Panel::hit`).
void xm_panel_ray(const float aim_p[3], const float aim_q[4],
                  const float spos[3], const float squat[4], float w, float h,
                  float a[3], float b[3], float hit[3], bool *on_panel,
                  float uv[2]);
