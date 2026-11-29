import { createUniqueId } from "solid-js";

// The three outlines share a 54-unit cap height. The diagonal on the 2
// follows through into the R's leg, with a short flat at either end.
const outlines = [
  "M3 3H15V24H38V3H50V57H38V35H15V57H3Z",
  "M59 13L69 3H98L109 14V27L100 35L78 46H109V57H59V45L66 38L93 24L97 20V16L94 13H74L70 17V21H59Z",
  "M118 3H155L167 15V29L157 39H153L170 57H154L137 39H130V57H118Z M130 14V28H150L155 23V19L150 14Z",
].join(" ");

/** Custom geometrical lettering for the H2R menu. */
export function H2rMark() {
  const silver = `h2r-silver-${createUniqueId()}`;
  return (
    <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 173 60" role="img" aria-label="H2R">
      <defs>
        <linearGradient id={silver} x1="0" y1="0" x2=".14" y2="1">
          <stop stop-color="#fbfdff" />
          <stop offset=".48" stop-color="#e7edf8" />
          <stop offset="1" stop-color="#b6c6de" />
        </linearGradient>
      </defs>
      <path d={outlines} fill-rule="evenodd" fill={`url(#${silver})`} />
    </svg>
  );
}
