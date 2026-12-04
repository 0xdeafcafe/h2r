# Input in the browser

Status: Built. The pads, keyboard, mouse, focus rule and button icons are tested off the page; a physical pad and mouse look in a browser are not verified.
Code: `web/src/halo2/pageInput.ts`, `web/src/halo2/padPorts.ts`, `web/src/halo2/LiftedGame.tsx`, `web/src/halo2/gameWorker.ts` (`give`), `crates/platform/input/src/backend/page.rs` (`PagePads`), `crates/runtime/web-runtime/src/services.rs` (`key`, `mouse_button`, `mouse_motion`, `release_input`, `set_pad_name`). Tests: `web/test/halo2/pageInput.test.ts`, `web/test/halo2/padPorts.test.ts`, `crates/platform/input/src/backend/page.rs`.
Switch: none.

A worker has no Gamepad API and sees no key or mouse events, so the page
(`web/src/halo2/LiftedGame.tsx`, `web/src/halo2/pageInput.ts`) reads them
and posts them to the game worker once per animation frame
(`{ op: "input" }`). The worker hands them to the runtime before the next
step (`give` in `web/src/halo2/gameWorker.ts`):

- **Pads.** Each browser pad in the standard mapping becomes an Xbox report
  (`padWords`): A, B, X, Y and the triggers by pressure, LB as White and RB
  as Black (the host keyboard's bumpers), Back, Start, the stick clicks and
  the d-pad as bits, the y axes turned up. Each pad keeps a port from the
  read it connects on until it unplugs (`PadPorts` in
  `web/src/halo2/padPorts.ts`, keyed by `Gamepad.index` and `id`): a new
  pad takes the lowest free port, an unplugged pad's port stays empty and
  the others stay where they are, and a fifth pad waits for a free port.
  The page holds one map (`padPorts`) for whatever shows the ports. The
  reports go to the runtime through `h2rt_pad`. `PagePads`
  (`crates/platform/input/src/backend/page.rs`) is their backend: a slot
  with a report is a connected pad on that port, an empty slot is
  unplugged, and reports are already in Xbox units
  (`HostPadState::from_gamepad`, no deadzone).
- **Keyboard and mouse.** Keys go by their DOM `KeyboardEvent.code`
  (`h2rt_key`), mouse buttons by `MouseEvent.button` (`h2rt_mouse_button`)
  and pointer-lock motion as summed CSS pixels (`h2rt_mouse_motion`) to the
  host's own `KeyboardMouse` with the default bindings
  (`input::bindings::Bindings::default`: WASD, mouse look, Space jump, left
  button fire, V back, Escape Start, Tab Back). `KeyboardFallback` merges
  it over the first pad, as the desktop app's player one does
  (`services::install_xapi`). In a menu the pad's menu keys apply
  ([input.md](../../platform/input/input.md), "Menu keys"): Escape and
  Backspace go back and Enter selects, and the prompts show ESC for Back.
  A click on the canvas focuses it and captures the mouse; the browser's
  Escape lets the mouse go, and the next Escape is the game's (Start in
  gameplay, back in a menu). The room's Back and Esc leave the game.
- **The room's view control.** In the room (`viewTaken`), Backquote and a
  PlayStation pad's touchpad click (`viewButton`) switch between the couch
  and full screen and never reach the game; neither is a control of the
  game's, so it keeps Tab and every pad's Back
  ([web-room-tv.md](../../apps/h2-web/web-room-tv.md), "In the game and watching it").
- **The tube.** `{ op: "tube", on }` asks for the picture: the page sends
  the tube's 640 by 480 as the size, and after each step that presented a
  frame the worker transfers an `ImageBitmap` of the canvas, flipped
  bottom row first, as `{ kind: "picture" }`, one on its way at a time.
- **Focus.** Input reaches the game only while it has focus
  (`gameFocused`): the tab shown, the window focused, and focus on the
  canvas or nothing, or the mouse captured; never while a control of the
  page's own has it. When focus goes, every held key and button is let go
  (`h2rt_input_release`), and connected pads report at rest, so the game
  sees no pad come or go.
- **Button icons.** The prompts follow the device in use, as on the host
  ([button-icons.md](../../platform/input/button-icons.md), `auto`): the disc's fonts
  are served with every icon set by the `glyphs` kit ([web-content.md](web-content.md#content),
  `services::content_disc`), and
  `game::icons::install` hooks the glyph lookups with the page's keyboard
  as its last-used device. Each pad's name is the browser's `Gamepad.id`
  (`h2rt_pad_name`, `PagePads::set_name`), so `input::active::pad_kind`
  tells a PlayStation pad, by name or by Sony's USB vendor `054c`, from
  an Xbox one.
- **Short taps.** The worker holds a press at least three steps (50 ms at
  60 Hz) before it passes the release: the game reads A, B, X and Y over
  more than one poll, and a tap can begin and end between two steps.

`input` builds without default features: no gilrs, no GameController, no
HID.

## Evidence

- **Run** (Chrome, a build before the menu keys): with focus on the
  canvas, Escape was Start (the title screen opened the profile list) and
  Space is A ("Create New Profile" opens the name keyboard), each as a tap
  of under a frame;
  with focus on the room's Back button, ArrowDown leaves the game's menu
  as it was. With the keyboard last used, the profile screen's prompts
  are keycaps ("SPACE Select", "V Back").
- **Test**: `web/test/halo2/pageInput.test.ts`: the standard mapping's
  report, the ports, the focus rule, and held keys let go on focus loss.

## Not verified

- A physical pad and mouse look in a browser: the pad mapping and the
  pointer lock are tested off the page only. The mouse's turn rate against
  the desktop's at the same sensitivity.
- The menu keys, the ESC prompt and the title's "PRESS SPACE TO CONTINUE"
  in a browser: unit tested off the page only.

## Related

- [web-runtime.md](web-runtime.md): the exports these reach (`h2rt_pad`, `h2rt_key`, `h2rt_mouse_*`, `h2rt_input_release`).
- [button-icons.md](../../platform/input/button-icons.md): the prompts' icon sets.
- [web-room-tv.md](../../apps/h2-web/web-room-tv.md): the room around the game.
