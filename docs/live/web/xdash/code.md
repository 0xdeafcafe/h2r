# The 3D dashboard's code level: create account and the sign-in code

Status: Built. CREATE ACCOUNT? (the `confirm` state), the create path, SIGN-IN CODE (the `code` state) with SHOW, COPY, APP and NEW, its first look, QR and post-code question; the signed-in ACCOUNT state opens it later.
Code: `web/src/xdash/code.ts` (`createCodeScreen`, `codeViewpoint`, `confirmPlane`, `createConfirmView`, `signInCodeView`, `codeValue`), `confirm.ts` (`createConfirmPanel`), `confirmLayout.ts`, `createOrb.ts` (`QR`, `paintQr`); the flow `web/src/dash/accountFlow.ts` (the create path, the code steps), run by `Dashboard.tsx` (`openCodePanel`) through `XdashMenu.tsx`; the QR encoder `web/src/lib/qr.ts`. Tests: `web/test/xdash-code.test.ts`, `web/test/account-flow.test.ts`.
Switch: none (the harness takes `xdash.html?screen=code&state=confirm&values=<gamertag>&row=0|1`, and `&state=code&values=<code>,<seconds>&hidden=1&row=0..3&qr=<text>|1`).

The code level is where a new account is confirmed, and later where its
sign-in code shows. Retail makes accounts in the online dashboard, which
is not in the reference set (`D.xap` 909-915 reboots into it). So the level
is retail's passcode framing with its camera solved to the owner's capture
`retail-create-account-confirm.webp`, and the panel is rebuilt from that
capture, as signed off on mock sheet 12. The rule: every outline is
measured on the capture's own plane, and the panel is put back in the
world on that plane.

## How it works

| Part | Construction | Kind |
|---|---|---|
| Camera | `PASSCODE_LEVEL` (`LT.xap` 166-177): its orientation and field of view 1.287; its position solved so the pod's sphere (centre and radius 1.95) lands on the capture's orb at (520, 143) px, radius 59 (`codeViewpoint`) | data; capture |
| Shell | the passcode level's centre, its scale grown so the camera sits at the same share of its radius (`codeShell`) | data; derived |
| Scene | `passcodeverify.xip`'s tubes, videopod backings, arms and the B and A pods (`CODE_SCENE`, `podParts.ts` `pv_tube_*`); the pods grown 1.29 and moved to the capture's places | data; capture |
| Orb | the main menu's orb with its pod backing and memory pod only, the X off, the ball at 0.4, a core, a skin and six shells from mock sheet 12 (`createOrb.ts`), mapped from the main menu's camera onto the sphere's place by a linear view-space map (`orbMap`) | data for the parts; the extras are the signed-off mock's, by eye |
| Panel plane | the capture's horizontals meet at one vanishing point, (2540, 207.5) px; the plane is yawed atan(F / x) = 9.7 degrees about the camera's vertical, one unit one de-stretched capture pixel at the pivot column (`confirmPlane`), squeezed with the 4:3 picture | capture; derived |
| Frame | one C-shaped FlatSurfaces slab with short steep cuts (33 to 56 degrees), two ring dots | capture; data for the material |
| Backing | PanelBacking_03 under a mask whose 50% contour is the frame's outer edge and whose feather is the field list's in plate heights (`confirmFeather`); the well 2,9,3 at 240 | data; derived; capture |
| Label plate and value bar | the plate (JewelSurface02) with a raised left top, the bar (DarkSurfaces2) 5.2 under it, offset right and 34.4 longer; label cap 0.40 of the plate, value 0.48 of the bar | capture; data for the materials |
| YES and NO | slim bars with square ends, 4.7 : 1; lit GameHilite_01 with a HilightedType word, unlit FlatSurfaces with NavType (`UpdatePanelMenu`); words 0.64 of the bar | capture; data |
| Hint tab | a FlatSurfaces slab whose upper-left side follows the frame's stepped end; its fill ramps from 21,57,13 to 56,108,30; three Body lines that follow the highlight (`UpdateRootMeta`) | capture; data for the behaviour |
| Heading `?` | a grid glyph (`text.ts`) 0.56 of a cap wide, in the face's stroke | capture |
| SIGN-IN CODE | the same panel, its words changed in place: heading SIGN-IN CODE, plate CODE, the value bar `123 456  17s` or the mask `*** ***` (an asterisk a digit, as the passcode level's asterisk line), four short buttons SHOW, COPY, APP and NEW in YES and NO's row (from YES's left end to NO's right, at their gap and height, 37.95 units each, `buttonRow`), the hint following the highlight (`signInCodeView`) | data for the mask and the behaviour; derived for the row; our words |
| QR | the otpauth URI (`lib/qr.ts`, error correction L) on a glowing plate: modules 5,35,5 (DarkPanels' front) on an EggGlow field 254,255,188 with the 4-module quiet zone, 1.3 glass radii across; round it a 0.75-module Wireframe rim 125,198,34 with a 0.25-module bevel line 243,255,107 (MenuCell's side), four 1.5-module 45-degree corner cuts, and a 3-module halo of FlatSelected's front 30,255,0 in Pulse1's alpha profile at 0.7; at the harness sphere's centre facing the main menu's eye, drawn after the orb's shells; the rim and halo lie outside the quiet zone, so the plane grows by them and a module keeps its size (`createOrb.ts` `QR`, `qrLayout`, `paintQr`) | data for the colours and the halo's profile; by eye for the sizes, the cuts and the halo's strength (no retail QR; it must scan) |

Every number is in `confirmLayout.ts` and `code.ts` with its source. The
line weight is one chamfer, 1.3 units (0.052 of the plate).

## Create account

```mermaid
flowchart LR
  list[List: NEW ACCOUNT] --> kb[CHOOSE A GAMERTAG]
  home[HOME: CREATE ACCOUNT] -- fly, NEW ACCOUNT lit --> kb
  kb -- invite only, or no answer --> inv[ENTER INVITE CODE]
  kb -- open server --> confirm[code level: CREATE ACCOUNT?]
  inv --> confirm
  confirm -- YES, Wait, signUp --> code[SIGN-IN CODE, first look]
  confirm -- NO or B, fly --> kb
```

`accountFlow.ts` holds the path as pure steps. `Dashboard.tsx` runs them
with `XdashMenuApi`'s `keyboard`, `confirm`, `code`, `toList`, `wait` and
`tell`, and `state/account.ts` `signUp`. NO and B fly back to the List,
then reopen the gamertag keyboard with its text wholly selected.

The server's facts (`GET /v1/server`) say whether an invite is needed; with no
answer the invite keyboard opens. On success the account is kept and
signed in and the same level turns to SIGN-IN CODE, its first look (no
flight). A server that answers no sign-in code setup flies home.

Every refusal is a TellUser with the error sound; OK returns to:

| When | OK returns to |
|---|---|
| The gamertag fails DONE's check | the gamertag keyboard, text selected |
| An empty invite code | the invite keyboard |
| 409 (taken), 400, 429, any other HTTP refusal | the List, the gamertag keyboard reopened |
| 403 naming the invite | the List, the invite keyboard reopened |
| Plain HTTP off loopback | the List |
| A network failure | CREATE ACCOUNT?, YES lit |

The pointer has a button over YES and NO; hover moves the highlight (by
eye: retail has no pointer).

## Sign-in code

```mermaid
flowchart LR
  signup[CREATE ACCOUNT? YES, signed up] --> first[SIGN-IN CODE, first look]
  account[ACCOUNT: SIGN-IN CODE] -- openCodePanel --> later[SIGN-IN CODE, masked]
  first -- B --> ask[AskQuestion: saved your code? NO lit]
  ask -- NO, or B --> first
  ask -- YES --> home[home, signed in]
  later -- B --> back[ACCOUNT, SIGN-IN CODE lit]
```

`Dashboard.tsx` `openCodePanel(leave)` opens the state for the signed-in
account over whatever screen is up, flying to the code level, and runs
`leave` when it is left. The code's state is `Recovery.tsx`
`createRecovery`'s: the setup a sign-up keeps with `keepFreshRecovery` is
the first look, else the code is read from the server; it rolls every
period, re-read at most every 2 s, and a reveal lasts 30 s
(`REVEAL_MS`), ending when the tab hides or the panel closes.

| | First look (after sign-up) | Later (`openCodePanel` from ACCOUNT) |
|---|---|---|
| The code | shown with its seconds left, for 30 s | `*** ***` until SHOW |
| Lit on arrival | COPY (mock `code-ours`) | SHOW |
| The orb | the otpauth URI's QR on its disc | the orb, until APP |
| B | AskQuestion "Have you saved your sign-in code? It's how you sign in on another device.", NO lit; YES runs `leave` (home), NO or B keeps the code | `leave` |

Left and right move along the four buttons, stopping at the ends. Each
button's hint says what it does (`signInCodeView`):

| Button | A | Hint |
|---|---|---|
| SHOW | reveals the code | "Show the code for 30 seconds. It changes every 30 seconds." |
| COPY | writes its six digits (no dash) to the clipboard and reads COPIED for 2 s (`COPIED_MS`); a refused clipboard tells "Couldn't copy the code. Show it and write it down." | "Keep this code. It's how you sign in on another device." |
| APP | shows or hides the authenticator setup: the otpauth QR on the orb, and the secret in groups of four in the hint | "Add your code to an authenticator app."; while shown, "Scan the orb, or type ABCD EFGH …" |
| NEW | with a code, asks "Make a new sign-in code? The current one stops working in every authenticator app it's in." (NO lit; `NEW_CODE_QUESTION`), YES replaces it; with none, sets one up at once. Either way the setup then shows; a refusal tells "Couldn't make a new sign-in code. Try again." | "Make a new code. The old one stops working.", or with none "Set up a code to sign in on another device." |

`accountFlow.ts` `codeButton` maps a button to its step. Any route change
closes the state. The pointer has a button over each of the four, and
screen readers hear the code as digits, or "hidden", not the seconds.

The signed-in ACCOUNT state's SIGN-IN CODE bar ([account.md](account.md))
calls `openCodePanel` with its own `leave`, which flies back to it.

## Rules and limits

- The stills, the edge match against the capture and the browser run
  against the mock are in [the create note](../notes/2026-11-30-create-confirm.md);
  SIGN-IN CODE's stills, the QR read back and its run against the mock in
  [the sign-in code note](../notes/2026-11-30-sign-in-code.md); the QR
  plate's style options and its read back in
  [the QR style note](../notes/2026-11-30-qr-style.md).
- The panel is fitted on the 4:3 capture; at other window shapes it
  stretches as the rest of the world does.
- The value's Body words are the data face, narrower than the capture's.
- The orb's shells sit about 14 px right of the capture's at 1280 x 960.
- The QR's size, its plate's rim, cuts and halo strength, the seconds
  after the code, COPIED and the four buttons' hints are by eye: retail
  shows no code. Its colours are retail materials'. The QR covers the
  orb's core while it shows.
