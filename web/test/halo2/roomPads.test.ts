import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import layout from "../../src/halo2/roomLayout.json";
import { PAD_PORTS, cableLine, leadAt, portAt } from "../../src/halo2/roomPads";

describe("leadAt", () => {
  test("starts on port 1's end of the lead and ends at its far end, as a clamped NURBS does", () => {
    const points = layout.pads.lead;
    const at = (p: number[]) => new THREE.Vector3(p[0], p[1], p[2]);
    expect(leadAt(0).distanceTo(at(points[0]!))).toBeLessThan(1e-9);
    expect(leadAt(1).distanceTo(at(points.at(-1)!))).toBeLessThan(1e-9);
  });

  test("moves smoothly: no jump between neighbouring samples", () => {
    let last = leadAt(0);
    for (let s = 1; s <= 1000; s++) {
      const p = leadAt(s / 1000);
      expect(p.distanceTo(last)).toBeLessThan(0.03);
      last = p;
    }
  });
});

describe("cableLine", () => {
  test("runs from each port's socket through its route to the controller's top edge", () => {
    const exit = new THREE.Vector3(0.8, 0.53, 0.5), back = new THREE.Vector3(-1, 0, 0);
    for (let i = 0; i < PAD_PORTS; i++) {
      const line = cableLine(i, exit, back);
      expect(line[0]!.distanceTo(portAt(i).at)).toBe(0);
      expect(line.at(-1)).toBe(exit);
      expect(line.length).toBe(5 + layout.pads.route[i]!.length);
    }
  });
});
