# Geometry
Change the shape of the level itself: its walls, floors and openings. Work on it in the same picture as the rest of the level. Your disc is never written to, and `Cmd+Z` takes a change back.

opens: *Level > Land > Geometry*; `Tab` while a level is open
keys: scene, mesh-edit
next: level = place things on it; ground = the land; wrong = when a map will not build

## What is where
- *The tool strip*: *Geometry* changes the surface. *Ground* and *Paint* change the land
- *The picture*: Press a point, an edge, a face or a whole piece to pick it
- *Geometry*: The pane at the right, with what can be done to what is picked
- *Level*: Press *Structure* to pick walls and floors instead of the things on them
- *Block-out*: A mode for building a rough shape out of plain brushes

## Things people do first
1. *Pick a whole piece*: With *Geometry* in hand, press `4` and click it.
2. *Move it*: Drag the handle on what is picked.
3. *Pick many*: Press `B` for a box, or `C` to paint over them.
4. *Move gently*: Press `O`, and a move draws along what is near.
5. *Build on it*: With a face picked, pull it out, set a smaller one into it, cut a doorway through the wall, or close an opening.
6. *Change what it is made of*: Pick a material, then press `P` over a face.
7. *Set how a room sounds*: *Ambience* is what one hears in it, and *Sounds like* what a step on the floor does.
8. *See that it fits*: *Checks* says what the game would refuse.
9. *Shape the land*: Press `T` for *Ground*. It has a page of its own.

## What Cmd+S keeps
Your changes to the shape, in your package. Turn on *Tools > Write rules > Allow unverified geometry writes* first: until then the shape is not saved. It is off each time ick starts, because no game has yet checked every shape ick can make.

## What the game can't do
- A level has at most 32,767 faces that things can bump into.
- A level holds at most 512 rooms. A room is a part of the level the game draws as one.
- Painted ground has at most four layers of material.

## What ick can't do yet
- Make a new room with *Geometry*. *Building* makes whole buildings with rooms in them.
