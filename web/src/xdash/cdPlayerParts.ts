// The CD player's parts (docs/live/web/xdash/cd-player.md): every shape of
// the Audio CD player's scene (music_playedit2.xip, theMusicPlayMenu in play
// mode) that no other screen already has, in the kinds parts.ts builds. The
// numbers are measured from the retail meshes (THIRD_PARTIES.md) by the
// reference kit's cdparts.py (the measurement note,
// docs/live/web/notes/2026-11-30-cd-player-measurements.md): a flat piece's
// silhouette on x and z, a turned piece's profile, a shell's sphere band,
// the wire's centreline. Every part is in its mesh's own coordinates; the
// scene's transforms place it (cdPlayerLayout.ts). A mesh in more than one
// piece (the transport icons) has its other pieces as `<name>_1`, `_2`.
//
// Shared with the main menu, vertex for vertex, so not repeated here:
// MU_L3_arm01_01 is mainmenu5.xip's game_arm_2 (parts.ts `crescent`),
// MU_L3_arm01_02 game_arm_pin (`armPin`), MU_L3_arm01_05
// Main_memory_ringpin_3 (`pin`), MU_L3_podsupport_04 game_podsupport_4
// (`podSupport`); the B and A pods are the Games screen's (filesParts.ts).
// No retail mesh ships; the surfaces are this project's.

import type { Part } from "./parts";

export const CD_PLAYER_PARTS: Record<string, Part> = {
  // MU_L3_panel_backing [data] (music_playedit2.xip MU_L3_panel_backing-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_panel_backing: { kind: "plate", axes: "xz", lo: -0.058, hi: 0.23, outline: [[-10.45, -14.53], [-12.74, -12.43], [-12.62, -11.69], [-11.14, -11.68], [-11.14, -0.642], [-12.21, 0.41], [-12.21, 2.43], [-11.39, 3.204], [-0.116, 3.09], [0.467, 2.518], [8.187, 2.597], [10.49, -0.248], [17.05, -0.227], [17.98, -0.913], [17.98, -3.357], [9.567, -3.368], [9.553, -3.979], [9.193, -4.419], [9.188, -12.55], [6.591, -15], [0.136, -15.06], [-0.521, -14.54]] },
  // MU_L3_Line01 [data] (music_playedit2.xip MU_L3_Line01-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_Line01: { kind: "plate", axes: "xz", lo: -0.01, hi: 0, outline: [[-0.285, -0.998], [-8.102, -0.998], [-8.932, -0.153], [-8.932, 1.013], [-8.111, 1.85], [-0.869, 1.839], [-0.287, 1.268]] },
  // MU_L3_panel_timedisplay_01 [data] (music_playedit2.xip MU_L3_panel_timedisplay_01-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_panel_timedisplay_01: { kind: "plate", axes: "xz", lo: -0.75, hi: 0, outline: [[-2.126, -2.88], [-2.565, -2.441], [-2.564, -0.652], [4.281, -0.648], [4.752, -1.121], [4.746, -2.414], [4.295, -2.87]] },
  // MU_L3_panel_timedisplay_02 [data] (music_playedit2.xip MU_L3_panel_timedisplay_02-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_panel_timedisplay_02: { kind: "plate", axes: "xz", lo: 0, hi: 0.75, outline: [[-10.9, 3.52], [-10.9, 5.764], [-10.29, 6.362], [-3.698, 6.351], [-2.834, 7.203], [-2.257, 6.63], [-2.245, 3.511]] },
  // MU_L3_panel_support_01 [data] (music_playedit2.xip MU_L3_panel_support_01-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_panel_support_01: { kind: "plate", axes: "xz", lo: -0.003, hi: 0.75, outline: [[3.594, -1.035], [3.026, -0.462], [-5.518, -0.458], [-5.146, -0.094], [-2.35, -0.095], [-1.873, 0.401], [5.813, 0.397], [6.825, -0.627], [6.42, -1.037]], polyHoles: [[[4.342, -0.208], [4.541, -0.407], [4.741, -0.208], [4.541, -0.008]], [[5.327, -0.008], [5.128, -0.208], [5.327, -0.407], [5.527, -0.208]]] },
  // MU_L3_panel_support_02 [data] (music_playedit2.xip MU_L3_panel_support_02-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_panel_support_02: { kind: "plate", axes: "xz", lo: -0.75, hi: 0, outline: [[2.456, -9.615], [2.444, -3.246], [3.321, -3.245], [3.318, -3.956], [2.909, -4.362], [2.919, -9.137]] },
  // MU_L3_panel_support_03 [data] (music_playedit2.xip MU_L3_panel_support_03-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_panel_support_03: { kind: "plate", axes: "xz", lo: 0, hi: 0.75, outline: [[-3.321, 3.245], [-3.318, 5.065], [-3.111, 5.25], [-3.104, 7.27], [-2.456, 6.63], [-2.444, 3.246]] },
  // MU_L3_panel_tracklist [data] (music_playedit2.xip MU_L3_panel_tracklist-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_panel_tracklist: { kind: "plate", axes: "xz", lo: -0.272, hi: 0, outline: [[-3.372, -7.683], [-2.967, -7.276], [-2.964, 0.183], [-2.445, 0.696], [13.54, 0.696], [14.01, 0.221], [14.01, -9.897], [13.56, -10.35], [-2.968, -10.36], [-3.373, -9.949]] },
  // MU_L3_panel_header [data] (music_playedit2.xip MU_L3_panel_header-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_panel_header: { kind: "plate", axes: "xz", lo: -0.005, hi: 0.767, outline: [[-0.435, -2.164], [-6.749, -2.166], [-8.771, -0.144], [-7.742, 0.886], [-7.146, 0.278], [9.839, 0.28], [10.59, 1.02], [11.84, 1.02], [11.84, 0.467], [9.666, -1.703], [0.035, -1.693]] },
  // MU_L3_panel_audiocontrols [data] (music_playedit2.xip MU_L3_panel_audiocontrols-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_panel_audiocontrols: { kind: "plate", axes: "xz", lo: -0.781, hi: 0, outline: [[-11.05, -0.785], [-11.86, -0.028], [-11.86, 1.937], [-11.04, 2.774], [-0.153, 2.764], [0.429, 2.192], [7.788, 2.195], [8.945, 0.716], [7.809, -0.673], [7.409, -0.277], [-10.52, -0.232]] },
  // MU_L3_button_rewind [data] (music_playedit2.xip MU_L3_button_rewind-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_button_rewind: { kind: "plate", axes: "xz", lo: 0.265, hi: 0.5, outline: [[-0.67, -0.7], [-0.785, -0.669], [-0.869, -0.585], [-0.9, -0.47], [-0.9, 0.47], [-0.869, 0.585], [-0.785, 0.669], [-0.67, 0.7], [0.67, 0.7], [0.785, 0.669], [0.869, 0.585], [0.9, 0.47], [0.9, -0.47], [0.869, -0.585], [0.785, -0.669], [0.67, -0.7]] },
  // MU_L3_button_play_01 [data] (music_playedit2.xip MU_L3_button_play_01-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_button_play_01: { kind: "plate", axes: "xz", lo: 0.265, hi: 0.5, outline: [[-0.67, -0.7], [-0.785, -0.669], [-0.869, -0.585], [-0.9, -0.47], [-0.9, 0.47], [-0.869, 0.585], [-0.785, 0.669], [-0.67, 0.7], [0.67, 0.7], [0.785, 0.669], [0.869, 0.585], [0.9, 0.47], [0.9, -0.47], [0.869, -0.585], [0.785, -0.669], [0.67, -0.7]] },
  // MU_L3_button_stop_01 [data] (music_playedit2.xip MU_L3_button_stop_01-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_button_stop_01: { kind: "plate", axes: "xz", lo: 0.265, hi: 0.5, outline: [[-0.67, -0.7], [-0.785, -0.669], [-0.869, -0.585], [-0.9, -0.47], [-0.9, 0.47], [-0.869, 0.585], [-0.785, 0.669], [-0.67, 0.7], [0.67, 0.7], [0.785, 0.669], [0.869, 0.585], [0.9, 0.47], [0.9, -0.47], [0.869, -0.585], [0.785, -0.669], [0.67, -0.7]] },
  // MU_L3_button_play [data] (music_playedit2.xip MU_L3_button_play-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_button_play: { kind: "plate", axes: "xz", lo: 0.265, hi: 0.5, outline: [[-0.67, -0.7], [-0.785, -0.669], [-0.869, -0.585], [-0.9, -0.47], [-0.9, 0.47], [-0.869, 0.585], [-0.785, 0.669], [-0.67, 0.7], [0.67, 0.7], [0.785, 0.669], [0.869, 0.585], [0.9, 0.47], [0.9, -0.47], [0.869, -0.585], [0.785, -0.669], [0.67, -0.7]] },
  // MU_L3_button_repeat [data] (music_playedit2.xip MU_L3_button_repeat-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_button_repeat: { kind: "plate", axes: "xz", lo: 0.265, hi: 0.5, outline: [[-2.02, -0.7], [-2.135, -0.669], [-2.219, -0.585], [-2.25, -0.47], [-2.25, 0.47], [-2.219, 0.585], [-2.135, 0.669], [-2.02, 0.7], [2.02, 0.7], [2.135, 0.669], [2.219, 0.585], [2.25, 0.47], [2.25, -0.47], [2.219, -0.585], [2.135, -0.669], [2.02, -0.7]] },
  // MU_L3_button_random [data] (music_playedit2.xip MU_L3_button_random-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_button_random: { kind: "plate", axes: "xz", lo: 0.265, hi: 0.5, outline: [[-2.02, -0.7], [-2.135, -0.669], [-2.219, -0.585], [-2.25, -0.47], [-2.25, 0.47], [-2.219, 0.585], [-2.135, 0.669], [-2.02, 0.7], [2.02, 0.7], [2.135, 0.669], [2.219, 0.585], [2.25, 0.47], [2.25, -0.47], [2.219, -0.585], [2.135, -0.669], [2.02, -0.7]] },
  // MU_L3_timeslider [data] (music_playedit2.xip MU_L3_timeslider-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_timeslider: { kind: "plate", axes: "xz", lo: 0, hi: 0.28, outline: [[-0.305, -0.175], [-0.327, -0.147], [-0.34, -0.114], [-0.345, 0.079], [-0.34, 0.114], [-0.327, 0.147], [-0.305, 0.175], [-0.277, 0.196], [-0.245, 0.209], [-0.21, 0.214], [0.21, 0.214], [0.245, 0.209], [0.277, 0.196], [0.305, 0.175], [0.327, 0.147], [0.34, 0.114], [0.345, 0.079], [0.34, -0.114], [0.327, -0.147], [0.305, -0.175], [0.277, -0.196], [0.245, -0.209], [0.21, -0.214], [-0.21, -0.214], [-0.245, -0.209], [-0.277, -0.196]] },
  // MU_L3_timeslider_slot [data] (music_playedit2.xip MU_L3_timeslider_slot-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_timeslider_slot: { kind: "plate", axes: "xz", lo: 0, hi: 0.28, outline: [[-3.291, -0.175], [-3.326, 0.114], [-3.195, 0.214], [3.195, 0.214], [3.291, 0.175], [3.33, 0.079], [3.312, -0.147], [3.195, -0.214]] },
  // MU_L3_icon_rewind [data] (music_playedit2.xip MU_L3_icon_rewind-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_icon_rewind: { kind: "plate", axes: "xz", lo: -0.001, hi: 0.001, outline: [[-6.78, -0.236], [-6.997, -0.003], [-6.78, 0.236]] },
  // MU_L3_icon_rewind_1 [data] (music_playedit2.xip MU_L3_icon_rewind-FACES.xm (piece 1 of the mesh): the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_icon_rewind_1: { kind: "plate", axes: "xz", lo: -0.001, hi: 0.001, outline: [[-7.056, -0.236], [-7.273, -0.003], [-7.056, 0.236]] },
  // MU_L3_icon_rewind_2 [data] (music_playedit2.xip MU_L3_icon_rewind-FACES.xm (piece 2 of the mesh): the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_icon_rewind_2: { kind: "plate", axes: "xz", lo: -0.001, hi: 0.001, outline: [[-7.344, -0.239], [-7.392, -0.239], [-7.392, 0.231], [-7.343, 0.231]] },
  // MU_L3_icon_fast_forward [data] (music_playedit2.xip MU_L3_icon_fast_forward-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_icon_fast_forward: { kind: "plate", axes: "xz", lo: -0.001, hi: 0.001, outline: [[-6.78, -0.236], [-6.997, -0.003], [-6.78, 0.236]] },
  // MU_L3_icon_fast_forward_1 [data] (music_playedit2.xip MU_L3_icon_fast_forward-FACES.xm (piece 1 of the mesh): the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_icon_fast_forward_1: { kind: "plate", axes: "xz", lo: -0.001, hi: 0.001, outline: [[-7.056, -0.236], [-7.273, -0.003], [-7.056, 0.236]] },
  // MU_L3_icon_fast_forward_2 [data] (music_playedit2.xip MU_L3_icon_fast_forward-FACES.xm (piece 2 of the mesh): the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_icon_fast_forward_2: { kind: "plate", axes: "xz", lo: -0.001, hi: 0.001, outline: [[-7.344, -0.239], [-7.392, -0.239], [-7.392, 0.231], [-7.343, 0.231]] },
  // MU_L3_icon_pause [data] (music_playedit2.xip MU_L3_icon_pause-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_icon_pause: { kind: "plate", axes: "xz", lo: -0.005, hi: 0, outline: [[-0.37, 0.236], [-0.188, 0.236], [-0.188, -0.236], [-0.37, -0.236]] },
  // MU_L3_icon_pause_1 [data] (music_playedit2.xip MU_L3_icon_pause-FACES.xm (piece 1 of the mesh): the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_icon_pause_1: { kind: "plate", axes: "xz", lo: -0.005, hi: 0, outline: [[-0.091, 0.236], [0.091, 0.236], [0.091, -0.236], [-0.091, -0.236]] },
  // MU_L3_icon_stop [data] (music_playedit2.xip MU_L3_icon_stop-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_icon_stop: { kind: "plate", axes: "xz", lo: 0, hi: 0, outline: [[0.236, 0.236], [0.236, -0.236], [-0.236, -0.236], [-0.236, 0.236]] },
  // MU_L3_panel_playicon [data] (music_playedit2.xip MU_L3_panel_playicon-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_panel_playicon: { kind: "plate", axes: "xz", lo: 0, hi: 0, outline: [[0.315, -0.002], [-0.236, -0.236], [-0.236, 0.236]] },
  // MU_L3_arm01_04 [data] (music_playedit2.xip MU_L3_arm01_04-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_arm01_04: { kind: "plate", axes: "xz", lo: 0, hi: 3.7, outline: [[0.079, -10.64], [-0.526, -9.415], [-0.703, -7.254], [-0.571, -4.817], [0.167, -0.604], [-3.47, 2.904], [-0.681, 6.306], [4.077, 2.84], [4.795, -7.862], [4.494, -9.532], [4.158, -10.14], [3.253, -10.98], [2.12, -11.56], [1.009, -11.27]] },
  // MU_L3_arm01_06 [data] (music_playedit2.xip MU_L3_arm01_06-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_arm01_06: { kind: "plate", axes: "xz", lo: 0, hi: 3.7, outline: [[0.691, -11.21], [-0.189, -10.08], [-5.35, -5.018], [-5.386, 0.301], [-0.358, 2.91], [4.885, -2.161], [4.991, -8.933], [4.641, -10.15], [4.039, -11], [3.175, -11.52], [2.616, -11.67], [1.959, -11.62], [1.063, -11.43]] },
  // MU_L3_podsupport_05 [data] (music_playedit2.xip MU_L3_podsupport_05-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_podsupport_05: { kind: "plate", axes: "xz", lo: -6.5, hi: 0, outline: [[-7.07, -4.157], [-7.634, -3.038], [-7.594, -2.254], [-6.004, 0.441], [-4.022, 2.981], [0.706, 7.241], [3.405, 9.015], [5.83, 10.21], [8.934, 10.82], [13.31, 10.41], [16.6, 9.282], [20.61, 6.54], [16.278, 7.389], [13.42, 7.221], [9.81, 6.159], [6.553, 4.349], [4.582, 2.528], [1.334, -1.657], [-0.803, -5.187], [-2.726, -9.64], [-3.827, -6.859], [-4.808, -6.915], [-5.377, -6.655]] },
  // MU_L3_podsupport_06 [data] (music_playedit2.xip MU_L3_podsupport_06-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_podsupport_06: { kind: "plate", axes: "xz", lo: -2.95, hi: 0, outline: [[-1.089, 7.064], [-1.893, 7.736], [-2.181, 8.449], [-0.426, 7.446], [0.949, 6.363], [2.252, 4.808], [3.155, 3.066], [3.567, 1.732], [3.771, -0.102], [3.718, -1.763], [3.243, -3.762], [2.345, -3.07], [2.117, -2.363], [1.449, -1.633], [0.883, -1.333], [0.042, -1.443], [0.48, -0.344], [0.853, 1.222], [0.864, 3.008], [0.648, 4.228], [0.322, 5.191], [-0.212, 6.069]], polyHoles: [[[1.512, 0.062], [1.379, -0.472], [1.657, -0.935], [2.192, -1.068], [2.654, -0.79], [2.788, -0.255], [2.51, 0.207], [1.975, 0.341]]] },
  // MU_L3_tube_attachment_02 [data] (music_playedit2.xip MU_L3_tube_attachment_02-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_tube_attachment_02: { kind: "plate", axes: "xz", lo: 0, hi: 1.1, outline: [[-1.749, -0.128], [-2.483, 0.474], [-2.75, 0.893], [-1.62, 0.448], [-0.519, 0.229], [-0.132, 0.201], [0.548, 0.226], [1.684, 0.469], [1.566, 0.197], [0.81, -0.113], [0.794, -0.291], [1.125, -0.49], [1.231, -0.615], [1.181, -0.869], [1.037, -1.155], [0.531, -1.135], [-0.096, -0.964], [-1.036, -0.563]] },
  // GM_L2_Arm01_03 [data] (music_playedit2.xip GM_L2_Arm01_03-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  GM_L2_Arm01_03: { kind: "plate", axes: "xz", lo: -4.7, hi: 0, outline: [[-4.526, 9.772], [-5.525, 10.95], [-5.048, 11.31], [-4.693, 11.29], [-2.424, 9.57], [-1.331, 9.101], [3.355, 8.644], [5.068, 8.195], [6.786, 7.465], [8.48, 6.407], [10.12, 4.972], [12.54, 2.173], [12.7, 1.543], [12.32, 1.214], [11.35, 1.09], [9.828, 1.139], [8.021, 1.506], [6.777, 1.494], [5.68, 1.01], [4.014, -0.776], [3.393, -0.935], [2.915, -0.811], [1.545, 0.268], [-0.674, 3.106], [-2.374, 5.676], [-2.504, 6.904], [-3.035, 7.997], [-3.534, 8.573], [-4.171, 8.703]] },
  // MU_L3_arm01_00 [data] (music_playedit2.xip MU_L3_arm01_00-FACES.xm: the silhouette on x, z (the union of its triangles), simplified to 0.6% of its size; y its thickness)
  MU_L3_arm01_00: { kind: "plate", axes: "xz", lo: 0, hi: 2.95, outline: [[-3.321, -2.629], [-3.752, -0.973], [-3.874, 0.664], [-3.714, 2.484], [-3.397, 3.883], [-2.345, 3.07], [-2.117, 2.363], [-1.449, 1.633], [-0.883, 1.333], [-0.055, 1.463], [-0.48, 0.344], [-0.9, -1.561], [-0.864, -3.008], [-0.648, -4.228], [-0.322, -5.191], [0.083, -5.891], [1.089, -7.064], [1.881, -7.721], [2.181, -8.449], [0.426, -7.446], [-1.325, -5.994], [-2.508, -4.364]], polyHoles: [[[-1.744, 0.99], [-2.295, 1.044], [-2.71, 0.703], [-2.764, 0.152], [-2.423, -0.263], [-1.872, -0.317], [-1.457, 0.024], [-1.403, 0.575]]] },
  // MU_L3_arm01_03 [data] (music_playedit2.xip MU_L3_arm01_03-FACES.xm: the largest distance from its y axis at each height)
  MU_L3_arm01_03: { kind: "lathe", sides: 16, profile: [[0, 0], [0.303, 0], [0.405, 0.1], [0.405, 1.9], [0.303, 2], [0, 2]] },
  // MU_L3_podsocket_inner [data] (music_playedit2.xip MU_L3_podsocket_inner-FACES.xm: the largest distance from its y axis at each height)
  MU_L3_podsocket_inner: { kind: "lathe", sides: 20, profile: [[0, 0], [2.967, 0], [2.747, 0.411], [2.191, 1.14], [1.621, 1.507], [1.621, 1.732], [2.018, 2.119], [2.018, 2.398], [1.832, 2.953], [1.832, 3.206], [2.166, 3.762], [2.166, 4.062], [0, 4.062]] },
  // MU_L3_podsocket_outer [data] (music_playedit2.xip MU_L3_podsocket_outer-FACES.xm: the largest distance from its y axis at each height)
  MU_L3_podsocket_outer: { kind: "lathe", sides: 20, profile: [[0, -4.667], [2.976, -4.667], [2.976, -4.304], [2.632, -3.808], [2.632, -3.556], [2.845, -3.054], [2.845, -2.707], [2.705, -2.283], [2.705, -1.84], [3.022, -1.45], [3.756, -0.471], [3.869, 0], [0, 0]] },
  // MU_L3_pod_shell_01 [data] (music_playedit2.xip MU_L3_pod_shell_01-FACES.xm: a band of the sphere about its origin: r the largest |p|, lat from its y range, az from atan2(z, x))
  MU_L3_pod_shell_01: { kind: "shell", r: 6.266, lat: 36.1, az: [155, 298] },
  // MU_L3_pod_shell_02 [data] (music_playedit2.xip MU_L3_pod_shell_02-FACES.xm: a band of the sphere about its origin: r the largest |p|, lat from its y range, az from atan2(z, x))
  MU_L3_pod_shell_02: { kind: "shell", r: 6.5, lat: 30.76, az: [78.5, 109.5] },
  // MU_L3_pod_shell_03 [data] (music_playedit2.xip MU_L3_pod_shell_03-FACES.xm: a band of the sphere about its origin: r the largest |p|, lat from its y range, az from atan2(z, x))
  MU_L3_pod_shell_03: { kind: "shell", r: 6.124, lat: 37.92, az: [69.5, 111] },
  // MU_L3_tube_01 [data] (music_playedit2.xip MU_L3_tube_01-FACES.xm: its vertices run in one spiral: the centroids of each 24 in a row, every fourth; radius by eye from the spiral's spread (0.05))
  MU_L3_tube_01: { kind: "tube", radius: 0.05, points: [[4.472, 6.799, -2.483], [4.106, 6.757, -2.461], [3.815, 6.92, -2.401], [3.642, 7.147, -2.308], [3.57, 7.455, -2.182], [3.494, 7.752, -2.057], [3.415, 8.013, -1.878], [3.249, 8.196, -1.714], [2.755, 8.367, -1.275], [2.233, 8.488, -0.791], [1.748, 8.477, -0.342], [1.316, 8.394, 0.11], [0.968, 8.214, 0.442], [0.759, 7.92, 0.7], [0.678, 7.54, 0.799], [0.744, 7.38, 0.864], [0.78, 7.226, 0.979], [0.821, 7.078, 1.086], [0.847, 6.969, 1.252], [0.842, 6.861, 1.421], [0.84, 6.803, 1.643], [0.777, 6.772, 1.895], [0.707, 6.675, 2.32], [0.633, 6.473, 2.659], [0.608, 6.183, 2.838], [0.599, 5.855, 2.905], [0.6, 5.556, 2.775], [0.643, 5.28, 2.462], [0.666, 5.11, 1.927], [0.744, 4.974, 1.349], [0.825, 4.736, 0.833], [0.95, 4.481, 0.411], [1.098, 4.144, 0.066], [1.254, 3.826, -0.225], [1.455, 3.477, -0.435], [1.646, 3.142, -0.614], [1.838, 2.864, -0.716], [1.959, 2.577, -0.767], [2.062, 2.337, -0.788], [2.116, 2.096, -0.742], [2.15, 1.873, -0.707], [2.179, 1.659, -0.616], [2.175, 1.437, -0.541], [2.993, 3.224, -1.204]] },
  // MU_L3_text_tracklist01 [data] (music_playedit2.xip MU_L3_text_tracklist01-FACES.xm: its x and z size)
  MU_L3_text_tracklist01: { kind: "quad", w: 12.942, h: 11.742 },
};
