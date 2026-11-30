// The Settings home's scene (docs/live/web/xdash.md, "The Settings screen"),
// as the retail Settings3 scene lays it out (settings3.xip default.xap; the
// level in x_settings3.xap, theSettingsMenu): the pod cluster, the panel,
// its title, six bars and their words, the meta tab and its word, the
// scroll arrows, the B and A pods, in the file's order, at the world place
// of the retail level (its Inline has no transform). The row icons are
// slice 2's. Numbers only (THIRD_PARTIES.md); the settings design's
// construction.md has each node's line.

import type { Group } from "./layout";
import type { Viewpoint } from "./scene";
import { WALL, type Shell } from "./wall";

/** The retail Settings home level (x_settings3.xap theSettingsMenu): its
 * viewpoint (theSettingsViewpoint, :3940-3946) and shell (:3928-3937). */
export const SETTINGS_LEVEL = {
  viewpoint: {
    position: [123.300003, -0.918, -152.600006],
    orientation: [0.1303, -0.9914, -0.007829, -0.1211],
    fov: 1.287,
  } satisfies Viewpoint,
  /** The shell: scale 75 at (123.2, 1.041, -190.3), swaying with
   * theSettingsWaver, the main menu's wall's (the same Inner_cell). */
  shell: { ...WALL, scale: 75, centre: [123.199997, 1.041, -190.300003] } satisfies Shell,
} as const;

/** The six bars, top to bottom: MenuButtons' children in file order (the
 * script's children[i]), and the word over each (MenuText's children). */
export const SETTINGS_BARS = ["S_Home_menubutton_04", "S_Home_menubutton_02", "S_Home_menubutton_03", "S_Home_menubutton_01", "S_Home_menubutton_07", "S_Home_menubutton_06"] as const;
export const SETTINGS_WORDS = ["S_Home_text_01", "S_Home_text_02", "S_Home_text_03", "S_Home_text_04", "S_Home_text_05", "S_Home_text_06"] as const;

/** How this screen's Text nodes are drawn against the retail capture
 * (retail-web-settings.png; the owner's choice, the settings design Q2):
 * the cap height times `k`, the width a further `wide`, the baseline lifted
 * `lift` of the node's em. Measured with the replica's faces through the
 * level's viewpoint at the capture's size, no drift
 * (docs/live/web/notes/2026-11-30-xdash-settings.md). [capture] */
export const SETTINGS_TEXT_FIT: Record<string, { k: number; wide: number; lift: number }> = {
  S_Home_text_games: { k: 1.27, wide: 1.18, lift: 0.41 },
  metaPanel: { k: 1.1, wide: 1.41, lift: 0 },
  ...Object.fromEntries(SETTINGS_WORDS.map((w) => [w, { k: 1.1, wide: 1.29, lift: 0.15 }])),
};

/** The scene, in the file's order. */
export const SETTINGS_SCENE: Group = { name: "Settings3", kids: [
  { name: "orb_and_arm", t: [119.6, 5.558, -180.8], kids: [
      { name: "S_Home_podsocket_outer", t: [-12.85, -4.989, -10.46], r: [0.8629, -0.3574, 0.3574, -1.718], s: 0.4485, kids: [
          { geo: "S_Home_podsocket_outer", mat: "FlatSrfc/PodParts" },
      ] },
      { name: "S_Home_Arm_02", t: [-6.863, -9.317, -5.357], r: [0, 1, 0, -0.8814], s: [1.33, 1, 1], kids: [
          { geo: "S_Home_Arm_02", mat: "Cell_Light" },
      ] },
      { name: "S_Home_Arm_01", t: [-6.863, -7.967, -5.357], r: [0, 1, 0, -0.8814], s: [1.33, 1, 1], kids: [
          { geo: "S_Home_Arm_01", mat: "Cell_Light" },
      ] },
      { name: "S_Home_tube_attachment_03", t: [-8.01, -21.32, 0.1478], r: [-0.7798, 0.5946, 0.1961, -3.607], s: 0.427, kids: [
          { name: "S_Home_GameModule_142", t: [-2.746, -1.8, 22.65], r: [0, 1, 0, -0.1309], kids: [
              { geo: "S_Home_GameModule_142", mat: "CellEgg/Parts" },
          ] },
      ] },
      { name: "S_Home_pod_shell_01", t: [-12.27, -5.05, -0.3981], r: [-1, 0, 0, -1.571], s: 1.14, kids: [
          { geo: "S_Home_pod_shell_01", mat: "FlatSrfc/PodParts" },
      ] },
      { name: "S_Home_tube_attachment_02", t: [-8.589, 10.23, -0.04446], r: [-0.7657, -0.5991, 0.2342, -2.643], s: 0.427, kids: [
          { name: "S_Home_GameModule_144", t: [-2.746, -1.8, 22.65], r: [0, 1, 0, -0.1309], kids: [
              { geo: "S_Home_GameModule_144", mat: "CellEgg/Parts" },
          ] },
      ] },
      { name: "S_Home_podsocket_inner", t: [-12.85, -4.989, -10.46], r: [0.8629, -0.3574, 0.3574, -1.718], s: 0.4485, kids: [
          { geo: "S_Home_podsocket_inner", mat: "FlatSrfc/PodParts" },
      ] },
      { name: "S_Home_tube_attachment_01", t: [-11.6, 10.56, 1.059], r: [-0.7163, -0.6548, 0.2413, -2.637], s: 0.427, kids: [
          { name: "S_Home_GameModule_140", t: [-2.746, -1.8, 22.65], r: [0, 1, 0, -0.1309], kids: [
              { geo: "S_Home_GameModule_140", mat: "CellEgg/Parts" },
          ] },
      ] },
      { name: "S_Home_pod_support_01", t: [-20.98, -9.615, -9.773], r: [0, 0, 1, -2.356], s: 0.4485, kids: [
          { geo: "S_Home_pod_support_01", mat: "FlatSrfc/PodParts" },
      ] },
      { name: "S_Home_pod_support_04", t: [-7.639, 3.723, -9.773], r: [0.3827, -0.9239, 0, -3.142], s: 0.4485, kids: [
          { geo: "S_Home_pod_support_04", mat: "FlatSrfc/PodParts" },
      ] },
      { name: "S_Home_tube_03", t: [-7.393, -18.15, 9.665], r: [-1, 0, 0, -1.571], kids: [
          { geo: "S_Home_tube_03", mat: "Tubes" },
      ] },
      { name: "S_Home_tube_04", t: [-8.033, -18.15, 9.665], r: [-1, 0, 0, -1.571], kids: [
          { geo: "S_Home_tube_04", mat: "Tubes" },
      ] },
      { name: "S_Home_pod_support_03", t: [-20.98, 0.33, -9.773], r: [-0.9239, 0.3827, 0, -3.142], s: 0.4485, kids: [
          { geo: "S_Home_pod_support_03", mat: "FlatSrfc/PodParts" },
      ] },
      { name: "S_Home_pod_support_02", t: [-7.639, -13.01, -9.773], r: [0, 0, 1, -0.7854], s: 0.4485, kids: [
          { geo: "S_Home_pod_support_02", mat: "FlatSrfc/PodParts" },
      ] },
      { name: "S_Home_Arm_03", t: [7.427, -7.057, 5.76], r: [-0.1134, 0.9913, 0.06614, -0.6774], kids: [
          { geo: "S_Home_Arm_03", mat: "Cell_Light" },
      ] },
      { name: "S_Home_tube_01", t: [-4.253, 3.625, 4.327], kids: [
          { geo: "S_Home_tube_01", mat: "Tubes" },
      ] },
      { name: "S_Home_tube_02", t: [-1.86, 3.625, 5.274], kids: [
          { geo: "S_Home_tube_02", mat: "Tubes" },
      ] },
      { name: "S_Home_Arm_04", t: [18.12, -7.862, 16.47], r: [-1, 0, -0.004363, -3.142], kids: [
          { geo: "S_Home_Arm_04", mat: "Cell_Light" },
      ] },
      { name: "S_Home_Arm_05", t: [18.12, -7.862, 16.47], r: [-1, 0, -0.004363, -3.142], kids: [
          { geo: "S_Home_Arm_05", mat: "Cell_Light" },
      ] },
      { name: "S_Home_Arm_06", t: [9.431, -6.962, 9.358], r: [0, 1, 0, -1.51], kids: [
          { geo: "S_Home_Arm_06", mat: "Cell_Light" },
      ] },
  ] },
  { name: "videoPodModel", t: [119.6, 5.558, -180.8], kids: [
      { name: "S_Home_videopod", t: [-12.68, -5.46, -0.809], r: [0, 1, 0, -1.571], s: 1.027, kids: [
          { geo: "S_Home_videopod", mat: "FlatSrfc/PodParts" },
      ] },
  ] },
  { name: "S_Home_panel_backing", t: [132.5, -4.199, -166.6], r: [-0.5774, -0.5774, 0.5774, -4.189], kids: [
      { geo: "S_Home_panel_backing", mat: "PanelBacking_01" },
  ] },
  { name: "S_Home_panel_header", t: [118.4, 4.422, -166.3], r: [1, 0, 0, -1.571], kids: [
      { geo: "S_Home_panel_header", mat: "FlatSurfaces" },
  ] },
  { name: "S_Home_panel_meta", t: [127.7, -8.424, -166.2], r: [1, 0, 0, -1.571], kids: [
      { geo: "S_Home_panel_meta", mat: "FlatSurfaces" },
  ] },
  { name: "S_Home_panel_support_02", t: [132.6, -4.199, -166.5], r: [-0.5774, -0.5774, 0.5774, -4.189], kids: [
      { geo: "S_Home_panel_support_02", mat: "FlatSurfaces" },
  ] },
  { name: "S_Home_panel_support_03", t: [123, -6.064, -166.5], r: [1, 0, 0, -1.571], kids: [
      { geo: "S_Home_panel_support_03", mat: "FlatSurfaces" },
  ] },
  { name: "S_Home_text_games", t: [118.9, 4.95, -165.6], s: 1.3, kids: [
      { geo: "text:heading:SETTINGS", mat: "NavType" },
  ] },
  { name: "MenuButtons", kids: [
      { name: "S_Home_menubutton_04", t: [127.5, 3.131, -166.3], r: [-1, 0, 0, -1.571], kids: [
          { geo: "S_Home_menubutton_04", mat: "GameHilite" },
      ] },
      { name: "S_Home_menubutton_02", t: [127.5, 1.704, -166.3], r: [-1, 0, 0, -1.571], kids: [
          { geo: "S_Home_menubutton_02", mat: "FlatSurfaces" },
      ] },
      { name: "S_Home_menubutton_03", t: [127.5, 0.2362, -166.3], r: [-1, 0, 0, -1.571], kids: [
          { geo: "S_Home_menubutton_03", mat: "FlatSurfaces" },
      ] },
      { name: "S_Home_menubutton_01", t: [127.5, -1.269, -166.3], r: [-1, 0, 0, -1.571], kids: [
          { geo: "S_Home_menubutton_01", mat: "FlatSurfaces" },
      ] },
      { name: "S_Home_menubutton_07", t: [127.5, -2.718, -166.3], r: [-1, 0, 0, -1.571], kids: [
          { geo: "S_Home_menubutton_07", mat: "FlatSurfaces" },
      ] },
      { name: "S_Home_menubutton_06", t: [127.5, -4.148, -166.3], r: [-1, 0, 0, -1.571], kids: [
          { geo: "S_Home_menubutton_06", mat: "FlatSurfaces" },
      ] },
  ] },
  { name: "metaPanel", t: [116.1, -6.796, -165.4], s: 1, kids: [
      { geo: "text:body:", mat: "NavType" },
  ] },
  { name: "MenuText", kids: [
      { name: "S_Home_text_01", t: [119.6, 2.717, -165.4], s: 1, kids: [
          { geo: "text:body:", mat: "NavType" },
      ] },
      { name: "S_Home_text_02", t: [119.6, 1.417, -165.4], s: 1, kids: [
          { geo: "text:body:", mat: "NavType" },
      ] },
      { name: "S_Home_text_03", t: [119.6, 0.017, -165.4], s: 1, kids: [
          { geo: "text:body:", mat: "NavType" },
      ] },
      { name: "S_Home_text_04", t: [119.6, -1.447, -165.4], s: 1, kids: [
          { geo: "text:body:", mat: "NavType" },
      ] },
      { name: "S_Home_text_05", t: [119.6, -2.847, -165.4], s: 1, kids: [
          { geo: "text:body:", mat: "NavType" },
      ] },
      { name: "S_Home_text_06", t: [119.6, -4.147, -165.4], s: 1, kids: [
          { geo: "text:body:", mat: "NavType" },
      ] },
  ] },
  { name: "movearrow_up", t: [129.5, 2.9, -165.4], r: [-1, -0.001438, 0.001438, -1.571], s: 0.8005, kids: [
      { geo: "MU_morearrow_down", mat: "XBoxGreen" },
  ] },
  { name: "movearrow_dn", t: [129.5, -3.883, -165.4], r: [0.001016, -0.7071, 0.7071, -3.144], s: 0.8005, kids: [
      { geo: "MU_morearrow_down01", mat: "XBoxGreen" },
  ] },
  { name: "Group06", t: [106.7, -17.63, -168.7], r: [0, -1, 0, -0.1309], s: 2.225, kids: [
      { name: "MU_back_probearm", t: [20.68, 14.96, 6.071], r: [0.7533, 0.3862, -0.5324, -1.747], s: 0.465, kids: [
          { geo: "MU_back_probearm", mat: "FlatSurfaces" },
      ] },
      { name: "MU_back_probe", t: [19.79, 14.11, 6.235], r: [0.7533, 0.3862, -0.5324, -1.747], s: 0.465, kids: [
          { geo: "MU_back_probe", mat: "FlatSurfaces" },
      ] },
      { name: "MU_back_pod_inner", t: [11.01, -11.29, 3.15], r: [-1, 0, 0, -3.142], s: 0.465, kids: [
          { geo: "MU_back_pod_inner", mat: "CellEgg/Parts" },
      ] },
      { name: "MU_Text_b", t: [1.889, 2.422, -0.4092], s: [0.605, 0.605, 0], kids: [
          { geo: "text:heading:B", mat: "NavType" },
      ] },
      { name: "MU_Text_back", t: [1.1833, 2.156, -0.4092], s: [0.375, 0.475, 0], kids: [
          { geo: "text:body:BACK", mat: "XBOXgreen" },
      ] },
      { name: "MU_back_pod_outer", t: [11.01, -11.29, 3.15], r: [-1, 0, 0, -3.142], s: 0.465, kids: [
          { geo: "MU_back_pod_outer", mat: "CellEgg/Parts" },
      ] },
      { name: "MU_back_tube", t: [-22.03, -27.75, 9.817], r: [0.9909, -0.09541, -0.09541, -1.58], s: 0.465, kids: [
          { geo: "MU_back_tube", mat: "TubesFade" },
      ] },
      { name: "MU_back_pod_HL", t: [11.01, -11.29, 3.15], r: [-1, 0, 0, -3.142], s: 0.465, kids: [
          { geo: "MU_back_pod_HL", mat: "EggGlow" },
      ] },
  ] },
  { name: "Group07", t: [133, -17.74, -171.5], r: [0, -1, 0, -0.008727], s: 2.225, kids: [
      { name: "MU_Text_a", t: [-1.959, 2.391, -0.4432], s: [0.605, 0.605, 0], kids: [
          { geo: "text:heading:A", mat: "NavType" },
      ] },
      { name: "MU_select_probearm", t: [-9.489, 15.92, 6.071], r: [-0.7865, 0.4999, 0.3626, -1.91], s: 0.465, kids: [
          { geo: "MU_select_probearm", mat: "FlatSurfaces" },
      ] },
      { name: "MU_text_select", t: [-1.2389, 2.156, -0.4093], s: [0.375, 0.475, 0], kids: [
          { geo: "text:body:SELECT", mat: "XBOXgreen" },
      ] },
      { name: "MU_select_probe", t: [-8.603, 15.06, 6.235], r: [-0.7865, 0.4999, 0.3626, -1.91], s: 0.465, kids: [
          { geo: "MU_select_probe", mat: "FlatSurfaces" },
      ] },
      { name: "MU_select_pod_inner", t: [0.178, -10.33, 3.15], s: 0.465, kids: [
          { geo: "MU_select_pod_inner", mat: "CellEgg/Parts" },
      ] },
      { name: "MU_select_pod_outer", t: [0.178, -10.33, 3.15], s: 0.465, kids: [
          { geo: "MU_select_pod_outer", mat: "CellEgg/Parts" },
      ] },
      { name: "MU_select_tube", t: [33.22, -26.79, 9.817], r: [-0.9909, 0.09541, -0.09541, -1.58], s: 0.465, kids: [
          { geo: "MU_select_tube", mat: "TubesFade" },
      ] },
      { name: "MU_select_pod_HL", t: [0.178, -10.33, 3.15], s: 0.465, kids: [
          { geo: "MU_select_pod_HL", mat: "EggGlow" },
      ] },
  ] },
] };
