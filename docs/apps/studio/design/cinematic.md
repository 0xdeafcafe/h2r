# Cinematic

Status: Planned. Shots, people, sound and titles over time, played in the level.
Drawn with four shots by the lake and with nothing in it.
Code: `crates/apps/studio/src/app/cinematics.rs`, `crates/apps/studio/src/ui/cinematics.rs`, `crates/apps/studio/src/ui/cinematic_timeline.rs`.
Switch: none.

```text
 add | See [The shot|The level|Both] | lock Lens [48]                Show grid | light [Retail]
+----------------------------------------------------------------+  +--------------+
|################################################################|  | the shot     |
|  through the camera, with the game's black bars                |  |  comes in    |
|################################################################|  |  lasts       |
+----------------------------------------------------------------+  |  moves       |
| Timeline  |0 s   |3 s        |7 s       |11 s                  |  | the camera   |
| Camera    |gate_wide|lake_low |pelican_in|miranda_close|       |  |  stands at   |
| miranda       |walk_front|idle       |talks               |    |  |  lens        |
|   line                              |Cortana? What exactly|    |  | while it     |
| music     ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~     |  | plays        |
+----------------------------------------------------------------+  +--------------+
```

The left pane is **Cinematic**: shots, who is in it, marks, titles, sound and
camera points.

| Size | Points |
|---|---|
| Timeline | 328 high, drags 160 to 600 |
| Black bars | As the game draws them, at the picture's size |
| A shot's picture in the right pane | 84 high |

## Seeing it

| **See** | Shows |
|---|---|
| The shot | Through the camera at this moment. Drag moves the camera while the lock is on |
| The level | From anywhere, with each camera, its path and each mark drawn. Drag a camera or a mark |
| Both | The shot in the corner of the level. A click swaps them |

Space plays it here. ⌘Return plays it in the game from this moment. A change
shows in the game at once.

## Tracks

The kit's one [timeline](../component-kit.md#the-timeline).

| Track | Clips are | Opens to |
|---|---|---|
| Camera | Shots, end to end | Lens, place, turn, shake |
| A person or vehicle | What they do: a clip, a walk to a mark, a recording | Their line, where they look, their place |
| Sound | Music, noises | Loudness |
| Titles | Words on the screen | Fade in, up, out |
| Events | Moments a script runs | Nothing |

| Gesture | Does |
|---|---|
| Drag a camera from the level, or press C | Adds a shot from here |
| Drag the line between two shots | One gets longer, the next shorter. ⌥ moves everything after it |
| Drop a person on the timeline | A track. Dropped on a track, a clip or a line joins it |
| Drop a line on a person | They say it, and their [lips](animation.md#lips) move |
| Drop a person on another | Takes the part over |
| Record | Play as that person in the game. What you do becomes their clip |
| Right click a shot | Cut here, comes in, make it move, hold, duplicate, delete |

| **Comes in** | Does |
|---|---|
| Straight cut | At once |
| Eases, travels | From the last shot's camera, over the time given |
| Fades | From black, white or a colour |

## A level's own

A cinematic on the disc is a script. ick shows it on the same tracks and
changes what the script can hold. A time that depends on play has slanted lines
and "about": ick never guesses. **Make it mine** copies it into the package,
where everything can change.

## States

| State | Shows |
|---|---|
| Nothing yet | One shot, two people talking, round a thing, nothing, bring in a camera |
| The level is loading | The timeline works, the picture is the last one |
| A person is missing | Their track is gold with **Pick another** |
| Can't start in the middle | "The game has to play it from the start" with **Play from the start** |
| A title past the end | The title is red, with **Make it longer** |
| Two shots at one moment | The later one wins, and the check says so |
| Black bars or skipping off | A word in the status bar |

## Keyboard

The timeline's keys, and:

| Key | Does |
|---|---|
| C | A shot from here |
| T | A title here |
| 1, 2, 3 | The shot, the level, both |
| ⌘Return | Plays in the game from here |
| Page Up, Page Down | The shot before, the shot after |

## Calls

`cinematic.list`, `cinematic.read`, `cinematic.play`, `cinematic.stop`,
`cinematic.scrub`, `cinematic.skim`, `cinematic.stage`, `cinematic.view`,
`cinematic.markers`, `cinematic.marker.add`, `cinematic.marker.set`,
`cinematic.marker.remove`, `cinematic.point.add`, `cinematic.point.set`,
`cinematic.point.remove`, `cinematic.flag.add`, `cinematic.flag.set`,
`cinematic.flag.remove`, `cinematic.title.set`, `cinematic.title.remove`,
`cinematic.undo`, `cine.new`, `cine.read`, `cine.set`, `cine.shot.import`,
`cine.save`, `camera_track.read`, `camera_track.set`, `camera_track.import`,
`camera_track.assign`.
