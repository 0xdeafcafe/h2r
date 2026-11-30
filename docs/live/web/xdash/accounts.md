# The 3D dashboard's account List

Status: Partly built. SIGN IN's List on the [3D dashboard](../xdash.md); sign in with a code and create account open the site's 2D screens.
Code: `web/src/xdash/accounts.ts` (`createAccountsScreen`, `ListSelection`, `accountRows`), `accountsParts.ts`, `podParts.ts`; the site's model `web/src/dash/accountsModel.ts`. Tests: `web/test/xdash-accounts.test.ts`.
Switch: none.

| Retail (x_AccountSelection.xap) | The List |
|---|---|
| SELECT ACCOUNT | SIGN IN, or the model's title |
| The console's Live accounts | The accounts this browser keeps for the server, the signed-in one first |
| ACCOUNT RECOVERY | SIGN IN WITH A CODE (`/dash/recover`) |
| NEW ACCOUNT | NEW ACCOUNT (`/dash/signup`) |
| (none) | IMPORT ACCOUNT (`/dash/server/import`) |
| The Live icon in the pod | The highlighted account's emblem, or the Live icon on a way in |

## The level

```mermaid
flowchart LR
  menu[main menu: SIGN IN] -- A, 1 s flight, fly sound --> list[account List]
  list -- B --> menu
  list -- A on an account --> home[signed in, back to the menu]
  list -- A on a way in --> page[its /dash page]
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
the top bar, clamped so the window stays full. `resize(n)` keeps the
highlighted row's place, clamped, when the model changes.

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

## Not verified

- The emblem's orientation in the pod against a retail Live icon.
- Metal_Chrome's look: its anisotropic shader is not in the data, so the
  chrome is the signed-off mock's.
- The Body words are the data face, about 23% narrower than the capture's.
