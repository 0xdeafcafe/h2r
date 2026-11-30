// The orb's ball (docs/live/web/xdash/main-menu.md, "The orb"): in the retail scene a
// picture on a flat disc facing the eye (Main_pod_backing01, material
// MainMenuOrb), its alpha cut by a round mask. The picture is painted here,
// from no texture; the mask is the retail formula (THIRD_PARTIES.md).

import * as THREE from "three";

// The ball's picture, painted: a glass ball lit from the lower right, darker
// green to the upper left, a bright rim, and the X raised on it, its four
// arms each with a ridge, their upward edges catching the light. In the
// picture's own square (P in 0..256, y down); the disc shows the middle of it.
const BALL_FRAG = /* glsl */ `
  uniform float fade;
  // A game's picture held in the glass in the X's place (art, 0 to 1 of the way in),
  // and its shape: width over height.
  uniform sampler2D picture; uniform float art; uniform float shape;
  // The X's share (1 on the main menu; 0 drops it, as the create orb does).
  uniform float cross;
  varying vec2 vUv;

  // The ball's colour by distance from its hot spot.
  vec3 ballColour(float d) {
    const vec3 c0 = vec3(210.0, 214.0, 80.0), c1 = vec3(204.0, 206.0, 40.0), c2 = vec3(176.0, 178.0, 4.0);
    const vec3 c3 = vec3(142.0, 162.0, 4.0), c4 = vec3(92.0, 146.0, 4.0), c5 = vec3(30.0, 118.0, 10.0);
    vec3 c = mix(c0, c1, smoothstep(0.0, 40.0, d));
    c = mix(c, c2, smoothstep(40.0, 67.0, d));
    c = mix(c, c3, smoothstep(67.0, 84.0, d));
    c = mix(c, c4, smoothstep(84.0, 95.0, d));
    c = mix(c, c5, smoothstep(95.0, 120.0, d));
    return c / 255.0;
  }

  // One stroke of the X, tip a through the centre to tip b: how far inside
  // (px, + in), and the outward normal of the side of its ridge p is on.
  float stroke(vec2 p, vec2 a, vec2 b, float w, out vec2 edge) {
    vec2 d = normalize(b - a), n = vec2(-d.y, d.x);
    float u = dot(p, d), v = dot(p, n);
    float len = u > 0.0 ? length(b) : length(a);
    float half_ = w * pow(clamp(1.0 - abs(u) / len, 0.0, 1.0), 1.6);
    edge = v < 0.0 ? -n : n;
    return half_ - abs(v);
  }

  void main() {
    vec2 P = vUv * 256.0;
    vec2 C = vec2(128.0, 128.0);
    float r = length(P - C);
    float alpha = clamp((93.0 - r) / 30.0, 0.0, 1.0);
    vec3 col = ballColour(length((P - vec2(146.0, 170.0)) * vec2(1.0, 1.15)));
    // The glass rim: lighter green where the ball turns away.
    col = mix(col, vec3(150.0, 196.0, 40.0) / 255.0, 0.2 * smoothstep(48.0, 66.0, r) * (1.0 - smoothstep(80.0, 93.0, r)));
    // A reflection along the upper left, inside the rim.
    float crescent = smoothstep(52.0, 56.0, r) * (1.0 - smoothstep(60.0, 66.0, length(P - C + vec2(14.0, 10.0))));
    col = mix(col, vec3(120.0, 200.0, 60.0) / 255.0, 0.35 * crescent * smoothstep(-0.2, 0.6, dot(normalize(C - P), normalize(vec2(1.0, 0.6)))));

    // A game's picture in the glass: its middle, filling the ball inside the rim.
    if (art > 0.0) {
      vec2 q = (P - C) / 124.0;
      // P runs down; the picture's v runs up.
      vec2 at = vec2(0.5 + q.x / min(1.0, shape), 0.5 - q.y * min(1.0, shape));
      vec3 pic = texture2D(picture, at).rgb;
      // Seen through green glass: tinted, with the ball's shading over it.
      pic = mix(pic, pic * vec3(0.8, 1.0, 0.6), 0.35) * (0.75 + 0.35 * dot(col, vec3(0.3, 0.6, 0.1)));
      col = mix(col, pic, art * (1.0 - smoothstep(54.0, 64.0, r)));
      col = mix(col, vec3(120.0, 200.0, 60.0) / 255.0, 0.35 * art * crescent);
    }

    // The X.
    vec2 X0 = vec2(122.0, 120.0);
    vec2 p = P - X0;
    float inside = -1e3;
    vec2 edge = vec2(0.0);
    vec2 e1, e2;
    float s1 = stroke(p, vec2(-44.0, -35.0), vec2(51.0, 47.0), 13.0, e1);
    float s2 = stroke(p, vec2(45.0, -32.0), vec2(-50.0, 48.0), 13.0, e2);
    inside = max(s1, s2);
    edge = s1 > s2 ? e1 : e2;
    if (inside > -1.0) {
      float k = clamp(inside + 0.5, 0.0, 1.0);
      // Lit from above: a blade side facing up is lighter, one facing down darker.
      float lit = -edge.y;
      // A paler, greyer green than the ball, a little lighter on the lit side.
      vec3 face = mix(col, vec3(0.62, 0.68, 0.45), 0.55) * (0.9 + 0.1 * lit);
      // The upward edges catch the light; the others are cut darker.
      float rim = 1.0 - smoothstep(0.8, 2.6, inside);
      face = mix(face, lit > 0.0 ? vec3(0.9, 0.95, 0.82) : col * 0.6, rim * abs(lit) * 0.9);
      col = mix(col, face, k * (1.0 - art) * cross);
    }
    // Lit from the right: the right side brighter, the left falling away
    // into the dark of the shape behind it.
    col *= mix(0.42, 1.12, smoothstep(-85.0, 45.0, P.x - C.x));
    // A highlight.
    col = mix(col, vec3(1.0), 1.0 - smoothstep(1.5, 3.5, length(P - vec2(95.0, 82.0))));

    // The round mask on the disc's own UVs: (1 - d) * 3, at most 1.
    float mask = clamp((1.0 - length(vUv * 2.0 - 1.0)) * 3.0, 0.0, 1.0);
    gl_FragColor = vec4(col, alpha * mask * fade);
  }
`;

const BALL_VERT = /* glsl */ `
  uniform vec2 square;
  varying vec2 vUv;
  void main() {
    // The disc lies in its xz plane; its picture's v runs down the disc's +z.
    vUv = square.x + square.y * position.xz;
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  }
`;

/** The disc's picture square, as a share of the disc: uv = 0.489 + 0.0116 * (x, z). */
const SQUARE = [0.489, 0.0116] as const;

export function ballMaterial(): THREE.ShaderMaterial {
  return new THREE.ShaderMaterial({
    uniforms: { fade: { value: 1 }, square: { value: new THREE.Vector2(...SQUARE) }, picture: { value: null }, art: { value: 0 }, shape: { value: 1 }, cross: { value: 1 } },
    vertexShader: BALL_VERT,
    fragmentShader: BALL_FRAG,
    transparent: true,
    depthWrite: false,
    side: THREE.DoubleSide,
  });
}
