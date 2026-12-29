# Devices

Status: Built, in the desktop window. No real device was used to check the page.
A person's own devices by name, the game on each, and the one button that plays there.
Code: `crates/apps/studio/src/ui/screens/devices/` (the page), `crates/apps/studio/src/ui/play_on.rs` (the choice beside Play), `crates/apps/studio/src/ui/kit/device.rs` (their pictures), `crates/apps/studio/src/app/device_hub.rs` (`Hub`, `Machine`), `crates/apps/device-play/src/board.rs` (`Board`, `Ask`), `crates/apps/studio/src/api/devices.rs`.
Tests: `ui::screens::devices`, `app::device_hub`, `api::tests::devices_tests`, `ui::kit::device`.

| Devices | Game | What is on it |
|---|---|---|
| Picture, name, model and status | Transport, current game and live picture | Free space |
| Other computers | Frame times and memory | Maps, packages and saves |
| Connection and Details | Game log and Command | Next start with Play latest, Crashes |

A game that runs on a linked device already is connected to by itself, whoever
started it ([device-play.md](../../device-play/device-play.md#a-game-that-runs-already)).
Where that can't be, the row says why in a few words, its tooltip and the
document say what to do, and a game behind another app has **Open it there**.

When the game stops the document shows the device, Play and the stages of
the last command. Details opens in that space too. The game log has its own
search and level filter. Switching tabs or hiding a pane leaves the game alone.
Each stage shows its last measured duration on that device when available.
Those measurements can come from different runs. The installation date comes
from the last app the computer actually put there.

**Tools > Devices** opens it, and so do **A console, phone or headset** on Home,
the box beside Play and `shell.open {page: "devices"}`. It is one page of the
strip, over whatever was in front, which keeps its unsaved edits. Opening it
starts nothing on a device, and leaving it stops nothing.

| Key | Does |
|---|---|
| 1 to 9 | Picks a device, in the list's order |
| P, S | Plays on it, stops it |
| K, `.` | Holds the game still or lets it go on; one tick of it |
| A | Adds a device, and goes back |
| D | Opens and shuts Details |
| R | Looks for devices again |
| V | Switches between Game and Performance |
| Left, Right, Home, End | Picks a second on the focused chart |
| Esc | Follows the latest readings |
| Shift F10 | Opens actions for the current row |
| Cmd C | Copies selected lines or the open crash report |

Tab and the arrows, or a controller, reach every control
([component kit](../component-kit.md#keyboard)).

## Who does it

The page, the toolbar and the API read one `Board` and ask one thing at a time
(`App::ask_device`). A `Machine` does what is asked and fills the board once a
frame; it never waits for a device. With no machine the page says that ick
can't reach devices here.

| Part | Is |
|---|---|
| `Board` | The devices, the runs, the games that answer, crashes, what is on each, a set-up |
| `Ask` | Look, play, open, stop, pause, step, debugger, read, send, remove, bring, clean, forget, and the steps of a set-up |
| `Hub::goes` | Where Play goes, kept in `play-on.json` |
| `Hub::mission` | The mission a device was last sent, for each new start there until its game has ended |
| `Hub::sends` | What goes to each kind of device and who signs it, kept in `device-sends.json` |
| `device_hub::stand_in` | Devices that are nobody's, for the tests and the captures |

## A device's picture

`kit::device::Model` draws every device, on one lighter plate, since many are
black. A linked computer has a plain frame. Studio never substitutes another
model's picture. Under Other computers, **Choose a game…** and **Manage
connection…** open the connection menu beside the button (`ui::play::connect`):
the connected game with **Disconnect**, the games here, on the devices and
**Pair over lab…**. A linked computer has a row, which opens its game. Neither
can install a build or change where Play goes.

**Add a device** opens the same pictured chooser while discovery is running
or after it finishes. Each card names a device kind and its usual input. The
iPhone, iPad and Apple TV cards use example models from the Mac's artwork.
Quest and Xbox show their maker's mark when the Mac supplies no picture.
**Connection** keeps the instructions for each kind in a padded band while
the chooser is open. Connected entries use the exact model the board reports.

| Device | Picture |
|---|---|
| Apple's | macOS's own, for that exact model code (`host_shell::device_picture`). Read while Studio runs and kept in memory only |
| Quest 3, Xbox Series X, the original Xbox | A photograph, `crates/apps/studio/assets/devices/` ([credits](../../../../THIRD_PARTIES.md#photographs-of-devices)) |
| Any other, and Apple's away from macOS | The maker's mark |

## Getting there

One press runs every stage. Each has a tick when it is done, how long it took,
and how long it took last time on that device while it waits.

| Stage | Is |
|---|---|
| Check | The tools, the disc and the device are there |
| Build | The game, when something changed |
| Install | It is signed and put on the device |
| Content | The maps and packages the device lacks |
| Start | |
| Connect | The game answers |

A stop says what went wrong, what to do, and has the button that does it
(`Mend`): try again, a step of the set-up, the disc, room on the device, who
signs, or all of it anew. **What the tool said** has the tool's own words.

A device that no link was made with has **Link and play on** it in place of
Play. That press links it (`Ask::Link`), then builds, sends and starts the
game. Only a person's press links: no API call does it.

While a run is under way its **Log** is brought to the foot of the page once,
with every line the tools say (`Run::log`), and stays there after a stop. What
stopped a run goes away by itself once it is put right: the device is back,
the step it asked for is done, or another disc or team is picked
(`Ask::Mended`).

What plays is the tag in front, where the game runs there and takes edits; else
the level that is open; else the game from its start (`App::what_plays`). An Xbox
always gets the game from its start: its recipe takes only the whole app.

| A device that is | Does |
|---|---|
| Asleep or locked | Plays: the run asks for it to be woken or unlocked |
| Not set up | Has **Set up** in place of Play, and under it what to press on the device: Trust This Computer on a phone or a tablet, the code's page on an Apple TV, Allow USB debugging in a headset (`told::untrusted_how`) |
| Away | Is listed under **Not here**, with Play off |
| Never to be played on from this computer | Says why, and Play is off |

## From anywhere

Game > **Play on**, in the window's menu bar and in the macOS one, has the same
list as the box below. With nothing linked it has this computer, **Join a running game** and
**Link a device**, which opens this page.

The box beside [Play](../frame.md#the-play-button) in the toolbar has where
Play goes: this computer, then each device with how it stands. Playing on a
device from the page picks it there too. Opening the box looks for devices
again.

| In the box | Means |
|---|---|
| Ready, Asleep, Locked | Play plays there |
| `43%`, Running | The game is on its way there, or runs |
| Not linked, Not set up | A pick opens the device on this page, where a person links it. Nothing links one by itself |
| Not here | It was seen before and is away |

**Walk here** on a device sends the level, then puts you where the camera was
once the game there takes edits (`device_machine::walked`). A game that rests
behind the level on this computer is let go.

While a device is picked, Play, Stop, Pause and Resume in the toolbar and the
menus are the device's (`ui/menu_commands.rs`). One that is gone says so: Play
never falls back to this computer.

The status bar says **Editing the game on Living Room** while what is changed
here shows there, and has the run while it is under way.

## The game on it

| Part | With less |
|---|---|
| Its picture, live, with how many come a second | How old the last one is, or why there is none |
| Pause, one step, stop, **Open in debugger** | Off, with why |
| Frame times and memory of the last two minutes | Two lines of words in a low window |
| Its log, by level and by the words that are in it | |

**Performance** aligns the last two minutes of samples with the game log.
The time is elapsed run time. A gap means no reading. Frame duration is
an average derived from the reported frame rate. The lines show the 60
and 30 fps display budgets. Choose a bar or drag along either graph to
highlight lines from that second. **Follow latest** in the chart menu or
Escape returns both charts and the log to the most recent readings. A device must report a memory limit
before Studio can show how much room is left. When the game ends, the
last picture, readings and log remain available until restart or forget.
The old readings have no live controls.

**Crashes** has each time the game ended by itself, in words, with the call
stack: the game's own functions bright, the system's dim.

## What is on it

The **Contents** tab is there once there is something to list. It shows maps, packages and saves with their size, beside
what is here, and the room left. Each category folds. A difference such as
an older copy appears beneath the affected item's name. What is ticked can be sent, removed or, for
saves, brought back. A save that only the device has is asked about before it
is removed.
**Next start**, under the transfer buttons, shows the open level, game type
and working package when Play will send the level. **Play latest on** the
device builds and sends changes, then
starts the game there.

## Setting one up

With no devices listed, setup is available while discovery runs. The right
pane shows how to connect each kind. With devices listed, **Add a device**
opens the same choices, and leaves a set-up that is under way. A device that
is in the list is set up on its own page, under its name, with the next step
open and how many are done. When nothing is left the steps go and Play is
there (`Devices::settled`).
The Connection pane under the Devices list shows a single matching device
or the confirmed one. Its title can hide or close it. The Devices toolbar
can reopen it. Measured build and install times are grouped in **Last install**.

Choosing a kind opens its steps (`Need::of`). **Another kind…** returns to the device choices,
and **Leave for later** keeps the progress. A step ticks itself off and shows
its outcome when it is seen to be done. One that can't be seen from here waits
for **It is done**. For Developer Mode on a Quest or an Xbox, **Show how…** opens
the maker's own page beside it. **Setup checks** shows pairing, signing on this Mac,
game access and disc images. The **Setup log** table records elapsed time,
the check that emitted each message and the outcome.
Only **Allow** grants game access. Trust is given on the unlocked phone.
A manual team ID stays a draft until **Use this team** or Return. It takes
ten letters or digits. Undo restores the previous choice. Xcode determines
whether the signing team can provision the app.

| Kind | Steps |
|---|---|
| iPhone, iPad | Xcode, the cable, trust, Developer Mode, who signs, following the game, the disc |
| Apple TV | Xcode, the network, pairing with the code it shows, Developer Mode, who signs, following the game, the disc |
| Quest | The Android tools, Developer Mode, the cable, USB debugging, following the game, the disc |
| Xbox | Developer Mode, its address, the disc |

### An Apple TV that no computer paired

It offers itself only while **Settings > Remotes and Devices > Remote App and
Devices** is open on it. The network step says so, and looks every three seconds.
macOS tells no app whether it may see the network, so **Local Network settings…**
is always beside it, and so is **Pair in Xcode…**, which opens Xcode's Device Hub
(`apple_pair::in_xcode`): press **+** there, then **Pair Nearby Device…**. The
steps tick themselves off once the list has it paired.

```
seen                asked                   it shows a code       typed
"Not paired yet" -> Pair… -> devicectl -> "Type the code on -> checked in the -> next step
                                            the TV"             list
```

| When | The step says |
|---|---|
| Several wait | One **Pair** button for each, by its name |
| The code is wrong | That it is not the one on the television, with the field again, or **Pair…** for a new code when the tool ended |
| Three minutes pass, or **Stop** | That nothing is paired, with **Pair…** |
| The page on the television was left | That it can't be found, and which page to open |
| Xcode's tool says it is done and the list disagrees | That it is not paired, and how Xcode does it. The step ticks itself off when that is done |

Leaving the Devices page, the set-up or ick ends the tool that waits
(`App::poll_devices`, `Machine::leave_step`). The code (`board::Code`) prints as
nothing, and the tool's own words are shown without it (`apple_pair.rs`).

| Computer | Plays on |
|---|---|
| Mac | All of them |
| Windows, Linux | Quest and Xbox. An Apple device says that it needs a Mac |
| Browser | None, and says to install ick on a computer |

## Details

What goes on every device of the kind, who signs it, the
[recipes](../../cli/building.md) one by one, and starting over. **Commands** is
shut at first: one list with **Run** and **Copy**. **Command** at the foot is
the log of the last recipe.

**Folder** is where the disc images are. The Xbox discs in it are found by
what is in them, whatever they are called (`ark_install::discovery`), and each
has a tick for whether it goes along. Picking a folder ticks its Halo 2 disc
and Map Pack. A game with no disc in the folder has **Pick a file…**.

| Source | Blank takes | Else |
|---|---|---|
| Halo 2 | `disc/halo2.iso`, which has to be there | A disc image |
| Map Pack | `disc/mappack.iso`, where it is there | A disc image, or `off` |
| Halo 1 | None | A disc image. Its levels are turned into ones this engine plays |
| Halo 3 | None | A disc image: the multiplayer maps, and campaign missions as an experiment |

A recipe's destination is checked against the last look
(`device_discovery::destination`), and **Send maps** against how the app on the
device was built (`device_build::data_refusal`).

## Signing

| For | Signed with |
|---|---|
| Apple | The team picked (this Mac's one team by itself), the Xcode project's, or a team ID that is typed. Without one a build is unsigned. Xcode sees to the provisioning |
| Quest | The Android build tools on this computer |
| Xbox | A development certificate in a folder outside Git, made when there is none. Updates need the same folder |

A headset needs the same signing key for updates. The page leaves signing
to the platform tools. The Apple team picker lists the teams Xcode is signed in
to, or those of the certificates on this Mac when Xcode names none
(`device_build::signing`): their names and IDs, nothing else. It accepts a
manual team ID too. Refresh reads the project settings again.

## For agents

[`device.*`](../agent-api/agent-api-workspace.md#a-persons-devices) does what the
page does, but for a set-up, which is the person's. `device.pair` pairs an Apple TV
with the code that the person reads on it.

| Widget id | What it is |
|---|---|
| `###device-<id>`, `###devices-add` | A device in the list, and **Add a device** |
| `###device-play`, `###device-stop-run`, `###device-stop-game`, `###device-set-up` | Play or stop, by what the device is doing |
| `##device-stages-<n>`, `###device-mend`, `###device-said` | A stage; what puts a stop right, and the tool's words |
| `###device-item-<id>`, `###device-send`, `-remove`, `-bring`, `-read` | What is on it |
| `###device-kind-<key>`, `###device-need-act`, `##device-need-typed`, `###device-need-said` | The set-up |
| `###device-pair`, `###device-pair-<id>`, `###device-pair-stop` | Pairing an Apple TV: the one on the page, one of several, ending it |
| `###device-pause`, `###device-step`, `###device-debugger`, `##device-log-find`, `###device-log-level-<n>` | The game that runs |
| `###device-crash-<id>`, `###device-frame-<n>` | A crash and a place of its stack |
| `###device-details`, `##device-discs`, `###device-iso`, `-mappack`, `-halo1`, `-halo3`, `###device-by-hand`, `###device-command-run`, `###device-clean`, `###device-forget` | Details |
| `###bar-place`, `###menu-play-on-here`, `###menu-play-on-<id>`, `###menu-play-on-join`, `###menu-play-on-add` | The box beside Play |

## Related

- [Start](start.md)
- [VR](vr.md)
- [Building](../../cli/building.md)
