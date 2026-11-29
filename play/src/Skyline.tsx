// The game screen's backdrop (./skyline.ts draws the shapes): an Amsterdam
// canal at night, the street reflected in slow-moving water.

import { For } from "solid-js";
import { pathD, rng, street } from "./skyline";

const W = 1600, GROUND = 560, WATER = 900;

export function Skyline() {
  const houses = street(1602, W, GROUND);
  const r = rng(7);
  const stars = Array.from({ length: 90 }, () => ({ x: r() * W, y: r() * 300, s: 0.4 + r() * 1.2, d: r() * 6 }));
  // A spire behind the houses, a little right of centre.
  const sx = 1060;
  const spire: [number, number][] = [[sx - 26, GROUND - 200], [sx - 26, GROUND - 330], [sx - 18, GROUND - 350], [sx - 18, GROUND - 400],
    [sx - 10, GROUND - 420], [sx - 10, GROUND - 470], [sx, GROUND - 540], [sx + 10, GROUND - 470], [sx + 10, GROUND - 420],
    [sx + 18, GROUND - 400], [sx + 18, GROUND - 350], [sx + 26, GROUND - 330], [sx + 26, GROUND - 200]];
  const row = (
    <g>
      <path d={pathD(spire)} fill="#0b1626" />
      <circle cx={sx} cy={GROUND - 380} r="7" fill="#e9b66a" opacity="0.65" />
      <For each={houses}>
        {(h) => (
          <g>
            <path d={pathD(h.outline)} fill={`hsl(${214 + h.shade * 14} 38% ${8 + h.shade * 6}%)`} />
            <For each={h.windows}>
              {(w) => <rect x={w.x} y={w.y} width={w.w} height={w.h} rx="1.5" fill={w.lit ? "#f3c27a" : "#16243a"} opacity={w.lit ? 0.85 : 1} />}
            </For>
            <path d={`M${h.hook[0]} ${h.hook[1]}v-10`} stroke="#07101c" stroke-width="3" />
          </g>
        )}
      </For>
      {/* The quay, its lamps, and a humpback bridge over the canal. */}
      <rect x="0" y={GROUND} width={W} height="14" fill="#060d18" />
      <For each={[140, 520, 900, 1280]}>
        {(x) => (
          <g>
            <rect x={x} y={GROUND - 46} width="3" height="46" fill="#060d18" />
            <circle cx={x + 1.5} cy={GROUND - 50} r="5" fill="#ffd79a" />
          </g>
        )}
      </For>
      <path d={`M600 ${GROUND + 14} Q800 ${GROUND - 60} 1000 ${GROUND + 14} L1000 ${GROUND + 40} L960 ${GROUND + 40} Q800 ${GROUND - 20} 640 ${GROUND + 40} L600 ${GROUND + 40}Z`} fill="#081222" />
    </g>
  );
  return (
    <svg class="skyline" viewBox={`0 0 ${W} ${WATER}`} preserveAspectRatio="xMidYMax slice" aria-hidden="true">
      <defs>
        <linearGradient id="sky" x1="0" x2="0" y1="0" y2="1">
          <stop offset="0" stop-color="#030611" />
          <stop offset="0.55" stop-color="#0d1d3c" />
          <stop offset="1" stop-color="#2b3e62" />
        </linearGradient>
        <linearGradient id="water" x1="0" x2="0" y1="0" y2="1">
          <stop offset="0" stop-color="#0b1730" stop-opacity="0.55" />
          <stop offset="1" stop-color="#02040a" stop-opacity="0.96" />
        </linearGradient>
        <filter id="ripple" x="0" y="0" width="100%" height="100%">
          <feTurbulence type="fractalNoise" baseFrequency="0.002 0.09" numOctaves="2" seed="3">
            <animate attributeName="baseFrequency" dur="18s" values="0.002 0.09;0.003 0.11;0.002 0.09" repeatCount="indefinite" />
          </feTurbulence>
          <feDisplacementMap in="SourceGraphic" scale="14" />
          <feGaussianBlur stdDeviation="1.2" />
        </filter>
      </defs>
      <rect width={W} height={GROUND} fill="url(#sky)" />
      <For each={stars}>
        {(s) => <circle class="star" cx={s.x} cy={s.y} r={s.s} style={{ "animation-delay": `${s.d}s` }} />}
      </For>
      <circle cx="300" cy="120" r="34" fill="#e8eefc" opacity="0.9" />
      <circle cx="314" cy="112" r="32" fill="#0a1630" opacity="0.92" />
      {row}
      <g transform={`translate(0 ${2 * GROUND + 28}) scale(1 -1)`} filter="url(#ripple)" opacity="0.55">{row}</g>
      <rect y={GROUND + 14} width={W} height={WATER - GROUND} fill="url(#water)" />
    </svg>
  );
}
