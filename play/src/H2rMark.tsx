import { createUniqueId } from "solid-js";

// Wide inscriptional capitals around a curved numeral. The small flares
// on the terminals remain part of the silhouette at phone sizes.
const letters = [
  "M5 8 Q18 8 18 14 V58 Q18 64 5 64 V66 H50 V64 Q38 64 38 58 V38 H113 V58 Q113 64 100 64 V66 H145 V64 Q133 64 133 58 V14 Q133 8 145 8 V6 H100 V8 Q113 8 113 14 V32 H38 V14 Q38 8 50 8 V6 H5Z",
  "M170 25 C177 8 194 4 217 4 C239 4 261 9 261 24 C261 39 238 45 216 49 C202 52 190 55 184 58 H240 Q254 58 261 49 H264 L259 66 H165 V62 C175 49 193 43 212 38 C234 32 243 27 243 20 C243 12 232 9 217 9 C199 9 185 14 174 27Z",
  "M286 6 H361 C391 6 406 12 406 23 C406 34 393 39 372 41 L405 60 Q411 64 420 64 V66 H388 L349 42 H319 V58 Q319 64 332 64 V66 H286 V64 Q299 64 299 58 V14 Q299 8 286 8Z M319 11 V36 H354 C373 36 386 33 386 24 C386 16 375 11 356 11Z",
].join(" ");

export function H2rMark() {
  const id = createUniqueId();
  return (
    <svg viewBox="0 0 425 74" aria-hidden="true">
      <defs>
        <linearGradient id={id} x2="0" y2="1">
          <stop stop-color="#ffffff" />
          <stop offset=".52" stop-color="#ecf3ff" />
          <stop offset=".7" stop-color="#becfed" />
          <stop offset="1" stop-color="#788fc6" />
        </linearGradient>
      </defs>
      <path d={letters} transform="translate(0 1.6)" fill="#29395d" fill-rule="evenodd" />
      <path d={letters} fill={`url(#${id})`} fill-rule="evenodd" stroke="#edf3ff" stroke-width=".55" />
    </svg>
  );
}
