import { expect, test } from "bun:test";
import { buildTrack, MAX_ROLL, ORIGIN, ROUTE, toLatLon, toLocal } from "../src/track";

const gap = (a: { e: number; n: number; h: number }, b: { e: number; n: number; h: number }) => Math.hypot(a.e - b.e, a.n - b.n, a.h - b.h);

test("Dam Square is the origin, east and north are positive", () => {
  const dam = toLocal(ORIGIN.lat, ORIGIN.lon);
  expect(dam.e).toBe(0);
  expect(dam.n).toBe(0);
  // A thousandth of a degree at 52.37 N on WGS 84: 111.27 m north, 68.11 m east.
  expect(toLocal(ORIGIN.lat + 0.001, ORIGIN.lon).n).toBeCloseTo(111.274, 2);
  expect(toLocal(ORIGIN.lat, ORIGIN.lon + 0.001).e).toBeCloseTo(68.106, 2);
  expect(toLocal(ORIGIN.lat - 0.001, ORIGIN.lon - 0.001).e).toBeLessThan(0);
});

test("Centraal Station is north-east of the Dam, about 850 m away", () => {
  const station = toLocal(52.3791, 4.9003);
  expect(station.e).toBeGreaterThan(450);
  expect(station.n).toBeGreaterThan(600);
  expect(Math.hypot(station.e, station.n)).toBeGreaterThan(800);
  expect(Math.hypot(station.e, station.n)).toBeLessThan(900);
});

test("local metres convert back to the same latitude and longitude", () => {
  for (const w of ROUTE) {
    const p = toLocal(w.lat, w.lon);
    const back = toLatLon(p.e, p.n);
    expect(back.lat).toBeCloseTo(w.lat, 9);
    expect(back.lon).toBeCloseTo(w.lon, 9);
  }
});

test("the track starts on its first waypoint and closes on it", () => {
  const track = buildTrack();
  const first = ROUTE[0]!;
  const start = track.pose(0);
  expect(gap(start, { ...toLocal(first.lat, first.lon), h: first.h })).toBeLessThan(1e-6);
  expect(start.at).toBe(first.at);
  // A whole lap later the camera is where it began, held the same way.
  const lap = track.pose(track.duration);
  expect(gap(lap, start)).toBeLessThan(1e-6);
  expect(gap(lap.look, start.look)).toBeLessThan(1e-6);
  expect(lap.roll).toBeCloseTo(start.roll, 9);
  expect(gap(track.point(track.length), track.point(0))).toBeLessThan(1e-6);
  // And there is no jump across the seam: 20 ms either side is under 2 m apart.
  expect(gap(track.pose(track.duration - 0.01), track.pose(0.01))).toBeLessThan(2);
});

test("the lap is a few minutes of smooth, low flight", () => {
  const track = buildTrack();
  expect(track.length).toBeGreaterThan(9000);
  expect(track.length).toBeLessThan(14000);
  expect(track.duration).toBeGreaterThan(300);
  expect(track.duration).toBeLessThan(600);
  let prev = track.pose(0);
  for (let t = 0.5; t <= track.duration; t += 0.5) {
    const p = track.pose(t);
    // Never faster than the fastest waypoint, so never a jump.
    expect(gap(p, prev)).toBeLessThan(0.5 * 44 + 0.5);
    // Above the canal houses, below the clouds.
    expect(p.h).toBeGreaterThan(50);
    expect(p.h).toBeLessThan(200);
    expect(Math.abs(p.roll)).toBeLessThanOrEqual(MAX_ROLL);
    // The camera looks ahead and down.
    expect(Math.hypot(p.look.e - p.e, p.look.n - p.n)).toBeGreaterThan(60);
    expect(p.look.h).toBeLessThan(p.h);
    prev = p;
  }
});

test("a square track banks into its turns and names its places", () => {
  // Clockwise round a 400 m square, seen from above: every turn is to the right.
  const corner = (e: number, n: number, at: string) => ({ ...toLatLon(e, n), h: 80, v: 30, at });
  const track = buildTrack([corner(0, 0, "south-west"), corner(0, 400, "north-west"), corner(400, 400, "north-east"), corner(400, 0, "south-east")]);
  const names = new Set<string>();
  for (let t = 0; t < track.duration; t += 1) {
    const p = track.pose(t);
    expect(p.roll).toBeGreaterThan(0);
    names.add(p.at);
  }
  expect(names.size).toBe(4);
});
