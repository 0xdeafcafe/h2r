# The 3D dashboard's type and text

Status: Built. The words of every screen of the [3D dashboard](../xdash.md).
Code: `web/src/xdash/text.ts` (`translate`, `CAP`, `layoutBody`), `web/src/xdash/kit.ts` (`dataText`, `bodyText`). Tests: `web/test/xdash.test.ts`.
Switch: none.

| Face | Drawn from | Used for |
|---|---|---|
| heading | this project's glyphs, blocky and monospaced | the main menu's items, screen headings |
| body | this project's glyphs, thin and condensed | the main menu's SELECT |
| data | Barlow Condensed (`kit.ts` `dataText`) | names, numbers and Body Text nodes |

## The type

`text.ts`. Two faces, drawn from this project's own glyphs after the look
of the retail ones:

- **heading**, blocky and monospaced, as retail's is: each glyph is
  square strokes on a grid 6 high, with a few diagonals. Every letter and
  digit is 0.97 cap wide (M and I alike), the stroke 0.19 cap, the gap
  between letters 0.19 cap (an advance of 1.16), and a space 0.77 cap from
  letter to letter. The glyphs are designed on a stroke-1 grid of their own
  widths (`GRID`) and `fit` sets them to those metrics;
- **body**, a thin condensed sans with cut corners.

A word is painted into a canvas once and shown on a quad in its Text node's
plane (x right, y up from the baseline), coloured by its material:

- NavType 190,250,94,178;
- HilightedType 3,44,0,255;
- XBoxGreen 139,200,24,255.

`translate` maps the script's keys to their words (XONLINE is "XBOX
LIVE"). The Text nodes don't give the glyph faces' cap heights. `CAP`'s heading
0.605 and the heading face's widths are measured on the main menu and
Games captures, corrected for each text plane's perspective through the
replica's own render; the create and account recovery captures agree
within their error
([notes/2026-11-30-xdash-heading-width.md](../notes/2026-11-30-xdash-heading-width.md)).

The heading's baseline drop (`DROP`) is set by eye against the capture.
`CAP`'s body 0.62, for the main menu's SELECT (the one word drawn in the
stroked body face), is measured on the retail capture
([notes/2026-11-30-xdash-body-cap.md](../notes/2026-11-30-xdash-body-cap.md)).

## The data face

Names and numbers the glyph faces don't cover are drawn in a data face
(`kit.ts` `dataText`): Barlow Condensed, the site's own, painted to a canvas
at one unit to the cap height.

A Body Text node drawn in the data face has a cap height of `BODY_CAP`,
0.58 of the node's line, measured on the retail captures of a message and
of the Games screen's meta panel (the same note). `layoutBody` lays its
words out:

- each newline starts a line;
- a positive `width` wraps at the last space that fits;
- a word wider than the width keeps a line to itself;
- every line's baseline is `LINE_DROP` (1.0 line) under the one before, for
  a wrap and a newline alike.

`kit.ts` `bodyText` draws those lines.

## Related

- [xdash.md](../xdash.md): the overview and the limits, among them the
  by-eye glyph shapes.
- [main-menu.md](main-menu.md), [games.md](games.md) and
  [overlays.md](overlays.md) set their words with these faces.
