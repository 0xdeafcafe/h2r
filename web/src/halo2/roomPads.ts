// The controllers on the bench (docs/apps/h2-web/web-room-pads.md): a Duke
// for each pad the page has on a port (padPorts.ts), lying on the bench by
// the console with its cable in the console's matching front port. Port 1's
// cable is the room's baked lead (room.py's `lead`), so its Duke lies on that
// lead; ports 2 to 4 have a cable drawn here. One drops onto the bench as its
// pad connects and fades out as it unplugs. Where each rests, where the ports
// are and how each cable runs come from roomLayout.json (`pads`).

import * as THREE from "three";
import layout from "./roomLayout.json";

/** The ports the console has. */
export const PAD_PORTS = 4;

/** The port whose cable is baked into the room (room.py's `lead`, port 1): no cable is drawn for it. */
export const BAKED_LEAD = 0;

/** How a controller comes and goes: seconds to fade in (and drop) and out, and
 * how far above the bench it starts its drop, in metres. */
export const PAD_MOTION = { in: 0.35, out: 0.25, drop: 0.06 } as const;

type Triple = [number, number, number];

/** The console's frame in the room: at its place, turned as it stands. */
const consoleFrame = () => new THREE.Matrix4().makeRotationY(layout.xbox.turn).setPosition(...(layout.xbox.at as Triple));

/** Port `i`'s socket (0 to 3) in the room, and the way out of it (the console's front). */
export function portAt(i: number): { at: THREE.Vector3; out: THREE.Vector3 } {
  const { ports, portY } = layout.pads;
  const front = layout.xbox.size[2]! / 2;
  return {
    at: new THREE.Vector3(ports[i]!, portY, front).applyMatrix4(consoleFrame()),
    out: new THREE.Vector3(Math.sin(layout.xbox.turn), 0, Math.cos(layout.xbox.turn)),
  };
}

/** Where controller `i` lies on the bench: its middle on the bench's top, and its turn about +Y. */
export function restOf(i: number): { at: THREE.Vector3; turn: number } {
  const [x, z, turn] = layout.pads.rest[i]!;
  return { at: new THREE.Vector3(x!, layout.xbox.at[1]!, z!), turn: turn! };
}

/** The cable's line from port `i` to `exit`, where it leaves the controller
 * (the middle of its top edge, in the room; `back` the way out of that edge),
 * the controller lying `lift` above its rest: a little way straight out of
 * the port, down onto the bench, along the port's `pads.route` on the bench
 * past the controllers between, and into the controller's top edge from
 * behind. */
export function cableLine(i: number, exit: THREE.Vector3, back: THREE.Vector3, lift = 0): THREE.Vector3[] {
  const { at, out } = portAt(i);
  const r = layout.pads.cable;
  const bench = layout.xbox.at[1]! + r;
  const p1 = at.clone().addScaledVector(out, 0.012);
  const p2 = at.clone().addScaledVector(out, 0.022).setY(bench + 0.003);
  const route = (layout.pads.route[i] ?? []).map(([x, z]) => new THREE.Vector3(x!, bench, z!));
  const behind = exit.clone().addScaledVector(back, layout.pads.approach).setY(bench + lift * 0.5);
  return [at, p1, p2, ...route, behind, exit];
}

/** room.py's `lead` as Blender draws it: a clamped cubic NURBS on
 * `pads.lead`'s control points, at `t` from 0 (port 1) to 1 (past the camera). */
export function leadAt(t: number, into = new THREE.Vector3()): THREE.Vector3 {
  const points = layout.pads.lead;
  const n = points.length, spans = n - 3;
  // The knots 0,0,0,0, 1..spans-1, spans x4, over [0, spans]; de Boor in the span t falls in.
  const u = Math.min(Math.max(t, 0), 1) * spans;
  const span = Math.min(Math.floor(u), spans - 1);
  const knot = (i: number) => Math.min(Math.max(i - 3, 0), spans);
  const d = [0, 1, 2, 3].map((j) => new THREE.Vector3(...(points[span + j] as Triple)));
  for (let r = 1; r <= 3; r++) {
    for (let j = 3; j >= r; j--) {
      const i = span + j;
      const lo = knot(i), hi = knot(i + 4 - r);
      const a = hi === lo ? 0 : (u - lo) / (hi - lo);
      d[j]!.lerpVectors(d[j - 1]!, d[j]!, a);
    }
  }
  return into.copy(d[3]!);
}

/** The room's baked lead (room.py's `lead`, in `room`'s meshes), bent at run
 * time: `follow(curve)` lays it along `curve` (port 1's line to its
 * controller), each ring of the tube where the same share of the way along
 * puts it, turned with the line; `follow(null)` puts it back as baked. Null
 * when the room has no lead. */
export function bakedLead(room: THREE.Object3D) {
  const SAMPLES = 1024;
  const line = Array.from({ length: SAMPLES + 1 }, (_, s) => leadAt(s / SAMPLES));
  const bounds = new THREE.Box3().setFromPoints(line).expandByScalar(0.01);
  // The tube's own vertices, its ends' among them; nothing else in the room comes this near its line.
  const near = layout.pads.cable * 4;
  type Bent = { mesh: THREE.Mesh; index: number[]; t: number[]; offset: THREE.Vector3[]; tangent: THREE.Vector3[]; normal: THREE.Vector3[]; was: Float32Array; wasNormal: Float32Array | null };
  const bent: Bent[] = [];
  const v = new THREE.Vector3();
  room.updateMatrixWorld(true);
  room.traverse((o) => {
    if (!(o instanceof THREE.Mesh) || o.name.startsWith("hit_")) return;
    const position = o.geometry.attributes.position as THREE.BufferAttribute | undefined;
    if (!position || !(position.array instanceof Float32Array)) return;
    if (!new THREE.Box3().setFromObject(o).intersectsBox(bounds)) return;
    const normal = o.geometry.attributes.normal as THREE.BufferAttribute | undefined;
    const toWorld = o.matrixWorld, normalToWorld = new THREE.Matrix3().getNormalMatrix(toWorld);
    const b: Bent = { mesh: o, index: [], t: [], offset: [], tangent: [], normal: [], was: position.array.slice(), wasNormal: normal?.array instanceof Float32Array ? normal.array.slice() : null };
    for (let i = 0; i < position.count; i++) {
      v.fromBufferAttribute(position, i).applyMatrix4(toWorld);
      if (!bounds.containsPoint(v)) continue;
      let best = Infinity, at = 0;
      for (let s = 0; s <= SAMPLES; s++) {
        const d = v.distanceToSquared(line[s]!);
        if (d < best) { best = d; at = s; }
      }
      if (Math.sqrt(best) > near) continue;
      b.index.push(i);
      b.t.push(at / SAMPLES);
      b.offset.push(v.clone().sub(line[at]!));
      b.tangent.push(line[Math.min(at + 1, SAMPLES)]!.clone().sub(line[Math.max(at - 1, 0)]!).normalize());
      b.normal.push(normal ? new THREE.Vector3().fromBufferAttribute(normal, i).applyMatrix3(normalToWorld).normalize() : new THREE.Vector3());
    }
    if (b.index.length) bent.push(b);
  });
  if (!bent.length) return null;

  const turn = new THREE.Quaternion(), along = new THREE.Vector3(), p = new THREE.Vector3(), n = new THREE.Vector3();
  const toLocal = new THREE.Matrix4(), normalToLocal = new THREE.Matrix3();
  return {
    follow(curve: THREE.Curve<THREE.Vector3> | null) {
      for (const b of bent) {
        const position = b.mesh.geometry.attributes.position as THREE.BufferAttribute;
        const normal = b.mesh.geometry.attributes.normal as THREE.BufferAttribute | undefined;
        if (!curve) {
          (position.array as Float32Array).set(b.was);
          if (normal && b.wasNormal) (normal.array as Float32Array).set(b.wasNormal);
        } else {
          toLocal.copy(b.mesh.matrixWorld).invert();
          normalToLocal.getNormalMatrix(toLocal);
          b.index.forEach((i, k) => {
            const t = b.t[k]!;
            curve.getPointAt(t, p);
            curve.getTangentAt(t, along);
            turn.setFromUnitVectors(b.tangent[k]!, along);
            p.add(n.copy(b.offset[k]!).applyQuaternion(turn)).applyMatrix4(toLocal);
            position.setXYZ(i, p.x, p.y, p.z);
            if (normal && b.wasNormal) {
              n.copy(b.normal[k]!).applyQuaternion(turn).applyMatrix3(normalToLocal).normalize();
              normal.setXYZ(i, n.x, n.y, n.z);
            }
          });
        }
        position.needsUpdate = true;
        if (normal) normal.needsUpdate = true;
      }
    },
  };
}

const ease = (t: number) => 1 - (1 - t) * (1 - t);

/** The bench's controllers, from the Duke model (room-pack.mjs `--duke`): add
 * `root` to the scene, `set` which ports have a pad, and `step` each frame;
 * `step` says whether anything moved. With `still` they come and go at once.
 * `lead` is the room's baked lead (`bakedLead`), port 1's cable. */
export function createPads(model: THREE.Object3D, still: boolean, lead: ReturnType<typeof bakedLead>) {
  const root = new THREE.Group();
  root.name = "pads";
  const box = new THREE.Box3().setFromObject(model);
  // Where the cable leaves the Duke: the middle of its top edge (the model's -Z), a little up its side.
  const exitLocal = new THREE.Vector3((box.min.x + box.max.x) / 2, box.min.y + (box.max.y - box.min.y) * 0.3, box.min.z + 0.004);
  const cableMaterial = new THREE.MeshStandardMaterial({ color: 0x0d0d0d, roughness: 0.5, metalness: 0 });
  const slots = Array.from({ length: PAD_PORTS }, (_, i) => {
    const pad = model.clone(true);
    const materials: THREE.Material[] = [];
    pad.traverse((o) => {
      if (!(o instanceof THREE.Mesh)) return;
      const m = (o.material as THREE.MeshStandardMaterial).clone();
      // The Duke's own colours lifted (`pads.lift`), so it reads from the
      // couch in the room's lamplight; the light on it is still the room's.
      m.color.multiplyScalar(layout.pads.lift);
      o.material = m;
      materials.push(m);
    });
    const group = new THREE.Group();
    group.add(pad);
    const cable = i === BAKED_LEAD ? null : new THREE.Mesh(new THREE.BufferGeometry(), cableMaterial.clone());
    if (cable) { materials.push(cable.material); group.add(cable); }
    group.visible = false;
    root.add(group);
    return { pad, cable, group, materials, level: 0, want: false, lift: -1 };
  });

  const exit = new THREE.Vector3(), back = new THREE.Vector3();
  function pose(i: number) {
    const s = slots[i]!;
    const { at, turn } = restOf(i);
    const lift = PAD_MOTION.drop * (1 - ease(s.level));
    s.pad.position.copy(at).setY(at.y + lift);
    s.pad.rotation.y = turn;
    s.pad.updateMatrix();
    s.pad.updateMatrixWorld(true);
    // The cable follows the controller down; rebuilt only while it moves.
    // Port 1's is the baked lead, bent onto the line, and back as baked once
    // its controller has gone.
    if (i === BAKED_LEAD && s.level === 0) { lead?.follow(null); s.lift = -1; return; }
    if (Math.abs(lift - s.lift) < 1e-5) return;
    s.lift = lift;
    exit.copy(exitLocal).applyMatrix4(s.pad.matrix);
    back.set(-Math.sin(turn), 0, -Math.cos(turn));
    const curve = new THREE.CatmullRomCurve3(cableLine(i, exit, back, lift), false, "centripetal");
    if (i === BAKED_LEAD) { lead?.follow(curve); return; }
    if (!s.cable) return;
    s.cable.geometry.dispose();
    s.cable.geometry = new THREE.TubeGeometry(curve, 96, layout.pads.cable, 6, false);
  }

  function fade(i: number) {
    const s = slots[i]!;
    const solid = s.level >= 1;
    for (const m of s.materials) {
      m.transparent = !solid;
      m.opacity = s.level;
      m.depthWrite = true;
    }
    s.group.visible = s.level > 0;
  }

  return {
    root,
    /** Which ports have a pad, 0 to 3. */
    set(connected: readonly boolean[]) {
      slots.forEach((s, i) => { s.want = !!connected[i]; });
    },
    /** Each controller toward its pad's state: true while any of them moves. */
    step(dt: number): boolean {
      let moving = false;
      slots.forEach((s, i) => {
        const goal = s.want ? 1 : 0;
        if (s.level === goal) return;
        const time = s.want ? PAD_MOTION.in : PAD_MOTION.out;
        s.level = still ? goal : goal > s.level ? Math.min(1, s.level + dt / time) : Math.max(0, s.level - dt / time);
        if (s.want || s.level === 0) pose(i);
        fade(i);
        moving = true;
      });
      return moving;
    },
    dispose() {
      lead?.follow(null);
      cableMaterial.dispose();
      for (const s of slots) {
        s.cable?.geometry.dispose();
        for (const m of s.materials) m.dispose();
      }
    },
  };
}
