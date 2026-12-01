// The code level (docs/live/web/xdash/code.md): retail's passcode verify
// level (LT.xap, passcodeverify.xip's scene) framed as the create capture is,
// with the confirm panel (confirm.ts) in its two states: `confirm`, CREATE
// ACCOUNT?, and `code`, SIGN-IN CODE (the code in the value bar, SHOW, COPY,
// APP and NEW, and while APP's setup shows, as on first look, the
// authenticator QR on the orb's disc).
// The level keeps its orientation and field of view [data]; its camera stands
// where the pod's sphere lands on the capture's orb [capture, solved]. The pod
// body gives way to the create orb (createOrb.ts), drawn over the level; the
// pod's tubes, arms and game modules stay behind it, and the B and A pods
// grow and move to the capture's [capture]. The level's own panel pieces,
// words, icons, ButtonGroup and asterisk line are not drawn (the owner's
// decision: the drawn panel replaces them). The parts are numbers
// (podParts.ts, filesParts.ts); no retail mesh ships (THIRD_PARTIES.md).

import * as THREE from "three";
import { createConfirmPanel, type ConfirmPanel, type ConfirmView } from "./confirm";
import { CREATE_CAPTURE } from "./confirmLayout";
import { createCreateOrb, stillCamera } from "./createOrb";
import { falloff, MATERIALS } from "./falloff";
import { createFilesMaterials } from "./filesMaterials";
import { dataText } from "./kit";
import type { V3, V4 } from "./layout";
import { fadeWithLevel, type Level } from "./level";
import { pulseHilites } from "./materials";
import { nodeMatrix } from "./message";
import { partGeometry } from "./parts";
import { ASPECT, RETAIL_SHAPE, type Viewpoint } from "./scene";
import { BODY_CAP, textMesh } from "./text";
import { createWall, type Shell, WALL } from "./wall";

/** The passcode verify level [data] (LT.xap:166-177): its viewpoint, and a
 * shell of scale 6.15 at (97.67, 4.819, -251.87). */
export const PASSCODE_LEVEL = {
  viewpoint: { position: [96.94, 4.728, -248.6], orientation: [0.1037, 0.9946, 0.00631, -0.1222], fov: 1.287 } satisfies Viewpoint,
  shell: { centre: [97.67, 4.819, -251.87] as V3, scale: 6.15 },
} as const;

/** The pod's sphere S_Home_videopod: its world centre and radius [data]
 * (pv/ mesh box through its transforms). It places the camera; it is not drawn. */
export const POD_SPHERE = { centre: [100.42, 5.357, -254.61] as V3, r: 1.95 } as const;

/** The capture's orb [capture] (create, as shot): centre (520, 143) px,
 * radius 59 px (y 85 to 202), which the pod's sphere lands on; and the glass
 * sphere the create orb's harness sphere fills, radius 58 px (the top rim y
 * 86 at x 515; 58 across x de-stretched) times a fit of 1.07 [by-eye] (the
 * harness sphere's picture is wider than the glass it shows). */
export const CAPTURE_ORB = { x: 520, y: 143, r: 59, glass: 58, fit: 1.07 } as const;

/** The B and A pods [capture] (create): grown 1.29 times (the B ring 26.2 x
 * 25 px of 415 de-stretched against ours at data size, 44 x 45 px of 942),
 * their centres moved to (172, 357) and (567, 356) px as shot. */
export const CAPTURE_PODS = { grow: 1.29, B: [172, 357], A: [567, 356] } as const;

/** The panel's plane stands this far in front of the sphere's near side, in
 * world units [derived] (the panel draws over the orb). */
const PANEL_GAP = 0.5;

/** The capture is a 4:3 picture; the dashboard draws its 1.5 projection
 * into it, so a capture pixel across is ASPECT / RETAIL_SHAPE of one up in
 * the camera's space [derived]. The panel and the camera are fitted on that
 * picture, so at any other window shape they stretch as the rest of the
 * world does (a function: scene.ts imports this module). */
const squeeze = () => ASPECT / RETAIL_SHAPE;

/** A capture pixel (as shot) on the 4:3 picture, as NDC. */
export function captureNdc(px: number, py: number): [number, number] {
  const C = CREATE_CAPTURE;
  return [((px - C.w / 2) / C.stretch) / (C.w / C.stretch / 2), 1 - (2 * py) / C.h];
}

/** The code level's viewpoint [capture + data]: the passcode level's
 * orientation and field of view, its position solved so the pod's sphere's
 * centre and radius land on the capture's orb. */
export function codeViewpoint(): Viewpoint {
  const vp = PASSCODE_LEVEL.viewpoint;
  const cam = stillCamera(vp);
  const T = Math.tan(vp.fov / 2);
  const [nx, ny] = captureNdc(CAPTURE_ORB.x, CAPTURE_ORB.y);
  const nr = (2 * CAPTURE_ORB.r) / CREATE_CAPTURE.h;
  const Z = POD_SPHERE.r / (nr * T);
  const local = new THREE.Vector3(nx * Z * T * ASPECT, ny * Z * T, -Z).applyQuaternion(cam.quaternion);
  const p = new THREE.Vector3(...POD_SPHERE.centre).sub(local);
  return { ...vp, position: [p.x, p.y, p.z] };
}

/** The shell [data + derived]: the level's centre (LT.xap:174-177), its
 * scale grown so the solved camera sits at the same share of its radius as
 * the data's camera does at scale 6.15. */
export function codeShell(vp: Viewpoint): Shell {
  const c = new THREE.Vector3(...PASSCODE_LEVEL.shell.centre);
  const k = PASSCODE_LEVEL.shell.scale / c.distanceTo(new THREE.Vector3(...PASSCODE_LEVEL.viewpoint.position));
  return { ...WALL, scale: k * c.distanceTo(new THREE.Vector3(...vp.position)), centre: PASSCODE_LEVEL.shell.centre };
}

/** The confirm panel's plane in the still camera's space [capture +
 * derived]: turned th = atan(F / x_vp) about the camera's vertical, F the
 * camera's focal length in de-stretched capture pixels and x_vp the
 * vanishing point's x from the middle (9.7 degrees); its pivot column at
 * `depth`; one plane unit one de-stretched capture pixel there. */
export function confirmPlane(depth: number): { position: THREE.Vector3; yaw: number; scale: number; squeeze: number } {
  const C = CREATE_CAPTURE;
  const F = C.h / 2 / Math.tan(PASSCODE_LEVEL.viewpoint.fov / 2);
  const yaw = Math.atan2(F, (C.vpx - C.w / 2) / C.stretch);
  const s = depth / F;
  return { position: new THREE.Vector3(((C.pivotX - C.w / 2) / C.stretch) * s, (C.h / 2 - C.vpy) * s, -F * s), yaw, scale: s, squeeze: squeeze() };
}

/** A node of the scene, as accounts.ts has them (message.ts `nodeMatrix`). */
interface Node {
  name?: string;
  t?: V3;
  r?: V4;
  s?: number | V3;
  so?: V4;
  shape?: { geo: string; mat: string } | { heading: string; mat: string } | { body: string; mat: string; justify?: "begin" | "end" };
  kids?: Node[];
}

// A passcode mesh that is an account one turned: x, y and z negated, or y
// alone (podParts.ts, "Passcode").
const NEGATED: V3 = [-1, -1, -1];
const FLIPPED: V3 = [1, -1, 1];
const part = (geo: string, mat: string, s?: V3): Node => (s ? { s, shape: { geo, mat } } : { shape: { geo, mat } });
const MODULE: Pick<Node, "r" | "t"> = { r: [0, 1, 0, -0.1309], t: [2.746, 1.8, -22.65] };
const POD = 0.465;
const PROBE = { back: { r: [0.7533, 0.3862, -0.5324, -1.747] as V4, so: [0.9813, 0.1803, 0.0675, -0.7155] as V4 }, select: { r: [-0.7865, 0.4999, 0.3626, -1.91] as V4, so: [0, 0.005536, 1, -0.4745] as V4 } };
const BALL_B: Pick<Node, "r" | "s" | "t"> = { r: [-1, 0, 0, -3.142], s: POD, t: [11.01, -11.29, 3.15] };
const BALL_A: Pick<Node, "s" | "t"> = { s: POD, t: [0.178, -10.33, 3.15] };

/** passcodeverify.xip's scene [data] (unpacked/passcodeverify/default.outline,
 * the line of each node in the comments), in node order, which is draw
 * order; the nodes the level doesn't draw left out (see the file's head). */
export const CODE_SCENE: Node[] = [
  { name: "auto_off", s: 0.2021, t: [98.07, 5.357, -264], kids: [ // 5
    { name: "Group02", t: [3.595, 5.057, 46.65], kids: [ // 9
      { name: "S_Home_tube_attachment_03", r: [-0.3543, 0.293, -0.8881, -1.419], s: 0.3745, so: [0.02913, -0.1539, -0.9877, -0.6082], t: [4.31, -19.33, 0.2846], kids: [ // 13
        { name: "S_Home_GameModule_142", ...MODULE, kids: [part("pod_module_142", "CellEgg/Parts", NEGATED)] }, // 17
      ] },
      { name: "S_Home_tube_attachment_02", r: [0.3683, 0.3384, 0.8659, -1.47], s: 0.3745, so: [0.2956, 0.07439, 0.9524, -0.431], t: [4.818, 8.342, 0.1159], kids: [ // 42
        { name: "S_Home_GameModule_144", ...MODULE, kids: [part("pod_module_144", "CellEgg/Parts", NEGATED)] }, // 46
      ] },
      { name: "S_Home_tube_attachment_01", r: [0.3465, 0.3243, 0.8802, -1.609], s: 0.3745, so: [0, -0.9932, 0.1166, -0.3151], t: [7.463, 8.638, 1.084], kids: [ // 71
        { name: "S_Home_GameModule_140", ...MODULE, kids: [part("pod_module_140", "CellEgg/Parts", NEGATED)] }, // 75
      ] },
      { name: "S_Home_tube_04", r: [1, 0, 0, -1.571], t: [0.9477, -18.69, 11.56], shape: { geo: "pv_tube_04", mat: "Tubes" } }, // 140
      { name: "S_Home_videopod_backing", r: [1, 0, 0, -1.571], s: 1.42, t: [10.78, -5.057, -6.674], kids: [part("pod_backing", "DarkenBacking", FLIPPED)] }, // 180
      { name: "S_Home_tube_01", r: [-1, 0, 0, -3.142], t: [-2.796, 3.084, 6.168], shape: { geo: "pv_tube_01", mat: "Tubes" } }, // 202
      { name: "S_Home_tube_03", r: [1, 0, 0, -1.571], t: [0.3441, -18.69, 11.51], shape: { geo: "pv_tube_03", mat: "Tubes" } }, // 221
      { name: "S_Home_tube_02", r: [-1, 0, 0, -3.142], t: [-5.189, 3.084, 7.115], shape: { geo: "pv_tube_02", mat: "Tubes" } }, // 240
      { name: "S_Home_videopod_backing01", r: [1, 0, 0, -1.571], s: [1.38, 0.537, 1.38], t: [12.04, -5.057, -9.169], kids: [part("pod_backing", "DarkenBacking", FLIPPED)] }, // 301
    ] },
    { name: "Group01", t: [-9.331, -1.42, 51.58], kids: [ // 1725
      { name: "S_Home_Arm_01", r: [0, -1, 0, -0.008727], s: 0.8475, so: [0, -1, 0, -0.111], t: [-8.632, -1.429, 11.55], kids: [part("pod_arm_04", "Cell_Light", NEGATED)] }, // 1729
      { name: "S_Home_Arm_02", r: [-0.889, 0, 0.4579, -3.142], s: [1.33, 1, 1], so: [0, -1, 0, -0.2531], t: [14.23, -3.38, -10.15], kids: [part("pod_arm_02", "Cell_Light", NEGATED)] }, // 1750
      { name: "S_Home_Arm_03", r: [-0.908, -0.01828, 0.4186, -3.221], s: 0.8621, so: [-0.009588, 1, 0, -0.7849], t: [1.047, -1.08, 1.023], kids: [part("pod_arm_03", "Cell_Light", NEGATED)] }, // 1771
      { name: "S_Home_Arm_05", r: [-0.889, 0, 0.4579, -3.142], s: [1.33, 1, 1], so: [0, -1, 0, -0.2531], t: [14.23, -2.03, -10.15], kids: [part("pod_arm_01", "Cell_Light", NEGATED)] }, // 1792
      { name: "S_Home_Arm_04", r: [-0.6788, 0, 0.7343, -3.142], s: 0.7752, t: [-2.954, -0.4968, 4.478], kids: [part("pod_arm_06", "Cell_Light", NEGATED)] }, // 1813
    ] },
    { name: "Group06", r: [0, -1, 0, -0.03491], s: 2.171, so: [0, 1, 0, -0.03302], t: [-16.49, -18.49, 58.98], kids: [ // 2050
      { name: "MU_back_probearm", ...PROBE.back, s: POD, t: [20.68, 14.96, 6.071], shape: { geo: "MU_back_probearm", mat: "FlatSurfaces" } }, // 2054
      { name: "MU_back_probe", ...PROBE.back, s: POD, t: [19.79, 14.11, 6.235], shape: { geo: "MU_back_probe", mat: "FlatSurfaces" } }, // 2075
      { name: "MU_back_pod_inner", ...BALL_B, shape: { geo: "MU_back_pod_inner", mat: "CellEgg/Parts" } }, // 2096
      { name: "MU_Text_b", s: [0.605, 0.605, 1], t: [1.889, 2.422, -0.4092], shape: { heading: "B", mat: "NavType" } }, // 2116
      { name: "MU_Text_back", s: [0.375, 0.475, 1], t: [1.1833, 2.156, -0.4092], shape: { body: "BACK", mat: "XBOXgreen", justify: "end" } }, // 2137
      { name: "MU_back_pod_outer", ...BALL_B, shape: { geo: "MU_back_pod_outer", mat: "CellEgg/Parts" } }, // 2158
      { name: "MU_back_tube", r: [0.9909, -0.09541, -0.09541, -1.58], s: POD, so: [0.01038, -0.2856, 0.9583, -0.08061], t: [-22.03, -27.75, 9.817], shape: { geo: "MU_back_tube", mat: "TubesFade" } }, // 2178
      { name: "MU_back_pod_HL", ...BALL_B, shape: { geo: "MU_back_pod_HL", mat: "EggGlow" } }, // 2199
    ] },
    { name: "Group07", r: [0, 1, 0, -0.1833], s: 2.171, so: [0, -1, 0, -0.1481], t: [8.965, -19.21, 60.53], kids: [ // 2225
      { name: "MU_Text_a", s: [0.605, 0.605, 1], t: [-1.959, 2.391, -0.4432], shape: { heading: "A", mat: "NavType" } }, // 2229
      { name: "MU_select_probearm", ...PROBE.select, s: POD, t: [-9.489, 15.92, 6.071], shape: { geo: "MU_select_probearm", mat: "FlatSurfaces" } }, // 2250
      { name: "MU_text_select", s: [0.375, 0.475, 1], t: [-1.2389, 2.156, -0.4093], shape: { body: "SELECT", mat: "XBOXgreen" } }, // 2271
      { name: "MU_select_probe", ...PROBE.select, s: POD, t: [-8.603, 15.06, 6.235], shape: { geo: "MU_select_probe", mat: "FlatSurfaces" } }, // 2292
      { name: "MU_select_pod_inner", ...BALL_A, shape: { geo: "MU_select_pod_inner", mat: "CellEgg/Parts" } }, // 2313
      { name: "MU_select_pod_outer", ...BALL_A, shape: { geo: "MU_select_pod_outer", mat: "CellEgg/Parts" } }, // 2332
      { name: "MU_select_tube", r: [-0.9909, 0.09541, -0.09541, -1.58], s: POD, so: [-0.01111, 0.4124, 0.911, -0.08898], t: [33.22, -26.79, 9.817], shape: { geo: "MU_select_tube", mat: "TubesFade" } }, // 2351
      { name: "MU_select_pod_HL", ...BALL_A, shape: { geo: "MU_select_pod_HL", mat: "EggGlow" } }, // 2372
    ] },
  ] },
];

/** The level's states: CREATE ACCOUNT? and SIGN-IN CODE, on the same panel
 * (no flight between them). */
export type CodeState = "confirm" | "code";

/** CREATE ACCOUNT?'s words [capture] (create: CREATE ACCOUNT?, GAMERTAG, YES,
 * NO; YES lit on arrival) and our hints (by eye: "Select YES to activate your
 * account." is the online service's). */
export function createConfirmView(gamertag: string, selected: 0 | 1 = 0): ConfirmView {
  return {
    heading: "CREATE ACCOUNT?",
    label: "GAMERTAG",
    value: gamertag,
    buttons: ["YES", "NO"],
    selected,
    hints: ["Select YES to make your account on this server.", "Select NO to choose another gamertag."],
  };
}

/** What SIGN-IN CODE shows: the code ("123-456", or null while there is none
 * to show, `note` in its place), whether it is revealed, the seconds until
 * it rolls (null for none), the otpauth URI to draw as a QR on the orb's
 * disc (null for none), and whether COPY CODE has just copied it. */
export interface SignInCode {
  code: string | null;
  revealed: boolean;
  left: number | null;
  qr: string | null;
  copied?: boolean;
  note?: string;
  /** The authenticator secret while APP's setup shows (with `qr`), for its hint. */
  secret?: string | null;
}

/** The masked code: an asterisk a digit [data] (the passcode level's
 * asterisk line, pv/ PasswordText), in the shown code's two groups [by-eye]. */
export const MASKED = "*** ***";

/** The value bar's words: the digits in two groups and the seconds left
 * after two spaces (`123 456  17s`, design.md section 7 [by-eye]: retail
 * shows no code), or the mask. */
export function codeValue(c: SignInCode): string {
  if (!c.code) return c.note ?? "";
  if (!c.revealed) return MASKED;
  const digits = c.code.replace(/[\s-]/g, "");
  const shown = /^\d{6}$/.test(digits) ? `${digits.slice(0, 3)} ${digits.slice(3)}` : c.code;
  return c.left === null ? shown : `${shown}  ${c.left}s`;
}

/** SIGN-IN CODE's buttons, left to right: SHOW, COPY, APP, NEW (the owner's
 * decision on account-page sheet 3: four short buttons in the approved row). */
export const CODE_BUTTONS = ["SHOW", "COPY", "APP", "NEW"] as const;

/** The secret in groups of four, as the 2D page showed it. */
const grouped = (s: string) => s.replace(/\s/g, "").replace(/(.{4})(?=.)/g, "$1 ");

/** SIGN-IN CODE's words (our words, by eye: retail shows no code; mock
 * code-ours, account-page sheet 3): the heading, the CODE plate, SHOW, COPY
 * (COPIED for a moment after a copy), APP and NEW, and each button's hint
 * (the hint tab says what each does; APP's, while its setup shows, the
 * secret to type in). */
export function signInCodeView(c: SignInCode, selected: number): ConfirmView {
  return {
    heading: "SIGN-IN CODE",
    label: "CODE",
    value: codeValue(c),
    buttons: ["SHOW", c.copied ? "COPIED" : "COPY", "APP", "NEW"],
    selected,
    hints: [
      "Show the code for 30 seconds. It changes every 30 seconds.",
      "Keep this code. It's how you sign in on another device.",
      c.qr && c.secret ? `Scan the orb, or type ${grouped(c.secret)}` : "Add your code to an authenticator app.",
      c.code ? "Make a new code. The old one stops working." : "Set up a code to sign in on another device.",
    ],
  };
}

/** The button lit on arriving at SIGN-IN CODE: COPY on first look, the
 * code showing [capture] (mock code-ours, signed off on sheet 10); SHOW
 * later, the code masked [by-eye]. */
export const arriveButton = (firstLook: boolean): number => (firstLook ? 1 : 0);

export type CodeInput = "left" | "right" | "select" | "back";
export type CodeOutcome = { kind: "none" } | { kind: "moved" } | { kind: "back" } | { kind: "answer"; button: number };

export interface CodeScreen {
  readonly level: Level;
  readonly state: CodeState;
  readonly confirm: ConfirmView;
  /** CREATE ACCOUNT?: new words and highlight on the panel, in place; the QR off. */
  showConfirm(v: ConfirmView): void;
  /** SIGN-IN CODE showing `c`, in place: the highlight on `selected`, or,
   * without one, where it is while the state is already SIGN-IN CODE (else
   * on SHOW). */
  showCode(c: SignInCode, selected?: number): void;
  /** Left and right move along the buttons (no wrap); A answers the lit one; B is back. */
  act(input: CodeInput, now: number): CodeOutcome;
  /** The pointer on button `i`: the highlight moves to it; false when it had it. */
  point(i: number): boolean;
  /** The meshes to point at: `button:0` on (one per button), `A`, `B`, and `qr` while it shows. */
  targets(): { key: string; meshes: THREE.Mesh[] }[];
  hover(which: "A" | "B" | null): void;
  advance(now: number): void;
}

/** The code level, its draw order from `firstOrder`. */
export function createCodeScreen(firstOrder = 6000): CodeScreen {
  const alpha = { value: 0 };
  const viewpoint = codeViewpoint();
  const group = new THREE.Group();
  group.name = "codeLevel";
  const wall = createWall(codeShell(viewpoint));
  group.add(wall.group);
  for (const m of [...wall.group.children] as THREE.Mesh[]) m.renderOrder += firstOrder;
  const mats = createFilesMaterials();
  const cellLight = falloff({ ...MATERIALS.podParts, twoSided: true });
  const material = (name: string, geo: THREE.BufferGeometry, p: string) => (name === "Cell_Light" ? cellLight : mats.get(name, geo, p));
  const named = new Map<string, THREE.Object3D>();
  let order = firstOrder + 10;
  const build = (n: Node, pod?: "A" | "B"): THREE.Object3D => {
    const o = new THREE.Object3D();
    o.matrixAutoUpdate = false;
    o.matrix.copy(nodeMatrix(n));
    if (n.name) { o.name = n.name; named.set(n.name, o); }
    const p = n.name === "Group06" ? "B" : n.name === "Group07" ? "A" : pod;
    const sh = n.shape;
    let mesh: THREE.Mesh | null = null;
    if (sh && "geo" in sh) {
      const geo = partGeometry(sh.geo);
      const m = !geo ? null : sh.mat === "EggGlow" && p ? mats.glow(p) : material(sh.mat, geo, sh.geo);
      if (geo && m) mesh = new THREE.Mesh(geo, m);
    } else if (sh && "heading" in sh) {
      mesh = textMesh("heading", sh.heading, sh.mat, "middle");
    } else if (sh && "body" in sh) {
      mesh = dataText(sh.body, sh.mat, sh.justify ?? "begin");
      mesh.scale.setScalar(BODY_CAP);
    }
    if (mesh) { mesh.renderOrder = order++; o.add(mesh); }
    for (const k of n.kids ?? []) o.add(build(k, p));
    return o;
  };
  for (const n of CODE_SCENE) group.add(build(n));

  const still = stillCamera(viewpoint);
  // The B and A pods grown about their own origin and moved so their outer
  // rings' centres land on the capture's, at their own depth [capture].
  group.updateMatrixWorld(true);
  const T = Math.tan(viewpoint.fov / 2);
  for (const [grp, ring, at] of [["Group06", "MU_back_pod_outer", CAPTURE_PODS.B], ["Group07", "MU_select_pod_outer", CAPTURE_PODS.A]] as const) {
    const g = named.get(grp)!, m = named.get(ring)!;
    for (const i of [0, 1, 2, 4, 5, 6, 8, 9, 10]) g.matrix.elements[i]! *= CAPTURE_PODS.grow;
    group.updateMatrixWorld(true);
    const c0 = new THREE.Box3().setFromObject(m).getCenter(new THREE.Vector3());
    const v = c0.clone().applyMatrix4(still.matrixWorldInverse);
    const [nx, ny] = captureNdc(at[0], at[1]);
    const want = new THREE.Vector3(nx * -v.z * T * ASPECT, ny * -v.z * T, v.z).applyMatrix4(still.matrixWorld);
    const inv = g.parent!.matrixWorld.clone().invert();
    const d = want.applyMatrix4(inv).sub(c0.clone().applyMatrix4(inv));
    g.matrix.elements[12]! += d.x; g.matrix.elements[13]! += d.y; g.matrix.elements[14]! += d.z;
  }

  // The orb over the level, its harness sphere on the capture's glass.
  const orb = createCreateOrb(order + 100);
  const sphere = new THREE.Vector3(...POD_SPHERE.centre).applyMatrix4(still.matrixWorldInverse);
  orb.place(still, sphere, (2 * CAPTURE_ORB.glass * CAPTURE_ORB.fit) / CREATE_CAPTURE.h);
  group.add(orb.group);

  // The confirm panel over the orb, on its plane in the still camera's space.
  const plane = confirmPlane(-sphere.z - POD_SPHERE.r - PANEL_GAP);
  const panel: ConfirmPanel = createConfirmPanel(createConfirmView(""), order + 2000);
  panel.group.position.copy(plane.position);
  panel.group.rotation.set(0, plane.yaw, 0);
  panel.group.scale.setScalar(plane.scale);
  const wrap = new THREE.Group();
  wrap.scale.set(plane.squeeze, 1, 1);
  wrap.add(panel.group);
  const holder = new THREE.Group();
  holder.matrixAutoUpdate = false;
  holder.matrix.copy(still.matrixWorld);
  holder.add(wrap);
  group.add(holder);
  fadeWithLevel(group, alpha);

  const podMeshes = (name: string) => { const out: THREE.Mesh[] = []; named.get(name)?.traverse((o) => { if ((o as THREE.Mesh).isMesh) out.push(o as THREE.Mesh); }); return out; };
  const level: Level = { name: "code", group, viewpoint, alpha };
  let state: CodeState = "confirm";
  let code: SignInCode | null = null;
  const select = (i: number): boolean => {
    if (panel.view.selected === i || i < 0 || i >= panel.view.buttons.length) return false;
    panel.show(state === "code" && code ? signInCodeView(code, i) : { ...panel.view, selected: i });
    return true;
  };
  return {
    level,
    get state() { return state; },
    get confirm() { return panel.view; },
    showConfirm(v) { state = "confirm"; code = null; orb.qr(null); panel.show(v); },
    showCode(c, selected) {
      const at = selected ?? (state === "code" ? panel.view.selected : 0);
      state = "code";
      code = c;
      orb.qr(c.qr);
      panel.show(signInCodeView(c, at));
    },
    act(input, now) {
      switch (input) {
        case "left": return select(panel.view.selected - 1) ? { kind: "moved" } : { kind: "none" };
        case "right": return select(panel.view.selected + 1) ? { kind: "moved" } : { kind: "none" };
        case "back": mats.flash("B", now); return { kind: "back" };
        case "select": mats.flash("A", now); return { kind: "answer", button: panel.view.selected };
        default: return { kind: "none" };
      }
    },
    point: select,
    targets: () => [
      ...panel.view.buttons.map((_, i) => ({ key: `button:${i}`, meshes: panel.buttonMeshes(i) })),
      { key: "B", meshes: podMeshes("MU_back_pod_outer") },
      { key: "A", meshes: podMeshes("MU_select_pod_outer") },
      ...(orb.qrMesh.visible ? [{ key: "qr", meshes: [orb.qrMesh] }] : []),
    ],
    hover: (which) => mats.hover(which),
    advance(now) {
      wall.advance(now);
      mats.advance(now);
      pulseHilites(now);
      orb.advance(now);
    },
  };
}
