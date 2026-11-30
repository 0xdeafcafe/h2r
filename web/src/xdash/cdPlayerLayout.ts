// The Audio CD player's scene (docs/live/web/xdash/cd-player.md): retail's
// theMusicPlayMenu (music2.xap) in play mode, the level AutoLaunch flies to
// for an Audio CD (default.xap:365-450), which the room's TV shows while a
// game disc goes in. The scene is music_playedit2.xip's default.xap, the
// line of each node in the comments, with StartMusicPlayer's moves applied
// (music2.xap:1257-1268: the B and A pods, the menu arm turned away, the
// audio panel) and the transport in Play (UpdateTransportIndicators,
// music2.xap:1055-1126). Nodes off the picture through the level's viewpoint
// and the ones play mode hides (CD_STACK, buttons_copy, buttons_edit, the
// other status icons, the More arrows) are left out. Numbers only
// (THIRD_PARTIES.md); the measurement is
// docs/live/web/notes/2026-11-30-cd-player-measurements.md.

import type { Mask } from "./filesMasks";
import type { V3, V4 } from "./layout";
import type { Viewpoint } from "./scene";
import { WALL } from "./wall";

/** A node of the scene: a transform, at most one shape, and its children. A
 * shape is a part in a material, or a Text node: its words (the scene's own,
 * or "" for one the screen fills), its face, its material, its justification
 * and its width (the scene's `width`), and the retail DEF the script fills it by. */
export interface CdNode {
  name?: string;
  t?: V3;
  r?: V4;
  s?: number | V3;
  so?: V4;
  fade?: number;
  shape?: { geo: string; mat: string } | { text: string; font: "body" | "heading"; mat: string; justify?: "begin" | "middle" | "end"; width?: number; def?: string };
  kids?: CdNode[];
}

/** theMusicPlayMenu [data]: musicPlayerViewpoint (music2.xap:1136-1142),
 * and the level's shell, scale 4.3176 at (-47.22, 55, -204.3) swaying with
 * theMusicMenuWaver (rpm 0.75; music2.xap:1820-1828, 317-319). The cell
 * tiling is the Games screen's [by-eye, as there]. */
export const CD_PLAYER_LEVEL = {
  viewpoint: { position: [-45.23, 54.81, -202.4], orientation: [-0.01744, -0.9998, 0.000769, -0.08819], fov: 1.316 } satisfies Viewpoint,
  shell: { ...WALL, scale: 4.3176, centre: [-47.22, 55, -204.3] as const, tiles: [32, 16] as const },
} as const;

/** The rows the list shows at once (music2.xap:35, nPlayVisible) [data]. */
export const VISIBLE_ROWS = 9;

/** A row's words: the cursor's row in CellEgg/Partsz, the rest in Material
 * #1335 (UpdateTrackList, music2.xap:1031-1040) [data]. */
export const ROW_MATERIAL = { lit: "CellEgg/Partsz", rest: "Material #1335" } as const;

/** The knob's place on its slot for a position p (SetMusicPlayPos,
 * music2.xap:631-642) [data]: x = -1.579 + 0.730 p, p clamped to 0..1, in
 * audio_panel's space. Its y and z stay the node's own (its translation at
 * load, default.xap:1909-1931). */
export const KNOB = { x0: -1.579, travel: 0.73 } as const;

/** The knob's x for a position (clamped to 0..1). */
export function knobX(p: number): number {
  return KNOB.x0 + KNOB.travel * Math.min(1, Math.max(0, Number.isFinite(p) ? p : 0));
}

/** The track list's lines: tracklist_lines.xbx [data] (512 x 512 DXT3) is
 * clear on eight rows of texels, centred on these rows, 5 texels wide at
 * half its peak; PanelBacking_04 draws through it, so the lines are what is
 * behind. The mesh's v runs with its z: v = 0.07046 - 0.08889 z (a fit to
 * its 20 vertices, worst 0.004; mesh.py). */
export const TRACK_LINES = {
  rows: [58, 114, 170, 226, 281, 337, 393, 449],
  width: 5,
  size: 512,
  v: [0.07046, -0.08889] as const,
} as const;

/** A line's centre and width in the track list mesh's own z. */
export function trackLineZ(i: number): { z: number; width: number } {
  const [a, b] = TRACK_LINES.v;
  const v = TRACK_LINES.rows[i]! / TRACK_LINES.size;
  return { z: (v - a) / b, width: Math.abs(TRACK_LINES.width / TRACK_LINES.size / b) };
}

/** The backings' masks: plate2b.xbx [data] (512 x 512 DXT3, peak 255) on
 * MU_L3_panel_backing and on MU_L3_Line01, measured as the Games screen's
 * are (filesMasks.ts; maskpoly.py on this xip). */
export const CD_MASKS: Record<string, Mask> = {
  MU_L3_panel_backing: {
    peak: 1,
    polygon: [[8.958, -5.491], [8.959, -12.1], [8.415, -12.813], [6.674, -14.453], [6.086, -14.814], [0.523, -14.864], [-0.66, -14.363], [-10.101, -14.311], [-10.695, -14.13], [-12.327, -12.624], [-12.563, -12.266], [-12.528, -12.124], [-10.451, -9.709], [-10.519, -5.379], [-10.599, -1.267], [-11.911, 0.55], [-11.963, 1.156], [-11.774, 2.349], [-11.47, 2.727], [-10.771, 3.005], [-1.048, 2.91], [-0.572, 2.835], [0.558, 2.291], [7.565, 2.384], [8.117, 2.057], [10.543, -0.479], [11.037, -0.593], [17.171, -0.708], [17.769, -1.314], [17.771, -2.599], [17.591, -2.813], [9.073, -4.241]],
    feather: [0.733, 0.772, 0.739, 0.713, 0.645, 0.693, 1.008, 0.611, 0.316, 0.329, 0.363, 2.815, 1.276, 1.276, 0.559, 0.362, 0.487, 0.462, 0.643, 0.719, 0.91, 1.025, 0.716, 0.826, 0.663, 0.68, 0.746, 0.823, 0.661, 0.841, 1.065, 0.732],
  },
  MU_L3_Line01: {
    peak: 1,
    polygon: [[8.776, -5.534], [8.781, -11.692], [8.305, -12.357], [6.771, -13.888], [6.189, -14.221], [0.409, -14.22], [-0.651, -13.754], [-7.852, -13.754], [-8.329, -13.587], [-9.759, -12.19], [-9.918, -11.857], [-9.865, -11.724], [-5.894, -9.527], [-5.896, -5.533], [-5.896, -1.739], [-8.28, -0.441], [-8.651, 0.125], [-8.651, 1.523], [-8.334, 1.955], [-7.804, 2.288], [-0.338, 2.288], [0.033, 2.221], [0.88, 1.723], [7.711, 1.723], [8.294, 1.423], [10.679, -0.907], [11.05, -1.007], [16.028, -1.074], [16.558, -1.639], [16.559, -2.838], [16.4, -3.037], [8.881, -4.369]],
    feather: [0.688, 0.703, 0.675, 0.693, 0.599, 0.653, 0.599, 0.738, 0.673, 0.774, 0.936, 1.591, 0.688, 0.688, 0.985, 0.708, 0.635, 0.651, 0.752, 0.566, 0.633, 0.698, 0.632, 0.719, 0.672, 0.666, 0.666, 0.73, 0.583, 0.745, 0.983, 0.688],
  },
};

/** The scene in play mode, in node order (draw order). */
export const CD_PLAYER_SCENE: CdNode[] = [
  { name: "theWholeThing", fade: 1, kids: [ // 5
    { name: "back1", t: [-47.34, 52.81, -204.3], r: [0, -1, 0, -0.3403], s: 0.2823, fade: 0.5, kids: [ // 10
      { name: "MU_back_probearm", t: [20.68, 14.96, 6.071], r: [0.7533, 0.3862, -0.5324, -1.747], s: 0.465, shape: { geo: "MU_back_probearm", mat: "FlatSurfaces" } }, // 15
      { name: "MU_back_probe", t: [19.79, 14.11, 6.235], r: [0.7533, 0.3862, -0.5324, -1.747], s: 0.465, shape: { geo: "MU_back_probe", mat: "FlatSurfaces" } }, // 36
      { name: "MU_back_pod_inner", t: [11.01, -11.29, 3.15], r: [-1, 0, 0, -3.142], s: 0.465, shape: { geo: "MU_back_pod_inner", mat: "CellEgg/Parts" } }, // 57
      { name: "MU_Text_b", t: [1.889, 2.422, -0.4093], s: [0.625, 0.625, 0.465], shape: { text: "B", font: "heading", mat: "NavType", justify: "middle" } }, // 77
      { name: "MU_Text_back", t: [1.163, 2.095, -0.4092], s: [0.405, 0.445, 0.465], shape: { text: "BACK", font: "body", mat: "XBOXgreen", justify: "end" } }, // 98
      { name: "MU_back_pod_outer", t: [11.01, -11.29, 3.15], r: [-1, 0, 0, -3.142], s: 0.465, shape: { geo: "MU_back_pod_outer", mat: "CellEgg/Parts" } }, // 119
      { name: "MU_back_tube", t: [-22.03, -27.75, 9.817], r: [0.9909, -0.09541, -0.09541, -1.58], s: 0.465, shape: { geo: "MU_back_tube", mat: "TubesFade" } }, // 139
      { name: "MU_back_pod_HL", t: [11.01, -11.29, 3.15], r: [-1, 0, 0, -3.142], s: 0.465, shape: { geo: "MU_back_pod_HL", mat: "EggGlow" } }, // 160
    ] },
    { name: "select1", t: [-43.54, 52.74, -204.8], r: [-0.01482, 0.9701, -0.2423, -0.1439], s: 0.2823, fade: 0.5, kids: [ // 185
      { name: "MU_Text_a", t: [-1.909, 2.391, -0.4432], s: [0.625, 0.625, 0.465], shape: { text: "A", font: "heading", mat: "NavType", justify: "middle" } }, // 190
      { name: "MU_select_probearm", t: [-9.489, 15.92, 6.071], r: [-0.7865, 0.4999, 0.3626, -1.91], s: 0.465, shape: { geo: "MU_select_probearm", mat: "FlatSurfaces" } }, // 211
      { name: "MU_text_select", t: [-1.139, 2.056, -0.4093], s: [0.405, 0.445, 0.465], shape: { text: "SELECT", font: "body", mat: "XBOXgreen" } }, // 232
      { name: "MU_select_probe", t: [-8.603, 15.06, 6.235], r: [-0.7865, 0.4999, 0.3626, -1.91], s: 0.465, shape: { geo: "MU_select_probe", mat: "FlatSurfaces" } }, // 253
      { name: "MU_select_pod_inner", t: [0.178, -10.33, 3.15], s: 0.465, shape: { geo: "MU_select_pod_inner", mat: "CellEgg/Parts" } }, // 274
      { name: "MU_select_pod_outer", t: [0.178, -10.33, 3.15], s: 0.465, shape: { geo: "MU_select_pod_outer", mat: "CellEgg/Parts" } }, // 293
      { name: "MU_select_tube", t: [33.22, -26.79, 9.817], r: [-0.9909, 0.09541, -0.09541, -1.58], s: 0.465, shape: { geo: "MU_select_tube", mat: "TubesFade" } }, // 312
      { name: "MU_select_pod_HL", t: [0.178, -10.33, 3.15], s: 0.465, shape: { geo: "MU_select_pod_HL", mat: "EggGlow" } }, // 333
    ] },
    { name: "MU_L3_podsupport_04", t: [-46.55, 54.58, -205.4], r: [0.3574, 0.8629, 0.3574, -1.718], s: 0.1247, shape: { geo: "podSupport", mat: "FlatSrfc/PodParts" } }, // 359
    { name: "MU_L3_arm01_00", t: [-47.05, 55.82, -204.8], r: [0.1294, 0.1294, 0.9831, -1.588], s: 0.1144, shape: { geo: "MU_L3_arm01_00", mat: "FlatSrfc/PodParts" } }, // 380
    { name: "MU_L3_arm01_01", t: [-46.99, 55.88, -204.7], r: [0.08683, 0.08683, 0.9924, -1.578], s: 0.1144, shape: { geo: "crescent", mat: "FlatSrfc/PodParts" } }, // 401
    { name: "MU_L3_podsupport_06", t: [-47.05, 54.55, -204.7], r: [0.7068, -0.7068, -0.03086, -3.08], s: 0.1176, shape: { geo: "MU_L3_podsupport_06", mat: "FlatSrfc/PodParts" } }, // 422
    { name: "MU_L3_podsupport_05", t: [-47.55, 54.76, -204.8], r: [-0.8967, -0.1581, 0.4134, -2.996], s: [0.0474, 0.03564, 0.03564], so: [0, -1, 0, -0.2531], shape: { geo: "MU_L3_podsupport_05", mat: "Cell_Light" } }, // 443
    { name: "MU_L3_tube_01", t: [-47.51, 55.83, -205.1], r: [-1, 0, 0, -1.571], s: 0.1247, shape: { geo: "MU_L3_tube_01", mat: "Tubes" } }, // 464
    { name: "MU_L3_tube_attachment_02", t: [-46.63, 54.43, -205], r: [0.4733, 0.7429, 0.4733, -1.864], s: 0.1247, shape: { geo: "MU_L3_tube_attachment_02", mat: "CellEgg/Parts" } }, // 484
    { name: "MU_L3_pod_shell_01", t: [-46.88, 55.13, -205], r: [-1, 0, 0, -1.571], s: 0.1247, shape: { geo: "MU_L3_pod_shell_01", mat: "GameEgg" } }, // 588
    { name: "MU_L3_pod_shell_03", t: [-46.88, 55.13, -205], r: [-1, 0, 0, -1.571], s: 0.1247, shape: { geo: "MU_L3_pod_shell_03", mat: "GameEgg" } }, // 608
    { name: "MU_L3_podsocket_inner", t: [-46.88, 55.13, -205.6], r: [1, 0, 0, -1.571], s: 0.1247, shape: { geo: "MU_L3_podsocket_inner", mat: "FlatSrfc/PodParts" } }, // 629
    { name: "MU_L3_podsocket_outer", t: [-46.88, 55.13, -205.5], r: [-1, 0, 0, -1.571], s: 0.1247, shape: { geo: "MU_L3_podsocket_outer", mat: "FlatSrfc/PodParts" } }, // 649
    { name: "MU_L3_pod_shell_02", t: [-46.88, 55.13, -205], r: [-0.4107, 0.6447, 0.6447, -2.362], s: 0.1247, shape: { geo: "MU_L3_pod_shell_02", mat: "GameEgg" } }, // 669
    { name: "MU_L3_text_tracklist01", t: [-46.85, 55.12, -204.6], r: [-1, 0, 0, -1.571], s: 0.1247, shape: { geo: "MU_L3_text_tracklist01", mat: "equalizer" } }, // 691
    { name: "MU_L3_musicpod", t: [-46.88, 55.13, -205], r: [-1, 0, 0, -1.571], s: 0.1247, shape: { geo: "sphere:5.786", mat: "GameEgg" } }, // 1053
    { name: "GM_L2_Arm01_03", t: [-47.86, 54.88, -205], r: [-0.9188, 0, 0.3947, -3.142], s: 0.1007, shape: { geo: "GM_L2_Arm01_03", mat: "Cell_Light" } }, // 1079 (its kids, the music menu arm, are off the picture in play mode)
    { name: "audio_panel", t: [-45.55, 55.07, -204.5], r: [1, 0, 0, -0.02618], fade: 1, kids: [ // 1696
      { name: "MU_L3_panel_backing", t: [0.4443, -0.7826, 0.04982], r: [0.006089, -0.6978, 0.7163, -3.154], s: 0.1247, shape: { geo: "MU_L3_panel_backing", mat: "PanelBacking_03" } }, // 1701
      { name: "MU_L3_arm01_03", t: [-1.366, 1.072, 0.2698], r: [-0.5774, -0.5774, 0.5774, -2.094], s: 0.1247, shape: { geo: "MU_L3_arm01_03", mat: "FlatSrfc/PodParts" } }, // 1726
      { name: "MU_L3_arm01_02", t: [-1.46, 1.071, 0.2694], r: [-0.5598, -0.5598, 0.6109, -2.045], s: 0.1247, shape: { geo: "armPin", mat: "FlatSrfc/PodParts" } }, // 1747
      { name: "MU_L3_panel_timedisplay_02", t: [-0.3635, 0.05755, 0.03558], r: [-1, 0, 0, -1.545], s: 0.1247, shape: { geo: "MU_L3_panel_timedisplay_02", mat: "FlatSurfaces" } }, // 1768
      { name: "MU_L3_arm01_05", t: [-0.7482, 0.7879, 0.008469], r: [-0.9999, -0.008726, 0.008958, -1.545], s: 0.1247, shape: { geo: "pin", mat: "FlatSrfc/PodParts" } }, // 1789
      { name: "MU_L3_Line01", t: [-1.757, -0.5061, 0.04794], r: [0, -0.6978, 0.7163, -3.142], s: 0.1247, shape: { geo: "MU_L3_Line01", mat: "PanelBacking_01" } }, // 1810
      { name: "MU_L3_panel_support_03", t: [-0.3022, 0.05755, 0.03558], r: [-1, 0, 0, -1.545], s: 0.1247, shape: { geo: "MU_L3_panel_support_03", mat: "FlatSurfaces" } }, // 1835
      { name: "MU_L3_panel_timedisplay_01", t: [-1.061, -0.7786, 0.08531], r: [0, -0.6978, 0.7163, -3.142], s: 0.1247, shape: { geo: "MU_L3_panel_timedisplay_01", mat: "Material #133" } }, // 1857
      { name: "MU_L3_text_time", t: [-1.15, -0.5856, 0.1819], s: 0.1247, kids: [ // 1879
        { t: [3, 0.1, 0], s: 1.5, shape: { text: "00:00", font: "body", mat: "NavType", justify: "end", def: "MusicTimeText" } }, // 1883
      ] },
      { name: "MU_L3_timeslider", t: [-1.528, -0.6668, 0.1278], r: [1, 0, 0, -0.03491], s: 0.1247, shape: { geo: "MU_L3_timeslider", mat: "GameHilite33" } }, // 1909
      { name: "MU_L3_timeslider_slot", t: [-1.176, -0.6461, 0.1437], r: [-1, 0, 0, -1.545], s: 0.1247, shape: { geo: "MU_L3_timeslider_slot", mat: "FlatSurfaces" } }, // 1934
      { name: "MU_L3_arm01_04", t: [-0.9982, 0.9886, 0.3416], r: [0.8934, 0.3056, -0.3294, -1.703], s: 0.03564, shape: { geo: "MU_L3_arm01_04", mat: "Cell_Light" } }, // 1955
      { name: "MU_L3_text_davidbowie01", t: [-0.1478, 0.903, 0.1083], s: 0.1247, kids: [ // 1976
        { t: [1.1, 0.1, 0], s: 1.1, shape: { text: "52 ITEMS", font: "body", mat: "CellEgg/Partsz", justify: "middle", def: "TrackCountText" } }, // 1980
      ] },
      { name: "MU_L3_text_davidbowie", t: [0.1014, 0.7871, 0.1114], s: 0.1247, kids: [ // 2005
        { t: [-4, 0, 0], s: 1.1, shape: { text: "", font: "heading", mat: "NavType", width: -15, def: "TitleText" } }, // 2009
      ] },
      { name: "MU_L3_panel_tracklist", t: [-0.04892, 0.5738, 0.1146], r: [0.9999, -0.008726, -0.008501, -1.597], s: 0.1247, shape: { geo: "MU_L3_panel_tracklist", mat: "PanelBacking_04" } }, // 2057
      { name: "Status_Icons", t: [-48.29, 58.81, -203.8], kids: [ // 2083
        { name: "MU_L3_panel_playicon", t: [46.72, -59.34, 203.9], r: [-1, 0, 0, -1.536], s: 0.2394, shape: { geo: "MU_L3_panel_playicon", mat: "NavType" } }, // 2171
      ] },
      { name: "TrackNames", kids: [ // 2198
        { t: [-0.35, 0.5691, 0.119], s: 0.13, shape: { text: "1.", font: "body", mat: "CellEgg/Partsz", width: -12, def: "TrackName1" } }, // 2202
        { t: [-0.35, 0.411, 0.1192], s: 0.13, shape: { text: "2.", font: "body", mat: "CellEgg/Partsz", width: -12, def: "TrackName2" } }, // 2217
        { t: [-0.35, 0.253, 0.1193], s: 0.13, shape: { text: "3.", font: "body", mat: "CellEgg/Partsz", width: -12, def: "TrackName3" } }, // 2232
        { t: [-0.35, 0.1, 0.1194], s: 0.13, shape: { text: "4.", font: "body", mat: "CellEgg/Partsz", width: -12, def: "TrackName4" } }, // 2247
        { t: [-0.35, -0.052, 0.1195], s: 0.13, shape: { text: "5.", font: "body", mat: "CellEgg/Partsz", width: -12, def: "TrackName5" } }, // 2262
        { t: [-0.35, -0.202, 0.1196], s: 0.13, shape: { text: "6.", font: "body", mat: "CellEgg/Partsz", width: -12, def: "TrackName6" } }, // 2277
        { t: [-0.35, -0.36, 0.1197], s: 0.13, shape: { text: "7.", font: "body", mat: "CellEgg/Partsz", width: -12, def: "TrackName7" } }, // 2292
        { t: [-0.35, -0.52, 0.1198], s: 0.13, shape: { text: "8.", font: "body", mat: "CellEgg/Partsz", width: -12, def: "TrackName8" } }, // 2307
        { t: [-0.35, -0.689, 0.1199], s: 0.13, shape: { text: "9.", font: "body", mat: "CellEgg/Partsz", width: -12, def: "TrackName9" } }, // 2322
      ] },
      { name: "TrackNumbers", kids: [ // 2341
        { t: [1.48, 0.5591, 0.119], s: 0.13, shape: { text: "1.", font: "body", mat: "CellEgg/Partsz", justify: "end", width: 3, def: "TrackNum1" } }, // 2345
        { t: [1.48, 0.401, 0.1192], s: 0.13, shape: { text: "2.", font: "body", mat: "CellEgg/Partsz", justify: "end", width: 3, def: "TrackNum2" } }, // 2359
        { t: [1.48, 0.244, 0.1193], s: 0.13, shape: { text: "3.", font: "body", mat: "CellEgg/Partsz", justify: "end", width: 3, def: "TrackNum3" } }, // 2373
        { t: [1.48, 0.091, 0.1194], s: 0.13, shape: { text: "4.", font: "body", mat: "CellEgg/Partsz", justify: "end", width: 3, def: "TrackNum4" } }, // 2387
        { t: [1.48, -0.062, 0.1195], s: 0.13, shape: { text: "5.", font: "body", mat: "CellEgg/Partsz", justify: "end", width: 3, def: "TrackNum5" } }, // 2401
        { t: [1.48, -0.212, 0.1196], s: 0.13, shape: { text: "6.", font: "body", mat: "CellEgg/Partsz", justify: "end", width: 3, def: "TrackNum6" } }, // 2415
        { t: [1.48, -0.369, 0.1197], s: 0.13, shape: { text: "7.", font: "body", mat: "CellEgg/Partsz", justify: "end", width: 3, def: "TrackNum7" } }, // 2429
        { t: [1.48, -0.527, 0.1198], s: 0.13, shape: { text: "8.", font: "body", mat: "CellEgg/Partsz", justify: "end", width: 3, def: "TrackNum8" } }, // 2443
        { t: [1.48, -0.689, 0.1199], s: 0.13, shape: { text: "9.", font: "body", mat: "CellEgg/Partsz", justify: "end", width: 3, def: "TrackNum9" } }, // 2457
      ] },
      { name: "MU_L3_panel_header", t: [0.4852, 0.7752, 0.009549], r: [-0.9999, -0.008726, 0.008958, -1.545], s: 0.1247, shape: { geo: "MU_L3_panel_header", mat: "FlatSurfaces" } }, // 2520
      { name: "MU_L3_panel_audiocontrols", t: [0.4266, -0.8043, 0.05071], r: [0.006089, -0.6978, 0.7163, -3.154], s: 0.1247, shape: { geo: "MU_L3_panel_audiocontrols", mat: "FlatSurfaces" } }, // 2541
      { name: "MU_L3_arm01_06", t: [-0.6754, 0.4757, 0.1507], r: [0.002964, -0.6978, 0.7163, -3.16], s: 0.03564, shape: { geo: "MU_L3_arm01_06", mat: "Cell_Light" } }, // 2562
      { name: "MU_L3_panel_support_02", t: [-0.3022, -0.7695, 0.05724], r: [0, -0.6978, 0.7163, -3.142], s: 0.1247, shape: { geo: "MU_L3_panel_support_02", mat: "FlatSurfaces" } }, // 2583
      { name: "MU_L3_panel_support_01", t: [-0.5427, -0.07171, 0.05027], r: [-0.5757, -0.5907, -0.5654, -2.089], s: 0.1247, shape: { geo: "MU_L3_panel_support_01", mat: "FlatSurfaces" } }, // 2604
      // The transport row with no button selected: each FlatSurfaces under a
      // NavType word or icon (UpdatePlayerMenu, music2.xap:741-768) [data].
      { name: "play_buttons", t: [-46.83, 55.23, -204.2], kids: [ // 3193
        { name: "MU_L3_button_rewind", t: [46.4, -56.16, 204.3], r: [-0.9999, -0.008726, 0.008958, -1.545], s: 0.1247, shape: { geo: "MU_L3_button_rewind", mat: "FlatSurfaces" } }, // 3197
        { name: "MU_L3_icon_rewind", t: [47.28, -56.15, 204.4], r: [-0.9999, -0.008726, 0.008958, -1.545], s: 0.1847, kids: [ // 3222
          { t: [2.35, -0.2, 0], shape: { geo: "MU_L3_icon_rewind", mat: "NavType" } }, // 3226
          { t: [2.35, -0.2, 0], shape: { geo: "MU_L3_icon_rewind_1", mat: "NavType" } }, // 3226 (piece 1)
          { t: [2.35, -0.2, 0], shape: { geo: "MU_L3_icon_rewind_2", mat: "NavType" } }, // 3226 (piece 2)
        ] },
        { name: "MU_L3_button_play", t: [46.64, -56.16, 204.3], r: [-0.9999, -0.008726, 0.008958, -1.545], s: 0.1247, shape: { geo: "MU_L3_button_play_01", mat: "FlatSurfaces" } }, // 3251
        { name: "MU_L3_play_icon_pause", t: [46.64, -56.15, 204.4], r: [-0.9999, -0.008726, 0.008958, -1.545], s: 0.1847, kids: [ // 3304
          { t: [0.2, -0.2, 0], shape: { geo: "MU_L3_icon_pause", mat: "NavType" } }, // 3308
          { t: [0.2, -0.2, 0], shape: { geo: "MU_L3_icon_pause_1", mat: "NavType" } }, // 3308 (piece 1)
        ] },
        { name: "MU_L3_button_stop", t: [46.89, -56.16, 204.3], r: [-0.9999, -0.008726, 0.008958, -1.545], s: 0.1247, shape: { geo: "MU_L3_button_stop_01", mat: "FlatSurfaces" } }, // 3326
        { name: "MU_L3_icon_stop", t: [46.89, -56.15, 204.4], r: [-0.9999, -0.008726, 0.008958, -1.545], s: 0.1847, kids: [ // 3351
          { t: [0, -0.2, 0], shape: { geo: "MU_L3_icon_stop", mat: "NavType" } }, // 3355
        ] },
        { name: "MU_L3_button_fastforward", t: [47.13, -56.16, 204.3], r: [-0.9999, -0.008726, 0.008958, -1.545], s: 0.1247, shape: { geo: "MU_L3_button_play", mat: "FlatSurfaces" } }, // 3379
        { name: "MU_L3_icon_fastforward", t: [46.25, -56.15, 204.4], r: [-0.006251, -0.7163, -0.6978, -3.154], s: 0.1847, kids: [ // 3398
          { t: [2.35, -0.2, 0], shape: { geo: "MU_L3_icon_fast_forward", mat: "NavType" } }, // 3402
          { t: [2.35, -0.2, 0], shape: { geo: "MU_L3_icon_fast_forward_1", mat: "NavType" } }, // 3402 (piece 1)
          { t: [2.35, -0.2, 0], shape: { geo: "MU_L3_icon_fast_forward_2", mat: "NavType" } }, // 3402 (piece 2)
        ] },
        { name: "MU_L3_button_repeat", t: [47.55, -56.16, 204.3], r: [-1, 0, 0, -1.545], s: 0.1247, shape: { geo: "MU_L3_button_repeat", mat: "FlatSurfaces" } }, // 3426
        { name: "MU_L3_text_repeat", t: [47.54, -56.17, 204.4], s: 0.1247, kids: [ // 3445
          { t: [-0.1, -0.1, -0.2], s: [0.8, 0.8, 0], shape: { text: "REPEAT", font: "body", mat: "NavType", justify: "middle" } }, // 3449
        ] },
        { name: "MU_L3_button_random", t: [48.13, -56.16, 204.3], r: [-1, -0.004363, 0.004479, -1.545], s: 0.1247, shape: { geo: "MU_L3_button_random", mat: "FlatSurfaces" } }, // 3474
        { name: "MU_L3_text_random", t: [48.13, -56.17, 204.4], s: 0.1247, kids: [ // 3493
          { t: [-0.2, -0.1, -0.2], s: [0.8, 0.8, 0], shape: { text: "RANDOM", font: "body", mat: "NavType", justify: "middle" } }, // 3497
        ] },
      ] },
    ] },
  ] },
];
