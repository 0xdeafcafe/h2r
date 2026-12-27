# Devices

Status: Built, in the desktop window. No device was used to check it since it
was drawn from the kit.
The game on a phone, an Apple TV, a Quest or an Xbox: what is on each, what
goes on it, and the jobs that build it, put it there and start it.
Code: `crates/apps/studio/src/ui/screens/devices/` (`Devices`), `crates/apps/studio/src/device_build.rs`, `crates/apps/studio/src/device_discovery.rs`, `crates/apps/studio/src/ui/kit/portrait.rs`.
Tests: `ui::screens::devices`, `device_build`, `device_discovery`, `api::tests::jobs_tests` (`device_build_resolves_destinations_and_carries_imports_from_the_last_lookup`).
Switch: `H2_XBOX`.

```text
 | next  stop | look again
+----------------+--------------------------------------------+----------------+
| Apple          | [drawing] iPhone & iPad                    | On this Mac 9  |
| [ ] iPhone     |           iOS and iPadOS                   | v Disc images  |
|     Built 2 h  |           Built 2 h ago                    |   halo2.iso    |
| [ ] Apple TV   | Goes to   [Pocket, iPhone 18.0  v] connected|  mappack.iso  |
| Meta Quest     | Steps                                      | v Halo 1 levels|
| [ ] Quest      | > Setup    Xcode.app found        [Set up] | v Custom maps  |
| [ ] Viewer     | v Content  Halo 2, Map Pack, Bundled       |   Lockout      |
| Xbox           |     Halo 2    [disc/halo2.iso] [Choose...] |                |
| [ ] Xbox       | > Build    Built 2 h ago          [Build]  |                |
|                | > Install  Next.                  [Install]|                |
|                | > Run                             [Launch] |                |
|                | More: Debug, Data, Reload                  |                |
|                +--------------------------------------------+                |
|                | Job log                                    |                |
+----------------+--------------------------------------------+----------------+
```

**Tools > Devices** opens it, and so do **A console, phone or headset** on Home,
**Quest builds** on the VR page and `shell.open {page: "devices"}`. It is one
page of the strip, over whatever was in front, which keeps its unsaved edits.
Opening it starts no job.

| Size | Points |
|---|---|
| The pane of devices | 280 wide to start with |
| A device | 50 high, its drawing 64 wide |
| The drawing over the steps | 104 by 60 |

| Key | Does |
|---|---|
| 1 to 5 | Picks the device, in the pane's order |
| N | Does the next step. Content opens; a step that can't start opens and says why |
| R | Looks for devices, discs and maps again |
| Cmd+C | Copies the job's log, or the lines picked, while the log has the keyboard |

## The devices

Each stands under who makes it, with a line on how it is: how long its job has
run, or that it is not there, or what is on it. The tooltip has all of it and
the next step. The makers' marks are credited in
[Studio device marks](../../../../THIRD_PARTIES.md#studio-device-marks).

| Says | When |
|---|---|
| Installed 2 h ago from 1a2b3c4 | Studio installed it since it was started. **Behind the checkout** when there is a newer commit |
| Built 2 h ago | There is a build in the checkout. **Older than the checkout** when it is from before the last commit |
| Not built | Neither. Studio does not read what another tool put on the device |

| Device | Takes | Goes to |
|---|---|---|
| iPhone & iPad | All maps from the Halo 2 disc, and the Map Pack where there is one | A paired one, by name, identifier or UDID |
| Apple TV | The same | The same |
| Quest | The game itself, on a screen in the room | ADB serial |
| Quest viewer | The picture a Mac sends it, so no disc | ADB serial, the same headset |
| [Xbox](../../uwp-host/xbox.md) | The disc, and the Map Pack where there is one | The console's IP address, or `H2_XBOX` |

**Goes to** lists the paired Apple devices the last look found:

| From | Listed as |
|---|---|
| `xcrun devicectl list devices` | Paired iPhones, iPads and Apple TVs. A pick is kept as its UDID, which stays the same when it is renamed |
| `xcrun simctl list devices` | Simulators, off: the recipes build for the hardware (`Target::takes_simulator`) |
| `H2_XBOX` | The console Studio was started with |

One that can't take a job is off, with why: not paired, locked, away from the
network, a simulator, or hardware no recipe builds for. **Type its name…**
opens a field for one that is not listed. A Quest's serial is always typed.

A job's destination is checked against the last look first
(`device_discovery::destination`):

| Destination | Result |
|---|---|
| Blank, one there | That one, by UDID |
| Blank, several there | Refused: pick one |
| A name, identifier or UDID of one that is there | That one, by UDID |
| Not there, or not in the last look | Refused with why. Look again, or pick another |
| `devicectl` did not answer | Sent as typed |

## The steps

A section each, with how it stands after its name, a bar in the colour of that,
and the one button that does it. The next one says **Next** and has the primary
button.

| Step | How it stands | In it |
|---|---|---|
| Setup | Whether Xcode (`xcode-select -p`) or the Android SDK (`adb` under `ANDROID_HOME`, `~/Library/Android/sdk` or `PATH`) is there. Read when the page opens and after a job | What an Xbox needs, which has no recipe for it |
| Content | What goes, and how it is packed | [The sources](#content) |
| Build | How old the build is, against the last commit | Where it goes, and [the signing](#signing) |
| Install | When it was installed from here, and from which commit | Who signs it, and what the device needs |
| Run | When it was started from here | |
| Debug | | The app's console on Apple, the log on Quest, the startup report on Xbox |
| Data | | Apple and Quest: [the files without the app](#data) |
| Reload | | Apple and Xbox: one screen of the game's UI |

The order of what is next (`Choices::next_step`):

1. **Setup**, while its tools are missing.
2. **Content**, while the Halo 2 disc is missing.
3. **Run**, when what was installed from here is current.
4. **Install**, when the device is there.
5. **Build**, when there is no current build.

A section is open while its job runs, after that failed, and while it is next
and can't start. Folded or opened by hand, it stays so. **Command** in it is the
recipe that runs in the checkout ([building](../../cli/building.md)), and a press
copies it.

One job runs at a time. It is the app's, so it goes on with another device or
page in front, and the status bar shows it ([activity](../activity.md)). The
**Job log** pane has the command and the last 200 lines. **Show the app** opens
the folder of a finished build.

**Reload** sends a saved screen from `content/ui/screens/`. The game shows it
the next time the screen opens. An Xbox needs the
[agent](../../uwp-host/xbox.md#remote-control) with `agent-on`, on a network you
trust.

## Content

| Source | Blank takes | Else |
|---|---|---|
| Halo 2 | `disc/halo2.iso`, which has to be there | A disc image |
| Map Pack | `disc/mappack.iso`, where it is there | A disc image, or `off` |
| Halo 1 | None | A disc image. Its levels are turned into ones this engine plays |
| Halo 3 | None | A disc image: the multiplayer maps, and campaign missions as an experiment |

Turning levels takes room for them on this Mac and again on the device.

Apple has a choice of **Packaging**. **Bundled** puts everything in the app.
**ISO in Files** (**Separate ISO** on Apple TV) makes a smaller app with no maps,
and [Data](#data) sends them. That build still needs the disc, to make the
game's code.

**On this Mac**, at the right, has what the last look found, in groups that fold.
The same list is [`devices.list`](../agent-api/agent-api-workspace.md#deviceslist).

| Group | A press on a row |
|---|---|
| Disc images | Makes it the source of its game |
| Halo 1 levels, Halo 3 levels | Nothing. **Take the imported levels** fills a blank Halo 1 or Halo 3 with the disc they came from (`Options::carry`), and the pack step imports them again for the device |
| Custom maps, and a group for each mode | Sends it, or keeps it back |
| Content packages | Nothing: they stay on this Mac |

A custom map is a package under `<data>/maps`, made with New scenario or a
block-out build, or imported:

| Goes | Stays |
|---|---|
| `manifest.toml` and each file it names | Studio's receipt, `report.json` and `sources/` |
| The newest `.h2lm` of each BSP in `<data>/lightmaps/<map>-bsp<N>` | Older ones |

The recipe gets their names as `custom=` and the data root as `customdata=`,
checked first (`device_discovery::custom_picks`). One whose files changed since
its manifest was written, or that the last look did not find, is refused with
why, and **Leave it out** drops it. The pack step and the device check again.

Loose `.map` files, folders of maps and levels whose disc image is not in the
disc folder are listed with why they stay.

## Data

Apple's goes to the app's Incoming folder (`ship/platform/apple/data.sh`). Only
an app with no files inside reads it (`crates/apps/h2host/src/layout.rs`), so
Studio checks first (`device_build::data_refusal`):

| The app on the device | Data |
|---|---|
| Installed from here | Goes by how it was built |
| Not installed from here | Off until **It was built as** is answered |
| Bundled | Off. **Install it with these maps** goes to Install with the same picks |
| Without files | Says what it sends and how much, "at least" where a part is sized only once it is packed (`device_build::payload`) |

The files are staged when the job ends. The app takes them or turns them down
when it next opens. On an iPhone or iPad the disc image can also be opened from
Files.

On **Quest**, close the game first. The pack has to be the one built with the
installed app, so a changed disc goes with **Install**.

## Signing

| For | Signed with |
|---|---|
| Apple | The team picked, the Xcode project's, or a team ID that is typed. Without one a build is unsigned. Xcode sees to the provisioning |
| Quest | This Mac's Android debug key, `~/.android/debug.keystore`. Build shows the start of its SHA-256 |
| Xbox | A development certificate in a folder outside Git, made when there is none. Updates need the same folder |

A headset takes an update, and keeps its saves, only from the key that installed
the app (`device_build::android_key`). To build updates on another Mac, **Export
key** there and **Import key** here. **Import key** checks that the file opens
as a debug key and asks before it takes the place of this Mac's, which is kept
beside it as `debug.keystore.backup`. Other debug apps signed here then need
installing again.

An install refused with `INSTALL_FAILED_UPDATE_INCOMPATIBLE` says that another
key signed the app on the headset, and how to bring that key here.

## For agents

`device.build` runs the same job and stops it, `devices.list` looks, and
`device.signing` reports the debug key and puts an export or an import in the
Review panel, where **Accept** does it
([Device builds](../agent-api/agent-api-workspace.md#device-builds),
[device.signing](../agent-api/agent-api-workspace.md#devicesigning)).
`shell.menu {"item":"device-builds"}` opens the page.

| Widget id | What it is |
|---|---|
| `###device-target-{0..4}` | A device, in the pane's order |
| `###device-step-{setup,content,build,install,run}`, `###device-tool-{debug,data,reload}` | A section |
| `###device-start-{action}`, `###device-step-{step}-stop` | Its button, and that while its job runs |
| `###device-next`, `###device-stop`, `###device-refresh` | The bar's tools |
| `##device-pick`, `###device-manual`, `##device-destination` | The Apple device, **Type its name…**, and the field that is typed in |
| `##device-iso`, `##device-mappack`, `##device-halo1`, `##device-halo3`, `##device-screen` | The files, each with `-browse` and `-clear` |
| `###device-content-{0,1}`, `###device-installed-{0,1,2}` | Packaging, and how the installed app was built |
| `###device-group-{key}`, `###device-found-{i}`, `###device-custom-{i}` | What was found |
| `##device-command-{action}` | The command |
| `###device-key-export`, `###device-key-import` | The Android key's buttons |

## Related

- [Start](start.md)
- [VR](vr.md)
- [Building](../../cli/building.md)
