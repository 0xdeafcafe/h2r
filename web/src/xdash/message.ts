// The message overlay (docs/live/web/xdash/overlays.md, "Overlays"): retail's
// theMessageLayer (x_default.xap:2804-2844) over `message.xip`'s scene, and
// the script that drives it (x_default.xap:2848-3201): TellUser (OK),
// AskQuestion (YES and NO, the default button set per call) and BlockUser (no
// button). The panel swings in from a turn of 1.5 rad about its top-left
// corner and fades in over its 0.25 s, and swings back out on close, which
// plays the completion beep. The parts are messageParts.ts's numbers; no
// retail mesh ships (THIRD_PARTIES.md).

import * as THREE from "three";
import { falloff, MATERIALS, type Rgba } from "./falloff";
import { createFilesMaterials } from "./filesMaterials";
import { bodyText } from "./kit";
import { createLayer, LAYER, type Layer } from "./layer";
import type { V3, V4 } from "./layout";
import { patch } from "./level";
import { gameHilite } from "./materials";
import { axisAngle } from "./menu";
import { MESSAGE_MASKS } from "./messageParts";
import { partGeometry } from "./parts";
import type { Box } from "./scene";
import { textMesh } from "./text";
import { WAIT_VIEWPOINT } from "./wait";

/** The message layer's viewpoint [data] (x_default.xap:2809-2814): the
 * wait cursor's too. */
export const MESSAGE_VIEWPOINT = WAIT_VIEWPOINT;

/** The panel's swing [data] (message.xip default.xap:31-34; x_default.xap
 * 2988-2989, 3157-3158): at rest MessagePanel is turned 1.5 rad about z with
 * alpha 0; a call turns it to 0 and alpha 1 over its fade, CloseMessage back. */
export const SWING = { rest: 1.5, fade: 0.25 } as const;

/** The Body Text node's wrap width [data] (message.xip default.xap:213). */
export const MESSAGE_WIDTH = 13;

export type MessageKind = "block" | "tell" | "ask";
export type MessageButton = "yes" | "no" | "ok";
export type MessageInput = "left" | "right" | "select" | "back";
/** The sounds a message asks for: A, B, the scroll beep (DashCue "move")
 * and the completion beep on every close. */
export type MessageCue = "select" | "back" | "move" | "complete";

/** The script's state: nMessageButtonCount and nCurMessageButton (0 YES or
 * OK, 1 NO, -1 none). */
export interface MessageButtons { count: 0 | 1 | 2; current: -1 | 0 | 1 }

/** The buttons each call shows, and where its highlight starts
 * [data] (x_default.xap AskQuestion, TellUser, BlockUserWithFunction). */
export function openButtons(kind: MessageKind, defaultButton: "yes" | "no" = "yes"): MessageButtons {
  if (kind === "ask") return { count: 2, current: defaultButton === "no" ? 1 : 0 };
  if (kind === "tell") return { count: 1, current: 0 };
  return { count: 0, current: -1 };
}

/** One input on the message: theMessageJoystick [data]
 * (x_default.xap:2885-2949). A runs the highlighted button; B on OK is A, on
 * a question it highlights NO and runs it, on a blocking message nothing;
 * left and right move between YES and NO with the scroll beep. An answer
 * closes the message, which plays the completion beep. */
export function messageStep(s: MessageButtons, input: MessageInput): { buttons: MessageButtons; answer: MessageButton | null; cues: MessageCue[] } {
  const none = { buttons: s, answer: null, cues: [] };
  if (input === "back" && s.count === 1) input = "select";
  switch (input) {
    case "select":
      if (s.current === -1) return none;
      return { buttons: s, answer: s.count === 1 ? "ok" : s.current === 0 ? "yes" : "no", cues: ["select", "complete"] };
    case "back":
      if (s.current === -1) return none;
      return { buttons: { ...s, current: 1 }, answer: "no", cues: ["back", "complete"] };
    case "left":
      if (s.count < 2 || s.current !== 1) return none;
      return { buttons: { ...s, current: 0 }, answer: null, cues: ["move"] };
    case "right":
      if (s.count < 2 || s.current !== 0) return none;
      return { buttons: { ...s, current: 1 }, answer: null, cues: ["move"] };
    default:
      return none;
  }
}

/** A node of the scene: a transform (T R SR S SR⁻¹, VRML's, `so` the scale
 * orientation) and what it holds. */
interface Node {
  name?: string;
  t?: V3;
  r?: V4;
  s?: number | V3;
  so?: V4;
  /** A part (messageParts.ts) in a material, a Body text or a Heading word. */
  shape?: { geo: string; mat: string } | { body: string } | { heading: string; mat: string };
  kids?: Node[];
}

// The buttons' shared turn [data] (message.xip default.xap:268-271, 314-317, 359-362).
const BUTTON_R: V4 = [-0.01323, 0.9998, -0.013, -1.581];
const UP: V4 = [1, 0, 0, -1.571];
const button = (name: string, word: string, t: V3, so: V4, wordAt: V3, wordName: string): Node => ({
  name, r: BUTTON_R, s: 2.482, so, t,
  kids: [{ shape: { geo: "message_button", mat: "GameHilite" } }, { name: wordName, r: UP, t: wordAt, s: 0.5, shape: { heading: word, mat: "NavType" } }],
});
const PANEL_GRAPHICS = { r: [-0.005328, 0.7024, 0.7118, -3.136] as V4, s: 0.1237, so: [-0.2474, -0.9124, -0.3261, -0.1279] as V4, t: [-0.2816, 2.766, 4.768] as V3 };

/** message.xip's scene [data] (its default.xap, the line of each node in
 * the comments), in node order, which is draw order. The slider and its slot
 * (ShowProgress) are left out: nothing here shows progress. */
export const MESSAGE_SCENE: Node = { name: "theWholePanel", kids: [
  // :24-28, a UIX edit of the retail −3.75 2.4 0.
  { t: [-3.85, 2.6, 0], s: 0.87, kids: [
    { name: "MessagePanel", kids: [ // :31-34, turned by the swing
      { t: [3.75, -2.4, 0], kids: [ // :37-39
        { name: "Group01", t: [0.2214, -0.01297, -4.688], kids: [ // :43, 480
          { name: "message_support_01", r: [-0.5817, -0.575, 0.5753, -4.188], s: 0.1586, so: [0.9896, 0.1338, 0.05288, -0.3453], t: [-1.166, 0.5168, 4.695], kids: [ // :47-86
            { shape: { geo: "message_support_01", mat: "FlatSurfaces" } },
            { name: "message_panel_support_02", r: [-0.7163, 0, 0.6978, -3.142], t: [3.408, 0, -5.734], kids: [
              { shape: { geo: "message_panel_support_02", mat: "FlatSurfaces" } },
            ] },
          ] },
          { name: "message_metapanel_back", ...PANEL_GRAPHICS, kids: [{ shape: { geo: "message_metapanel_back", mat: "PanelBacking_01" } }] }, // :88-113
          { name: "Rectangle01", r: [-1, 0, 0, -1.571], t: [1.179, -0.3749, 4.822], kids: [{ shape: { geo: "Rectangle01", mat: "Material #1336" } }] }, // :114-132
          { name: "message_panel_graphics", ...PANEL_GRAPHICS, kids: [ // :133, 411-414
            { name: "message_metapanel", r: [-0.008565, 0.9999, 0.009258, -1.571], t: [2.804, 0.6958, -28.23], kids: [ // :137, 407-408
              { shape: { geo: "message_metapanel", mat: "FlatSurfaces" } },
              { name: "message_tube", r: [0.01318, -0.9999, -0.00017, -3.14], s: 10.28, so: [-0.6655, -0.2199, 0.7133, -0.7622], t: [1.692, -1.533, 0.3529], kids: [{ shape: { geo: "message_tube", mat: "Tubes" } }] }, // :152-172
              { name: "message_tube_0", r: [0.01318, -0.9999, -0.00017, -3.14], s: 10.28, so: [-0.6655, -0.2199, 0.7133, -0.7622], t: [3.31, -1.467, -1.813], kids: [{ shape: { geo: "message_tube_0", mat: "Tubes" } }] }, // :173-193
              { name: "message_Text01", r: [-0.000271, 1, 0.000089, -1.581], s: 1.65, so: [-0.4533, 0.861, 0.2307, -0.2081], t: [8, 0.1772, 3.6], kids: [ // :195-223
                { r: UP, kids: [{ name: "MessageText", shape: { body: "CellEgg/Partsz" } }] },
              ] },
              button("button_yes", "YES", [-6.874, -0.3792, 10.99], [-0.02641, -0.3215, 0.9465, -0.2641], [-0.02663, 0.491, 0.1435], "text_yes"), // :224-272
              button("button_no", "NO", [-6.932, -0.3654, 16.77], [-0.02835, -0.305, 0.9519, -0.2968], [-0.06, 0.491, 0.1427], "text_no"), // :273-318
              button("button_center", "OK", [-6.908, -0.3911, 13.9], [-0.02835, -0.305, 0.9519, -0.2968], [0.004117, 0.4944, 0.1427], "text_center"), // :319-363
              { name: "text_frame", r: [-0.000275, 1, 0.000087, -1.564], s: 1.282, so: [0.9947, -0.1021, -0.01051, -0.7592], t: [17.69, -0.2025, 17.12], kids: [{ shape: { geo: "text_frame", mat: "FlatSurfaces" } }] }, // :385-405
            ] },
          ] },
          { name: "message_clip", r: [0.8537, 0.5186, -0.04842, -1.952], s: 0.146, so: [0.6663, -0.7134, 0.2171, -0.586], t: [-2.764, 2.081, 2.804], kids: [{ shape: { geo: "message_clip", mat: "FlatSurfaces" } }] }, // :416-436
          { name: "message_clip01", r: [0.2502, 0.8379, -0.4852, -1.441], s: 0.146, so: [-0.564, -0.07993, -0.8219, -0.9187], t: [-2.916, 1.06, 3.458], kids: [{ shape: { geo: "message_clip", mat: "FlatSurfaces" } }] }, // :437-457
          { name: "message_tube_02", r: [-0.000826, -0.7056, 0.7087, -3.138], s: 0.4115, so: [-0.7053, -0.6773, -0.2095, -0.1489], t: [-5.481, -0.4968, 3.921], kids: [{ shape: { geo: "message_tube_02", mat: "Tubes" } }] }, // :458-478
        ] },
        { name: "Sound_2_arm01_outer01", r: [-0.8285, 0.4863, 0.2776, -1.342], s: [0.1188, 0.0803, 0.08993], so: [0.1517, -0.9521, 0.2655, -0.4361], t: [-2.281, 1.822, -1.73], kids: [{ shape: { geo: "message_arm_outer01", mat: "Cell_Light/LegSkin" } }] }, // :505-525
        { name: "Sound_2_arm01_inner01", r: [-0.8378, 0.478, 0.2639, -1.327], s: [0.1033, 0.06982, 0.0782], so: [0.1506, -0.9413, 0.3022, -0.4137], t: [-2.278, 1.843, -1.639], kids: [{ shape: { geo: "message_arm_inner01", mat: "FlatSrfc/PodParts" } }] }, // :526-546
        { name: "Sound_2_arm01_outer", r: [0.3507, -0.4555, -0.8183, -1.381], s: [0.1188, 0.0803, 0.08993], so: [0.1517, -0.9521, 0.2655, -0.4361], t: [-1.853, 1.01, -0.2732], kids: [{ shape: { geo: "message_arm_outer", mat: "Cell_Light/LegSkin" } }] }, // :547-567
        { name: "Sound_2_arm01_inner", r: [0.3555, -0.4672, -0.8095, -1.401], s: [0.1033, 0.06982, 0.0782], so: [0.1506, -0.9413, 0.3022, -0.4137], t: [-1.774, 0.9603, -0.2642], kids: [{ shape: { geo: "message_arm_inner", mat: "FlatSrfc/PodParts" } }] }, // :568-588
      ] },
    ] },
  ] },
] };

/** A VRML transform: T · R · SR · S · SR⁻¹ (Theseus, SceneGroups.md). */
export function nodeMatrix(n: { t?: V3; r?: V4; s?: number | V3; so?: V4 }): THREE.Matrix4 {
  const s = n.s === undefined ? [1, 1, 1] as const : typeof n.s === "number" ? [n.s, n.s, n.s] as const : n.s;
  const m = new THREE.Matrix4().makeTranslation(...(n.t ?? [0, 0, 0]));
  if (n.r) m.multiply(new THREE.Matrix4().makeRotationFromQuaternion(axisAngle(n.r)));
  const so = n.so ? new THREE.Matrix4().makeRotationFromQuaternion(axisAngle(n.so)) : null;
  if (so) m.multiply(so);
  m.multiply(new THREE.Matrix4().makeScale(...s));
  if (so) m.multiply(so.clone().invert());
  return m;
}

/** The materials the message draws that the Games screen's set lacks
 * [data] (materials_retail.inl, as Theseus documents it): Rectangle01's
 * black at 128 (mat:70) and the outer arms' Cell_Light/LegSkin falloff. */
const SOLIDS: Record<string, Rgba> = { "Material #1336": [0, 0, 0, 128] };
const LEG_SKIN = MATERIALS.podParts; // 191,255,107,51 / 0,255,18,0, the same numbers

const SOLID_VERT = /* glsl */ `void main() { gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`;
const SOLID_FRAG = /* glsl */ `
  uniform vec4 colour;
  uniform float fade;
  void main() { gl_FragColor = vec4(colour.rgb, colour.a * fade); }
`;

/** The message overlay: its layer, and the calls the script makes. */
export interface Message {
  readonly layer: Layer;
  /** The call shown, or null while closed. */
  readonly kind: MessageKind | null;
  readonly text: string;
  readonly buttons: MessageButtons;
  /** The highlighted button, or null for none. */
  readonly selected: MessageButton | null;
  /** AskQuestion: YES and NO, `defaultButton` highlighted. */
  ask(text: string, defaultButton: "yes" | "no", now: number): void;
  /** TellUser: OK. */
  tell(text: string, now: number): void;
  /** BlockUser: no button, and no input closes it. */
  block(text: string, now: number): void;
  /** CloseMessage: swings out; the completion beep (none if closed already). */
  close(now: number): MessageCue[];
  /** A pad or key input. An answer closes the message. */
  act(input: MessageInput, now: number): { answer: MessageButton | null; cues: MessageCue[] };
  /** The pointer on a button: it takes the highlight (this project's; retail
   * has no pointer). */
  point(button: MessageButton, now: number): MessageCue[];
  /** The buttons shown, where they land on a picture of `aspect` (the
   * level's projection) once the swing ends, as boxes from 0 to 1 (y down). */
  targets(aspect: number, tall?: number): { key: MessageButton; box: Box }[];
  /** Called after each change of the call or the highlight. */
  onChange: (() => void) | null;
}

export function createMessage(): Message {
  const files = createFilesMaterials(MESSAGE_MASKS);
  const alpha: THREE.IUniform<number> = { value: 0 };
  const named = new Map<string, THREE.Object3D>();
  const meshesOf = new Map<string, THREE.Mesh[]>();
  let order = 0;
  const material = (name: string, geo: THREE.BufferGeometry, part: string): THREE.Material => {
    if (name === "GameHilite") return gameHilite();
    if (name === "Cell_Light/LegSkin") return falloff({ ...LEG_SKIN, twoSided: true });
    const solid = SOLIDS[name];
    if (solid) {
      return new THREE.ShaderMaterial({
        uniforms: { colour: { value: new THREE.Vector4(...solid.map((v) => v / 255)) }, fade: { value: 1 } },
        vertexShader: SOLID_VERT, fragmentShader: SOLID_FRAG, transparent: true, depthWrite: false, side: THREE.DoubleSide,
      });
    }
    const m = files.get(name, geo, part);
    if (!m) throw new Error(`the message has no material ${name}`);
    return m;
  };
  let body: THREE.Object3D | null = null;
  let bodyParent: THREE.Object3D | null = null;
  /** A button's word in both of its colours: NavType, and black at 192 when lit. */
  const words = new Map<string, { rest: THREE.Mesh; lit: THREE.Mesh }>();
  const place = (mesh: THREE.Mesh, into: THREE.Object3D, owner: string | undefined) => {
    mesh.renderOrder = order++;
    patch(mesh.material as THREE.Material, alpha);
    into.add(mesh);
    if (owner) meshesOf.set(owner, [...(meshesOf.get(owner) ?? []), mesh]);
  };
  const build = (n: Node, owner?: string): THREE.Object3D => {
    const o = new THREE.Object3D();
    o.matrixAutoUpdate = false;
    o.matrix.copy(nodeMatrix(n));
    if (n.name) { o.name = n.name; named.set(n.name, o); }
    const own = n.name?.startsWith("button_") ? n.name : owner;
    const sh = n.shape;
    if (sh && "geo" in sh) {
      const geo = partGeometry(sh.geo);
      if (geo) place(new THREE.Mesh(geo, material(sh.mat, geo, sh.geo)), o, own);
    } else if (sh && "heading" in sh) {
      const rest = textMesh("heading", sh.heading, "NavType", "middle")!;
      const lit = textMesh("heading", sh.heading, "Material #133", "middle")!;
      place(rest, o, undefined);
      place(lit, o, undefined);
      words.set(own ?? "", { rest, lit });
    } else if (sh && "body" in sh) {
      bodyParent = o;
      order += 1; // the words' place in the draw order, kept for each new text
    }
    for (const k of n.kids ?? []) o.add(build(k, own));
    return o;
  };
  const root = build(MESSAGE_SCENE);
  // The body's slot in the draw order: after message_tube_0, before the buttons.
  const textOrder = (meshesOf.get("button_yes")?.[0]?.renderOrder ?? order) - 1;
  const panel = named.get("MessagePanel")!;
  const show = (on: string[]) => {
    for (const b of ["button_yes", "button_no", "button_center"]) named.get(b)!.visible = on.includes(b);
  };
  show([]);

  // The swing: a slerp of MessagePanel's turn and a lerp of its alpha, each
  // from where it is when written, over the fade (straight, as CTransform's).
  const rest = new THREE.Quaternion().setFromAxisAngle(new THREE.Vector3(0, 0, 1), SWING.rest);
  const open = new THREE.Quaternion();
  const swing = { from: rest.clone(), to: rest.clone(), a0: 0, a1: 0, start: -Infinity };
  const turn = new THREE.Quaternion();
  const at = (now: number) => Math.min(1, Math.max(0, (now - swing.start) / SWING.fade));
  const advance = (now: number) => {
    const k = at(now);
    turn.slerpQuaternions(swing.from, swing.to, k);
    panel.matrix.makeRotationFromQuaternion(turn);
    alpha.value = swing.a0 + (swing.a1 - swing.a0) * k;
    files.advance(now);
  };
  const write = (q: THREE.Quaternion, a: number, now: number) => {
    const k = at(now);
    swing.from = swing.from.clone().slerp(swing.to, k);
    swing.a0 = swing.a0 + (swing.a1 - swing.a0) * k;
    swing.to = q.clone();
    swing.a1 = a;
    swing.start = now;
  };
  advance(0);

  const layer = createLayer({ name: "message", fade: LAYER.fade, viewpoint: MESSAGE_VIEWPOINT, content: root, tick: advance });
  let kind: MessageKind | null = null;
  let text = "";
  let buttons: MessageButtons = openButtons("block");
  const keys = (): MessageButton[] => (buttons.count === 2 ? ["yes", "no"] : buttons.count === 1 ? ["ok"] : []);
  const node = (b: MessageButton) => (b === "ok" ? "button_center" : `button_${b}`);
  /** UpdateMessageButtonHighlight [data] (x_default.xap:2862-2883): the lit
   * button GameHilite and its word Material #133, the other FlatSurfaces and
   * NavType. OK keeps the file's GameHilite and black word. */
  const highlight = () => {
    const lit = kind === null ? null : buttons.count === 1 ? "button_center" : buttons.current === 0 ? "button_yes" : buttons.current === 1 ? "button_no" : null;
    for (const b of ["button_yes", "button_no", "button_center"]) {
      const on = b === lit;
      const [mesh] = meshesOf.get(b)!;
      mesh!.material = on ? hilites.get(b)! : flat;
      const w = words.get(b)!;
      w.lit.visible = on;
      w.rest.visible = !on;
    }
  };
  const hilites = new Map(["button_yes", "button_no", "button_center"].map((b) => [b, meshesOf.get(b)![0]!.material as THREE.Material]));
  // The unlit button's FlatSurfaces: the frame's own, already under the alpha.
  const flat = files.get("FlatSurfaces")!;

  const setText = (s: string) => {
    text = s;
    if (body) {
      bodyParent!.remove(body);
      body.traverse((o) => {
        const m = o as THREE.Mesh;
        if (!m.isMesh) return;
        ((m.material as THREE.ShaderMaterial).uniforms.map?.value as THREE.Texture | null)?.dispose();
        (m.material as THREE.Material).dispose();
        m.geometry.dispose();
      });
    }
    // The Body node's words, grey, wrapped at its width (text.ts layoutBody).
    body = bodyText(s, "CellEgg/Partsz", { width: MESSAGE_WIDTH });
    body.traverse((o) => {
      const m = o as THREE.Mesh;
      if (!m.isMesh) return;
      m.renderOrder = textOrder;
      patch(m.material as THREE.Material, alpha);
    });
    bodyParent!.add(body);
  };

  const api: Message = {
    layer,
    get kind() { return kind; },
    get text() { return text; },
    get buttons() { return buttons; },
    get selected() { return buttons.current === -1 || kind === null ? null : keys()[buttons.current] ?? null; },
    onChange: null,
    ask: (s, d, now) => call("ask", s, now, d),
    tell: (s, now) => call("tell", s, now),
    block: (s, now) => call("block", s, now),
    close(now) {
      if (kind === null) return [];
      write(rest, 0, now);
      layer.hide(now);
      kind = null;
      highlight();
      api.onChange?.();
      return ["complete"];
    },
    act(input, now) {
      if (kind === null) return { answer: null, cues: [] };
      const r = messageStep(buttons, input);
      buttons = r.buttons;
      highlight();
      if (r.answer) {
        api.close(now);
        return { answer: r.answer, cues: r.cues };
      }
      if (r.cues.length) api.onChange?.();
      return { answer: null, cues: r.cues };
    },
    point(b, now) {
      void now;
      const i = keys().indexOf(b);
      if (kind === null || i < 0 || i === buttons.current) return [];
      buttons = { ...buttons, current: i as 0 | 1 };
      highlight();
      api.onChange?.();
      return ["move"];
    },
    targets(aspect, tall = 1) {
      if (kind === null) return [];
      const cam = layer.camera;
      const fov = THREE.MathUtils.radToDeg(2 * Math.atan(Math.tan(MESSAGE_VIEWPOINT.fov / 2) * tall));
      if (cam.aspect !== aspect || cam.fov !== fov) { cam.aspect = aspect; cam.fov = fov; cam.updateProjectionMatrix(); }
      // Where the buttons land once the swing is done, whatever its moment.
      const was = panel.matrix.clone();
      panel.matrix.makeRotationFromQuaternion(swing.to);
      layer.scene.updateMatrixWorld(true);
      cam.updateMatrixWorld();
      const box = new THREE.Box3(), p = new THREE.Vector3();
      const out = keys().map((key) => {
        const b = { x0: 1, y0: 1, x1: 0, y1: 0 };
        const mesh = meshesOf.get(node(key))![0]!;
        if (!mesh.geometry.boundingBox) mesh.geometry.computeBoundingBox();
        box.copy(mesh.geometry.boundingBox!).applyMatrix4(mesh.matrixWorld);
        for (let c = 0; c < 8; c++) {
          p.set(c & 1 ? box.max.x : box.min.x, c & 2 ? box.max.y : box.min.y, c & 4 ? box.max.z : box.min.z).project(cam);
          const x = (p.x + 1) / 2, y = (1 - p.y) / 2;
          b.x0 = Math.min(b.x0, x); b.x1 = Math.max(b.x1, x);
          b.y0 = Math.min(b.y0, y); b.y1 = Math.max(b.y1, y);
        }
        return { key, box: b };
      });
      panel.matrix.copy(was);
      layer.scene.updateMatrixWorld(true);
      return out;
    },
  };
  function call(k: MessageKind, s: string, now: number, d: "yes" | "no" = "yes") {
    kind = k;
    buttons = openButtons(k, d);
    show(k === "ask" ? ["button_yes", "button_no"] : k === "tell" ? ["button_center"] : []);
    setText(s);
    highlight();
    write(open, 1, now);
    layer.show(now);
    api.onChange?.();
  }
  highlight();
  return api;
}
