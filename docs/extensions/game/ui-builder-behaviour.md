# UI builder: pages and list behaviour

How each native screen's page is stepped and proven, and how a list of
ours lays out its rows and draws its scroll arrows. Part of
[ui-builder.md](ui-builder.md).

## Behaviour

Each native screen's `Page` is proven by table tests: an input sequence
from a named state, then the expected state summary and effects. For
sign-in that covers:

- digits wrapping and the cursor stopping at either end;
- A submitting, and B cancelling from every page;
- an error showing, and clearing on the next edit;
- Checking ignoring edits;
- the new-account pages handing off to the keyboard;
- a taken gamertag turning into the code page.

The glue (`list_class` events, `TEXT_SET`, tints) keeps its runner tests
(`engine::entry::testing::run`).

`ui_kit::page`:

- **`Page`**: `step(&mut State, Event) -> Effect`, `spec(&State)` (the
  `ScreenSpec` the preview turns into a `View`), `states()` and a
  `summary(&State)` line for tables. Events are at least the pad's
  `Input`s; pages that wait on the keyboard or a server take those too.
  `Live` drives any page behind one type (`Driven<P>`), for the editor and
  `h2 ui preview --press`. `screens::live(name)` is every native screen's
  page, and `screens::states` and `sample` come from it, so the sheet
  draws exactly the states the tables start from.
  Theater's and the Forge screens' pages come from the registry the
  leaf features fill at install (`ui_kit::screens::register`,
  `ui_kit/screen_registry.rs`); the names the checks need are in
  `ui_kit::screen_ids`.
- **`ListPage`**: every list screen (the skulls pages, the Halo 1
  options, the three co-op screens, the kit's example) is its real
  `ListClass` stepped offline. An event goes through the class's own
  hook, then `list_class::route` (the same pure function the runtime's
  `event_with` uses: action buttons, then sideways steps), then the
  Controls handler: up and down move the focus, A presses the row
  (`Rows::press`), B and Back close. Effects: `Focus`, `Hook`, `Action`,
  `Stepped(line)`, `Open(screen)`, `Retail(line)`, `Close`. The rows keep
  their own state (an in-memory profile store, a lobby without Live), so
  each table case builds a fresh page. The page stops the focus at
  either end. The game stops it there too, or wraps it to the other end
  when the list block's flag bit 0 is set (`0x24c1c5`, below); the
  value picker's `default6` list has the flag.
- **`StackPage`**: list screens that open one another, walked as the
  player walks them: an `Open(screen)` it has pushes that screen, B or Back
  pops it, and the summary names the screen on top (`closed` once the
  first one closes). A state is the presses since the first screen, and
  `spec` replays them on the rows first, so a named state (given as
  presses, `.state(name, &[Down, A])`) shows what its presses chose. That
  holds for rows whose presses only choose; rows that toggle a store are
  stepped through their own `ListPage`. The map select's model is the first
  ([map-select.md](map-select.md)).
- **`AccountPage`**: the account screen (`AccountScreen`, already pure),
  with typed text and server answers as events.
- **`SigninPage`** (`signin_screen`): the prompt plus the code being
  typed. A press goes through `CodeEntry::press` as on the screen; what the
  HLE then does follows `live_hle::signin`'s own transitions, pure
  functions the HLE uses too: `typed` (keyboard text on a page), `refused`
  (a code that isn't six digits) and `settled` (the page after a server
  call ends). Typed text and server answers are events.

The tables (`ui_kit/page/tests.rs`, `live_hle::signin` tests) cover every
row of the list above, plus the campaign pages (Skulls opens Sandbox,
Sandbox opens Review Mission, A on Play runs the action, X and Start don't, A opens the picker on a collected skull and
does nothing on a locked one, left and right do nothing, each row kind's
legend the same on both pages), the co-op screens (Start starts or readies, Invite a Friend opens
the friends list), the account menu, and every screen taking every input
in every state with its spec still passing the kit's checks.

**Closing.** The first occupied window receives the input dispatch.
When a closing kit screen sees its closing press again within 50 ms,
`lifecycle::while_closing` consumes it. For a later press, it checks the
active screen on the same slot, starting with that window and continuing
underneath the closing screen.

A pending replacement or an unsettled
active screen consumes the press. A settled screen can receive it when
the channel's focused widget belongs to that screen. The first widget
on the focus path that accepts the pressing controller receives the event
through its own slot (`lifecycle::hand_down`). The tests
`lifecycle::tests::a_closing_dialog_only_forwards_to_the_next_active_widgets`
and `list_class::tests::a_press_while_a_dialog_closes_goes_to_the_screen_beneath`
cover this dispatch.

Rules the tables hold:

- **An error clears on the next edit** (`CodeEntry::error`), and shows again with the next answer, the same error included.
- **Back cancels sign-in.** The hook takes Back as B, so the HLE's logon does not stay pending.
- **Only A and Start submit the code**, matching the legend (`signin_screen::ACTION_BUTTONS`, Start alone); X does nothing.

`h2 ui preview <screen> [--state S] --press up,right,a` steps a page,
prints each effect and the summary, and draws where it ends as
`<state>-pressed`.

### Item count

A list shows one row per item widget linked to its handler, and the
game is given exactly the rows our list lays out
([ui.md](../../formats/tags/ui.md) "Item widgets, scrolling and spacing"):

- **Linking.** "Add items" (`0x24bb60`, list slot 17) links as many of
  the handler's embedded items as slot 19 says. The Controls list's
  slot 19 (`0x2b198a`) says six whatever its tag lays out. Our list
  vtable's slot 19 (`list_class::item_count`) reads the visible count
  of the list block the screen's pane was built from (the tag the
  screen-tag function `0x22f871` serves, `list_class::laid_out`) and
  links that many, less the item widgets of ours a list taller than six
  gets (`list_class::item_widgets`). Embedded items an earlier call
  linked past that count are unlinked first.
- **What was wrong.** The layout (`0x24bc12`, called from the pane
  builder at `0x22f828` with its "drop the rest" argument 0) places
  children up to the visible count and leaves the rest. Rows go to
  every child in order (`0x24c0c4`), so on a list laid out shorter than
  six a row landed on a child never placed: not drawn, but Down reached
  it, A pressed it, and past it the list scrolled. Every list of ours
  built on the in-game Controller Settings tag (screen 200 lays out
  five) with six rows or more had one; so did the theater film page
  (four laid out, six actions).
- **Focus.** Down (`0x24c1c5`) moves to the next child when it has a
  row (`0x24ac76`); at the last child it scrolls while a row follows.
  At the end it wraps to the first row (`0x24c0c4`) when the list
  block's flag bit 0 is set (`0x24bc12` copies it to `+0x7c`), else it
  stops. Up is the same back. A presses the focused child's row
  (`0x24c024`); Start does too.
- **Model.** `list_class::game_list::GameList` is the list as the game
  holds it: item widgets, laid-out rows, rows, focus, scroll and arrows.
  `game_list::tests::a_list_laid_out_shorter_than_its_six_items_had_a_phantom_row`
  shows the retail count's phantom row, and
  `consistency::tests::every_list_links_the_rows_it_lays_out_and_the_focus_stays_on_them`
  holds every list of `NAMES` in every state: the item widgets are the
  rows laid out, the focus stays on placed rows, A presses only a real
  row, and a list whose rows all fit never scrolls.

A dialog with no layout of its own takes its visible count from its
row count when the class is built. A dialog whose rows outgrow that
count scrolls to the rest.

### Scroll arrows

The list draw (`0x24bda2`) shows the up arrow while the first item
widget's row has a row before it (`0x24c63e`) and the down arrow while
the last one's has a row after it (`0x24c676`), so a list whose rows all
fit shows neither. It places both from the list's top-left at the
skin's two points (`skin +0xc` and `+0x10`), at the size of the skin
`bitm`'s images 0 and 1. The down point is fixed: the `default` family
puts it beside the last row of the skin's own list, `(rows - 2) × 22`
below the anchor (`default5` -66 for five rows, `default6` -88 for
six, `default` -44 for four), and `setting_lists` puts it under the
Controls list's six. `list_class::SKIN_ARROWS` holds those numbers from
the disc. In the game every list draws them at its skin's offsets
(`ui_overlay::list::arrows`), so a moved list of another length keeps the
skin's down arrow where the skin has it; a list that wants them by its
last row is on a skin of ours (`content/ui/skins/`, the `skin` item:
[adding-ui.md](adding-ui.md), "Put a list's scroll arrows elsewhere").

The preview draws a list of ours with the down arrow moved to its last
row, as a skin made for that length would (`SkinArrows::placed`,
`view::scroll_arrows`, widgets
`scroll.up` and `scroll.down`, art `Art::Arrow`), and the `items` and
`scroll` consistency rules hold them.
