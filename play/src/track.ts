// The backdrop camera's track (./city.ts): one closed lap of central
// Amsterdam, as waypoints in latitude and longitude. This file is plain
// maths with no three.js in it, so `bun test` covers it
// (../test/track.test.ts).
//
// From the IJ the camera descends across Centraal, turns southwest into the
// canal belt, follows the Prinsengracht to the Amstel, then climbs back
// to open water via the Oosterdok.

/** Dam Square: the origin of the local frame and of the tiles (ReorientationPlugin). */
export const ORIGIN = { lat: 52.3731, lon: 4.8926 } as const;

const RAD = Math.PI / 180;
// WGS 84.
const A = 6378137;
const E2 = 0.00669437999014;

/** Metres per radian of longitude and of latitude at the origin. */
function scale(): { east: number; north: number } {
  const phi = ORIGIN.lat * RAD;
  const w = Math.sqrt(1 - E2 * Math.sin(phi) ** 2);
  return { east: (A / w) * Math.cos(phi), north: (A * (1 - E2)) / w ** 3 };
}

/** Metres east and north of Dam Square. Flat-earth, which is off by centimetres across the lap. */
export function toLocal(lat: number, lon: number): { e: number; n: number } {
  const k = scale();
  return { e: (lon - ORIGIN.lon) * RAD * k.east, n: (lat - ORIGIN.lat) * RAD * k.north };
}

/** The inverse of `toLocal`. */
export function toLatLon(e: number, n: number): { lat: number; lon: number } {
  const k = scale();
  return { lat: ORIGIN.lat + n / k.north / RAD, lon: ORIGIN.lon + e / k.east / RAD };
}

/** A point the camera passes through: `h` metres above the street, at `v` metres a second, over `at`. */
export interface Waypoint { lat: number; lon: number; h: number; v: number; at: string }

export const ROUTE: readonly Waypoint[] = [
  { lat: 52.3853, lon: 4.9025, h: 226, v: 32, at: "IJ" },
  { lat: 52.3824, lon: 4.9013, h: 175, v: 30, at: "IJ" },
  { lat: 52.3792, lon: 4.9001, h: 117, v: 28, at: "Centraal Station" },
  { lat: 52.3773, lon: 4.8977, h: 98, v: 26, at: "Stationsplein" },
  { lat: 52.3758, lon: 4.8940, h: 88, v: 25, at: "Nieuwezijds Voorburgwal" },
  { lat: 52.3733, lon: 4.8896, h: 78, v: 23, at: "Singel" },
  // Follow the northern three of the Nine Streets, west to the Prinsengracht.
  { lat: 52.372226, lon: 4.887750, h: 66, v: 18, at: "Gasthuismolensteeg" },
  { lat: 52.372313, lon: 4.885992, h: 58, v: 16, at: "De Negen Straatjes" },
  { lat: 52.372385, lon: 4.883886, h: 55, v: 16, at: "Reestraat" },
  { lat: 52.37218, lon: 4.88294, h: 55, v: 17, at: "Prinsengracht" },
  { lat: 52.37025, lon: 4.88267, h: 56, v: 21, at: "Prinsengracht" },
  { lat: 52.3681, lon: 4.8826, h: 60, v: 23, at: "Prinsengracht" },
  { lat: 52.3667, lon: 4.8827, h: 60, v: 24, at: "Prinsengracht" },
  { lat: 52.36533, lon: 4.88404, h: 64, v: 24, at: "Prinsengracht" },
  { lat: 52.36271, lon: 4.88797, h: 69, v: 25, at: "Prinsengracht" },
  { lat: 52.36161, lon: 4.89598, h: 70, v: 26, at: "Prinsengracht" },
  { lat: 52.36223, lon: 4.89965, h: 67, v: 24, at: "Prinsengracht" },
  { lat: 52.3631, lon: 4.9021, h: 65, v: 22, at: "Amstel" },
  { lat: 52.3644, lon: 4.9020, h: 62, v: 23, at: "Magere Brug" },
  { lat: 52.3665, lon: 4.9004, h: 73, v: 25, at: "Amstel" },
  { lat: 52.3694, lon: 4.8998, h: 90, v: 26, at: "Amstel" },
  { lat: 52.3730, lon: 4.9032, h: 111, v: 28, at: "Nieuwmarkt" },
  { lat: 52.3766, lon: 4.9085, h: 135, v: 31, at: "Oosterdok" },
  { lat: 52.3810, lon: 4.9125, h: 168, v: 34, at: "IJ" },
  { lat: 52.3864, lon: 4.9110, h: 201, v: 35, at: "IJ" },
  { lat: 52.3880, lon: 4.9061, h: 235, v: 34, at: "IJ" },
];

/** A position: metres east and north of Dam Square, `h` metres above the street. */
export interface Point { e: number; n: number; h: number }

/** Where the camera is and how it is held. */
export interface Pose extends Point {
  /** The point ahead on the track that the camera looks at. */
  look: Point;
  /** Bank in radians, positive into a right turn. */
  roll: number;
  /** Metres a second along the track. */
  speed: number;
  /** Metres from the start of the lap. */
  s: number;
  /** The place under the camera, from the nearest waypoint. */
  at: string;
}

export interface Track {
  /** Metres round the lap. */
  length: number;
  /** Seconds round the lap. */
  duration: number;
  /** The point `s` metres from the start; `s` wraps. */
  point(s: number): Point;
  /** The camera `t` seconds from the start; `t` wraps. */
  pose(t: number): Pose;
}

/** The most the camera banks, in radians (6 degrees). */
export const MAX_ROLL = 0.105;

/** One term of a uniform Catmull-Rom spline through p1 and p2. */
function spline(p0: number, p1: number, p2: number, p3: number, t: number): number {
  return 0.5 * (2 * p1 + (p2 - p0) * t + (2 * p0 - 5 * p1 + 4 * p2 - p3) * t * t + (3 * p1 - p0 - 3 * p2 + p3) * t * t * t);
}

const wrap = (x: number, m: number) => ((x % m) + m) % m;
const ease = (t: number) => t * t * (3 - 2 * t);

/** The last index `i` with `table[i] <= x`, for a rising table that starts at 0. */
function find(table: Float64Array, x: number): number {
  let lo = 0, hi = table.length - 1;
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    if (table[mid]! <= x) lo = mid; else hi = mid;
  }
  return lo;
}

/**
 * The closed track through `route`: a Catmull-Rom curve through the
 * waypoints, walked at each waypoint's speed with the change between two
 * of them eased. `per` is the samples a segment gets in the distance and
 * time tables.
 */
export function buildTrack(route: readonly Waypoint[] = ROUTE, per = 24): Track {
  const n = route.length;
  const pts = route.map((w) => ({ ...toLocal(w.lat, w.lon), h: w.h, v: w.v }));
  const pt = (i: number) => pts[wrap(i, n)]!;

  /** The curve at `u`, in waypoints: 2.5 is halfway from waypoint 2 to 3. */
  const curve = (u: number): Point => {
    const k = Math.floor(u), t = u - k;
    const a = pt(k - 1), b = pt(k), c = pt(k + 1), d = pt(k + 2);
    return { e: spline(a.e, b.e, c.e, d.e, t), n: spline(a.n, b.n, c.n, d.n, t), h: spline(a.h, b.h, c.h, d.h, t) };
  };
  const speedAt = (u: number): number => {
    const k = Math.floor(u);
    return pt(k).v + (pt(k + 1).v - pt(k).v) * ease(u - k);
  };

  // Distance and time at each sample, so a time maps to a place on the curve.
  const count = n * per;
  const dist = new Float64Array(count + 1);
  const time = new Float64Array(count + 1);
  let prev = curve(0);
  for (let i = 1; i <= count; i++) {
    const p = curve(i / per);
    const step = Math.hypot(p.e - prev.e, p.n - prev.n, p.h - prev.h);
    dist[i] = dist[i - 1]! + step;
    time[i] = time[i - 1]! + step / ((speedAt((i - 1) / per) + speedAt(i / per)) / 2);
    prev = p;
  }
  const length = dist[count]!;
  const duration = time[count]!;

  /** Waypoints along the curve at `x` in `table` (metres or seconds). */
  const along = (table: Float64Array, x: number): number => {
    const i = find(table, x);
    const span = table[i + 1]! - table[i]!;
    return (i + (span > 0 ? (x - table[i]!) / span : 0)) / per;
  };
  const point = (s: number): Point => curve(along(dist, wrap(s, length)));
  const heading = (s: number): number => {
    const a = point(s - 4), b = point(s + 4);
    return Math.atan2(b.e - a.e, b.n - a.n);
  };

  const pose = (t: number): Pose => {
    const u = along(time, wrap(t, duration));
    const here = curve(u);
    const i = Math.min(count - 1, Math.floor(u * per));
    const s = dist[i]! + (dist[i + 1]! - dist[i]!) * (u * per - i);
    const speed = speedAt(u);

    // Look further ahead from higher up, at a point well below the track,
    // so the camera tips down at the water in front of it.
    const ahead = point(s + 80 + 1.2 * here.h);
    // At IJ altitude, frame the skyline across the river. Down in the
    // canals the steeper sightline keeps the banks and bridges in view.
    const skyline = ease(Math.max(0, Math.min(1, (here.h - 110) / 100)));
    const reach = Math.hypot(ahead.e - here.e, ahead.n - here.n);
    const canalHeight = ahead.h * 0.3;
    const look = { e: ahead.e, n: ahead.n,
      h: canalHeight + skyline * (here.h - 0.22 * reach - canalHeight) };

    // Bank by the turn's sideways pull, v^2 / r, over 60 m of track.
    let turn = heading(s + 30) - heading(s - 30);
    turn = Math.atan2(Math.sin(turn), Math.cos(turn));
    const pull = (speed * speed * turn) / 60 / 9.81;
    const roll = Math.max(-MAX_ROLL, Math.min(MAX_ROLL, Math.atan(pull) * 0.3));

    return { ...here, look, roll, speed, s, at: route[wrap(Math.round(u), n)]!.at };
  };

  return { length, duration, point, pose };
}
