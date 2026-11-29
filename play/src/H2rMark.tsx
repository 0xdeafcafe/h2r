import { createUniqueId } from "solid-js";

// The H and R share a slightly raked stem and cut-back feet. The 2 sweeps
// through its diagonal into a flat baseline so it reads at menu size.
const glyphs = [
  "M5 8 L39 8 L35 12 L34 36 L117 36 L119 14 L112 8 L149 8 L144 13 L140 63 L148 70 L111 70 L116 65 L117 45 L33 45 L32 64 L40 70 L3 70 L9 64 L13 15 Z",
  "M173 23 C183 11 210 6 248 6 C282 6 302 12 303 25 C305 36 291 42 265 48 L223 57 L204 63 L280 63 Q292 63 303 55 L298 70 L167 70 L171 64 Q184 56 208 49 L249 38 C266 34 278 30 278 24 C278 17 265 14 244 14 C217 14 197 19 184 29 Z",
  "M325 8 L396 8 C427 8 450 13 451 27 C452 38 440 45 415 48 L447 63 Q455 67 465 68 L463 71 L433 71 L382 47 L351 47 L349 64 L357 70 L321 70 L327 64 L331 15 Z M352 39 L393 39 C412 39 426 36 426 28 C426 20 411 17 391 17 L354 17 Z",
].join(" ");

/** Hand-drawn H2R lettering for the title and main menu. */
export function H2rMark() {
  const id = `h2r-mark-${createUniqueId()}`;
  const face = `${id}-face`, edge = `${id}-edge`, shape = `${id}-shape`;
  return (
    <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 470 79" role="img" aria-label="H2R"
      style={{ display: "block", width: "100%", height: "auto", overflow: "visible" }}>
      <defs>
        <path id={shape} d={glyphs} fill-rule="evenodd" />
        <linearGradient id={face} x1="0" y1="6" x2="0" y2="71" gradientUnits="userSpaceOnUse">
          <stop offset="0" stop-color="#e1e9ff" />
          <stop offset=".15" stop-color="#fff" />
          <stop offset=".47" stop-color="#f3f6ff" />
          <stop offset=".62" stop-color="#c8d6ff" />
          <stop offset=".81" stop-color="#8499e4" />
          <stop offset="1" stop-color="#4c60b6" />
        </linearGradient>
        <linearGradient id={edge} x1="0" y1="6" x2="0" y2="71" gradientUnits="userSpaceOnUse">
          <stop offset="0" stop-color="#fff" />
          <stop offset=".46" stop-color="#dce7ff" />
          <stop offset=".75" stop-color="#6179bd" />
          <stop offset="1" stop-color="#cbd8ff" />
        </linearGradient>
      </defs>
      <use href={`#${shape}`} transform="translate(0 2.4)" fill="#293665" stroke="#111b39" stroke-width="1.8" />
      <use href={`#${shape}`} fill={`url(#${face})`} stroke={`url(#${edge})`} stroke-width="1.35" />
      <path d="M7 9H35L31 12H13Z M115 9H144L140 12H120Z M329 9H392Q412 9 421 12H335Z"
        fill="#fff" opacity=".72" />
      <path d="M13 66L31 66L37 69H8Z M120 66H136L143 69H116Z M175 66H294L296 64L295 68H172Z M329 68L335 65H348L353 69H328Z M433 67L452 68L458 70H434Z"
        fill="#aabaff" opacity=".85" />
    </svg>
  );
}
