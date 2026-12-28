# Ground and paint
Shape the land, and paint it with grass, rock, trees and animals. Each drag is one step, `Cmd+Z` takes it back, and your disc is never written to.

opens: *Level > Land > Ground* (`T`); *Level > Land > Paint* (`B`)
keys: scene
next: water = lakes and streams; level = place things on it; geometry = walls and floors; sky = the light it stands in

## What is where
- *The tools*: At the top of the Ground pane. The one in hand says at the bottom what a drag does
- *The brush*: *Size*, *Strength* and *Soft edge* over the picture. `[` and `]` change the size, with `Shift` the strength
- *The handles*: The dots and arrows on what you just made. Drag them to change it: it is still one step
- *Whole ground*: New ground, rain over all of it, and the height of the water
- *Paint*: The ground's layers, and *Things*: rocks, trees, bushes, grass, animals, people and what they left. *Blend* softens an edge, *Stamp* copies paint from one place to another. A layer has its own *Texture size*, *Turn* and *Sounds like*

## Things people do first
1. *Make a hill*: Press `T` and drag with *Raise*. Hold `Ctrl` to dig and `Shift` to smooth.
2. *Make a cliff*: Take *Cliff* and drag along its foot. The ground on the left goes up.
3. *Cut a way through*: Take *Cut out* and drag a trench, or *Ramp* and drag from the foot to the top.
4. *Dig a cave*: Take *Cave* and drag from where one goes in, into the hill. Drag out of the other side and it is a tunnel. `Ctrl` and a drag fills it in.
5. *Fill a lake*: Take *Water*, press where the shore should be, and drag up or down.
6. *Let rain at it*: Under *Whole ground*, press *Wear it down*. *Stop here* keeps what it has done, *Put it back* gives it up.
7. *Try another one*: Take *New land* and press. Press `.` for another one in its place.
8. *Do the other half*: Take *Mirror* and drag a line through the middle. Weapons, goals, water, buildings and caves go along, and red and blue change over.
9. *Plant it*: Press `B`, open *Things*, pick a few and drag. *Slope* and *Height* say where they may stand.

## Can I have more room?
- Take *Edge* and drag a side or a corner of the ground outwards. The new land goes on as the rest does.
- Drag it inwards for less. What would go is said beside the pointer, and `Cmd+Z` gives it back.

## Do I have to paint it?
- No. The ground has rock where it is steep, grass where it is flat, and sand where it meets water, and it follows as you shape it.
- Pick another look in *Paint*: an island, a desert, snow. What you paint by hand stays over it.

## What Cmd+S keeps
The ground is kept as you go. Save keeps the things on it. *Build it in* in the Ground pane puts the ground in the map: until then only a game that is running shows it. A new cave shows in the game once it is built in.

## What the game can't do
- Ground has one height at each place. A *Cave* is rock of its own under it, and an overhang is a piece from the block-out.
- Ground has at most four layers.
- Ground is at most 256 blocks of 32 by 32 units.

## What ick can't do yet
- Turn a building into its mirror image. *Mirror* leaves one out that has another shape on each side: set *Copies* to *Turned half round* and it goes along.
