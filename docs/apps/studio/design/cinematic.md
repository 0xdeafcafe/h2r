# Cinematic

Status: Partly built. Shots, people, sound and titles over time, played in the
level. The screen, its tracks and its calls are in; [Limits](#limits) has what
is drawn and not there, and [In the browser](#in-the-browser) what a page does.
Code: `crates/apps/studio/src/ui/screens/cinematic/`, `crates/apps/studio/src/app/cinematics.rs`, `crates/apps/studio/src/app/cinematics/{sheet,acts,line,authored}.rs`, `crates/tools/cine-edit/src/differs.rs`, `crates/tools/cine-edit/src/change.rs` ([Changes](../../../tools/cine-edit/cinematic-timeline.md#changes)).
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

The left pane is **Cinematic**: shots, who is in it, marks, titles, sound,
camera points and moments, and under them the level's other cinematics.
What a row, a bar or a key is of shows in **Properties** at the right.

A field of the cinematic, a shot or its camera that is not as the package
holds it has a mark and says what it was. A press on the mark puts it back.
One that no package holds yet has no marks. Beside Properties are three
more tabs (`beside.rs`):

| Tab | Shows |
|---|---|
| Changes | each shot, title, person, mark and setting that is not saved, and how it differs. **Put back** on a row makes that part as it was saved, as one step of Undo. A press picks it, Return shows it in Properties |
| Used by | the level, the scripts and the cinematics that start this one. A press opens the one it names |
| History | each time it was saved into a package, with who and when. A press opens that change |

| Size | Points |
|---|---|
| Timeline | 328 high, 224 with no shots, with a 24-point ruler and 240-point name rail |
| Black bars | As the game draws them, at the picture's size |
| A shot's picture in the right pane | 84 high |

## Script drafts

**Animate > Cinematics > Cinematic drafts** opens the most recent script
draft. **Add > A script draft** starts one. The **Script drafts** tree lists
the saved scripts and the open one's cues. Each cue has its time, with
`+` for a lower bound after a wait that depends on play. Its tooltip
shows the script call.

The **Script draft** inspector holds the title, picked cue, script and
destination level. Title and script changes go straight to the draft's
file. **Update cue** writes the picked call, **Put back** leaves the
script as it is. Picking another cue, switching drafts and compiling
write the cue first. **Compile into level** checks the script with the
pending cue included. The level gets one undoable change.

Code lives in `crates/apps/studio/src/ui/cinematic_drafts.rs` and
`crates/apps/studio/src/app/cinematic_drafts.rs`.

## Seeing it

| **See** | Shows |
|---|---|
| The shot | Through the camera at this moment. A drag or a [controller](../component-kit.md#a-controller) moves the camera while the lock is on |
| The level | From anywhere, with each camera, its path and each mark drawn. Drag a camera or a mark |
| Both | The shot in the corner of the level. A click swaps them |

Space plays it here. ⌘Return plays it in the game from this moment, and Esc or
the status bar's last cell puts the game back.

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
| Drag a camera point from the left pane, or press C | A shot from there, or from here |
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
| Nothing yet | A clear stage with One shot, Two people talking, Round a thing, Nothing and Bring in a camera. The timeline has Camera, Sound and Titles rows ready for a drop |
| The level is loading | The timeline works, the picture is the last one |
| A person is missing | Their track is gold. **Pick another** is in its menu and its fields |
| Can't start in the middle | "The game has to play it from the start" with **Play from the start** |
| A title past the end | The title is red and says why. **Make it longer** is in its menu |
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
| J, L | The key, edge or mark before, and after |
| K | A key on what is picked |
| M, ⇧M | Turns the picked track off or on, a mark here |
| ⇧L | Shapes the mouth of the picked line or face |
| I, O | The part that repeats starts here, ends here |
| F | Shows what is picked, or all of it |
| G | The thirds and the safe areas |
| ⌘B, ⌘D, Delete | Splits, duplicates, deletes what is picked |
| Esc | Lets go of somebody, or puts the game back |

They work with the picture, the timeline or either pane in hand
(`app::shortcuts`, "Cinematic").

F2 renames an editable cinematic, actor, clip or moment in the tree. On the
timeline, F2 opens the picked clip or track name in Properties. Return keeps
the draft and Escape restores the saved name. A refused name stays beside
its reason (`ui::kit::rename`).

## In the browser

The same page, over the visitor's disc: Tools > Cinematics, or **Find**. The
level's scripts, the people, their clips and the sounds come off the disc as
they are needed. A level's own cinematics say they are being read until its
scripts are here; one of the package can be made meanwhile, and stays shown
(`App::sync_cinematics`).

| Part | In the browser |
|---|---|
| The picture | the page's own drawing of the level, through the shot's lens, with the people in their poses over it |
| Play | here, with the lines and the sounds. It starts once the sounds it needs are off the disc |
| Save | the Name row's context menu in Properties writes the cinematic into the package saves go to, and so does File > Save into the package with the level. Edits that no package has are in the list of what is not saved |
| A shot of the level's own | compiles into the open level, as a script does. Save keeps the level with it in the package, and until then closing the level warns |
| **Bring in a camera** | the page's picker takes the `.jma`, and one dropped on the window comes in too (`crates/apps/studio/src/app/browser/cinematics.rs`) |
| Plays in the game, looking through a shot there, taking hold of somebody and recording a take | not there: a page has no running game, and each says so |

## Limits

| Drawn or said | What there is |
|---|---|
| The picture through the camera | the running game's, or ick's own drawing of the level. The small pictures (**Both**'s corner, a shot at the right) show the framing: the ground and who is in sight, as lines |
| People in the picture | in the poses and with the mouths of the timeline, for a cinematic of the package. They are drawn over the level, so nothing hides them ([more](../cinematics.md#people-in-the-picture)) |
| Play | the lines and the sounds of the map are heard, but no mix and nothing that goes round ([more](../cinematics.md#playing-here)) |
| Titles, lines and fades over the picture | for a cinematic of the package. A level's own shows them in the game |
| **Comes in** through a colour | black. Another colour is a **Fade** on a track of its own |
| **Skips** | off, and says why: the game's own skip is the level script's |
| **Then** | back to the player |
| A camera point's and a mark's name | shown and not changed: shots go by it |
| A recording's keys | `cine.set {recording}` |
| A look at a moment under the pointer | `cinematic.skim` |
| The main menu's flythrough and its props | `cine.set {menu}` and `{prop}` |
| Problems, Output | not on this screen: they are panes of the window |
| Marks of what was saved | on the cinematic's, a shot's and its camera's fields. A title, a line, a light or an effect is put back whole, under Changes |

## Calls

`cinematic.list`, `cinematic.read`, `cinematic.play`, `cinematic.stop`,
`cinematic.scrub`, `cinematic.skim`, `cinematic.stage`, `cinematic.view`,
`cinematic.markers`, `cinematic.marker.add`, `cinematic.marker.set`,
`cinematic.marker.remove`, `cinematic.point.add`, `cinematic.point.set`,
`cinematic.point.remove`, `cinematic.flag.add`, `cinematic.flag.set`,
`cinematic.flag.remove`, `cinematic.title.set`, `cinematic.title.remove`,
`cinematic.undo`, `cine.new`, `cine.read`, `cine.set`, `cine.timeline`,
`cine.edit`, `cine.about`, `cine.fill`, `cine.pick`, `cine.mine`,
`cine.shot.here`, `cine.mouth`, `cine.people`, `cine.shot.import`, `cine.save`, `camera_track.read`,
`camera_track.set`, `camera_track.import`, `camera_track.assign`.
