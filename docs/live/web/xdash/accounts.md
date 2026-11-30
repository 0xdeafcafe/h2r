# The 3D dashboard's account List

Status: Partly built. SIGN IN's List and its field list (sign in with a code) on the [3D dashboard](../xdash.md); create account on the [code level](code.md).
Code: `web/src/xdash/accounts.ts` (`createAccountsScreen`, `ListSelection`, `accountRows`), `accountsParts.ts`, `podParts.ts`, `fields.ts`, `fieldsLayout.ts`, `slab.ts`; the site's model `web/src/dash/accountsModel.ts` and flow `web/src/dash/accountFlow.ts`. Tests: `web/test/xdash-accounts.test.ts`, `web/test/account-flow.test.ts`.
Switch: none.

| Retail (x_AccountSelection.xap) | The List |
|---|---|
| SELECT ACCOUNT | SIGN IN, or the model's title |
| The console's Live accounts | The accounts this browser keeps for the server, the signed-in one first |
| ACCOUNT RECOVERY | SIGN IN WITH A CODE (the field list, in place) |
| NEW ACCOUNT | NEW ACCOUNT (the create path, [code.md](code.md)) |
| (none) | IMPORT ACCOUNT (`/dash/server/import`) |
| The Live icon in the pod | The highlighted account's emblem, or the Live icon on a way in |

## The level

```mermaid
flowchart LR
  menu[main menu: SIGN IN] -- A, 1 s flight, fly sound --> list[account List]
  list -- B --> menu
  list -- A on an account --> home[signed in, back to the menu]
  list -- A on SIGN IN WITH A CODE --> fields[field list, no flight]
  fields -- B --> list
  fields -- CONTINUE, Wait, signed in --> menu
  list -- A on NEW ACCOUNT --> create[gamertag keyboard, then the code level]
  list -- A on IMPORT ACCOUNT --> page[the import page]
```

`ACCOUNTS_LEVEL` is retail's `theAccountSelectionLevel` [data]
(`x_AccountSelection.xap` 171-187): viewpoint (123.3, −0.918, −152.6),
field 1.287, and a shell of scale 75 at (123.6, 1.041, −190.2). HOME's
SIGN IN calls `GoToAccountSelection`, which goes to the level with no
viewpoint jump, so the flight is the standard one of
[engine.md](engine.md), "Levels". The scene's content fades in at 0.5 a
second the first time it shows (the Inline's load fade).

`ACCOUNTS_SCENE` is `accountselection.xip`'s scene in its node order, each
node's transform composed as `message.ts` `nodeMatrix` does:

| Group | Parts | Materials |
|---|---|---|
| `orb_and_arm` | the pod, shell, backing, supports, arms, wires, modules, sockets (`POD_PARTS`, `socketOuter`, `socketInner`) | Cell_Light and the pod's [data] |
| Icon_live | the ring, triangle and dot (`as_icon_live*`), waving about z at 5 rpm, field 0.392 [data] | Metal_Chrome, by eye |
| the panel | backing (PanelBacking_03 under `panel_select`'s mask), header plate, two supports | files materials [data] |
| the bars | menubutton_01..04, slim chamfered slabs | GameHilite_01 lit, the outline texture unlit (`gameHilite`) |
| the words | the title (Heading), four rows (Body, scale 0.87, width 11.5) | HilightedType on the lit bar, NavType on the rest |
| the arrows and pods | arrow_up, arrow_down; the B (BACK) and A (SELECT) pods | XBoxGreen |

The parts' measurements are in
[2026-11-30-account-list.md](../notes/2026-11-30-account-list.md).

## The selection

`ListSelection` is the script's `nTopVisibleAccount` and
`nCurrentAccountSelectionMenu` [data]:

| State | Bars | Arrows |
|---|---|---|
| 4 rows or fewer | one per row, the rest hidden | none |
| more than 4, at the top | 4 | down, lit while the highlight is on the last bar |
| scrolled | 4 | up and down, each lit on its end bar |
| at the bottom | 4 | up, lit on the first bar |

Down on the last bar scrolls the window by one, as `OnMoveDown` does; up
on the first bar scrolls back. `preselect(i)` puts a row in view as
`UpdatePreselectedAccountSelection` does: a row past the window goes to
the top bar, clamped so the window stays full. When the model changes
(`setModel`), the highlight stays on the same row by its key, wherever it
went, and on the first row when that row is gone (`keptRow`): never on the
row that slid under the old index.

The pointer (by eye: retail has none) lights a shown bar on hover and
picks it on click, and the wheel moves one row a notch. `XdashMenu.tsx`
lays an unseen button over each bar for the pointer and screen readers.

## Using it

`createAccountsScreen({ title, rows })` returns the level and:

- `setModel(model)`: new title and rows, in place;
- `enter(now, key?)`: shows it with the highlight on `key`'s row;
- `act("up"|"down"|"select"|"back", now)`: `{ kind: "pick", row }`,
  `{ kind: "back" }` or `{ kind: "none" }`;
- `point(bar)`, `scroll(±1)`, `picture(key, texture)`, `targets()`,
  `hover`.

`accountRows(kept, active)` makes the rows and `firstRow(rows, key)` finds
the highlight's start; `rowAction(row)` says where A goes. The ACCOUNT and
SETTINGS screens reuse the List with their own title and rows, and
`POD_PARTS` is the passcode level's pod cluster too (`podParts.ts`
names which meshes match).

## The field list

SIGN IN WITH A CODE is the level's `fields` state: the retail ACCOUNT
RECOVERY screen, which no scene in the set has (`x_AccountSelection.xap`
240-244 calls into the online dashboard), rebuilt from the owner's capture
with our two fields, as signed off on mock sheet 12. `showFields` crossfades
the List's own parts (`LIST_ONLY`: its panel pieces, bars, words and
arrows, the Live icon, and the pod's hanging tubes `tube_03` and
`tube_04`) out and the panel in over 0.25 s [by-eye], with no flight;
`showList` goes back. The List's parts keep their own copies of shared
materials, so only their fade differs.

| Part | Construction | Kind |
|---|---|---|
| Widgets | `slab.ts`: a chamfered slab from an outline, the front inset by the chamfer, faceted normals (front 1, band 0.555), no side walls | data for the normals; walls dropped by eye |
| Label plate | 14.5 h, a top-left cut, a tail down the left, a 45° chevron end; JewelSurface02 unlit, GameHilite on GameHilite_01 lit; label Heading, NavType or HilightedType | capture (rec); materials data |
| Value bar | under the plate by 0.07 h, 1.06 h tall, its end nesting under the chevron; DarkSurfaces2; value Body | capture; data |
| Frame | header, right bracket and bottom strip in FlatSurfaces, four ring dots, PanelBacking_03 behind; re-cut for two rows | capture; data |
| Backing | PanelBacking_03 (4, 20, 0 at 240) under the whole panel as a mask backing (`filesMaterials.ts`): its 50% contour the frame's outer edge and the well's left side, its feather panel_select's median, 0.8465 world units (`BACKING_FEATHER`); nothing behind shows through but left of the plates' tails, as the capture shows the orb there | data for the colour and feather; contour derived |
| CONTINUE | a slim bar 9.1 × 0.95 h in the strip, 0.12-of-height cuts, lit as a plate | capture |
| Place | the capture's first plate at the same place and size on the picture through the level's viewpoint, on the bars' plane z −166.3; the box centred on the picture's height (`fieldsPlace`); `h` comes out at 1.052 world units | capture on the data's camera; owner's decision |

`h` is one plate body's height; every number is in `fieldsLayout.ts` with
its source. The stills against the mock and the capture at four picture
shapes, and the browser run against the mock, are in
[the field list note](../notes/2026-11-30-field-list.md). The pointer and
screen-reader buttons are one per field
("Gamertag, MasterChief" / "Sign-in code, empty") and Continue.

### Typing in place

Over each value bar (`targets()`' `value:<i>`, the panel's `valueMeshes`)
lies one of the keyboard form's own inputs, `username` and `one-time-code`
(`FIELD_INPUTS`; [the hidden input](overlays.md#the-hidden-input),
`inline`), so a keyboard and mouse type straight into a field and a
password manager fills both in one go. The inputs draw nothing: the value
bar's words, the plate's highlight and the canvas are all that shows (no
caret, selection colour or autofill tint, `dash-xdash.css`).

- A click on a field, or Tab to it, focuses its input and moves the
  highlight there. Up and down move the highlight and the focus with it.
- Each keystroke or fill puts the text as typed in the value bar
  (`fieldTyped`); CONTINUE's checks trim and normalize it.
- Enter in a field runs DONE's check (`fieldEnter`; a refusal tells and
  returns to the field) and moves to the next row; Tab moves on without the
  check. On CONTINUE its button has the focus, and Enter submits.
- Escape is B: back to the List.
- A on a field (Enter, a click on its plate, the A pod) types in place with a
  keyboard or mouse; with a pad, the page's last input (`inputMode`,
  `dash/input.ts`), it opens the keyboard (`XdashMenuApi.typeIn`).

## Sign in with a code

`accountFlow.ts` is the flow as pure steps; `Dashboard.tsx` runs them
against the replica (`XdashMenuApi`: `showFields`, `setFields`,
`showList`, `keyboard`, `wait`, `tell`) and the site's API
(`state/recovery.ts` `recoverAccount`).

- A pad's A on a field opens the keyboard titled ENTER GAMERTAG or ENTER
  SIGN-IN CODE, its text wholly selected, over the hidden input's `username` or
  `one-time-code` field. DONE checks it (`gamertagError`, `codeError`),
  puts it in the value bar and moves the highlight to the next row,
  ending on CONTINUE. The code shows in the clear as `123 456`.
- The highlight arrives on CONTINUE when both fields hold a value, else on
  GAMERTAG. B goes back to the List on SIGN IN WITH A CODE; the values
  stay until the List is left.
- CONTINUE checks both fields, shows Wait and calls `recoverAccount`; on
  success the account is kept and signed in and the camera flies home.
- With a keyboard and mouse the fields are typed in place
  ([Typing in place](#typing-in-place)).
- A password manager's fill, while the keyboard shows, puts both fields'
  values in their value bars: the other field's and the keyboard's own
  (`filled`). Once both hold a value the highlight is on CONTINUE.

Every refusal is a TellUser with the error sound; OK returns to:

| When | OK returns to |
|---|---|
| A field fails DONE's check | that field's keyboard, text selected |
| CONTINUE with an empty or refused field | that field |
| 403 (wrong code), 400 | SIGN-IN CODE |
| 404 (no such gamertag) | GAMERTAG |
| 429 (too many wrong codes), plain HTTP off loopback | the List |
| any other HTTP error, a network failure | CONTINUE |

## Not verified

- The frame's fill: retail's header, bracket and strip read mid-green over
  a darker well; ours are the backing's dark under FlatSurfaces' clear front.

- The emblem's orientation in the pod against a retail Live icon.
- Metal_Chrome's look: its anisotropic shader is not in the data, so the
  chrome is the signed-off mock's.
- The Body words are the data face, about 23% narrower than the capture's.
