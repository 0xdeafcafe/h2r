# FRIENDS and MESSAGES on the Live level measured (2026-12-01)

The numbers behind the built FRIENDS and MESSAGES states
([friends.md](../xdash/friends.md)): where the rows, marks and arrows land
on the picture, how much text the message area holds, and the state
crossfade. Measured on the slice-5 commit `2b5395715` (the rendering code is
unchanged by the later slices).

## How to reproduce

Bundle a driver that builds `createXdash` on a canvas, applies
`liveView(state, data)` (`web/src/dash/liveFlow.ts`) to `x.account()` as
`XdashMenu.tsx`'s `showLive` does, flies to `account` and runs the clock
40 s on, then reads `x.boxOf(meshes)` for the bars (`bars()`), the words
(`text_menu_0N`), the marks (`mark_N`), the arrows (`arrowMeshes()`) and the
pocket (`pocketWord`). Open it from `file://` in Chrome at 1288 × 942 (the
picture used for every Live Today still). The line counts come from
`messageWindow` (`web/src/xdash/live.ts`) with the page's data face.

## Rows, marks and arrows

FRIENDS with six rows (Arbiter, Johnson, Cortana, Miranda Keyes, Kat, ADD
FRIEND), the fourth bar lit, in px of the 1288 × 942 picture (x0, y0, x1,
y1; word boxes include the text quad's padding):

| Bar | Bar box | Word box | Mark box |
|---|---|---|---|
| 1 Arbiter (request) | 195, 274, 680, 338 | 227, 293, 299, 328 | 532, 281, 572, 326 (Icon_03) |
| 2 Johnson (playing) | 195, 343, 649, 403 | 227, 359, 314, 394 | 543, 354, 562, 390 (Icon_02) |
| 3 Cortana (online) | 195, 413, 645, 469 | 225, 425, 306, 459 | 543, 423, 562, 459 |
| 4 Miranda Keyes (away) | 194, 481, 651, 538 | 224, 492, 362, 526 | 543, 491, 562, 528 |

- The down arrow is at 585, 491, 610, 518, on the bottom bar inside its far
  end; the marks' column ends 23 px left of it.
- The longest gamertag tried, "Miranda Keyes", ends at x 362: 181 px clear
  of its mark.
- MESSAGES in the pocket spans 240 to 452 at 0.315 (seven letters' width).

## The message area

| Text | Lines at width 10.5 | Shown |
|---|---|---|
| The design's long message (330 characters) | 10 | 8; the list cuts the eighth with "…", the message's own state scrolls 2 |
| 512 × "m" in words of five (the widest the server takes) | 29 | 8; scrolls 21 |

The area holds 8 lines: its height, 8.5 node units, over the Body line drop
of 1 (`MESSAGE_LINES`).

## The crossfade

`crossfade` at t, then the clock at t + 0.125 s: the old words' and marks'
`fade` is 0.5 and the new ones' 0.5; at t + 0.25 s the old are gone and the
new at 1 (`web/test/xdash-friends-screen.test.ts`). A still at mid-fade
(FRIENDS to Johnson's state) shows both sets of words at half strength over
one lit bar.
