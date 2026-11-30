// The Memory files screen's scene (docs/live/web/xdash.md, "The Games
// screen"), as the retail Memory_Files2 scene lays it out: the B and A pods,
// the arms and wires, the header plate and the meta panel, in the file's
// order, at the world place of the retail files level (its Inline has no
// transform). Then the saved-game grid's pieces, as the scene hands them to
// the grid (SavedGameGrid's node fields), and the numbers the grid's own
// drawing places them by (Theseus's reconstruction of RenderLoop,
// docs/decomp/SavedGameGrid.md). Numbers only (THIRD_PARTIES.md).

import type { Group } from "./layout";

export const FILES_SCENE: Group = { name: "Saved_Game_Parent", fade: 0.5, kids: [
  { name: "Group16", t: [33.56, 14.35, -213.3], r: [0, -1, 0, -0.3316], s: 0.123, kids: [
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
    { name: "MU_Text_back", t: [1.1833, 2.156, -0.4092], s: [0.375, 0.475, 0], hidden: true, kids: [
      { geo: "text:body:BACK", mat: "XBOXgreen" },
    ] },
    { name: "MU_back_pod_outer", t: [11.01, -11.29, 3.15], r: [-1, 0, 0, -3.142], s: 0.465, kids: [
      { geo: "MU_back_pod_outer", mat: "CellEgg/Parts" },
    ] },
    { name: "MU_back_tube", t: [-22.03, -27.75, 9.817], r: [0.9909, -0.0954, -0.0954, -1.58], s: 0.465, kids: [
      { geo: "MU_back_tube", mat: "TubesFade" },
    ] },
    { name: "MU_back_pod_HL", t: [11.01, -11.29, 3.15], r: [-1, 0, 0, -3.142], s: 0.465, kids: [
      { geo: "MU_back_pod_HL", mat: "EggGlow" },
    ] },
  ] },
  { name: "Group17", t: [34.22, 14.46, -213.3], r: [0, -1, 0, -0.0611], s: 0.123, kids: [
    { name: "MU_Text_a", t: [-1.959, 2.391, -0.4432], s: [0.605, 0.605, 0], kids: [
      { geo: "text:heading:A", mat: "NavType" },
    ] },
    { name: "MU_select_probearm", t: [-9.489, 15.92, 6.071], r: [-0.7865, 0.4999, 0.3626, -1.91], s: 0.465, kids: [
      { geo: "MU_select_probearm", mat: "FlatSurfaces" },
    ] },
    { name: "MU_text_select", t: [-1.2389, 2.156, -0.4093], s: [0.375, 0.475, 0], hidden: true, kids: [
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
    { name: "MU_select_tube", t: [33.22, -26.79, 9.817], r: [-0.9909, 0.0954, -0.0954, -1.58], s: 0.465, kids: [
      { geo: "MU_select_tube", mat: "TubesFade" },
    ] },
    { name: "MU_select_pod_HL", t: [0.178, -10.33, 3.15], s: 0.465, kids: [
      { geo: "MU_select_pod_HL", mat: "EggGlow" },
    ] },
  ] },
  { name: "MEM_L2_arm01", t: [34.2, 15.29, -213.2], r: [0.0087, 0.0168, -0.9998, -0.9601], s: 0.0545, kids: [
    { geo: "MEM_L2_arm01", mat: "FlatSrfc/PodParts" },
  ] },
  { name: "MEM_L2_arm04", t: [34.445, 15.33, -213.5], s: 0.0594, kids: [
    { name: "MEM_L2_tube_01", t: [-11.65, 4.27, -3.905], r: [-1, 0, 0, -1.571], kids: [
      { geo: "MEM_L2_tube_01", mat: "Tubes" },
    ] },
  ] },
  { name: "MEM_L2_arm05", t: [34.42, 15.36, -213.5], r: [0, 1, 0, -0.192], s: 0.0594, kids: [
    { geo: "MEM_L2_arm05", mat: "FlatSrfc/PodParts" },
  ] },
  { name: "MEM_L2_armhinge_00", t: [34.19, 15.33, -213.5], r: [0, 1, 0, -0.0175], s: 0.0594, kids: [
    { geo: "MEM_L2_armhinge_00", mat: "FlatSrfc/PodParts" },
  ] },
  { name: "MEM_L2_armhinge_01", t: [34.19, 15.33, -213.5], r: [0, 1, 0, -0.0175], s: 0.0594, kids: [
    { geo: "MEM_L2_armhinge_01", mat: "FlatSrfc/PodParts" },
  ] },
  { name: "MEM_L2_tube_00", t: [33.782, 15.448, -213.7], r: [-1, 0, 0, -1.571], s: 0.0594, kids: [
    { geo: "MEM_L2_tube_00", mat: "Tubes" },
  ] },
  { name: "MEM_L2_podsocket", t: [34.3, 15.45, -213.5], r: [-0.9999, 0.0087, -0.0087, -1.571], s: 0.0594, kids: [
    { geo: "MEM_L2_podsocket", mat: "FlatSrfc/PodParts" },
  ] },
  { name: "ArmStructure2", kids: [
    { name: "MEM_L2_arm00", t: [34.22, 15.28, -213.2], r: [0.0087, 0.0168, -0.9998, -0.9601], s: 0.0545, kids: [
      { geo: "MEM_L2_arm00", mat: "FlatSrfc/PodParts" },
    ] },
    { name: "MEM_L2_arm03", t: [34.11, 15.54, -213.2], r: [0, 0, 1, -0.9599], s: 0.0545, kids: [
      { geo: "MEM_L2_arm01", mat: "FlatSrfc/PodParts" },
    ] },
    { name: "MEM_L2_arm02", t: [34.09, 15.53, -213.2], r: [0, 0, 1, -0.9599], s: 0.0545, kids: [
      { geo: "MEM_L2_arm00", mat: "FlatSrfc/PodParts" },
    ] },
  ] },
  { name: "Group03", t: [34.33, 7.93, -213.6], r: [0, 1, 0, -0.0175], kids: [
    { name: "Dummy01", t: [0.3188, -7.93, 0.1102], kids: [
      { name: "SavedGame", t: [1.817, 16.35, -12.72], r: [0, -1, 0, -0.0175], s: 0.0594, kids: [
        { name: "moving_panel", t: [-30.56, -26.62, 217.1], s: 16.83, kids: [
          { t: [0, 0.7397, 0], kids: [
            { name: "theSavedGameGrid" },
          ] },
        ] },
      ] },
    ] },
  ] },
  { name: "HeaderPanel", kids: [
    { name: "MEM_L2_header_backing", t: [34.64, 15.63, -213.1], r: [0, -0.7071, 0.7071, -3.142], s: 0.0594, kids: [
      { geo: "MEM_L2_header_backing", mat: "PanelBacking_01" },
    ] },
    { name: "MEM_L2_panel_header", t: [34.88, 15.682, -213.1], r: [0, -0.7071, 0.7071, -3.142], s: 0.0594, kids: [
      { geo: "MEM_L2_panel_header", mat: "FlatSurfaces" },
    ] },
    { name: "MEM_L2_panel_header_support", t: [33.03, 15.43, -213.1], r: [0.5774, 0.5774, -0.5774, -2.094], s: 0.0594, kids: [
      { geo: "MEM_L2_panel_header_support", mat: "MetaFlatSurfaces" },
    ] },
    { name: "MEM_L2_text_stevesgames", t: [34.17, 15.665, -213.1], s: [0.0694, 0.0694, 0.0594], kids: [
      { geo: "text:heading:", mat: "CellEgg/Partsz" },
    ] },
    { name: "MEM_L2_text_total/freememory", t: [34.08, 15.73, -213.1], s: 0.0514, kids: [
      { geo: "text:body:", mat: "NavType" },
    ] },
  ] },
  { name: "MetaDataPanel", kids: [
    { name: "MEM_L2_meta_backing", t: [34.75, 15.13, -213.1], r: [-0.0062, -0.7071, 0.7071, -3.129], s: 0.0594, kids: [
      { geo: "MEM_L2_meta_backinga", mat: "PanelBacking_01" },
    ] },
    { name: "MEM_L2_panel_meta_support", t: [32.876, 15.12, -213.1], r: [-0.5807, -0.5807, 0.5706, -4.179], s: 0.0594, kids: [
      { geo: "MEM_L2_panel_meta_support", mat: "MetaFlatSurfaces" },
    ] },
    { name: "MEM_L2_panel_meta", t: [34.55, 15.23, -213.1], r: [-0.9999, 0.0087, -0.0087, -1.571], s: 0.0594, kids: [
      { geo: "MEM_L2_panel_metaa", mat: "MetaFlatSurfaces" },
    ] },
    { name: "metaTextLine1", t: [33.955, 15.21, -213.1], s: 0.0534, kids: [
      { geo: "text:body:", mat: "CellEgg/Partsz" },
    ] },
    { name: "metaTextLine2", t: [33.955, 15.15, -213.1], s: 0.0534, kids: [
      { geo: "text:body:", mat: "NavType" },
    ] },
    { name: "metaTextLine3", t: [33.955, 15.09, -213.1], s: 0.0514, kids: [
      { geo: "text:body:", mat: "NavType" },
    ] },
    { name: "metaTextLine4", t: [33.955, 15.03, -213.1], s: 0.0514, kids: [
      { geo: "text:body:", mat: "NavType" },
    ] },
  ] },
] };

/** The grid's pieces: a title's pod, picture and ring, its header bar (and
 * the lit one), its icon rows, a save icon and its picture. */
export const FILES_GRID_PARTS: Record<string, Group> = {
  pod: { t: [-4.2, 0.5, 0.75], kids: [
  { name: "mainPodComponents", kids: [
    { geo: "MEM_L2_sc_pod_backing", mat: "DarkenBacking" },
    { r: [-0.1237, 0.7017, 0.7017, -2.895], kids: [
      { geo: "MEM_L2_d2_podshell_01", mat: "GameMenuEgg" },
    ] },
    { r: [-0.9831, 0.1294, 0.1294, -1.588], kids: [
      { geo: "MEM_L2_d2_podshell_00", mat: "GameMenuEgg" },
    ] },
    { geo: "sphere:2.5", mat: "GameMenuEgg" },
  ] },
] },
  podSavePanel: { t: [-4.2, 0.5, 0.75], fade: 0.75, kids: [
  { name: "mainPodPanel", kids: [
    { geo: "MEM_L2_sc_pod_icon", mat: "TitleIcon" },
  ] },
] },
  podRing: { r: [-1, 0, 0, -1.571], kids: [
  { t: [-5.18, 0, 2.95], r: [1, 0, 0, -1.571], s: 20, kids: [
    { geo: "Torus01", mat: "Black80" },
    { geo: "Torus01", mat: "EggGlowPulse" },
  ] },
] },
  podHilite: { t: [-4.2, 0.5, 0.75], kids: [
  { geo: "sphere:2.4", mat: "EggGlowPulse" },
] },
  MUheader: { t: [-0.1, -0.25, 0], kids: [
  { geo: "MEM_L2_sc_panel_header01", mat: "FlatSurfacesMemory" },
] },
  MUhiliteHeader: { t: [-0.1, -0.25, 0], kids: [
  { geo: "MEM_L2_sc_panel_header01", mat: "MemoryHeader" },
] },
  // Wider to the left than the retail node (t 2.8, no scale), out to the
  // pod's middle, to cover the lit bar's leg under the pod as the retail
  // capture's panel does; its right edge stays where it was. Its left end
  // clears under the pod (RowPanelUnderPod), so no corner shows by the ring.
  firstMURow: { t: [0.249, 0.1, 0.18], s: [1.25, 1, 1], kids: [
  { geo: "MEM_L2_sc_panel_savedgames_00", mat: "RowPanelUnderPod" },
] },
  header: { kids: [{ geo: "MEM_L2_hk_panel_header", mat: "FlatSurfacesMemory" }] },
  hiliteHeader: { kids: [{ geo: "MEM_L2_hk_panel_header", mat: "MemoryHeader" }] },
  firstRow: { kids: [{ geo: "MEM_L2_hk_panel_savedgames", mat: "RowPanel" }] },
  secondRow: { kids: [{ geo: "MEM_L2_sc_panel_savedgames_01", mat: "RowPanel" }] },
  otherRow: { kids: [{ geo: "MEM_L2_sc_panel_savedgames_02", mat: "RowPanel" }] },
  smallIconHilite: { t: [-5.2, 0, 1.2], kids: [
  { geo: "sphere:1.5", mat: "EggGlowPulse" },
] },
  smallIcon: { t: [-5.2, 0, 1.2], s: 1.2, kids: [
  { t: [0, 0.1, 0], kids: [
    { geo: "MEM_L2_sc_savedgame_backing_08", mat: "DarkenBacking" },
  ] },
  { t: [0, -0.15, 0], kids: [
    { geo: "MEM_L2_hk_savedgame_pod_00", mat: "SavedGameEgg" },
  ] },
] },
  SavedIconPanel: { t: [-5.2, 0, 1.2], s: 1.2, fade: 0.75, kids: [
  { name: "svIconPanel", s: [1, 1, 0.75], kids: [
    { geo: "MEM_L2_d2_savedgame_icon_02", mat: "SavedGameIcon" },
  ] },
] },
};

/** The grid's drawing (RenderLoop and RenderIconRow). The frame turns its
 * pieces a quarter turn about -x and scales them 0.05942; each piece is then
 * placed at (x, y, z) in the grid's own space, rows running down from the
 * scroll. */
export const FILES_GRID = {
  frame: { axis: [-1, 0, 0] as const, angle: -1.571, scale: 0.05942 },
  /** The pod, header and name of a title, at its row's y. */
  pod: [-0.3292, -0.0271] as const,
  /** The name: offset from the pod by (-s, +s, 0.6 s) and scaled 0.06442. */
  name: { scale: 0.06442 },
  /** The name's tint: selected, otherwise (RGB). */
  nameTint: { selected: [170, 170, 170], rest: [140, 201, 25] } as const,
  /** The icon rows: x of the first, second and later rows, and their z. */
  rowX: [-0.3292, -0.3301, -0.3412] as const,
  rowZ: 0.01144,
  /** Steps down the list: under the header, after the first icon row, after each later one, between titles. */
  step: { header: 0.0092, first: 0.2455, next: 0.24499, gap: 0.09 },
  iconsPerRow: 4,
  /** The icons' pitch along a row (smallIconSpacing). */
  iconSpacing: 0.227,
  /** The icon rows a title shows at most. */
  visibleRows: 3,
  /** Rows draw only while `y - 0.25 < 0.5`, and stop below -1.25. */
  top: 0.75,
  bottom: -1.25,
  /** The scroll eases to its target over a quarter second; unselected titles draw at half strength, easing as the selection moves. */
  scrollTime: 0.25,
  restAlpha: 0.5,
} as const;
