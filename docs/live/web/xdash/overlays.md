# The 3D dashboard's overlays: layer, keyboard, message and wait

Status: Partly built. The layer, the keyboard, the message and the wait cursor of the [3D dashboard](../xdash.md); the message's progress bar is not built.
Code: `web/src/xdash/layer.ts` (`Layers`), `keyboard.ts`, `keyboardParts.ts`, `message.ts`, `messageParts.ts`, `wait.ts`; the page's parts `web/src/dash/messageDialog.ts` and `web/src/dash/keyboardInput.ts`. Tests: `web/test/xdash.test.ts`, `web/test/xdash-keyboard.test.ts`, `web/test/xdash-keyboard-input.test.ts`.
Switch: none.

| Layer | Retail | Fade | Draw order |
|---|---|---|---|
| [Keyboard](#keyboard) | `theKeyboardLayer` over `keyboard.xip` | 0.25 s | first |
| [Message](#message) | `theMessageLayer` over `message.xip` | 0.25 s | second |
| [Wait](#wait) | `theWaitCursorLayer` over `waitcursor.xip` | 0.1 s | last |

## Overlays

`layer.ts`, `keyboard.ts`, `keyboardParts.ts`, `message.ts`,
`messageParts.ts`, `wait.ts`. An overlay is the
retail engine's CLayer: it draws over whatever level is current, from a
fixed viewpoint of its own, and the level's camera does not move. Each
layer is a scene and camera of its own, drawn after the level
(`Layers.draw`).

It first lays a full-screen black
quad at alpha `1 − transparency` (the wash), then its children at full
strength, and draws nothing at alpha 0. Showing a layer writes
transparency 0.25 (black at 0.75, the level at a quarter) and hiding it
writes 1; each write lerps the alpha straight from where it is over the
layer's fade (`LAYER`, `washAlpha`). A layer's projection is the level's
aspect (1.5 or 1.875) with its own field of view, near 0.1 and far 1000.

While a layer is shown it owns the input, as the retail binds its
Joystick: `move`, `select`, `press` and `goTo` do nothing, `pods()` is
empty so the page hides its pod buttons, `hoverPod` lights nothing, and the
Games screen's `act` and `point` do nothing. The room's TV draws the
layers too, over its level (`web/src/halo2/dashboard.ts`), for the
install's TellUser and AskQuestion
([web-room-tv.md](../../../apps/h2-web/web-room-tv.md), "The replica's messages").

The layers draw in the retail file's order: the keyboard, the message,
then the wait cursor, so a message shows over the keyboard.

### Keyboard

The keyboard is retail's `theKeyboardLayer` (`x_default.xap`) over
`keyboard.xip`'s scene, from the layer's viewpoint at (10, 6, 150), field of
view 1.2, no turn. `show({ title, text, max })` is ShowKeyboard: the
highlight on DONE, the text loaded wholly selected (cursor −1, so the first
edit replaces it), shift, caps and the page cleared. It grows
`theKeyboardTransform` from scale 0 and alpha 0 to 1 over its 0.25 s fade
while the wash comes up; `close()` is CloseKeyboard, the same back, silent.

The model is the engine's Keyboard node (Theseus `Keyboard.md` and
`keyboard_node.cpp`), as pure functions over `KeyboardState`:

- `PAGES`: alpha, symbols and accents, 5 × 11 cells each. BACKSPACE takes 4
  cells, SPACE 6, `<` and `>` 2 each, so 45 key nodes cover 55 cells
  (`NODE_CELLS`), and a wide key lights from any of its cells (`litNode`).
- Moves: up and down wrap round the rows and keep the column. Left and
  right wrap round the row; a wide key is one stop, landed on at its first
  cell going right and at its last going left. On row 4 SYMBOLS, SPACE,
  `<` and `>` are four stops (`selectLeft`, `selectRight`).
- `activate`: a character inserts at the cursor, upper case when caps and
  shift disagree (5960's CharUpperW: sharp s stays), and clears shift. SHIFT
  and CAPS LOCK are refused on symbols. BACKSPACE, `<`, `>` and SPACE edit;
  a full string takes no SPACE and raises nothing. DONE trims spaces and is
  refused on an empty string.
- The string holds 31 characters, or `max` where a field's limit is
  shorter; a key past it is refused.

The pad map is `keyboardStep` and `KEYBOARD_PAD`, retail's
`theKeyboardJoystick` with Q11's stand-ins:

| Pad | Action | Cue |
|---|---|---|
| d-pad | move the highlight | `stroke1` |
| A | press the highlighted key | `stroke2` |
| B | cancel: close | none |
| X | next page | none |
| LB / RB (White / Black) | backspace / insert a space | `stroke2` |
| LT / RT | caret left / right | none |
| L3 | shift | none |
| Start | DONE (retail binds none) | `stroke2` |

A refused edit (OnError) adds the `error` cue before the stroke. `act`
returns the cues and the outcome: `done` with the trimmed text, or
`cancel`; either closes the keyboard. `point` moves the highlight to a cell
under the pointer, silently (by eye), and `targets` gives each key's box on
the picture.

`mirror(value, caret)` loads a page input's value and caret into the line
(null for the whole string selected), and `onChange` reports each change
the keys make, so [the hidden input](#the-hidden-input) and the 3D line
stay one text.

The scene is built in the order Render draws: the five tubes
(TubesFade), the panel back (PanelBacking_02, black, under keyboard_alpha's
26-point contour carried into the mesh's x and z, feathers 0.12 to 0.82
units), the five frame panels (FlatSurfaces plates with their round
holes), the title, the edit line, then each key and its word. A key is a
chamfered slab, a loft of its mesh's four 5-point rings, faces turned out
and backs culled. The key colours are CKeyMatInfo's falloffs:

| Key | Side | Front | Word |
|---|---|---|---|
| Key | 243, 255, 107, 222 | 20, 192, 0, 15 | NavType |
| BrightKey (the function column) | 243, 255, 107, 255 | 25, 225, 0, 34 | NavType |
| highlighted | 178, 208, 0, 255 | 178, 208, 0, 190 | black at 192 (Material #133) |

The title is the Heading face, justified middle. The edit line and the key
words are the Body face in the data face at `BODY_CAP` ([type.md](type.md)).
The cursor is a quad 0.1 wide from −0.1 to 0.75 of the line at the caret,
in the line's colour; a selection draws none. The line's −16.8 width never
wraps, and 31 characters fit it, so its fade at the end is not built.

On a 1288 × 942 picture the keys and the frame land within 2 px of the
account design's signed-off mock, which draws the same retail data, and the
highlight and key fills match it to the unit
([notes/2026-11-30-keyboard.md](../notes/2026-11-30-keyboard.md)).

### The hidden input

`web/src/dash/keyboardInput.ts` (`mountKeyboardInput`) puts a real `<form>`
behind the keyboard, so the browser does the typing, paste, IME, undo and
autofill, and the 3D line shows the result.

| Path | Into the model | Out to the input |
|---|---|---|
| typing, paste, IME, undo, autofill | `input` and `selectionchange`: `mirrorOf` then `mirror(value, caret)` | none: the input is the source |
| the pad, the 3D keys | `act` | `onChange`: value and `selectionFor`'s selection |
| a tap on the text line | `caretAt(u)` at the tap's place | the caret set there |

- **The form.** One `<input>` per field the flow names (`KEYBOARD_FIELDS`:
  `username`, `code` with `one-time-code` and `inputmode="numeric"`,
  `invite`, `text`), each with its `<label>`, the form labelled by the
  keyboard's title. The live field takes `tabindex=0` and the hint
  "Enter to finish, Escape to cancel"; the others stay in the DOM,
  `tabindex=-1` and `aria-hidden`, so a password manager sees the whole
  sign-in form. A fill of any field, the live one too, goes to `filled`,
  so the flow holds both values at once. Done is the form's submit, Cancel
  a button. The form carries `data-open` while the keyboard shows.
- **Where it sits.** Over the edit line (`lineBox`, `LINE_BOX`), its text
  and caret transparent, 16 px so iOS doesn't zoom, a real box so IME,
  autofill and assistive tech find it.
- **Units.** The input counts UTF-16 units and the model code points
  (`unitsOf`, `codePointsOf`). The whole value selected is the model's
  cursor −1.
- **Keys.** Enter is DONE and Escape cancels; every other key is the
  input's own (arrows move its caret), and none reaches the page's key map.
  This holds wherever the focus is, from the moment the keyboard opens: a
  key pressed outside the form (nothing clicked yet, a click elsewhere on
  the page, a password manager's menu) is taken at the window (`strayKey`):
  Escape is B, Enter is DONE, a key that types or edits focuses the input
  and lands in it, and the rest stop there. Opening focuses the input, and
  again on the next frame if something took the focus back.
  Each accepted insert or delete plays `stroke2`, an insert past the
  field's `maxlength` `error` (`typedCues`, `overLimit`; by eye).
- **IME.** While composing, the line shows the composing text, pad keys
  other than the d-pad play `error`, and Enter belongs to the IME.
- **The pad.** While the keyboard shows, `mountKeyboardInput` polls the pads
  (`keyboardPadHeld`) and acts on each press; `Dashboard.tsx` `onPad` stands
  aside. A pad's A that opened the keyboard counts as held.
- **The 3D keys.** An unseen, `aria-hidden` button over each (`targets`)
  cancels `pointerdown`, so a click or tap never takes the focus: hover is
  `point`, a click is `point` then A.
- **Typing in place.** While the keyboard is down, `inline` shows the
  field list's inputs over its value bars (`place`, each frame), live for
  the mouse, the keys and a password manager
  ([accounts.md](accounts.md#typing-in-place)): their input goes to
  `typed`, their focus to `focused`, Enter and Tab to `key`; up, down and
  Escape reach the page (the inputs are `data-nav` rows). `setValue` puts
  the flow's values back in. When the keyboard opens over the field list it
  takes the form, and gives it back on close.
- **Phones** (account design Q9). On a fine pointer, opening focuses the
  input. On a coarse one nothing is focused, so the system keyboard stays
  down and the 3D keys work alone; a tap on the line focuses the input and
  the system keyboard rises.

`XdashMenu.tsx` mounts it with the username and code fields and offers
`keyboard(o, finished)` to the flows; `xdash.html` mounts it with every
field (`&field=`).

### Message

The message is retail's `theMessageLayer` (`x_default.xap`) over
`message.xip`'s scene, from the wait cursor's viewpoint at the scene's own
size (root scale 0.87). It has three calls, as the retail script does:

- `tell(text)`: TellUser, with OK;
- `ask(text, default)`: AskQuestion, with YES and NO and the highlight on
  `default`;
- `block(text)`: BlockUser, with no button, and no input closes it.

`close()` is CloseMessage. ShowProgress and its slider are not built.

Each call turns `MessagePanel` from 1.5 rad about z (its top-left corner)
to 0 and its alpha from 0 to 1 over its 0.25 s fade, while the wash comes
up over the same 0.25 s. The turn is a slerp and the alpha a straight lerp,
each from where it is. Closing turns it back to 1.5 rad and alpha 0.

The scene is built in node order, which is draw order:

- the two supports;
- the panel backing: PanelBacking_01, (4, 20, 0), under panel8's mask, its
  20-point contour carried into the mesh's x and z;
- Rectangle01, black at 128;
- the outline plate;
- two wires;
- the Body text;
- YES, NO and OK;
- the text frame;
- two clips and a third wire;
- the four arms: Cell_Light/LegSkin outside, FlatSrfc/PodParts inside.

Each node keeps its transform with its scale orientation (`nodeMatrix`,
T · R · SR · S · SR⁻¹). Flat pieces are plates traced from their face
rings. Wires are tubes through their rings' centres. The arms are lofts of
three rings, and the two bent arms are the flat arms' points carried to the
same vertices of the bent meshes.

The text is grey (170, 170, 170) in the Body face, wrapped at the node's
width 13 (`bodyText`) at scale 1.65. The lit button is the shared
GameHilite with GameHilite_01 on the button's planar UVs, its word black at
192 (Material #133). The other button is FlatSurfaces, its word NavType. OK
keeps the file's GameHilite and black word.

The input is `messageStep`, retail's `theMessageJoystick`:

- A answers the lit button.
- B on a question lights NO and answers it. B on OK is A. A blocking
  message takes nothing.
- Left and right move between YES and NO and play the scroll beep (the
  `move` cue).

An answer closes the message, and every close asks for the completion beep
(the `complete` cue). `act` returns the answer and the cues, and `point`
lights a button under the pointer (by eye: retail has no pointer).

`web/src/dash/messageDialog.ts` is the page's part: an `alertdialog`,
`aria-modal`, labelled by the words, with an unseen button over each 3D
button where it lands once the swing is done (`targets`). Focus moves to the
lit button on open and follows the highlight, and goes back where it was
on close. Escape is B, the arrows are left and right, Enter or Space is
A, a click is A on that button, and hovering lights it.

On a 720 × 540 picture the text frame spans 221..557 across, as f069's
4:3 picture has it to a pixel, and 127..362 down against retail's
118..368: 0.94 of retail's height
([notes/2026-11-30-message.md](../notes/2026-11-30-message.md)).

### Wait

Wait is retail's `theWaitCursorLayer` (`default.xap`) over
`waitcursor.xip`. Eight segments of a ring, each the same eighth with its
ends cut off-radial so the eight leave gaps, turned 45° on from the last.

The segment is built from its measured outline: an outer edge on radius
21.85 and an inner edge near 3.72, 19.08 deep. The segments keep the
scene's transforms and alternate the solid greens (17, 255, 34),
(18, 193, 10), (10, 117, 28) and (18, 55, 0), flat colours with no light.

They spin at 25 rpm about (0, 0, −1), one turn in 2.4 s, at scale 0.0055
and (0.4, −1.4, 0), from the viewpoint at (0.4247, 0, 6.052), field of view
0.6024. That puts a ring 69 px wide and 80 px tall at (643, 821) on a
1288 × 942 picture, as the retail capture has it
([notes/2026-11-30-wait-cursor.md](../notes/2026-11-30-wait-cursor.md)).

## Related

- [xdash.md](../xdash.md): the overview, the dev page's `?overlay=` and
  the overlays' limits.
- [engine.md](engine.md): materials and parts; [type.md](type.md): the
  Body face.
