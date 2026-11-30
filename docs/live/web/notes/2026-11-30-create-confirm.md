# CREATE ACCOUNT? against the capture and the mock

Evidence for [code.md](../xdash/code.md). Nothing here states what the
code does; that page does.

## Stills

Commit: the slice 10 commit on master. Reproduce: run the web dev server
(`cd web && bun run dev`), open
`http://localhost:5174/xdash.html?w=1280&h=960&screen=code&values=BlueOneTrunk&still=1`
in a 1280 x 960 window at device pixel ratio 2, and render at t = 8 s,
where the camera's drift is zero (its yaw is sin(pi) and its pitch
sin(2 pi)). The capture `retail-create-account-confirm.webp` is a 4:3
picture shown 16:9, so it is de-stretched (x / 1.336) and scaled to
1280 x 960 for the comparison. The stills and the sheet are kept outside
the repository (`$RUSH_KEEP/slice10/`), never committed.

## Edge match

Edge strength (central differences of luma) per region, correlated over
shifts of up to 24 px each way; the best shift, ours minus the capture, in
picture pixels at 1280 x 960:

| Region | Shift (x, y) |
|---|---|
| frame | (-5, -1) |
| plate and bar | (-5, 0) |
| YES and NO | (-2, -2) |
| hint tab | (-5, -1) |
| orb | (-14, -4) |
| B pod | (-2, -1) |
| A pod | (-1, -3) |

The panel is within 0.4% of the picture's width and 0.2% of its height of
the capture's; the orb's shells are 1.1% to the left.

## Browser run against the mock

At `/dash/signin` against `web/mock/`: NEW ACCOUNT opened CHOOSE A
GAMERTAG; DONE with `BlueOneTrunk` flew to CREATE ACCOUNT? with YES lit
(the mock's server is not invite only); B flew back to the List and
reopened the keyboard with `BlueOneTrunk` wholly selected; DONE and A on
YES signed up (201) and told the code, and OK went to `/dash/account`.
The same gamertag again got a 409, "Someone already has that gamertag.",
and OK reopened the gamertag keyboard on the List with the text
selected. HOME's CREATE ACCOUNT was not run (it shows only signed out).
