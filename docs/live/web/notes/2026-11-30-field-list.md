# xdash: the field list measured

Evidence for [accounts.md](../xdash/accounts.md), "The field list". Nothing
here states what the code does today; the design page does.

## 2026-11-30: stills against the mock and the capture, and a sign-in run

Measured on master after commit 6ddb124a6 with this entry's change, in
Chrome through `web/xdash.html?screen=accounts&state=fields&values=MasterChief,123%20456&row=2&still=1`
and `renderAt(3)`, the window sized to the picture. The field list's key
points come from projecting `fieldsLayout`'s outline points through the
level's camera; the mock's from normalised cross-correlation of 48 px patches
of our still over the mock (±30 px search).

### The reported "too big, off the right edge"

`xdash.html?w=1920&h=1080` in a 1288 × 942 window drew a 1920 × 1080 CSS-px
canvas and showed only its top-left 1288 × 942: the title and bracket ran off
the right and CONTINUE sat near the bottom. Seen whole, the same render
matches the mock. The page scales the picture down to fit the window.

### Against the signed-off mock (`recover-ours.png`, 1288 × 942)

| Feature | Ours (px) | Mock − ours (px) |
|---|---|---|
| first plate's chevron point | (1084, 404) | (−14, −8) |
| first plate's top-left | (428, 391) | (−11, −7) |
| CONTINUE top-left / bottom-right | (428, 633) / (815, 696) | (−11, −7) / (−13, −8) |
| header top-left | (439, 288) | (−6, −7) |
| title, GAMERTAG, value 2 | | (−6, −8), (−10, −8), (−12, −7) |

Sizes agree within 0.5% (plate 656 vs 653 px, CONTINUE 387 vs 385 px). The
whole panel sits 11-14 px (1.3% of the height) right and 8 px (0.9%) lower
than the mock's: the prototype solved its place through the camera with the
drift at t = 3 s; `fieldsPlace` solves it without the drift. The backdrop
(orb, tubes, pods) coincides. One plate body is 1.052 world units tall, in
both; values.md's "h ≈ 0.90 world" was an estimate, not a measurement.

### Picture shapes

| Picture | Chevron point | CONTINUE | Bracket's right edge |
|---|---|---|---|
| 1477 × 1080 | (1243, 463) | (491, 726)-(935, 798) | 1363 |
| 1920 × 1080 | (1484, 463) | (703, 726)-(1164, 798) | 1610 |
| 810 × 1080 | (682, 497) | (269, 645)-(513, 685) | 748 |
| 1280 × 960 | (1077, 412) | | |

At 1477 × 1080 every point is the 1288 × 942 point times 1080 / 942. At
810 × 1080 the panel is narrower on the taller lens and stays inside the
picture, its box centred on the height.

### Against the capture (`retail-account-recovery.webp`, 4:3)

At 1280 × 960 the first plate runs x 425 to 1077 (the capture's, halved:
408.5 to 1075.5) and is 45.1 px tall (46); the field pitch is 109.4 px
(108.5 to 111.5). The plate is 2% shorter than the capture's: the mock's
place is matched on a 1288 × 942 picture whose projection keeps the 1.5
aspect, so on a 4:3 picture its NDC width is 0.975 of the capture's. The
capture's header, bracket and strip fronts read mid-green over a darker
well; ours read as the dark backing under FlatSurfaces' clear front.

### Sign in with a code against the mock

In a fresh browser context on `/dash` (1477 × 1080): an account made on the
mock with `signUp` (not kept), then SIGN IN → SIGN IN WITH A CODE, the
gamertag typed into the keyboard, the code computed from the recovery secret
with `totp` and typed, CONTINUE: the mock's
`POST /v1/accounts/{gamertag}/recover` answered, the account was kept
(`loadAccounts` lists it) and the camera flew home to the signed-in menu
(GAMES, FRIENDS, MESSAGES, SETTINGS). A first try failed with "Couldn't
sign in: Failed to fetch" while the mock restarted (fixed by 6ddb124a6); the
refusal returned to CONTINUE as designed.

Reproduce: the stills and sheets are in the run's keep folder
(`slice9/sheet-*.webp`), made by `slice9/tools/` (`sbs.py`, `shift.py`,
`sheet.py`).
