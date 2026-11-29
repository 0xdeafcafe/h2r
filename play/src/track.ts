// The backdrop camera's track (./city.ts): one closed lap of central
// Amsterdam, as waypoints in latitude and longitude. This file is plain
// maths with no three.js in it, so `bun test` covers it
// (../test/track.test.ts).
//
// The lap: down the Nieuwe Herengracht and over the Amstel, the whole
// Herengracht from its mouth to the Brouwersgracht, back south and east
// along the Prinsengracht, north up the Amstel and the Rokin to the Dam,
// down the Damrak, over Centraal Station, a turn above the IJ, and home
// across the Oosterdok. The canal waypoints sit on the middle of the water
// in ./water.ts (BGT, CC0).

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

// The lowest stretch is 58 m, above every canal house, and the track rises
// before each tower beside it: the Westertoren (87 m) on the Prinsengracht,
// the Munttoren, and Centraal Station's roof.
export const ROUTE: readonly Waypoint[] = [
  { lat: 52.36707, lon: 4.90665, h: 170, v: 30, at: "Nieuwe Herengracht" },
  { lat: 52.36626, lon: 4.90376, h: 150, v: 30, at: "Nieuwe Herengracht" },
  { lat: 52.36578, lon: 4.90141, h: 120, v: 28, at: "Amstel" },
  { lat: 52.36526, lon: 4.89844, h: 85, v: 26, at: "Herengracht" },
  { lat: 52.36476, lon: 4.89592, h: 62, v: 24, at: "Herengracht" },
  { lat: 52.36512, lon: 4.89319, h: 58, v: 24, at: "Herengracht" },
  { lat: 52.3655, lon: 4.8905, h: 58, v: 24, at: "Herengracht" },
  { lat: 52.36653, lon: 4.88869, h: 58, v: 24, at: "Herengracht" },
  { lat: 52.36748, lon: 4.88702, h: 60, v: 22, at: "Herengracht" },
  { lat: 52.36897, lon: 4.88677, h: 58, v: 24, at: "Herengracht" },
  { lat: 52.3704, lon: 4.88689, h: 58, v: 26, at: "Herengracht" },
  { lat: 52.37175, lon: 4.88701, h: 58, v: 26, at: "Herengracht" },
  { lat: 52.3731, lon: 4.88715, h: 58, v: 26, at: "Herengracht" },
  { lat: 52.37434, lon: 4.88753, h: 60, v: 24, at: "Herengracht" },
  { lat: 52.37576, lon: 4.88883, h: 60, v: 24, at: "Herengracht" },
  { lat: 52.37678, lon: 4.88977, h: 62, v: 24, at: "Herengracht" },
  { lat: 52.37793, lon: 4.89084, h: 66, v: 24, at: "Herengracht" },
  { lat: 52.37887, lon: 4.89169, h: 75, v: 22, at: "Herengracht" },
  { lat: 52.37971, lon: 4.88988, h: 90, v: 20, at: "Brouwersgracht" },
  { lat: 52.3802, lon: 4.8882, h: 95, v: 20, at: "Brouwersgracht" },
  { lat: 52.37887, lon: 4.88692, h: 88, v: 22, at: "Prinsengracht" },
  { lat: 52.37758, lon: 4.88573, h: 80, v: 24, at: "Prinsengracht" },
  { lat: 52.3762, lon: 4.88449, h: 88, v: 24, at: "Prinsengracht" },
  { lat: 52.375, lon: 4.88336, h: 104, v: 24, at: "Prinsengracht" },
  { lat: 52.37355, lon: 4.88303, h: 92, v: 24, at: "Prinsengracht" },
  { lat: 52.37175, lon: 4.88285, h: 68, v: 26, at: "Prinsengracht" },
  { lat: 52.3704, lon: 4.88279, h: 60, v: 26, at: "Prinsengracht" },
  { lat: 52.3686, lon: 4.88257, h: 60, v: 26, at: "Prinsengracht" },
  { lat: 52.36692, lon: 4.88242, h: 62, v: 24, at: "Prinsengracht" },
  { lat: 52.36533, lon: 4.88404, h: 60, v: 24, at: "Prinsengracht" },
  { lat: 52.36397, lon: 4.88607, h: 60, v: 26, at: "Prinsengracht" },
  { lat: 52.36271, lon: 4.88797, h: 60, v: 26, at: "Prinsengracht" },
  { lat: 52.36215, lon: 4.89188, h: 60, v: 26, at: "Prinsengracht" },
  { lat: 52.36161, lon: 4.89598, h: 60, v: 26, at: "Prinsengracht" },
  { lat: 52.36223, lon: 4.89965, h: 64, v: 24, at: "Prinsengracht" },
  { lat: 52.36277, lon: 4.90214, h: 76, v: 20, at: "Amstel" },
  { lat: 52.36402, lon: 4.90236, h: 84, v: 22, at: "Amstel" },
  { lat: 52.36555, lon: 4.90126, h: 80, v: 26, at: "Amstel" },
  { lat: 52.36706, lon: 4.8996, h: 72, v: 26, at: "Amstel" },
  { lat: 52.36736, lon: 4.89627, h: 70, v: 24, at: "Amstel" },
  { lat: 52.36735, lon: 4.89407, h: 76, v: 20, at: "Muntplein" },
  { lat: 52.36824, lon: 4.89303, h: 72, v: 22, at: "Rokin" },
  { lat: 52.36995, lon: 4.89238, h: 76, v: 24, at: "Rokin" },
  { lat: 52.37175, lon: 4.89245, h: 78, v: 24, at: "Rokin" },
  { lat: 52.37328, lon: 4.89275, h: 82, v: 22, at: "Dam" },
  { lat: 52.37463, lon: 4.89451, h: 76, v: 24, at: "Damrak" },
  { lat: 52.3758, lon: 4.89656, h: 72, v: 24, at: "Damrak" },
  { lat: 52.37607, lon: 4.89789, h: 72, v: 24, at: "Damrak" },
  { lat: 52.37741, lon: 4.89921, h: 86, v: 24, at: "Damrak" },
  { lat: 52.3793, lon: 4.90024, h: 106, v: 26, at: "Centraal Station" },
  { lat: 52.38119, lon: 4.9006, h: 108, v: 32, at: "IJ" },
  { lat: 52.382, lon: 4.90273, h: 102, v: 40, at: "IJ" },
  { lat: 52.38119, lon: 4.90552, h: 98, v: 44, at: "IJ" },
  { lat: 52.38011, lon: 4.90802, h: 96, v: 42, at: "IJ" },
  { lat: 52.37849, lon: 4.90912, h: 96, v: 36, at: "IJ" },
  { lat: 52.37669, lon: 4.90853, h: 96, v: 32, at: "Oosterdok" },
  { lat: 52.37481, lon: 4.90728, h: 90, v: 30, at: "Oosterdok" },
  { lat: 52.37256, lon: 4.90626, h: 94, v: 28, at: "Oosterdok" },
  { lat: 52.37103, lon: 4.90846, h: 118, v: 26, at: "Oosterdok" },
  { lat: 52.36951, lon: 4.91007, h: 150, v: 26, at: "Nieuwe Herengracht" },
  { lat: 52.3682, lon: 4.90905, h: 172, v: 28, at: "Nieuwe Herengracht" },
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
    const look = { e: ahead.e, n: ahead.n, h: ahead.h * 0.3 };

    // Bank by the turn's sideways pull, v^2 / r, over 60 m of track.
    let turn = heading(s + 30) - heading(s - 30);
    turn = Math.atan2(Math.sin(turn), Math.cos(turn));
    const pull = (speed * speed * turn) / 60 / 9.81;
    const roll = Math.max(-MAX_ROLL, Math.min(MAX_ROLL, Math.atan(pull) * 0.3));

    return { ...here, look, roll, speed, s, at: route[wrap(Math.round(u), n)]!.at };
  };

  return { length, duration, point, pose };
}
