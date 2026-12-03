# The UI tree and menu navigation: research for `ui.current`

Supports [agent-api-host.md](../agent-api-host.md), "`ui`: what the menus
show" and "Menu inspection and navigation".

Date: 2026-12-03. Commit: `rush/ae1616a3` at `6a76820e3b` (a research lane;
no code changed). Method: static reads of the retail XBE with `h2 disasm`
(E), this repository's readers (Code) and read-only agent calls on a running
game at `coop-alpha.sock` (Run). Reproduce: run the disasm commands below
against the retail image, and `h2 agent --socket <path> ui.audit '{}'` on a
game at its main menu.

The owner's question (2026-12-03): driving the co-op menus through the agent
API needed a screenshot after nearly every press; can the API instead answer
a JSON view of the current UI ("`ui.current` or something") and take intent
actions (what to click, hover or move to next)? The answer is yes, and most
of the read already exists: `ui.audit` walks every widget of every occupied
screen and reads each row's resolved text and the focused row. What is
missing is one merged answer with names, rects and logical row indices, and
actions above the single button press. Everything below is what an
implementer needs without repeating the tracing.

## 1. What exists, and what each call reads

| Call | Access | Reads | The gap when driving menus |
|---|---|---|---|
| `ui.screen` (`H2_UI_WATCH=1`) | read | `boot::ui_watch::read`: the first screen in the first occupied channel's list whose mask holds controller 0, its id from that list entry `+0x70`, plus the first dialog on windows 0 to 4 | The pregame lobby reads `"screen": null`: dialog channels' list entries carry no plausible id at `+0x70`, and `dialog_name` names only eight ids, not the lobby's 14. No rows, no focus |
| `ui.stack` | read | Every occupied channel (active, pending, outgoing), the window-5 history as parent ids, the generic Back target, kit primitives | `focused_row` only for the map picker stages, game-type and variant lists (`ui_stack::screen_view`); null on the pregame lobby |
| `ui.audit` | read | Every occupied screen's widget tree, panes, labels, lists with rows (datum index, resolved text, per-label status), buttons, the input owner token, `focused_row`, `focused_widget`, issues | Labels and rows lack rects (rects appear only in findings); dialogs are a bare list; no token substitution for units retail left unresolved; the answer is a finding-first shape rather than a view |
| `ui.press` | act | One button through the XAPI tap, guarded by the owner token and, for `choose`, the observed focused row, re-checked at the pad read | One raw button per call; no row targeting, no movement, no post-verification of what the press did |
| `pointer.set` / `click` / `scroll` / `state` | act, read | A canvas point hit-tested against the widget tree; hover moves the focus, click holds A once focus is on the widget | Point-driven; nothing names a row, so the caller needs a rect first |
| `sim lobby ...` (`agent_proto::sim::menu`) | client | Blind presses on player one's pad with a fixed row table, each step checked only against the screen id from `ui.screen` | Assumes each menu opens with its cursor on row 0; a wrong row shows up as the wrong screen, one step late |

Run (2026-12-03, `coop-alpha.sock`, main menu): `ui.audit` answered the main
menu's list as six rows (`CAMPAIGN` to `SETTINGS`), `focused_row` 2,
`item_count` 6, every row `resolved`. The same game's `ui` had answered
`{"screen": 30, "mode": 2}` on the players' screen and `ui.stack` a channel
with `focused_row: null`: the thin calls move with the screen, the audit
already carries the tree.

## 2. The traced structure

### Channels and screens

Six windows of channels (Code, `boot::ui_watch`; E for the record layout).
Windows 0, 2 and 4 are single channels at `0x0054d99c`, `0x0054dba8`,
`0x0054d9e0` (shared slot only); windows 1 and 3 are arrays at `0x0054d884`
and `0x0054d76c` with stride 0x38, window 5 at `0x0054d62c` with stride 0x40.
A channel record:

| Offset | Field |
|---:|---|
| `+0x08` | the active screen |
| `+0x0c` | the pending screen |
| `+0x30` | the outgoing screen (`ui_stack`) |
| `+0x34` | the focus widget, the leaf input goes to (E: `0x00148df8` `mov eax,[eax+34h]` ends the record lookup `0x00148d91`) |
| `+0x34` (screens) | the channel's screen list, linked through screen `+0x10` |
| `+0x38` (window 5) | the reopen history, each link's screen id at `+0x24` |

A screen is a widget with kind 0 at `+4`, its id at `+0x70`, controller mask
word at `+8`, its window at `+0x74` and slot at `+0x78`, transition state
byte at `+0x42`, current pane at `+0x5f0`, and for the players' screen
(`0x1e`) its mode at `+0x610`. The pregame lobby is id 14 on window 3 (Code,
`lobby_options::SCREEN`, `ui_back::LOBBY_DIALOG`); kit dialogs open on
window 1 (`ui_kit::dialog_tag::DIALOG_WINDOW`).

Every widget shares one header (Code, `scene_extract::ui::read_header`; E,
the constructor `0x0022e27b`): vtable at `+0`, kind at `+4`, mask word at
`+8`, parent at `+0x10`, first child at `+0x14`, next sibling at `+0x18`,
rectangle `[top,left,bottom,right]` at `+0x20`, transition clock at `+0x50`,
animated offset at `+0x58`, alpha at `+0x64`, draw gates at `+0x6d` and
`+0x6e`, transition bits at `+0x42`, depth at `+0x60`. Kinds the readers
know: 0 screen, 1 list handler, 2 list item, 3 button, 5 tabs, 6 text, 9
shader bitmap.

### The focused row

The retail path (E, `h2 disasm 0x24c447 8`, `0x24bae6 10`, `0x22ed7a 20`):

| Address | What it does |
|---|---|
| `0x0024c447` | EAX the list: calls `0x24bae6`; with a child, returns that child's row handle (`+0x70`) in EAX and its kind word in ECX, else EAX = -1 |
| `0x0024bae6` | Walks the list's children (first at `+0x14`, next at `+0x18`) and returns the first for which `0x22ed7a` holds |
| `0x0022ed7a` | ESI the widget: the root (`0x0022eeee`, parent chain `+0x10` to a kind 0), its user (root vtable `+0x54`) and channel (`+0x50`), then `0x00148d91(user, channel)` returns the channel record's focus widget (`record+0x34`); true if the widget is that leaf or one of its parents |

No virtual call is needed to read it: the focus widget is plain memory at
`record+0x34`. Two static readers already do this: `ui_kit::lifecycle::
focused_row_handle` (climb `+0x10` from the focus widget to the list, read
the child's `+0x70`) and `ui_audit::focus` (the same climb, collecting the
list, the row's datum and the pane on the way, gated on the chain reaching
the screen with no transition bits). The sentence "the focused row is not
read" in [live-coop-test.md](../../../live/coop/live-coop-test.md) 12.6 is about
`ui_watch` only: it counts its own moves instead. `ui.audit` reads focus on
every screen it can climb, which the Run above confirms.

### How input reaches a widget

The dispatcher `0x00147dbe` (E) tries the shared slot 4 and then the
controller's own, windows 0 to 5, the first occupied channel
(`0x001473b6`) winning, and hands the event to `0x0023515d`: that walks the
focus widget's parents (`+0x10`) to the first whose mask word holds the
controller and calls its vtable slot `+0x28`, thiscall, the event record on
the stack, AL true meaning consumed. The base handler `0x0022ec73` passes an
unconsumed event to the parent's `+0x28`, so events bubble from the focused
leaf to the screen. The event record: kind word at `+0`, controller at `+4`,
and for kind 5 the button id at `+8` (E: `0x0024c024` and `0x002540e8`
switch on it; Run: `list_class` tests press kind 5 with id 16 for X).

| Kind | Meaning |
|---:|---|
| 1 | D-pad up |
| 2 | D-pad right |
| 3 | D-pad down |
| 4 | D-pad left |
| 5 | a button: 0 A, `0xc` START, 16 X (Code, `ui_press`, `list_class`) |

### How focus moves

The list handler's input handler is `0x0024c024` (E; the vtable `0x0045d240`
slot `+0x28` reads `0x0024c024` from the table dword). Kind 1 calls
`0x0024c1c5(-1)`, kind 3 `0x0024c1c5(+1)`: that (E, `h2 disasm 0x24c1c5 40`)
starts at the focused child (`0x24bae6`), walks siblings in the direction
and stops at the first item whose vtable `+0x44` returns true. For item
widgets that slot is `0x0024ac76` (E; item vtable `0x00459f10` dword at
`+0x44`): `[item+0x70] != -1`, an item is focusable exactly when it holds a
row handle.

At the list's ends the move wraps through the row array
(`0x0016bcc0` row before, `0x0016bc40` row after, replayed in
`render-bridge`'s list reader) and scrolls. Where the move writes the
channel's `+0x34` is not traced (S: reading it after the press is enough for
the API; find it by breaking on the write if ever needed).

Buttons (kind 3, vtable `0x0045a628`, input handler `0x002540e8`, E) move
within their bar on up, down and right through their own vtable `+0x20` and
`+0x24` slots unless the direction flag byte at `+0xf4` blocks it (bit 0
vertical, bit 1 horizontal); left bubbles to the parent. That flag pair is
how a horizontal two-button bar refuses up and down.

### What A does

On a list: kind 5 with button 0 or `0xc` runs `0x0022ef1b` (the event's
channel and user must match the list's), finds the focused child
(`0x24bae6`), takes its row handle at `+0x70` and delivers the pair to the
press records linked at handler `+0x84` through `0x0024c7e4` (E): each
record's vtable slot 0 (`0x002b27f9`: `ecx = [record+0x10]; jmp
[record+0x14]`) calls the stored row-chosen function with the stored handler.
The item fires its own records at item `+0x7c` first (`0x0024ac05`, E), then
passes the event to the list handler. On a button, `0x002540e8` delivers to
the record at button `+0xfc` with the button's index word at `+0xf8`. So
"activate row N" is exactly: focus the item whose row handle index is N,
then one A; nothing else reads the row.

Left and right on a focused row reach the handler's sideways steps, which
runtime classes answer per focused row through `0x24c447` (Code,
`list_class`).

### Row text and its tokens

A text (kind 6) or button (kind 3) widget holds its string in a text
interface at `+0x74` (text) or `+0x70` (button), UTF-16 at interface
`+0x44`, capacity 32 or 256 by the interface vtable's slot-1 function
(`0x0022f50d` / `0x0022f545`) (Code, `ui_audit::read_text`,
`render-bridge`'s `text::interface`). This buffer holds what retail already
resolved, which `ui.audit` reads.

The overlay's text reader goes one step further and replays retail's
substitution pass `0x0022d2ee` (`substitute` in
`crates/rewrites/render-bridge/src/native_hud/ui_overlay/text.rs`): private
use units with a handler in the table at `0x00470204` (131 entries) are
tokens, replaced by what the handler writes (map name, player names, counts,
`tokens.rs`); the 18 named sequences at `0x0044a3f0` collapse to units;
button glyph units stay. `ui.current` should do the same on any label whose
units are in the private-use range, reporting both the substituted text and
the raw units. It needs only memory reads, no fonts.

### Enabled, visible, disabled

`ui_audit::Widget::read` already carries the gates: a widget is enabled when
its byte `+0x6d` and its byte `+0x6e` are nonzero, inherited down the tree
(E, `0x0022e3b4`, with the transition clock `+0x50` against the UI clock at
`0x0054d5b8`); a screen or widget draws nothing while byte `+0x42` has bit 0
(hidden) or bit 1 (disabled) set (E, `0x0022f0ff`). Rows also report
their datum handle: `-1` is an unbound pool slot in a scrolling list, not a
row. The rectangle at `+0x20` is the laid-out rect in UI units about the
canvas centre, Y up, after the list placed its children; the audit's
`rect()` reader and the overlay's `offset_rect` show the conventions.

## 3. Proposed API

### The read: `ui.current`

One merged view of everything section 1 and 2 can see, in the `ui.<noun>`
family. Params: `{}` (or `{"surface": "screen"|"dialogs"|"all"}` to page).
Access: read, registered whenever the game glue is (no `H2_UI_WATCH`
needed; same readers as `ui.audit`).

- The occupied channels with active, pending, outgoing, history, the input
  owner and its token, the Back target, kit primitives: `ui.stack`'s answer.
- For the input screen and each dialog, `ui.audit`'s screen shape extended
  with: each label and row's `rect`, `kind`, `enabled`, `visible` (the
  `+0x42` bits), the list's `first_row` (the smallest materialised index)
  beside `item_count` and `visible_capacity`, each row's `focused` flag, and
  the screen's `name` from the class, the dialog table or known ids
  (`pregame_lobby` for 14).
- Substituted text with `raw_units` where tokens were resolved.
- `age_ms` and the `at` stamp.

Constructed example (labels invented; resolved text comes from the user's
disc and must not land in tests): a pregame lobby with a two-item button bar
and the mode picker dialog over it.

```json
{
  "input": {"window": 3, "slot": 4, "id": 14, "name": "pregame_lobby",
            "instance": "0x82d37c20",
            "target": "3/4/82d37c20/45b0b8/e/1/82d38104/82d38210/3/"},
  "back": {"action": "close", "parent": {"id": 188}},
  "channels": [{"window": 3, "slot": 4, "active": {"id": 14, "focused_row": 2},
                "history": [188]}],
  "screen": {
    "id": 14, "name": "pregame_lobby", "window": 3, "slot": 4,
    "address": "0x82d37c20", "pane": 1,
    "panes": [{"index": 1, "active": true,
      "labels": [{"text": "EXAMPLE HEADER", "kind": "text", "status": "resolved",
                  "rect": [140, 96, 156, 224], "enabled": true, "visible": true,
                  "address": "0x82d37f40"}],
      "lists": [
        {"kind": "list", "address": "0x82d38104", "item_count": 6,
         "first_row": 0, "visible_capacity": 6, "focused_row": 2,
         "rows": [
           {"index": 0, "text": "Example row one", "focused": false,
            "enabled": true, "visible": true, "status": "resolved",
            "rect": [40, 96, 66, 224], "address": "0x82d38210",
            "labels": [{"text": "Example row one", "kind": "text"}]},
           {"index": 1, "text": "", "focused": false, "enabled": true,
            "visible": true, "status": "empty", "address": "0x82d382e0",
            "labels": []}
         ]},
        {"kind": "buttons", "item_count": 2, "focused_row": 0,
         "rows": [
           {"index": 0, "text": "Example accept", "focused": true,
            "enabled": true, "address": "0x82d396a0"},
           {"index": 1, "text": "Example back", "focused": false,
            "enabled": true, "address": "0x82d39730"}
         ]}
      ]}
    ]
  },
  "dialogs": [
    {"id": 223, "class": "kit.picker.mode", "window": 1, "slot": 4,
     "address": "0x82d60010", "pane": 0,
     "panes": [{"index": 0, "active": true,
       "lists": [{"kind": "list", "item_count": 5, "first_row": 0,
                  "visible_capacity": 5, "focused_row": 1,
                  "rows": [{"index": 0, "text": "Example mode", "focused": false,
                            "enabled": true, "address": "0x82d60190"},
                           {"index": 1, "text": "Example other mode", "focused": true,
                            "enabled": true, "address": "0x82d60200"}]}]}]}
  ],
  "kit": {"cards": null, "floating": null},
  "age_ms": 4
}
```

### The actions: `ui.act`

One method in `ui.press`'s shape (Access::Act, XAPI tap, token-guarded),
above the single button: it plans presses from the current view, delivers
them through the existing `agent::MenuPad` queue with the `still_receives`
re-check at each pad read, then defers (`ctx.defer_for`, as `ui_press`
does) polling the same read until the expectation holds or the timeout
(TIMEOUT, with the last view attached).

| Action | Params | Delivers | Verified before answering |
|---|---|---|---|
| `focus` | `row` (index) or `text`, `list?`, `target?`, `timeout_ms?` | that many up/down presses, recomputed after each press from the new `focused_row` (scrolling materialises the next rows) | `focused_row` is the wanted row |
| `choose` | `row` or `text`, plus `focus`'s params | `focus`, then one A | the row was the focused row at the pad read (`ui.press`'s check); the answer carries the new view |
| `move` | `direction` (`up/down/left/right`), `times?` | that many D-pad presses | the focus leaf or row changed |
| `next` | `from?` | `move down` repeated | `focused_row` is the next enabled, bound row (wraps as retail wraps) |
| `hover` | `row` or `text` | `pointer.set` at the row's rect centre (canvas mapping as `pointer_tap::frame_to_canvas` inverses it) | `pointer.state`'s widget is that row |
| `back` | `target?` | one B | the Back target's action ran or the screen changed |

Refusals: INVALID_PARAMS for an unknown row index or label; GONE when the
owner token, row or screen changed under the action (as `ui.press`); 
UNAVAILABLE while loading or with no owner (an ambiguous receiver already
makes `ui_audit::owner` answer none). Row matching by text is exact on the
substituted text, case-insensitive, unique-prefix refused when ambiguous.

`ui.press` stays as the one-press escape hatch; `pointer.*` stays as the
point-driven path.

### CLI and scripts

Short forms beside `ui-crawl`'s: `h2 agent ui current`, `h2 agent ui focus
3`, `h2 agent ui choose "Example row one"`, `h2 agent ui move down 2`,
`h2 agent ui back`. Script verbs in `h2 agent run` (`agent_sim.rs`):
`ui current`, `ui focus/choose/move/back ...`, and `ui expect {JSON}` matching
a view subtree, so a script can wait on a row's text rather than a screen
id.

### `sim lobby` on top

Each lobby verb becomes read, then act, then expect, keeping the screen ids
only as the fallback check (`agent_proto::sim::menu` reworked to call the new
methods through its `Rpc`, so its tests' fake RPC covers them):

| Verb | Becomes |
|---|---|
| `lobby mode <m>` | `ui current`; find the row whose text is the mode's; `ui focus` it; `ui choose`; expect the players' screen or campaign page as today |
| `lobby host live_coop` | `ui current` through the players' screen; on the Live menu, `ui focus` the Co-op row by text (no restored-row arithmetic); `ui choose`; expect the lobby |
| `lobby invite [n]` | `ui back` to the lobby, Y, `ui focus <n>`, `ui choose` |
| `lobby start` | `ui choose 0` on the lobby's Start Game row; expect the screen to go |
| `lobby press ...` | unchanged, plus `ui expect` as an alternative to the screen check |

The "menu opens on row 0" assumption goes away: the focus is read before
every press, which is what the driver's own cursor counting tried to be.

## 4. Test plan

Fake-guest tests, no live game (the pattern of `ui_stack`'s and `ui_audit`'s
tests: `FakeGuest` with a screen, channel, list, items and text interfaces):

- The read: a screen with a two-item button bar, a list of three rows (one
  disabled at `+0x6d`, one unbound at `+0x70 == -1`, one past the visible
  count) and a dialog over it; assert ids, names (`pregame_lobby`),
  rects, `first_row`, `focused_row`, substituted text with `raw_units`
  (invented strings), and the dialog's class name. A screen whose id is not
  plausible reads by class only; the account picker's `0xe1670000` at
  `+0x70` must not become an id.
- The planner: distance presses from a read view (including wrap and
  scroll), refusal on a stale token or changed row, `next` skipping
  disabled and unbound rows, ambiguous text refused.
- The deferred answer: the fake `MenuPad` delivery with the recheck
  refusing mid-sequence, the poll seeing the new focus, TIMEOUT carrying
  the last view.
- Wire and CLI: params validation (`deny_unknown_fields`), short forms
  become methods, `ui expect` matching, the rebuilt `sim lobby` verbs
  against the fake RPC.
- Dispatch and access in the agent crate (`exec` tests): Act refused while
  another connection holds control.

Needs a live game (one run, by hand or the coop harness): the retail co-op
path main menu, Xbox Live, Co-op Campaign, the lobby, Game Setup and the
level list; that the COOPERATIVE SETUP dialog's id and rows read; that focus
moves land; that hover works on the lobby's rows; the slow-menu timeouts.

Docs to update in the implementing branch: the method index row and the
`ui` sections in agent-api.md and agent-api-host.md, the lobby steps in
agent-api-sim.md, the skill `.claude/skills/h2-agent-api/SKILL.md`, and
`docs/README.md` for this note.

## 5. Risks and unknowns

- The materialised viewport: only the visible rows exist as item widgets, so
  `focus` beyond the viewport must press, re-read and repeat; a direct write
  of the channel's focus widget would be a guest write and is refused by
  design (pads only). Stated as such, not solved.
- The COOPERATIVE SETUP dialog's screen id is not established here (S: read
  it with `ui.current` on a live lobby; `ui.campaign` already covers the kit
  campaigns screens). Until then it may read as an unnamed dialog with rows,
  which still answers the owner's need.
- Where the focus move writes `record+0x34` is not traced (S above); nothing
  in the API depends on it.
- Kit screens and runtime classes hold vtables outside the retail table
  range; the read must go by kind and offset (as `ui.audit` does), never by
  vtable identity alone, except where a class name is wanted.
- Token substitution reads guest tables that a damaged tree could loop; the
  overlay bounds its walks (`CHAIN`), and the read must keep those bounds.
- Two receivers (shared and personal) can both accept an event; the owner
  walk already refuses to name one, and `ui.act` inherits that refusal, so
  some screens stay undrivable until they settle.
- Menu timing: the existing constants (150 ms press, two reads, 15 s step)
  stay; a `focus` across a scrolling list is several presses and can take
  seconds, so the default `timeout_ms` must be the step timeout, not the
  press timeout.
- Text resolved from the user's disc reaches the client and never the
  repository; tests use invented strings (the agent API's rule).
