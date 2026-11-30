// The Live Today scene (docs/live/web/xdash.md, "The ACCOUNT screen"), as
// the retail livetoday.xip lays it out (its default.xap, numbers only;
// THIRD_PARTIES.md): the panel with its tubes, grills, chrome lines, main
// and top panels, footer, header band and glow cylinder; the A (select) and
// B (back) pods; the message of the day's picture (hidden: no MOTD picture);
// the four menu bars; the status icons; and the words, in the file's order.
// A shape's part is liveParts.ts's, its material resolved in live.ts. A word
// is `text:<face>:<word>[:<justify>]`, the Text node's justify (begin when it
// names none). An empty `text:body:` is a word the screen fills, by its node's name. The
// menu and status words in the file are placeholders ("LIVE TODAY ... MENU")
// and are dropped here.

import type { Group } from "./layout";

export const LIVE_SCENE: Group = { name: "theLiveTodayInline", kids: [
  { name: "panel", t: [100.9, 3.892, -226.2], kids: [
    { name: "tube_01", t: [4.444, 2.335, -1.211], s: 0.1811, kids: [
      { geo: "tube_01", mat: "Tubes" },
    ] },
    { name: "tube_02", t: [2.178, -2.523, -1.039], s: 0.1811, kids: [
      { geo: "tube_02", mat: "Tubes" },
    ] },
    { name: "top_grill", t: [-1.475, 2.852, -1.025], r: [-0.7792, -0.6267, -0.00676, -3.153], s: [1.257, 0.9901, 0.9901], kids: [
      { geo: "top_grill", mat: "grill grey" },
    ] },
    { name: "lower_grill", t: [-1.539, -2.823, -1.025], r: [-0.01932, -0.0166, 0.9997, -1.495], s: [1.257, 0.9901, 0.9901], kids: [
      { geo: "lower_grill", mat: "grill grey" },
    ] },
    { name: "Line07", t: [-3.126, 2.068, -0.8992], r: [-1, 0, 0, -1.571], kids: [
      { geo: "Line07", mat: "LiveChrome" },
    ] },
    { name: "Line05", t: [1.234, -0.6242, -0.7507], r: [-1, 0, 0, -1.571], kids: [
      { geo: "Line05", mat: "grey" },
    ] },
    { name: "Line06", t: [-0.437, -1.37, -0.8154], r: [-1, 0, 0, -1.571], s: 1.02, kids: [
      { geo: "Line06", mat: "grill grey" },
    ] },
    { name: "mainpanel", t: [-0.2136, -0.7641, -0.616], r: [-1, 0, 0, -1.571], kids: [
      { geo: "mainpanel", mat: "dark green panels" },
    ] },
    { name: "top_panel", t: [0.4019, 1.985, -0.5914], r: [-1, 0, 0, -1.571], kids: [
      { geo: "top_panel", mat: "dark green panels falloff" },
    ] },
    { name: "footer", t: [-0.007278, -2.361, -0.6284], r: [-1, 0, 0, -1.571], kids: [
      { geo: "footer", mat: "footer" },
    ] },
    { name: "header", t: [0.1007, 2.321, -0.3681], r: [-1, 0, 0, -1.571], s: [1, 0.1873, 1], kids: [
      { geo: "header", mat: "live header" },
    ] },
    { name: "Cylinder02", t: [-3.899, 1.894, -0.3508], r: [-0.5774, -0.5774, 0.5774, -2.094], s: 1.27, kids: [
      { geo: "Cylinder02", mat: "orangeEggGlow" },
    ] },
  ] },
  { name: "select", t: [104, 0.8018, -226], r: [0.2179, 0.9744, -0.05533, -0.5099], s: 0.9648, kids: [
    { name: "S_Lang_select_pod_inner01", t: [0.972, -4.161, 0.7659], r: [0, -1, 0, -0.08727], s: 0.1811, kids: [
      { geo: "S_Lang_select_pod_inner01", mat: "CellEgg/Parts" },
    ] },
    { name: "S_Lang_select_text_a01", t: [0.04042, 0.7937, -0.5574], r: [-0.9981, -0.04358, 0.04358, -1.573], s: 0.1497, kids: [
      { t: [-0.1, 0, 0.1], r: [1, 0, 0, -1.571], s: 1.8, kids: [
        { geo: "text:heading:A:middle", mat: "NavType" },
      ] },
    ] },
    { name: "S_Lang_select_pod_outer01", t: [0.972, -4.161, 0.7659], r: [0, -1, 0, -0.08727], s: 0.1811, kids: [
      { geo: "S_Lang_select_pod_outer01", mat: "CellEgg/Parts" },
    ] },
    { name: "S_Lang_select_text_select01", t: [-0.4956, 0.8455, -0.2726], r: [-0.9459, -0.2182, 0.2402, -1.722], s: 0.1811, kids: [
      { t: [1.5, 0, 0.3], r: [1, 0, 0, -1.571], s: 1.4, kids: [
        { geo: "text:body:SELECT:end", mat: "NavType" },
      ] },
    ] },
  ] },
  { name: "gamepic", t: [101.9, 4.872, -226.7], r: [0, 0.7071, 0.7071, -3.142], s: 0.25, hidden: true, kids: [
    { geo: "gamepic", mat: "MotdIcon" },
  ] },
  { name: "back", t: [97.78, 0.7099, -226], r: [0.2179, 0.9744, -0.05533, -0.5099], s: 0.9648, kids: [
    { name: "S_Lang_select_pod_inner02", t: [0.972, -4.161, 0.7659], r: [0, -1, 0, -0.08727], s: 0.1811, kids: [
      { geo: "S_Lang_select_pod_inner02", mat: "CellEgg/Parts" },
    ] },
    { name: "S_Lang_select_text_a02", t: [0.04042, 0.7937, -0.5574], r: [-0.9981, -0.04358, 0.04358, -1.573], s: 0.1497, kids: [
      { t: [-0.1, 0, 0.1], r: [1, 0, 0, -1.571], s: 2.0, kids: [
        { geo: "text:heading:B:middle", mat: "NavType" },
      ] },
    ] },
    { name: "S_Lang_select_pod_outer02", t: [0.972, -4.161, 0.7659], r: [0, -1, 0, -0.08727], s: 0.1811, kids: [
      { geo: "S_Lang_select_pod_outer02", mat: "CellEgg/Parts" },
    ] },
    { name: "S_Lang_select_text_select02", t: [0.5135, 0.8179, -0.8134], r: [-0.9464, -0.2124, 0.2434, -1.737], s: 0.1811, kids: [
      { t: [-1, 0, 0.3], r: [1, 0, 0, -1.571], s: 1.5, kids: [
        { geo: "text:body:BACK", mat: "NavType" },
      ] },
    ] },
  ] },
  { name: "Highlight_05", t: [99.58, 4.731, -226.8], r: [-1, 0, 0, -1.571], s: 1.164, kids: [
    { geo: "Highlight_05", mat: "highlight" },
  ] },
  { name: "Highlight_06", t: [99.58, 5.244, -226.8], r: [-1, 0, 0, -1.571], s: 1.164, kids: [
    { geo: "Highlight_06", mat: "button" },
  ] },
  { name: "Highlight_07", t: [99.58, 4.217, -226.8], r: [-1, 0, 0, -1.571], s: 1.164, kids: [
    { geo: "Highlight_07", mat: "button" },
  ] },
  { name: "Highlight_08", t: [99.58, 3.704, -226.8], r: [-1, 0, 0, -1.571], s: 1.164, kids: [
    { geo: "Highlight_08", mat: "button" },
  ] },
  { name: "Icon_02", t: [97.77, 2.67, -226.6], s: 0.7445, kids: [
    { name: "Shape11", t: [-0.02165, 0.007375, -1.4e-05], r: [-1, 0, 0, -1.571], kids: [
      { geo: "Shape11", mat: "NavType" },
    ] },
    { name: "Shape10", t: [-0.02164, 0.007375, -1.4e-05], r: [-1, 0, 0, -1.571], kids: [
      { geo: "Shape10", mat: "NavType" },
    ] },
  ] },
  { name: "message_Text_01", t: [103.6, 4.791, -226.7], r: [-1, -0.002227, 0.000831, -1.572], s: 2.114, kids: [
    { t: [-0.97, 0, 0.025], r: [1, 0, 0, -1.571], s: 0.13, kids: [
      { geo: "text:body:", mat: "NavType" },
    ] },
  ] },
  { name: "Icon_01", t: [97.77, 3.147, -226.6], r: [-0.911, 0.2916, 0.2916, -1.664], s: 0.6004, kids: [
    { geo: "Icon_01", mat: "NavType" },
  ] },
  { name: "Icon_03", t: [97.77, 2.209, -226.6], r: [-1, 0, 0, -1.571], s: 0.6004, kids: [
    { geo: "Icon_03", mat: "NavType" },
  ] },
  { name: "Text_DATE", t: [103.9, 5.501, -226.5], r: [-1, -0.002227, 0.000831, -1.572], s: 2.579, kids: [
    { t: [0.14, 0, 0], r: [1, 0, 0, -1.571], s: 0.1, kids: [
      { geo: "text:body:", mat: "NavType" },
    ] },
  ] },
  { name: "Text_FRIENDS_01", t: [99.05, 3.093, -226.7], r: [-1, -0.000244, -0.000244, -1.571], s: 1.468, kids: [
    { t: [-0.6, 0, 0.03], r: [1, 0, 0, -1.571], s: 0.17, kids: [
      { geo: "text:body:", mat: "NavType" },
    ] },
  ] },
  { name: "Text_FRIENDS_03", t: [99.13, 2.548, -226.7], r: [-1, -0.000244, -0.000244, -1.571], s: 1.468, kids: [
    { t: [-0.65, 0, 0.3], r: [1, 0, 0, -1.571], s: 0.17, kids: [
      { geo: "text:body:", mat: "NavType" },
    ] },
  ] },
  { name: "Text_FRIENDS_02", t: [99.18, 3.046, -226.7], r: [-1, -0.000244, -0.000244, -1.571], s: 1.468, kids: [
    { t: [-0.685, 0, 0.32], r: [1, 0, 0, -1.571], s: 0.17, kids: [
      { geo: "text:body:", mat: "NavType" },
    ] },
  ] },
  { name: "text_gamertag", t: [103.1, 5.825, -226.3], r: [-1, 0, 0, -1.571], s: 0.2825, kids: [
    { t: [3.9, 0, 0], r: [1, 0, 0, -1.571], s: 0.9, kids: [
      { geo: "text:body:", mat: "NavType" },
    ] },
  ] },
  { name: "text_menu_01", t: [98.12, 5.15, -226.6], r: [-1, -0.000244, -0.000244, -1.571], s: 1.33, kids: [
    { t: [-0.33, 0, 0], r: [1, 0, 0, -1.571], s: 0.2, kids: [
      { geo: "text:body:", mat: "OrangeNavType" },
    ] },
  ] },
  { name: "text_menu_03", t: [98.98, 4.668, -226.6], r: [-1, -0.000244, -0.000244, -1.571], s: 1.33, kids: [
    { t: [-0.99, 0, 0.4], r: [1, 0, 0, -1.571], s: 0.2, kids: [
      { geo: "text:body:", mat: "OrangeNavType" },
    ] },
  ] },
  { name: "text_menu_02", t: [98.31, 5.175, -226.6], r: [-1, -0.000244, -0.000244, -1.571], s: 1.33, kids: [
    { t: [-0.47, 0, 0.4], r: [1, 0, 0, -1.571], s: 0.2, kids: [
      { geo: "text:body:", mat: "white" },
    ] },
  ] },
  { name: "text_menu_04", t: [98.28, 4.156, -226.6], r: [-1, -0.000244, -0.000244, -1.571], s: 1.33, kids: [
    { t: [-0.47, 0, 0.4], r: [1, 0, 0, -1.571], s: 0.2, kids: [
      { geo: "text:body:", mat: "OrangeNavType" },
    ] },
  ] },
] };
