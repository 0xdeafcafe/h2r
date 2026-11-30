// The Xbox room's tone mapping: AgX with the look its stills are rendered
// with in Blender ("AgX - Punchy", web/scripts/halo2/room.py, LIGHT), so the live
// room and the still behind it agree. three.js has an AgX of its own, a
// little brighter than Blender's, and no looks. This bends it to Blender's
// result with one curve, applied where OpenColorIO applies a look: on AgX's
// log-encoded colour, before its contrast curve. three gets the result as
// its custom tone mapping. See docs/apps/h2-web/web-room.md, "The light".

import * as THREE from "three";

/** The curve over AgX's log encoding, 0 to 1 in 40 steps: the value at which
 * three's AgX shows the grey Blender shows, with the look, for this one.
 * Printed by web/scripts/halo2/room_look.py, with the colours it was checked on
 * (a lamplit wall comes out within 5 of 255 of Blender's); run it again if
 * LIGHT's look or three's AgX changes. */
export const LOOK = [
  0.1517, 0.1542, 0.1560, 0.1584, 0.1606, 0.1628, 0.1649, 0.1679, 0.1725, 0.1792, 0.1883, 0.2004, 0.2148, 0.2324,
  0.2530, 0.2770, 0.3043, 0.3328, 0.3606, 0.3877, 0.4144, 0.4419, 0.4694, 0.4970, 0.5247, 0.5528, 0.5823, 0.6122,
  0.6410, 0.6683, 0.6941, 0.7186, 0.7422, 0.7650, 0.7875, 0.8100, 0.8331, 0.8575, 0.8843, 0.9155, 0.9524,
] as const;

/** Colour added back after the curve, 1 for none: three's AgX leaves a
 * lamplit wall a little greyer than Blender's does. */
export const SATURATION = 1.1;

/** The look at one log-encoded value, as the shader computes it. */
export function lookAt(x: number): number {
  const steps = LOOK.length - 1;
  const f = Math.min(1, Math.max(0, x)) * steps;
  const i = Math.min(steps - 1, Math.floor(f));
  return LOOK[i]! + (LOOK[i + 1]! - LOOK[i]!) * (f - i);
}

const STEPS = LOOK.length - 1;
const CURVE = /* glsl */ `
float roomLook( float x ) {
	const float curve[${LOOK.length}] = float[${LOOK.length}]( ${LOOK.map((v) => v.toFixed(4)).join(", ")} );
	float f = clamp( x, 0.0, 1.0 ) * ${STEPS}.0;
	int i = int( min( f, ${STEPS - 1}.0 ) );
	return mix( curve[ i ], curve[ i + 1 ], f - float( i ) );
}
`;

// Where three's AgX leaves room for a look, and its empty custom tone mapping.
const SLOT = "color = agxDefaultContrastApprox( color );";
const EMPTY = "vec3 CustomToneMapping( vec3 color ) { return color; }";

/** The tone mapping to give the room's renderer. It rewrites three's custom
 * tone mapping, which nothing else on the site uses, as AgX with the look.
 * If three's shader no longer has the places this needs, plain AgX. */
export function roomToneMapping(): THREE.ToneMapping {
  const chunk = THREE.ShaderChunk.tonemapping_pars_fragment;
  if (chunk.includes("float roomLook(")) return THREE.CustomToneMapping;
  const from = chunk.indexOf("vec3 AgXToneMapping( vec3 color ) {");
  const to = chunk.indexOf("\n}", from);
  if (from < 0 || to < 0 || !chunk.includes(EMPTY) || !chunk.slice(from, to).includes(SLOT)) return THREE.AgXToneMapping;
  const agx = chunk.slice(from, to + 2)
    .replace("vec3 AgXToneMapping(", "vec3 CustomToneMapping(")
    .replace(SLOT, `color = vec3( roomLook( color.r ), roomLook( color.g ), roomLook( color.b ) );
	${SLOT}
	color = mix( vec3( dot( color, vec3( 0.2126, 0.7152, 0.0722 ) ) ), color, ${SATURATION.toFixed(3)} );`);
  THREE.ShaderChunk.tonemapping_pars_fragment = `${chunk.replace(EMPTY, "")}\n${CURVE}\n${agx}\n`;
  return THREE.CustomToneMapping;
}
