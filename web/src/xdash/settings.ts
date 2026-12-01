// The Settings screen (docs/live/web/xdash/settings.md): the
// retail Settings home (x_settings3.xap theSettingsMenu, the Settings3
// scene) with the site's rows. It is a level of its own at the retail
// level's place, with its shell and viewpoint. On it: the pod cluster, the
// panel and its SETTINGS title, six slim bars and their words, the meta tab
// and its word, the scroll arrows and the B and A pods (settingsLayout.ts
// SETTINGS_SCENE), run as the retail script runs them: StartSettingsMenu
// (the bars a short list hides), UpdateSettingsMenu (the lit bar, the
// arrows), UpdateRootMeta (the meta word) and the joystick's moves.

import * as THREE from "three";
import { createFilesMaterials, type FilesMaterials } from "./filesMaterials";
import { MASKS } from "./filesMasks";
import { INLINE_FADE } from "./games";
import { dataText } from "./kit";
import { type Group, isShape } from "./layout";
import { fadeWithLevel, type Level } from "./level";
import { gameHilite, plain } from "./materials";
import { transformMatrix } from "./menu";
import { partGeometry } from "./parts";
import { SETTINGS_BARS, SETTINGS_LEVEL, SETTINGS_SCENE, SETTINGS_TEXT_FIT, SETTINGS_WORDS } from "./settingsLayout";
import { BODY_CAP, type Justify, textMesh, TYPE_COLOURS } from "./text";
import { createWall } from "./wall";

/** The bars the panel shows (nNumSettingsMenuItems). */
export const SETTINGS_SHOWN = 6;

/** The retail icons a row can show in the pod (MenuIcon), by node name.
 * Slice 2 builds them; until then the pod is empty. */
export type SettingsIcon = "Icon_live" | "MonoIcon" | "ConsoleIcon" | "ClockIcon" | "network_icon" | "LockIcon";

/** One row: its word on the bar, the icon in the pod and the meta tab's word
 * while it is selected (UpdateRootMeta: the row's current value or hint). */
export interface SettingsItem {
  id: string;
  label: string;
  icon: SettingsIcon;
  meta: string;
}

/** The retail list's cursor (x_settings3.xap): the selected row
 * (nCurSettingsMenuItem), the first row shown (nSettingsScroll) and the lit
 * bar (nCurSettingsMenuButton), over `count` rows on six bars. */
export class SettingsSelection {
  item = 0;
  scroll = 0;
  button = 0;
  constructor(public count: number) {}
  /** The bars a list of this length shows (StartSettingsMenu): six, but four
   * rows hide bars 5 and 6, five rows bar 6. */
  get bars(): number { return Math.min(SETTINGS_SHOWN, Math.max(4, this.count)); }
  /** The scroll arrows (UpdateSettingsMenu). */
  get arrows(): { up: boolean; down: boolean } {
    return { up: this.scroll > 0, down: this.scroll + SETTINGS_SHOWN < this.count };
  }
  /** OnMoveUp: up one; from the first row, to the last. */
  up(): void {
    this.item--;
    if (this.item < 0) {
      this.item = this.count - 1;
      this.scroll = Math.max(0, this.item - (SETTINGS_SHOWN - 1));
      this.button = this.item - this.scroll;
    } else if (this.button === 0) this.scroll--;
    else this.button--;
  }
  /** OnMoveDown: down one; from the last row, to the first. */
  down(): void {
    this.item++;
    if (this.item >= this.count) { this.item = 0; this.scroll = 0; this.button = 0; }
    else if (this.button === SETTINGS_SHOWN - 1) this.scroll++;
    else this.button++;
  }
  /** OnMoveLeft: a page up, to the first row at most; false at the first. */
  left(): boolean {
    const n = SETTINGS_SHOWN;
    if (this.item - n >= 0) {
      this.item -= n;
      if (this.scroll - n >= 0) this.scroll -= n;
      else { this.scroll = this.item; this.button = 0; }
    } else if (this.item === 0) return false;
    else { this.item = 0; this.scroll = 0; this.button = 0; }
    return true;
  }
  /** OnMoveRight: a page down, to the last row at most; false at the last. */
  right(): boolean {
    const n = SETTINGS_SHOWN, last = this.count - 1;
    if (this.item + n <= last) { this.item += n; this.scroll += n; }
    else if (this.item === last) return false;
    else {
      this.item = last;
      if (this.scroll + n <= last) this.scroll += n;
      this.button = last - this.scroll;
    }
    return true;
  }
  /** Straight to a shown bar (a pointer). */
  point(bar: number): void {
    if (bar < 0 || bar >= this.bars || this.scroll + bar >= this.count) return;
    this.button = bar;
    this.item = this.scroll + bar;
  }
  /** Back to a row (coming back from its screen). */
  at(item: number): void {
    this.item = Math.max(0, Math.min(item, this.count - 1));
    if (this.item < this.scroll) this.scroll = this.item;
    if (this.item >= this.scroll + SETTINGS_SHOWN) this.scroll = this.item - SETTINGS_SHOWN + 1;
    this.button = this.item - this.scroll;
  }
}

/** The clock's words as the retail meta tab draws `<clock>` for the Clock
 * row: month/day/year, hour:minute and AM or PM (the capture shows
 * "12/14/2022 12:19 AM"). */
export function clockWords(d: Date): string {
  const h = d.getHours() % 12 || 12;
  const m = String(d.getMinutes()).padStart(2, "0");
  return `${d.getMonth() + 1}/${d.getDate()}/${d.getFullYear()} ${h}:${m} ${d.getHours() < 12 ? "AM" : "PM"}`;
}

export type SettingsInput = "up" | "down" | "left" | "right" | "select" | "back";
export type SettingsOutcome = { kind: "none" } | { kind: "moved" } | { kind: "open"; item: SettingsItem } | { kind: "back" };

export interface SettingsScreen {
  readonly level: Level;
  readonly selection: SettingsSelection;
  setItems(items: readonly SettingsItem[]): void;
  act(input: SettingsInput, now: number): SettingsOutcome;
  /** The meshes to point at: `bar:n` (shown bars), `A` and `B`. */
  targets(): { key: string; meshes: THREE.Mesh[] }[];
  hover(which: "A" | "B" | null): void;
  /** Entering from the main menu (row 0), or back from a row's screen (that row). */
  enter(now: number, item?: number): void;
  advance(now: number): void;
}

type Word = THREE.Mesh & { setText(s: string): void; setColour(name: string): void };

const SOLID_FRAG = /* glsl */ `
  uniform vec4 colour;
  uniform float fade;
  void main() { gl_FragColor = vec4(colour.rgb, colour.a * fade); }
`;
const solid = (name: string) => {
  const c = TYPE_COLOURS[name]!;
  return plain(SOLID_FRAG, { colour: { value: new THREE.Vector4(c[0] / 255, c[1] / 255, c[2] / 255, c[3] / 255) } });
};

/** The Settings screen as a level: built once, its rows set by `setItems`. */
export function createSettingsScreen(items: readonly SettingsItem[], firstOrder = 2000): SettingsScreen {
  const alpha = { value: 0 };
  const group = new THREE.Group();
  group.name = "settingsLevel";
  const wall = createWall(SETTINGS_LEVEL.shell);
  group.add(wall.group);
  for (const m of [...wall.group.children] as THREE.Mesh[]) m.renderOrder += firstOrder;
  const mats: FilesMaterials = createFilesMaterials(MASKS, { cull: true });
  const lit = gameHilite("GameHilite_01"), unlit = gameHilite("outline");
  const arrowRest = solid("XBoxGreen"), arrowLit = solid("Material #133");

  // The content's first fade in (CInline::Render, as the Games screen's).
  const content = { value: 0 };
  let loadedAt: number | null = null;
  const track = (mesh: THREE.Mesh) => {
    mesh.onBeforeRender = (_r, _s, _c, _g, material) => {
      const m = material as THREE.ShaderMaterial;
      if (!m.uniforms?.fade) return;
      m.uniforms.fade.value = content.value;
      m.uniformsNeedUpdate = true;
    };
  };

  const named = new Map<string, THREE.Object3D>();
  const meshesOf = new Map<string, THREE.Mesh[]>();
  const words = new Map<string, Word>();
  const out: THREE.Mesh[] = [];

  const word = (name: string, font: string, key: string, mat: string, justify: Justify): THREE.Mesh | null => {
    const fit = SETTINGS_TEXT_FIT[name];
    let mesh: THREE.Mesh | null;
    if (font === "heading") mesh = textMesh("heading", key, mat, justify);
    else {
      mesh = dataText(key, mat, justify) as Word;
      mesh.scale.setScalar(BODY_CAP);
      words.set(name, mesh as Word);
    }
    if (!mesh) return null;
    if (fit) {
      const holder = new THREE.Group();
      holder.scale.set(fit.k * fit.wide, fit.k, 1);
      holder.position.y = fit.lift;
      holder.add(mesh);
      holder.userData.fitted = true;
    }
    return mesh;
  };
  /** The Text nodes' justify, from the scene ([data]: metaPanel middle,
   * MU_Text_b and MU_Text_a middle, MU_Text_back end). */
  const JUSTIFY: Record<string, Justify> = { metaPanel: "middle", MU_Text_b: "middle", MU_Text_a: "middle", MU_Text_back: "end" };

  const build = (g: Group, pod?: "A" | "B"): THREE.Object3D | null => {
    if (g.hidden) return null;
    const o = new THREE.Object3D();
    o.matrixAutoUpdate = false;
    o.matrix.copy(transformMatrix(g));
    if (g.name) { o.name = g.name; named.set(g.name, o); }
    const glow = g.name === "Group06" ? "B" : g.name === "Group07" ? "A" : pod;
    const mine: THREE.Mesh[] = [];
    for (const k of g.kids ?? []) {
      if (!isShape(k)) {
        const child = build(k, glow);
        if (child) o.add(child);
        continue;
      }
      if (k.geo.startsWith("text:")) {
        const [, font, ...rest] = k.geo.split(":");
        const name = g.name ?? "";
        const mesh = word(name, font!, rest.join(":"), k.mat, JUSTIFY[name] ?? "begin");
        if (!mesh) continue;
        track(mesh);
        out.push(mesh);
        o.add(mesh.parent ?? mesh);
        mine.push(mesh);
        continue;
      }
      const geo = partGeometry(k.geo);
      if (!geo) continue;
      const bar = (SETTINGS_BARS as readonly string[]).includes(g.name ?? "");
      const arrow = g.name === "movearrow_up" || g.name === "movearrow_dn";
      const material = bar ? unlit
        : arrow ? arrowRest
        : k.mat === "EggGlow" && glow ? mats.glow(glow)
        : mats.get(k.mat, geo, k.geo);
      if (!material) continue;
      const mesh = new THREE.Mesh(geo, material);
      mesh.matrixAutoUpdate = false;
      if (k.mat !== "EggGlow") track(mesh);
      out.push(mesh);
      o.add(mesh);
      mine.push(mesh);
    }
    if (g.name) meshesOf.set(g.name, mine);
    return o;
  };
  const scene = build(SETTINGS_SCENE)!;
  group.add(scene);
  // Draw order is the file's order.
  out.forEach((m, i) => { m.renderOrder = firstOrder + 10 + i; });
  fadeWithLevel(group, alpha);

  const level: Level = { name: "settings", group, viewpoint: SETTINGS_LEVEL.viewpoint, alpha };
  let list: readonly SettingsItem[] = items;
  const selection = new SettingsSelection(list.length);
  const meshes = (name: string) => meshesOf.get(name) ?? [];

  /** UpdateSettingsMenu and UpdateRootMeta: the bars, their words, the arrows and the meta word. */
  const show = () => {
    const shown = selection.bars;
    SETTINGS_BARS.forEach((b, i) => {
      const on = i < shown;
      named.get(b)!.visible = on;
      named.get(SETTINGS_WORDS[i]!)!.visible = on;
      for (const m of meshes(b)) m.material = i === selection.button ? lit : unlit;
      const w = words.get(SETTINGS_WORDS[i]!);
      if (w) {
        w.setText(list[selection.scroll + i]?.label ?? "");
        w.setColour(i === selection.button ? "HilightedType" : "NavType");
      }
    });
    const { up, down } = selection.arrows;
    named.get("movearrow_up")!.visible = up;
    named.get("movearrow_dn")!.visible = down;
    for (const m of meshes("movearrow_up")) m.material = selection.button === 0 ? arrowLit : arrowRest;
    for (const m of meshes("movearrow_dn")) m.material = selection.button === SETTINGS_SHOWN - 1 ? arrowLit : arrowRest;
    const meta = words.get("metaPanel");
    if (meta) meta.setText(list[selection.item]?.meta ?? "");
  };
  show();

  return {
    level,
    selection,
    setItems(next) {
      const id = list[selection.item]?.id;
      list = next;
      selection.count = next.length;
      const keep = next.findIndex((it) => it.id === id);
      selection.at(keep >= 0 ? keep : 0);
      show();
    },
    act(input, now) {
      switch (input) {
        case "up": selection.up(); show(); return { kind: "moved" };
        case "down": selection.down(); show(); return { kind: "moved" };
        case "left": if (!selection.left()) return { kind: "none" }; show(); return { kind: "moved" };
        case "right": if (!selection.right()) return { kind: "none" }; show(); return { kind: "moved" };
        case "select": {
          mats.flash("A", now);
          const item = list[selection.item];
          return item ? { kind: "open", item } : { kind: "none" };
        }
        case "back": mats.flash("B", now); return { kind: "back" };
      }
    },
    targets() {
      const t = SETTINGS_BARS.slice(0, selection.bars).map((b, i) => ({ key: `bar:${i}`, meshes: meshes(b) }));
      const pod = (name: string) => { const all: THREE.Mesh[] = []; named.get(name)?.traverse((o) => { if ((o as THREE.Mesh).isMesh) all.push(o as THREE.Mesh); }); return all; };
      return [...t, { key: "B", meshes: pod("Group06") }, { key: "A", meshes: pod("Group07") }];
    },
    hover: (which) => mats.hover(which),
    enter(now, item) {
      if (loadedAt === null) loadedAt = now;
      // A fresh entry starts at the first row; coming back keeps the row
      // (retail's bBackToSettings).
      if (item === undefined) selection.scroll = 0;
      selection.at(item ?? 0);
      show();
    },
    advance(now) {
      content.value = loadedAt === null ? 1 : Math.min(1, Math.max(0, (now - loadedAt) * INLINE_FADE));
      wall.advance(now);
      mats.advance(now);
    },
  };
}

/** Rows for the harness and the tests: an admin's, signed in. */
export function sampleSettings(now = new Date(2022, 11, 14, 0, 19)): SettingsItem[] {
  return [
    { id: "account", label: "Account", icon: "Icon_live", meta: "Gamertag" },
    { id: "notifications", label: "Notifications", icon: "MonoIcon", meta: "2 New" },
    { id: "games", label: "Games", icon: "ConsoleIcon", meta: "Halo 2" },
    { id: "events", label: "Event Log", icon: "ClockIcon", meta: clockWords(now) },
    { id: "server", label: "Server", icon: "network_icon", meta: "h2r" },
    { id: "admin", label: "Admin", icon: "LockIcon", meta: "Server admin" },
  ];
}
