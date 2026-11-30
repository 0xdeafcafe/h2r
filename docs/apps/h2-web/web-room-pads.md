# The room's controllers

Status: Built.
Code: `web/src/halo2/roomPads.ts` (`createPads`, `cableLine`, `bakedLead`, `leadAt`, `portAt`, `restOf`), `web/src/halo2/padPorts.ts` (`padPorts`), `web/src/halo2/room.ts` (`padsOnPorts`), `web/src/halo2/roomLayout.json` (`pads`); `web/scripts/halo2/duke_import.mjs`, `room-pack.mjs` (`--duke`), `room.py` (`lead`). Tests: `web/test/halo2/roomPads.test.ts`.
Switch: none. A dev server takes `?pads=N`: N controllers on the bench, whatever pads are plugged in.

A Duke lies on the bench for each pad the page has on a port, its cable in
the console's matching front port. The ports are the page's map (`padPorts`
in `web/src/halo2/padPorts.ts`), the one the game's input uses, so a pad
keeps its controller and its port until it unplugs. `roomPads.ts`
(`createPads`) draws them; `room.ts` loads `duke.glb` after the room, so the
room never waits on it, and sets the ports each frame.

## Where they lie

| Port | Where its controller lies (`pads.rest` in `roomLayout.json`) |
|---|---|
| 1 | left of the console, between it and the TV, its top edge toward the console |
| 2 | right of the console's front, turned across, its top edge to the left |
| 3 | beside the console's right side, its top edge toward the console |
| 4 | right of port 2's, turned across, its top edge to the left |

The four sit together around the console so that, at 16:9, port 4's lies
whole inside the couch view's frame (its right edge about 2.5% of the width in
from the frame's edge). A narrower window crops it. None lies in front of the
console's left half: the tray comes 11.8 cm out of it (`xbox.trayTravel`) at
2.8 cm above the bench, and rests open with no disc in, where a Duke 7 to
10 cm tall would stand in it.

## Cables

The ports are at `pads.ports` across the console's front, `pads.portY` above
its base, read off `xbox.glb`. A cable's line (`cableLine`) runs a little way
straight out of its port, down onto the bench, along its port's `pads.route`
(points on the bench that take it past the controllers and the tray's path),
and into the middle of the controller's top edge, where a Duke's lead leaves
it, coming down `pads.approach` behind it. Ports 2, 3 and 4 have a tube drawn
along that line (`pads.cable`, 3.2 mm), only while a pad is on the port.

Port 1's cable is the room's own: `room.py`'s `lead`, baked into the room
from port 1 over the bench's front edge and along the floor toward the couch.
Its control points are `pads.lead`. While a pad is on port 1, `bakedLead`
bends that baked tube onto port 1's line to its controller: it finds the
room's vertices within 12.8 mm of the lead's curve (`leadAt`, the clamped
cubic NURBS Blender draws through those points), keeps where along the curve
each sits and its offset from it, and moves each to the same share of the
way along the new line, its offset turned with the line. Once port 1's
controller has gone, the lead goes back as baked. Its shadow stays where the
bake put it, faint on the floor in front of the bench.

## Their look

The Duke's own colours are multiplied by `pads.lift` (2.5), so the black
plastic reads as dark grey from the couch. The light on it is still the
room's: the reflections of `env.webp`, the table lamp and the tube's light,
dimmed with the lamp like the console's.

## Coming and going

A controller drops 6 cm onto the bench and fades in over 0.35 s as its pad
connects, its cable following it down, and fades out over 0.25 s as it
unplugs (`PAD_MOTION`); with reduced motion it is there or not at once, and
the room wakes on `gamepadconnected` and `gamepaddisconnected`.

## The model

`duke.glb` is focca's "Xbox DUKE Controller" under CC BY 4.0
(THIRD_PARTIES.md). `duke_import.mjs` reads the download as data, lays it
face up with its top edge away from the player (`--up`, `--top`), scales it
to `--width` (255 mm) on y = 0 and writes the credit into
`roomCredits.json`; `room-pack.mjs --duke` packs it like the console:
meshopt geometry and ETC1S KTX2 textures at the download's 256 px.
