# The 3D dashboard's code level: create account

Status: Partly built. CREATE ACCOUNT? (the `confirm` state) and the create path; the SIGN-IN CODE state is a TellUser until its slice.
Code: `web/src/xdash/code.ts` (`createCodeScreen`, `codeViewpoint`, `confirmPlane`, `createConfirmView`), `confirm.ts` (`createConfirmPanel`), `confirmLayout.ts`, `createOrb.ts`; the flow `web/src/dash/accountFlow.ts` (the create path), run by `Dashboard.tsx` through `XdashMenu.tsx`. Tests: `web/test/xdash-code.test.ts`, `web/test/account-flow.test.ts`.
Switch: none (the harness takes `xdash.html?screen=code&state=confirm&values=<gamertag>&row=0|1`).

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
  confirm -- YES, Wait, signUp --> code[TellUser with the code, then the account screen]
  confirm -- NO or B, fly --> kb
```

`accountFlow.ts` holds the path as pure steps. `Dashboard.tsx` runs them
with `XdashMenuApi`'s `keyboard`, `confirm`, `code`, `toList`, `wait` and
`tell`, and `state/account.ts` `signUp`. NO and B fly back to the List,
then reopen the gamertag keyboard with its text wholly selected. The
server's facts (`GET /v1/server`) say whether an invite is needed; with no
answer the invite keyboard opens. On success the account is kept and
signed in, the recovery setup is kept for the account screen, and a
TellUser shows the code.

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

## Rules and limits

- The stills, the edge match against the capture and the browser run
  against the mock are in [the create note](../notes/2026-11-30-create-confirm.md).
- The panel is fitted on the 4:3 capture; at other window shapes it
  stretches as the rest of the world does.
- The value's Body words are the data face, narrower than the capture's.
- The orb's shells sit about 14 px right of the capture's at 1280 x 960.
- The SIGN-IN CODE state and the post-code question are the next slice.
