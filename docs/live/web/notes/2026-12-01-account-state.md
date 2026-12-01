# ACCOUNT and SIGNED IN built (2026-12-01)

The checks behind the built ACCOUNT and SIGNED IN states
([account.md](../xdash/account.md#account-and-signed-in)) and SIGN-IN
CODE's four buttons ([code.md](../xdash/code.md#sign-in-code)), against the
signed-off account-page sheet 3 (tiles 2, 3 and 5 to 8). Built on the
branch after commit `afb293828`.

## How to reproduce

Bundle a driver that builds `createXdash` on a canvas and, for a Live tile,
applies `liveView(state, data)` (`web/src/dash/liveFlow.ts`) to
`x.account()` as `XdashMenu.tsx`'s `showLive` does, then flies to
`account`; for a code tile calls `x.code().showCode(code, button)` and
flies to `code`. Run the clock 40 s on and read the canvas. Open it from
`file://` in Chrome at 1288 × 942, the picture of every Live Today still.
The sample data: two friends (one online, one playing), one request in,
one game invitation, the message of the day "Halo 2 nights every Friday
from 8 pm. Bring a friend.", and five sign-ins (this browser, Chrome on
Windows, Halo 2, Firefox on Linux, Safari on iPhone).

## What the stills show

| Still | Shows |
|---|---|
| account | LIVE in the pocket; SIGN-IN CODE lit; the message of the day in the message area; "1 Game Invitation", "2 Friends Online", "1 Friend Request" |
| signins | THIS BROWSER, Chrome on Windows (lit), HALO 2, Firefox on Linux, the down arrow; "Chrome on Windows / Used 3 h ago / Signed in with a code"; no status lines |
| signins-end | scrolled to SIGN OUT ALL OTHERS, the up arrow; "Signs out every browser and copy of Halo 2 but this one. / All 4 others" |
| signins-ask | the question with the device's words, NO lit |
| code-show, code-copied, code-app, code-new, code-none | SHOW, COPY (COPIED), APP and NEW in YES and NO's row, each lit in turn with its hint; APP with the QR on the orb and the secret in the hint's last two lines |
| code-new-ask | NEW's question, NO lit |

Each matches its tile on sheet 3 in layout. Every button word, COPIED the
longest, fits its 37.95-unit button, and APP's hint with a 32-letter
secret keeps to the tab's three lines (`web/test/xdash-code.test.ts`).

The routes and the actions (`/dash/account` signed in opening ACCOUNT,
SWITCH ACCOUNT, SIGN OUT, a sign-out against the server) are covered by
`web/test/xdash-account-screen.test.ts`, not by a run in the full site:
the lane had no dev server of its own for the branch.
