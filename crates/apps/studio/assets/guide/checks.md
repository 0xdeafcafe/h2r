# Checks, bots and speed
Find out whether a level can be played before somebody else does. ick looks it over, plays it with bots, and times it.

opens: *World > Playtest*; *Tools > Bots and training*; *Game > Profiler*; *Problems*, at the foot of the window
keys: training, playtest, superbounce, profiler
next: wrong = what a message means; level = mend it; playing = play it yourself

## What is where
- *Problems*: What is wrong in all that is open, with what the running game says. A press goes there
- *Playtest*: In the World: starts, goals and ways through, for each kind of game
- *Level checks*: Whole levels played by themselves, with what broke and what mended
- *Bots and training*: Bots that learn a level, and matches between them
- *Profiler*: How long each frame of the game took, and why

## Is my level all right?
1. *Look at Problems*: Some rows have a button that mends them. *Tools > Check* looks again.
2. *Open Playtest*: It says which games the level is ready for, and what each lacks.
3. *Let bots play it*: Press *Play matches*. The picture then shows where they fight and die.
4. *Run the level checks*: Open them from *Playtest*. In a campaign level our bot, Clanker, plays through and stops where it can't go on.
5. *Go to a fault*: *Open in the level* shows the place. *Try it here* starts the game there.

## What the game says
While the game runs, its complaints about the level stand over the picture and in *Problems*. *View > Game text* turns them off. A script that stopped is marked at its line.

## Teach a bot
1. *Say what it learns*: Pick the level, the game and who it plays against under *Setup*.
2. *Start*: Press `P`. It plays rounds out of sight, and the line goes up as it gets better.
3. *Watch one*: `W` shows a round in the level.
4. *Keep it*: `Enter` keeps the bot of that step, and `G` puts it in your game. *Test match* plays two bots against each other.

## Is it fast enough?
1. *Record*: Open *Game > Profiler*, press `R`, play, and press `R` again.
2. *Find the bad ones*: `.` goes to the next frame that came late, and the list says what took the time.
3. *Compare*: `G` marks a recording as good, and `A` sets another against it.
