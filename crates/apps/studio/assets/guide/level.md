# Level
Make a level of your own, or change one from your disc. Your disc is never written to. Your changes are kept in a package, a folder of your own.

opens: *New > Level*; *File > New > New...* and choose Level; *File > Open > Open a level...*
keys: scene, viewport, outliner
next: people = enemies, birds and events; geometry = change walls and floors; sky = the time of day and the air; checks = whether it can be played; playing = try what you made

## What is where
- *The picture*: The level itself. Press a thing to pick it
- *The tool strip*: One letter each, such as Select, Move, Place and Paint
- *Level*: Every kind of thing in the level, with how many there are
- *Properties*: What is picked, or the settings of the tool in hand
- *Show*: What is marked in the picture, such as names, player starts, volumes, collision and where bots can walk
- *Playtest*: Whether the level can be played, and what is missing

## Things people do first
1. *Look round*: Hold the right mouse button and fly with `W`, `A`, `S` and `D`. `F` or a double click goes to a thing.
2. *Move something*: Press it and drag. Or press `G`, then `X`, `Y` or `Z`, type a number and press `Enter`.
3. *Add something*: Drag a weapon from *Library > Objects* onto the ground. Or press `Shift+A` over the picture and pick from the list.
4. *Copy it*: `Cmd+D` makes another. `End` drops it to the ground.
5. *Change just this one*: Press *Only here* in *Properties*. It gets a copy of its own, and the others like it stay as they are.
6. *Put two levels together*: Drag a whole level from *Library > Levels* into yours. Press `Shift+S` to cut it in two, and delete the part you do not want. *Bridge* in *Properties* joins the edge to the next one. For more than a bridge, press `Shift+J` and drag roughly over a bit of each side: *Straight across* joins them, and with an assistant connected you can say what goes between and pick from four.
7. *Take it back*: `Cmd+Z` undoes. `Delete` removes what is picked.

## Getting about
- *Up and down*: `E` and `Q`, while the right button is held
- *Faster*: Hold `Shift`. The wheel sets the speed while you fly, and goes nearer when you do not
- *Round a thing*: Hold `Alt` and drag
- *Sideways*: Drag with the middle button
- *A controller*: Flies the camera too. *View* over the picture says who has it while you play

## What Cmd+S keeps
Your changes, in your package.

- *A map file*: *File > Export > Export map for this game...*
- *A level others can build*: *File > Export > Share map*. It holds none of the game, so they need their own disc.

## What the game can't do
- A level holds only so many of each thing: 255 weapons and vehicles that come back, and an Xbox only 100.
- A full list grows to make room for one more. Turn *Tools > Write rules > Allow growing full blocks* off, and it stays as big as the disc made it.
- A level holds 32,767 solid faces. Two whole levels are often more: nothing is refused, and it is built once it fits. *Limits* in *Properties* says how many are over.

## What ick can't do yet
- Make a new copy of one of the level's own models. A change to it changes every one.
