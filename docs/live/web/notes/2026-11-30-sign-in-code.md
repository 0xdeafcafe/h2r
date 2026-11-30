# SIGN-IN CODE against the mocks, the QR read back, and a run against the mock

Evidence for [code.md](../xdash/code.md). Nothing here states what the
code does; that page does.

## Stills

Commit: the slice 11 commit on master. Reproduce: run the web dev server
(`cd web && bun run dev`) and open, in a 1288 x 942 window (the mocks'
size) at device pixel ratio 2:

- `http://localhost:5174/xdash.html?w=1288&h=942&screen=code&state=code&values=123456,17&qr=1`
  against `mocks/code-ours.png`;
- the same, then Escape (B), against `mocks/code-confirm.png`;
- `...&state=code&values=123456,17&hidden=1&row=0`, the later look.

Render with `window.renderAt(5)` (and `renderAt(6.5)` after B, so the
message has swung in). The stills and the sheet are kept outside the
repository (`$RUSH_KEEP/slice11/`, `sheet-slice11.webp`), never committed.

Against `code-ours`: the panel, words and hint match the mock's places
(the panel is the confirm panel, unchanged; compared by eye on the
sheet); `123 456  17s` sits inside the value bar as the mock's does. The QR covers the
orb's core, which the mock (drawn before the QR's place was set) shows.
The mask `*** ***` reads small: the data face's asterisk is a raised
mark. Against `code-confirm`: the message is the same size and place; the
unlit YES keeps message.ts's outline, which the mock lacks.

## The QR read back

Chrome's `BarcodeDetector` (format `qr_code`) on the stills:

| Picture | QR across | Read |
|---|---|---|
| the 2576 x 1884 still (DPR 2) | 367 px | the sample otpauth URI |
| scaled to 1288 x 942 | 184 px (3.8 px a module) | yes |
| scaled to 644 x 471 | 92 px (1.9 px a module) | yes |
| the canvas at 500 px wide | 71 px | yes |

The mock run's own QR (`otpauth://totp/h2%20live%20(mock.h2live.local)%3ASliceEleven?...`,
version 6 at L) read back from the dashboard's canvas the same way. A
phone's camera was not available to this run; the 1.9 px-a-module read is
the margin a phone at arm's length has over it.

The QR is version 6 at L for a 15-letter gamertag's URI (41 modules, 49
with the quiet zone); M would be version 8 (57 with the quiet zone).

## Run against the mock

At `/dash/signin` against `web/mock/`: NEW ACCOUNT, DONE with
`SliceElevenB`, A on YES signed up and landed on SIGN-IN CODE with the
code showing (`701 982`), COPY CODE lit, the QR on the orb; A on COPY CODE
wrote `701982` to the clipboard and the button read COPIED for 2 s; B
opened "Have you saved your sign-in code? It's how you sign in on another
device." with NO lit; A on NO closed it and the code stayed; B again, left
to YES and A flew home signed in (`/`). The code rolled and was re-read
while the panel was up. Another session's edits in the checkout reloaded
the page twice during the first tries (Vite's full reload), not the flow.
