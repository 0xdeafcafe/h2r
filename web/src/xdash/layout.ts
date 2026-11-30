// The main menu's scene, as the retail scene file lays it out
// (docs/live/web/xdash/main-menu.md, "The layout"): each group's transform (VRML's
// translation, rotation as axis and angle, scale and scale orientation; the
// retail engine, and menu.ts, ignore the scale orientation),
// which part it draws (parts.ts) and in which material, in the file's order,
// which is the order things draw in. Numbers only, read from the scene
// script (THIRD_PARTIES.md); the menu's state (the item positions for four
// items, which item is selected) is in menu.ts.

export type V3 = readonly [number, number, number];
export type V4 = readonly [number, number, number, number];

/** One shape: a part (parts.ts) in a material (materials.ts). */
export interface Shape {
  geo: string;
  mat: string;
  /** The name the script uses to swap this shape's material. */
  matDef?: string;
}

export interface Group {
  name?: string;
  t?: V3;
  r?: V4;
  s?: number | V3;
  so?: V4;
  spin?: { kind: "Spinner" | "Waver"; rpm: number; axis: V3 };
  hidden?: true;
  /** The transform's fade: how long its alpha and moves take (seconds). */
  fade?: number;
  kids?: (Group | Shape)[];
}

export const isShape = (n: Group | Shape): n is Shape => "geo" in n;

/** theMainMenuLevel and its siblings in the main menu's scene. */
export const MAIN_MENU_SCENE: Group[] = [
  { name: "theMainMenuLevel", kids: [
    { name: "ring", t: [-57.98, -13.69, -84.76], s: 1.08, kids: [
      { name: "Rotating_Large_X", t: [0, 0, 0], s: 0.9259, kids: [
        { name: "Large_X_Spinner", spin: { kind: "Spinner", rpm: 0, axis: [0, 0, 2] }, kids: [
          { name: "podsupport_3a", t: [45.13, 0.6928, 2.796], r: [0.01226, 0.9999, -0.0036, -1.432], s: [19, 2.072, 8.992], so: [-0.1188, 0.9879, 0.1001, -0.141], hidden: true, kids: [
            { geo: "linkPlateMirror", mat: "PanelBacking_01", matDef: "podsupport_3a_material" },
          ] },
          { name: "podsupport_1a", t: [-45.13, 0.3111, 2.796], r: [-0.7546, 0.00236, 0.6562, -3.126], s: [19, 2.072, 8.992], so: [-0.1188, 0.9879, 0.1001, -0.141], hidden: true, kids: [
            { geo: "linkPlate", mat: "PanelBacking_01" },
          ] },
          { name: "podsupport_2a", t: [-4.415, 41.96, 2.796], r: [-0.6003, 0.5989, 0.53, -4.089], s: [19, 2.072, 8.992], so: [-0.1188, 0.9879, 0.1001, -0.141], hidden: true, kids: [
            { geo: "linkPlate", mat: "PanelBacking_01" },
          ] },
          { name: "podsupport_4a", t: [-4.415, -41.96, 2.796], r: [0.5574, 0.5392, 0.6313, -2.018], s: [19, 2.072, 8.992], so: [-0.1188, 0.9879, 0.1001, -0.141], hidden: true, kids: [
            { geo: "linkPlateMirror", mat: "PanelBacking_01" },
          ] },
          { name: "podsupport_3", t: [45.13, 0.6928, 2.796], r: [0.01226, 0.9999, -0.0036, -1.432], s: [19, 2.072, 8.992], so: [-0.1188, 0.9879, 0.1001, -0.141], kids: [
            { geo: "linkPlateMirror", mat: "FlatSrfc/PodParts", matDef: "podsupport_3_material" },
          ] },
          { name: "podsupport_1", t: [-45.13, 0.3111, 2.796], r: [-0.7546, 0.00236, 0.6562, -3.126], s: [19, 2.072, 8.992], so: [-0.1188, 0.9879, 0.1001, -0.141], kids: [
            { geo: "linkPlate", mat: "FlatSrfc/PodParts" },
          ] },
          { name: "podsupport_2", t: [-4.415, 41.96, 2.796], r: [-0.6003, 0.5989, 0.53, -4.089], s: [19, 2.072, 8.992], so: [-0.1188, 0.9879, 0.1001, -0.141], kids: [
            { geo: "linkPlate", mat: "FlatSrfc/PodParts" },
          ] },
          { name: "podsupport_4", t: [-4.415, -41.96, 2.796], r: [0.5574, 0.5392, 0.6313, -2.018], s: [19, 2.072, 8.992], so: [-0.1188, 0.9879, 0.1001, -0.141], kids: [
            { geo: "linkPlateMirror", mat: "FlatSrfc/PodParts" },
          ] },
          { name: "podsupport_ring", t: [48.43, 94.71, 105.5], r: [-0.07556, 0.7043, 0.7059, -2.989], s: 6.409, kids: [
            { geo: "ring", mat: "FlatSrfc/PodParts" },
          ] },
        ] },
      ] },
      { name: "theMenuItems", kids: [
        { name: "Main_memory_ringpin_2", r: [0.9975, -0.04792, 0.05259, -1.573], s: [6.057, 6.927, 6.057], so: [0.00893, 0.9983, -0.05752, -0.08113], kids: [
          { name: "theMemoryItem", kids: [
            { geo: "pin", mat: "FlatSrfc/PodParts" },
            { name: "music_arm03", t: [-0.3115, -0.7851, 0.4781], r: [0.1276, -0.01139, -0.9918, -1.591], s: [0.2251, 0.2575, 0.2575], so: [-0.4474, 0.8919, 0.06636, -0.1566], kids: [
              { geo: "linkPlate", mat: "FlatSrfc/PodParts" },
              { name: "memory_arm_04", t: [-6.689, 0.2368, -4.083], r: [0.0014, -0.01584, 0.9999, -3.163], s: 1.296, kids: [
                { geo: "crescent", mat: "FlatSrfc/PodParts" },
                { name: "memory", t: [5.701, 15.4, -1.711], r: [-0.6021, -0.5996, -0.5273, -2.191], s: 0.4581, kids: [
                  { name: "pod_rotate_structure1", t: [-31.01, -4.135, -10.43], kids: [
                    { name: "Pod_1_Spinner", spin: { kind: "Spinner", rpm: 0, axis: [0, 0, 2] }, kids: [
                      { name: "game_podsupport_09", t: [7.24, 4.402, 2.442], r: [-0.4014, 0.8647, -0.302, -1.753], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts", matDef: "podsupportMaterial" },
                      ] },
                      { name: "game_podsupport_10", t: [-3.08, 7.282, 2.861], r: [-0.6896, 0.3146, -0.6522, -2.669], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_11", t: [-5.69, -2.973, 1.715], r: [0.6725, 0.244, 0.6987, -2.514], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_12", t: [4.64, -5.295, 1.36], r: [0.3156, 0.8547, 0.4122, -1.672], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsocket_inner02", t: [0, 0, 0], r: [0.9949, -0.00265, -0.101, -1.675], s: 0.3296, kids: [
                        { geo: "socketInner", mat: "MenuCell" },
                      ] },
                    ] },
                  ] },
                  { name: "game_podshell_07", t: [-32.3, -3.419, -3.64], r: [-0.9969, -0.0637, 0.04646, -1.47], s: 0.3296, kids: [
                    { geo: "shell09", mat: "MenuCell" },
                  ] },
                  { name: "game_podshell_08", t: [-32.3, -3.419, -3.64], r: [-0.2055, -0.7361, -0.645, -2.839], s: 0.3296, kids: [
                    { geo: "shell10", mat: "MenuCell" },
                  ] },
                  { name: "game_podshell_09", t: [-32.3, -3.419, -3.64], r: [-0.2142, -0.7351, -0.6432, -2.82], s: 0.3296, kids: [
                    { geo: "shell11", mat: "MenuCell" },
                  ] },
                  { name: "game_nozzle02", t: [-29.04, 3.861, -5.73], r: [0.3398, 0.9044, -0.2579, -1.602], s: 0.3296, kids: [
                    { geo: "nozzle", mat: "CellEgg/Parts" },
                    { name: "game_nozzledial02", t: [-0.6575, 6.793, -0.7879], r: [0.6596, -0.6712, -0.3383, -3.784], kids: [
                      { geo: "dial", mat: "CellEgg/Parts" },
                    ] },
                  ] },
                  { name: "game_pod02", t: [-32.3, -3.419, -3.64], r: [-0.9225, -0.3292, -0.2017, -1.575], s: 0.3296, kids: [
                    { geo: "sphere:25", mat: "MenuCell" },
                  ] },
                  { name: "gamepod_backing02", t: [-32.3, -3.419, -3.64], r: [-0.9938, -0.1114, 0.00292, -1.478], s: 0.3296, kids: [
                    { geo: "disc", mat: "TextBacking" },
                  ] },
                  { name: "game_arm04", t: [-34.17, 4.055, -0.6153], r: [0.07824, 0.06969, 0.9945, -1.575], s: 1.35, kids: [
                    { geo: "hiddenArm", mat: "FlatSrfc/PodParts" },
                  ] },
                  { name: "music_tube", t: [-14.78, -25.05, 2.837], r: [-0.9999, -0.00873, 0.00888, -1.553], s: 5.523, kids: [
                    { geo: "music_tube", mat: "Tubes" },
                  ] },
                  { name: "music_tube_0", t: [-16.16, -26.09, 2.88], r: [-0.9999, -0.00873, 0.00888, -1.553], s: 5.523, kids: [
                    { geo: "music_tube_0", mat: "Tubes" },
                  ] },
                  { name: "games_panel_support", t: [-23.52, -7.377, 2.082], r: [-0.5857, -0.5707, 0.5756, -4.179], s: 2.04, kids: [
                    { geo: "panelSupport", mat: "FlatSurfaces" },
                  ] },
                  { name: "music_metapanel", t: [-12.03, -17.93, 4.047], r: [0.00254, -0.701, 0.7131, -3.149], s: 1.591, kids: [
                    { geo: "music_metapanel", mat: "GameHilite", matDef: "MemoryPanelMaterial" },
                  ] },
                  { name: "game_select_pod_inner02", t: [-31.96, -3.733, -3.075], r: [-0.3352, 0.9207, -0.1997, -0.4248], s: 0.5988, kids: [
                    { geo: "sphere:10.54", mat: "EggGlowPulse" },
                  ] },
                  { name: "memory_text", t: [-14.379, -10.54, 3.903], r: [-1, 0.00297, 0.00389, -1.551], s: [7, 0, 7], kids: [
                    { r: [-1, 0, 0, 1.571], kids: [
                      { geo: "text:Heading:MEMORY", mat: "NavType", matDef: "MemoryTextMaterial" },
                    ] },
                  ] },
                ] },
                { name: "music_arm_pin02", t: [-1.495, -1.031, 4.525], r: [-0.00853, -1, -0.00392, -2.201], s: [1.294, 2.019, 1.294], so: [0.0626, 0.9976, 0.03028, -0.266], kids: [
                  { geo: "armPin", mat: "FlatSrfc/PodParts" },
                ] },
              ] },
            ] },
          ] },
        ] },
        { name: "Main_memory_ringpin_3", r: [0.9975, -0.04792, 0.05259, -1.573], s: [6.057, 6.927, 6.057], so: [0.00893, 0.9983, -0.05752, -0.08113], kids: [
          { name: "theMusicItem", kids: [
            { geo: "pin", mat: "FlatSrfc/PodParts" },
            { name: "game_arm1", t: [-0.3521, -0.7823, 0.518], r: [0.1276, -0.01139, -0.9918, -1.591], s: [0.2251, 0.2575, 0.2575], so: [-0.3804, 0.9218, 0.07438, -0.1515], kids: [
              { geo: "linkPlate", mat: "FlatSrfc/PodParts" },
              { name: "game_arm_2", t: [-6.689, 0.2368, -4.083], r: [0.0014, -0.01584, 0.9999, -3.163], s: 1.296, kids: [
                { geo: "crescent", mat: "FlatSrfc/PodParts" },
                { name: "music", t: [5.673, 15.93, -1.773], r: [-0.6021, -0.5996, -0.5273, -2.191], s: 0.4581, kids: [
                  { name: "pod_rotate_structure2", t: [-32.78, -4.461, -10.33], kids: [
                    { name: "Pod_2_Spinner", spin: { kind: "Spinner", rpm: 0, axis: [0, 0, 2] }, kids: [
                      { name: "game_podsupport_1", t: [7.24, 3.8715, 2.441], r: [-0.4014, 0.8647, -0.302, -1.753], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_2", t: [-3.08, 7.282, 2.859], r: [-0.6896, 0.3146, -0.6522, -2.669], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_3", t: [-5.67999, -2.973, 1.714], r: [0.6725, 0.244, 0.6987, -2.514], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_4", t: [4.64, -5.295, 1.358], r: [0.3156, 0.8547, 0.4122, -1.672], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsocket_inner", t: [0, 0, 0], r: [0.9949, -0.00265, -0.101, -1.675], s: 0.3296, kids: [
                        { geo: "socketInner", mat: "MenuCell" },
                      ] },
                    ] },
                  ] },
                  { name: "game_podshell_1", t: [-32.07, -3.745, -3.542], r: [-0.9969, -0.0637, 0.04646, -1.47], s: 0.3296, kids: [
                    { geo: "shell09", mat: "MenuCell" },
                  ] },
                  { name: "game_podshell_2", t: [-32.07, -3.745, -3.542], r: [-0.2142, -0.7351, -0.6432, -2.82], s: 0.3296, kids: [
                    { geo: "shell11", mat: "MenuCell" },
                  ] },
                  { name: "game_podshell_3", t: [-32.07, -3.745, -3.542], r: [-0.2055, -0.7361, -0.645, -2.839], s: 0.3296, kids: [
                    { geo: "shell10", mat: "MenuCell" },
                  ] },
                  { name: "game_nozzle", t: [-28.8, 3.534, -5.631], r: [0.3398, 0.9044, -0.2579, -1.602], s: 0.3296, kids: [
                    { geo: "nozzle", mat: "CellEgg/Parts" },
                    { name: "game_nozzledial", t: [-0.6575, 6.793, -0.7879], r: [0.6596, -0.6712, -0.3383, -3.784], kids: [
                      { geo: "dial", mat: "CellEgg/Parts" },
                    ] },
                  ] },
                  { name: "game_pod", t: [-32.07, -3.745, -3.542], r: [-0.9225, -0.3292, -0.2017, -1.575], s: 0.3296, kids: [
                    { geo: "sphere:25", mat: "MenuCell" },
                  ] },
                  { name: "gamepod_backing", t: [-32.07, -3.745, -3.542], r: [-0.9938, -0.1114, 0.00292, -1.478], s: 0.3296, kids: [
                    { geo: "disc", mat: "TextBacking" },
                  ] },
                  { name: "game_arm01", t: [-33.93, 3.729, -0.5168], r: [0.07824, 0.06969, 0.9945, -1.575], s: 1.35, kids: [
                    { geo: "hiddenArm", mat: "FlatSrfc/PodParts" },
                  ] },
                  { name: "games_tube", t: [-16.33, -25.71, 2.877], r: [-0.9999, -0.00873, 0.00888, -1.553], s: 5.523, kids: [
                    { geo: "games_tube", mat: "Tubes" },
                  ] },
                  { name: "games_tube_0", t: [-14.95, -24.67, 2.835], r: [-0.9999, -0.00873, 0.00888, -1.553], s: 5.523, kids: [
                    { geo: "games_tube_0", mat: "Tubes" },
                  ] },
                  { name: "music_panel_support", t: [-23.88, -7.148, 2.04], r: [-0.5857, -0.5707, 0.5756, -4.179], s: 2.04, kids: [
                    { geo: "panelSupport", mat: "FlatSurfaces" },
                  ] },
                  { name: "games_metapanel", t: [-12.27, -17.87, 3.95], r: [0.00254, -0.701, 0.7131, -3.149], s: 1.591, kids: [
                    { geo: "games_metapanel", mat: "GameHilite", matDef: "MusicPanelMaterial" },
                  ] },
                  { name: "game_select_pod_inner", t: [-31.72, -4.059, -2.976], r: [-0.3352, 0.9207, -0.1997, -0.4248], s: 0.5988, kids: [
                    { geo: "sphere:10.54", mat: "EggGlowPulse" },
                  ] },
                  { name: "music_text", t: [-14.665, -10.57, 3.916], r: [-1, 0.00297, 0.00389, -1.551], s: [7, 0, 7], kids: [
                    { r: [-1, 0, 0, 1.571], kids: [
                      { geo: "text:Heading:MUSIC", mat: "NavType", matDef: "MusicTextMaterial" },
                    ] },
                  ] },
                ] },
                { name: "game_arm_pin", t: [-1.507, -1.074, 4.436], r: [-0.00853, -1, -0.00392, -2.201], s: [1.294, 2.019, 1.294], so: [0.08382, 0.9955, 0.04429, -0.1949], kids: [
                  { geo: "armPin", mat: "FlatSrfc/PodParts" },
                ] },
              ] },
            ] },
          ] },
        ] },
        { name: "Main_Online_ringpin", r: [0.9975, -0.04792, 0.05259, -1.573], s: [6.057, 6.927, 6.057], so: [0.00893, 0.9983, -0.05752, -0.08113], kids: [
          { name: "theOnlineItem", kids: [
            { geo: "pin", mat: "FlatSrfc/PodParts" },
            { name: "game_arm1", t: [-0.3521, -0.7823, 0.518], r: [0.1276, -0.01139, -0.9918, -1.591], s: [0.2251, 0.2575, 0.2575], so: [-0.3804, 0.9218, 0.07438, -0.1515], kids: [
              { geo: "linkPlate", mat: "FlatSrfc/PodParts" },
              { name: "game_arm_2", t: [-6.689, 0.2368, -4.083], r: [0.0014, -0.01584, 0.9999, -3.163], s: 1.296, kids: [
                { geo: "crescent", mat: "FlatSrfc/PodParts" },
                { name: "music", t: [5.673, 15.93, -1.773], r: [-0.6021, -0.5996, -0.5273, -2.191], s: 0.4581, kids: [
                  { name: "pod_rotate_structure3", t: [-32.78, -4.461, -10.33], kids: [
                    { name: "Pod_3_Spinner", spin: { kind: "Spinner", rpm: 0, axis: [0, 0, 2] }, kids: [
                      { name: "game_podsupport_1", t: [7.24, 4.40205, 2.441], r: [-0.4014, 0.8647, -0.302, -1.753], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_2", t: [-3.08, 7.282, 2.859], r: [-0.6896, 0.3146, -0.6522, -2.669], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_3", t: [-5.57, -2.973, 1.714], r: [0.6725, 0.244, 0.6987, -2.514], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_4", t: [4.64, -5.295, 1.358], r: [0.3156, 0.8547, 0.4122, -1.672], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsocket_inner", t: [0, 0, 0], r: [0.9949, -0.00265, -0.101, -1.675], s: 0.3296, kids: [
                        { geo: "socketInner", mat: "MenuCell" },
                      ] },
                    ] },
                  ] },
                  { name: "game_podshell_1", t: [-32.07, -3.745, -3.542], r: [-0.9969, -0.0637, 0.04646, -1.47], s: 0.3296, kids: [
                    { geo: "shell09", mat: "MenuCell" },
                  ] },
                  { name: "game_podshell_2", t: [-32.07, -3.745, -3.542], r: [-0.2142, -0.7351, -0.6432, -2.82], s: 0.3296, kids: [
                    { geo: "shell11", mat: "MenuCell" },
                  ] },
                  { name: "game_podshell_3", t: [-32.07, -3.745, -3.542], r: [-0.2055, -0.7361, -0.645, -2.839], s: 0.3296, kids: [
                    { geo: "shell10", mat: "MenuCell" },
                  ] },
                  { name: "game_nozzle01", t: [-28.8, 3.534, -5.631], r: [0.3398, 0.9044, -0.2579, -1.602], s: 0.3296, kids: [
                    { geo: "nozzle", mat: "CellEgg/Parts" },
                    { name: "game_nozzledial01", t: [-0.6575, 6.793, -0.7879], r: [0.6596, -0.6712, -0.3383, -3.784], kids: [
                      { geo: "dial", mat: "CellEgg/Parts" },
                    ] },
                  ] },
                  { name: "game_pod", t: [-32.07, -3.745, -3.542], r: [-0.9225, -0.3292, -0.2017, -1.575], s: 0.3296, kids: [
                    { geo: "sphere:25", mat: "MenuCell" },
                  ] },
                  { name: "gamepod_backing", t: [-32.07, -3.745, -3.542], r: [-0.9938, -0.1114, 0.00292, -1.478], s: 0.3296, kids: [
                    { geo: "disc", mat: "TextBacking" },
                  ] },
                  { name: "game_arm02", t: [-33.93, 3.729, -0.5168], r: [0.07824, 0.06969, 0.9945, -1.575], s: 1.35, kids: [
                    { geo: "hiddenArm", mat: "FlatSrfc/PodParts" },
                  ] },
                  { name: "games_tube", t: [-16.33, -25.71, 2.877], r: [-0.9999, -0.00873, 0.00888, -1.553], s: 5.523, kids: [
                    { geo: "games_tube", mat: "Tubes" },
                  ] },
                  { name: "games_tube_0", t: [-14.95, -24.67, 2.835], r: [-0.9999, -0.00873, 0.00888, -1.553], s: 5.523, kids: [
                    { geo: "games_tube_0", mat: "Tubes" },
                  ] },
                  { name: "music_panel_support", t: [-23.88, -7.148, 2.04], r: [-0.5857, -0.5707, 0.5756, -4.179], s: 2.04, kids: [
                    { geo: "panelSupport", mat: "FlatSurfaces" },
                  ] },
                  { name: "games_metapanel", t: [-12.27, -17.87, 3.95], r: [0.00254, -0.701, 0.7131, -3.149], s: 1.591, kids: [
                    { geo: "games_metapanel", mat: "GameHilite", matDef: "OnlinePanelMaterial" },
                  ] },
                  { name: "game_select_pod_inner04", t: [-31.72, -4.059, -2.976], r: [-0.3352, 0.9207, -0.1997, -0.4248], s: 0.5988, kids: [
                    { geo: "sphere:10.54", mat: "EggGlowPulse" },
                  ] },
                  { name: "music_text", t: [-14.665, -10.57, 3.916], r: [-1, 0.00297, 0.00389, -1.551], s: [7, 0, 7], kids: [
                    { r: [-1, 0, 0, 1.571], kids: [
                      { geo: "text:Heading:XONLINE", mat: "NavType", matDef: "OnlineTextMaterial" },
                    ] },
                  ] },
                ] },
                { name: "game_arm_pin", t: [-1.507, -1.074, 4.436], r: [-0.00853, -1, -0.00392, -2.201], s: [1.294, 2.019, 1.294], so: [0.08382, 0.9955, 0.04429, -0.1949], kids: [
                  { geo: "armPin", mat: "FlatSrfc/PodParts" },
                ] },
              ] },
            ] },
          ] },
        ] },
        { name: "Main_memory_ringpin_4", r: [0.9975, -0.04792, 0.05259, -1.573], s: [6.057, 6.927, 6.057], so: [0.00893, 0.9983, -0.05752, -0.08113], kids: [
          { name: "theLauncherItem", kids: [
            { geo: "pin", mat: "FlatSrfc/PodParts" },
            { name: "launcher_arm03", t: [-0.4166, -0.8015, 0.4635], r: [0.1276, -0.01139, -0.9918, -1.591], s: [0.2251, 0.2575, 0.2575], so: [-0.4387, 0.8961, 0.06744, -0.1559], kids: [
              { geo: "linkPlate", mat: "FlatSrfc/PodParts" },
              { name: "launcher_arm_04", t: [-6.689, 0.2368, -4.083], r: [0.0014, -0.01584, 0.9999, -3.163], s: 1.296, kids: [
                { geo: "crescent", mat: "FlatSrfc/PodParts" },
                { name: "launcher", t: [5.641, 15.51, -1.711], r: [-0.6021, -0.5996, -0.5273, -2.191], s: 0.4581, kids: [
                  { name: "pod_rotate_structure4", t: [-33.25, -4.746, -10.29], kids: [
                    { name: "Pod_4_Spinner", spin: { kind: "Spinner", rpm: 0, axis: [0, 0, 2] }, kids: [
                      { name: "game_podsupport_13", t: [7.24, 4.4022, 2.441], r: [-0.4014, 0.8647, -0.302, -1.753], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_14", t: [-3.08, 7.282, 2.86], r: [-0.6896, 0.3146, -0.6522, -2.669], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_15", t: [-5.68, -2.973, 1.714], r: [0.6725, 0.244, 0.6987, -2.514], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_16", t: [4.64, -5.294, 1.359], r: [0.3156, 0.8547, 0.4122, -1.672], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsocket_inner03", t: [0, 0, 0], r: [0.9949, -0.00265, -0.101, -1.675], s: 0.3296, kids: [
                        { geo: "socketInner", mat: "MenuCell" },
                      ] },
                    ] },
                  ] },
                  { name: "game_podshell_10", t: [-32.54, -4.03, -3.501], r: [-0.9969, -0.0637, 0.04646, -1.47], s: 0.3296, kids: [
                    { geo: "shell09", mat: "MenuCell" },
                  ] },
                  { name: "game_podshell_11", t: [-32.54, -4.03, -3.501], r: [-0.2055, -0.7361, -0.645, -2.839], s: 0.3296, kids: [
                    { geo: "shell10", mat: "MenuCell" },
                  ] },
                  { name: "game_podshell_12", t: [-32.54, -4.03, -3.501], r: [-0.2142, -0.7351, -0.6432, -2.82], s: 0.3296, kids: [
                    { geo: "shell11", mat: "MenuCell" },
                  ] },
                  { name: "game_nozzle03", t: [-29.28, 3.249, -5.591], r: [0.3398, 0.9044, -0.2579, -1.602], s: 0.3296, kids: [
                    { geo: "nozzle", mat: "CellEgg/Parts" },
                    { name: "game_nozzledial03", t: [-0.6575, 6.793, -0.7879], r: [0.6596, -0.6712, -0.3383, -3.784], kids: [
                      { geo: "dial", mat: "CellEgg/Parts" },
                    ] },
                  ] },
                  { name: "game_pod03", t: [-32.54, -4.03, -3.501], r: [-0.9225, -0.3292, -0.2017, -1.575], s: 0.3296, kids: [
                    { geo: "sphere:25", mat: "MenuCell" },
                  ] },
                  { name: "gamepod_backing03", t: [-32.54, -4.03, -3.501], r: [-0.9938, -0.1114, 0.00292, -1.478], s: 0.3296, kids: [
                    { geo: "disc", mat: "TextBacking" },
                  ] },
                  { name: "game_arm03", t: [-34.4, 3.444, -0.4763], r: [0.07824, 0.06969, 0.9945, -1.575], s: 1.35, kids: [
                    { geo: "hiddenArm", mat: "FlatSrfc/PodParts" },
                  ] },
                  { name: "launcher_tube", t: [-16.01, -25.79, 2.971], r: [-0.9999, -0.00873, 0.00888, -1.553], s: 5.523, kids: [
                    { geo: "settings_tube", mat: "Tubes" },
                  ] },
                  { name: "launcher_tube_0", t: [-14.63, -24.74, 2.929], r: [-0.9999, -0.00873, 0.00888, -1.553], s: 5.523, kids: [
                    { geo: "settings_tube_0", mat: "Tubes" },
                  ] },
                  { name: "launcher_panel_support", t: [-23.51, -6.908, 2.461], r: [-0.5857, -0.5707, 0.5756, -4.179], s: 2.04, kids: [
                    { geo: "panelSupport", mat: "FlatSurfaces" },
                  ] },
                  { name: "launcher_metapanel", t: [-11.79, -17.68, 4.164], r: [0.00254, -0.701, 0.7131, -3.149], s: 1.591, kids: [
                    { geo: "settings_text_metapanel", mat: "GameHilite", matDef: "LauncherPanelMaterial" },
                  ] },
                  { name: "game_select_pod_inner03", t: [-32.2, -4.344, -2.936], r: [-0.3352, 0.9207, -0.1997, -0.4248], s: 0.5988, kids: [
                    { geo: "sphere:10.54", mat: "EggGlowPulse" },
                  ] },
                  { name: "launcher_text", t: [-13.937, -10.38, 4.323], r: [-1, 0.00297, 0.00389, -1.551], s: [7, 0, 7], so: [0.5271, 0.6813, 0.508, -0.1771], kids: [
                    { r: [-1, 0, 0, 1.571], kids: [
                      { geo: "text:Heading:LAUNCHER", mat: "NavType", matDef: "LauncherTextMaterial" },
                    ] },
                  ] },
                ] },
                { name: "launcher_arm_pin02", t: [-1.506, -1.191, 4.435], r: [-0.00853, -1, -0.00392, -2.201], s: [1.294, 2.019, 1.294], so: [0.04902, 0.9986, 0.0213, -0.3469], kids: [
                  { geo: "armPin", mat: "FlatSrfc/PodParts" },
                ] },
              ] },
            ] },
          ] },
        ] },
        { name: "Main_memory_ringpin_5", r: [0.9975, -0.04792, 0.05259, -1.573], s: [6.057, 6.927, 6.057], so: [0.00893, 0.9983, -0.05752, -0.08113], kids: [
          { name: "theSettingsItem", kids: [
            { geo: "pin", mat: "FlatSrfc/PodParts" },
            { name: "settings_arm03", t: [-0.4166, -0.8015, 0.4635], r: [0.1276, -0.01139, -0.9918, -1.591], s: [0.2251, 0.2575, 0.2575], so: [-0.4387, 0.8961, 0.06744, -0.1559], kids: [
              { geo: "linkPlate", mat: "FlatSrfc/PodParts" },
              { name: "settings_arm_04", t: [-6.689, 0.2368, -4.083], r: [0.0014, -0.01584, 0.9999, -3.163], s: 1.296, kids: [
                { geo: "crescent", mat: "FlatSrfc/PodParts" },
                { name: "settings", t: [5.641, 15.51, -1.711], r: [-0.6021, -0.5996, -0.5273, -2.191], s: 0.4581, kids: [
                  { name: "pod_rotate_structure5", t: [-33.25, -4.746, -10.29], kids: [
                    { name: "Pod_5_Spinner", spin: { kind: "Spinner", rpm: 0, axis: [0, 0, 2] }, kids: [
                      { name: "game_podsupport_53", t: [7.24, 4.4022, 2.441], r: [-0.4014, 0.8647, -0.302, -1.753], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_54", t: [-3.08, 7.282, 2.86], r: [-0.6896, 0.3146, -0.6522, -2.669], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_55", t: [-5.68, -2.973, 1.714], r: [0.6725, 0.244, 0.6987, -2.514], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsupport_56", t: [4.64, -5.294, 1.359], r: [0.3156, 0.8547, 0.4122, -1.672], s: 1.472, kids: [
                        { geo: "podSupport", mat: "FlatSrfc/PodParts" },
                      ] },
                      { name: "game_podsocket_inner05", t: [0, 0, 0], r: [0.9949, -0.00265, -0.101, -1.675], s: 0.3296, kids: [
                        { geo: "socketInner", mat: "MenuCell" },
                      ] },
                    ] },
                  ] },
                  { name: "game_podshell_50", t: [-32.54, -4.03, -3.501], r: [-0.9969, -0.0637, 0.04646, -1.47], s: 0.3296, kids: [
                    { geo: "shell09", mat: "MenuCell" },
                  ] },
                  { name: "game_podshell_51", t: [-32.54, -4.03, -3.501], r: [-0.2055, -0.7361, -0.645, -2.839], s: 0.3296, kids: [
                    { geo: "shell10", mat: "MenuCell" },
                  ] },
                  { name: "game_podshell_52", t: [-32.54, -4.03, -3.501], r: [-0.2142, -0.7351, -0.6432, -2.82], s: 0.3296, kids: [
                    { geo: "shell11", mat: "MenuCell" },
                  ] },
                  { name: "game_nozzle05", t: [-29.28, 3.249, -5.591], r: [0.3398, 0.9044, -0.2579, -1.602], s: 0.3296, kids: [
                    { geo: "nozzle", mat: "CellEgg/Parts" },
                    { name: "game_nozzledial05", t: [-0.6575, 6.793, -0.7879], r: [0.6596, -0.6712, -0.3383, -3.784], kids: [
                      { geo: "dial", mat: "CellEgg/Parts" },
                    ] },
                  ] },
                  { name: "game_pod05", t: [-32.54, -4.03, -3.501], r: [-0.9225, -0.3292, -0.2017, -1.575], s: 0.3296, kids: [
                    { geo: "sphere:25", mat: "MenuCell" },
                  ] },
                  { name: "gamepod_backing05", t: [-32.54, -4.03, -3.501], r: [-0.9938, -0.1114, 0.00292, -1.478], s: 0.3296, kids: [
                    { geo: "disc", mat: "TextBacking" },
                  ] },
                  { name: "game_arm05", t: [-34.4, 3.444, -0.4763], r: [0.07824, 0.06969, 0.9945, -1.575], s: 1.35, kids: [
                    { geo: "hiddenArm", mat: "FlatSrfc/PodParts" },
                  ] },
                  { name: "settings_tube", t: [-16.01, -25.79, 2.971], r: [-0.9999, -0.00873, 0.00888, -1.553], s: 5.523, kids: [
                    { geo: "settings_tube", mat: "Tubes" },
                  ] },
                  { name: "settings_tube_0", t: [-14.63, -24.74, 2.929], r: [-0.9999, -0.00873, 0.00888, -1.553], s: 5.523, kids: [
                    { geo: "settings_tube_0", mat: "Tubes" },
                  ] },
                  { name: "settings_panel_support", t: [-23.51, -6.908, 2.461], r: [-0.5857, -0.5707, 0.5756, -4.179], s: 2.04, kids: [
                    { geo: "panelSupport", mat: "FlatSurfaces" },
                  ] },
                  { name: "settings_metapanel", t: [-11.79, -17.68, 4.164], r: [0.00254, -0.701, 0.7131, -3.149], s: 1.591, kids: [
                    { geo: "settings_text_metapanel", mat: "GameHilite", matDef: "SettingsPanelMaterial" },
                  ] },
                  { name: "game_select_pod_inner05", t: [-32.2, -4.344, -2.936], r: [-0.3352, 0.9207, -0.1997, -0.4248], s: 0.5988, kids: [
                    { geo: "sphere:10.54", mat: "EggGlowPulse" },
                  ] },
                  { name: "settings_text", t: [-13.937, -10.38, 4.323], r: [-1, 0.00297, 0.00389, -1.551], s: [7, 0, 7], so: [0.5271, 0.6813, 0.508, -0.1771], kids: [
                    { r: [-1, 0, 0, 1.571], kids: [
                      { geo: "text:Heading:SETTINGS", mat: "NavType", matDef: "SettingsTextMaterial" },
                    ] },
                  ] },
                ] },
                { name: "settings_arm_pin02", t: [-1.506, -1.191, 4.435], r: [-0.00853, -1, -0.00392, -2.201], s: [1.294, 2.019, 1.294], so: [0.04902, 0.9986, 0.0213, -0.3469], kids: [
                  { geo: "armPin", mat: "FlatSrfc/PodParts" },
                ] },
              ] },
            ] },
          ] },
        ] },
      ] },
    ] },
    { name: "select", t: [162, -217.5, -36.47], kids: [
      { t: [-12, 10, 0], kids: [
        { name: "Main_select_text_select", t: [-19.85, 60.05, -4.62], r: [-0.993, 0.08268, -0.08379, -1.588], kids: [
          { t: [-12, 0, 0], r: [1, 0, 0, -1.571], s: [10, 12, 0], kids: [
            { geo: "text:body:SELECT", mat: "XBoxGreen" },
          ] },
        ] },
        { name: "Main_select_probe", t: [-66.78, 115.1, -8.603], r: [-0.7908, 0.5123, 0.3349, -1.95], kids: [
          { geo: "probe", mat: "FlatSurfaces" },
        ] },
        { name: "Main_select_probearm", t: [-68.66, 116.9, -9.057], r: [-0.7908, 0.5123, 0.3349, -1.95], kids: [
          { geo: "probeArm", mat: "FlatSurfaces" },
        ] },
        { name: "Main_select_tube", t: [22.67, 25.09, 3.836], r: [-0.9841, 0.1253, -0.126, -1.598], kids: [
          { geo: "Main_select_tube", mat: "Tubes" },
        ] },
        { name: "Main_select_pod_inner", t: [-47.41, 60.54, -14.6], r: [-0.1647, 0.986, -0.02608, -0.06431], kids: [
          { geo: "sphere:10.54", mat: "CellEgg/Parts" },
        ] },
        { name: "Main_select_pod_outer", t: [-47.41, 60.54, -14.6], r: [-0.1647, 0.986, -0.02608, -0.06431], kids: [
          { geo: "sphere:11.55", mat: "CellEgg/Parts" },
        ] },
        { name: "select_pod_HL", t: [-47.41, 60.54, -14.6], r: [-0.1647, 0.986, -0.02608, -0.06431], kids: [
          { geo: "sphere:11.53", mat: "EggGlow" },
        ] },
        { name: "Main_select_text_a", t: [-47.22, 55.81, -14.64], r: [-0.995, 0.06974, -0.07099, -1.586], kids: [
          { t: [-1, 0, 0], r: [1, 0, 0, -1.571], s: 15, kids: [
            { geo: "text:heading:A", mat: "NavType" },
          ] },
        ] },
      ] },
    ] },
    { name: "main_pod", t: [-61.69, -13.4, 0.3374], s: 1.13, kids: [
      { name: "MainPod_1_Spinner", spin: { kind: "Spinner", rpm: 0, axis: [0, 0, 2] }, kids: [
        { name: "Main_memory_podshell_09", t: [-0.3039, 0.6514, 11.73], r: [-0.9988, 0.03352, 0.03437, -1.57], s: 1.626, kids: [
          { geo: "shell09", mat: "MenuCell" },
        ] },
      ] },
      { name: "MainPod_2_Spinner", spin: { kind: "Spinner", rpm: 0, axis: [0, 0, 2] }, kids: [
        { name: "Main_memory_podshell_10", t: [-0.3038, 0.6514, 11.73], r: [-0.2107, -0.6921, -0.6904, -2.727], s: 1.626, kids: [
          { geo: "shell10", mat: "MenuCell" },
        ] },
      ] },
      { name: "MainPod_3_Spinner", spin: { kind: "Spinner", rpm: 0, axis: [0, 0, 2] }, kids: [
        { name: "Main_memory_podshell_11", t: [-0.3039, 0.6513, 11.73], r: [-0.2201, -0.6906, -0.6889, -2.709], s: 1.626, kids: [
          { geo: "shell11", mat: "MenuCell" },
        ] },
      ] },
    ] },
    { name: "main_poda", t: [-61.69, -13.4, 0.3374], s: 1.13, kids: [
      { name: "MainPod_4_Spinner", spin: { kind: "Spinner", rpm: 0, axis: [0, 0, 2] }, kids: [
        { name: "Main_memory_podarm_1", t: [14.4, 31.13, -19.72], r: [0.3916, -0.9201, 0.00085, -3.143], s: 1.626, kids: [
          { geo: "claw", mat: "MenuCell" },
        ] },
        { name: "Main_memory_podarm_2", t: [-30.89, 15.31, -19.64], r: [-0.9275, 0.3737, 0, -3.139], s: 1.626, kids: [
          { geo: "claw", mat: "MenuCell" },
        ] },
        { name: "Main_memory_podarm_3", t: [-15.06, -29.97, -19.55], r: [-0.9201, -0.3916, 0.00086, -3.14], s: 1.626, kids: [
          { geo: "claw", mat: "MenuCell" },
        ] },
        { name: "Main_memory_podarm_4", t: [30.22, -14.15, -19.63], r: [-0.3737, -0.9275, 0.00121, -3.142], s: 1.626, kids: [
          { geo: "claw", mat: "MenuCell" },
        ] },
        { name: "Main_memory_podsocket_outer02", t: [-0.3351, 0.5753, -22.12], r: [0.9999, 0.00922, -0.01016, -1.573], s: 1.626, kids: [
          { geo: "socketOuter", mat: "MenuCell" },
        ] },
        { name: "Main_memory_podsocket_inner02", t: [-0.3351, 0.5753, -22.12], r: [0.9999, 0.00922, -0.01016, -1.573], s: 1.626, kids: [
          { geo: "socketInner", mat: "MenuCell" },
        ] },
      ] },
      { name: "Main_memory_pod03", t: [-0.3039, 0.6514, 11.73], r: [-0.9501, -0.2212, -0.2199, -1.62], s: 1.626, kids: [
        { geo: "sphere:25", mat: "FlatSrfc/PodParts" },
      ] },
    ] },
    { name: "Main_pod_backing01", t: [-58.22, -12.68, 29.98], r: [-0.9937, -0.08844, 0.06897, -1.576], s: 1.5, kids: [
      { geo: "disc", mat: "MainMenuOrb" },
    ] },
    { name: "Main_pod_backing02", t: [-58.22, -12.1, 15], r: [-0.9937, -0.08844, 0.06897, -1.576], s: 43, kids: [
      { spin: { kind: "Spinner", rpm: 7.75, axis: [0, 2, 2] }, kids: [
        { geo: "orbCell", mat: "InnerWall_01" },
      ] },
      { spin: { kind: "Spinner", rpm: 7.75, axis: [2, 2, 0] }, kids: [
        { geo: "orbCell", mat: "InnerWall_01" },
      ] },
      { spin: { kind: "Spinner", rpm: 7.75, axis: [2, 0, 2] }, kids: [
        { geo: "orbCell", mat: "InnerWall_01" },
      ] },
      { spin: { kind: "Waver", rpm: 5, axis: [0, 1, 0] }, kids: [
        { geo: "orbCell", mat: "InnerWall_01" },
      ] },
    ] },
    { name: "gasorb", t: [-54.88, -15.1, 29.98], r: [-0.9937, -0.08844, 0.06897, -1.576], s: 43, hidden: true, kids: [
      { spin: { kind: "Spinner", rpm: 5, axis: [0, 2, 2] }, kids: [
        { geo: "disc", mat: "MenuCell" },
      ] },
    ] },
  ] },
];
