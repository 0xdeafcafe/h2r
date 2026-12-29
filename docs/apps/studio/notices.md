# Notices of long jobs

Status: Built.
Code: `crates/apps/studio/src/app/notices.rs` (`Notices`, `Reach`), `app/notices/work.rs` (what is a long job, and how it ended), `app/browser/notices_work.rs` (the browser's), `ui/screens/settings.rs` (Settings). Tests: `app/notices_tests.rs`, `app::notices::work::tests`, `ui::screens::settings::tests`.
Switch: **Tools > Settings**.

Somebody who starts a bake and goes to another window is told when it ends.
What the system can show is asked of
[host-shell](../../platform/host-shell/host-shell.md).

| While | What is seen |
|---|---|
| A job has run 2 seconds | How far it is, on the Dock icon, the taskbar or the browser tab. With several, the one that has run longest |
| Light is baked | The machine does not go to sleep |
| A job of 10 seconds or more ends, and no window of ick's is in front | A notification. Where none can be had, the Dock icon jumps or the taskbar button flashes |
| Its notification is pressed | ick comes to the front, on the job: its log, the Games page, Extract or the voice |
| Somebody comes back to the window | A note at its foot for 8 seconds says what finished and how many jobs failed |

A job somebody stopped is not told of. A notification holds no name and no
path.

The window and the browser share a stack of up to three notices in the
bottom right corner (`ui/toast.rs`). A short acknowledgement such as
**Copied** stays for 1.6 seconds. Repeating one renews it. Rest the pointer
on the stack to pause the timers or press **Dismiss** to remove a notice.

## The kinds

| Kind | Jobs | In the browser |
|---|---|---|
| Builds | `build-*` jobs, a building, a rebuild of the game, a device build | a building, a map made here, a package built on the disc's levels, a level for the original Xbox |
| Light | `bake-lightmaps` | |
| Exports | Extract, `extract-disc` | |
| Imports | `import-*`, `install-content`, `convert-halo1`, `open-geometry`, Campaign Evolved | |
| Sharing | a map being shared | |
| Voices | a voice's jobs, a batch of lines | |
| Reading every map | the disc read, the tag library, the palettes | the lists of every map |

A new job of the Jobs catalogue is given a kind, or listed as one nobody waits
for: `every_job_that_makes_something_is_of_a_kind` fails until it is.

`Notices` only decides, from the keys of [`App::activity`](activity.md) and
the voices' jobs, looked at twice a second. `Reach` belongs to the window
(`main.rs`, `src/web/run.rs`) and calls the system, so a headless Studio and a test
show nothing.

A browser stops drawing a tab that is hidden, and the page's own work waits
with it. Its notices are for a window in view behind another.

## On a Mac

macOS gives notifications to an app alone, by the bundle its program is in.

| Started as | When a long job ends out of sight |
|---|---|
| `ick.app`, from the Dock or Applications ([ick in the Dock](../cli/building.md#ick-in-the-dock)) | A notification, once **Allow notifications** was pressed in Settings |
| `h2 studio` in a terminal, a bare `h2studio`, or ick.app when its notifications are refused | The Dock icon jumps, and the note is at the window's foot on the way back. Settings says why there is no notification |

## Settings

**Tools > Settings** (Cmd+,) opens the [tool page](frame.md#tool-pages)
`settings`. Search **Sections** on the left or use the arrow keys to reach
a setting in the scrolling form. The selection follows the scroll. **Keyboard
shortcuts** opens the keyboard editor. **Appearance** reports the system's
motion preference. Choose Dark, Light or As the computer is set in
**Appearance** with the **Theme** control. [Colour](component-kit.md#colour)
covers storage and the other ways to choose.

**Notifications** has a switch per kind, all on to begin with, and says
whether notifications can be seen here. What stands in their way is said whole at
the top of the section. Where the browser or system has not
been asked, **Allow notifications** asks. Nothing else does in a browser.

The kinds that are off are kept in `studio/notices.json` under the active
data root (`App::set_data_root`, `app/kept.rs`). Windows using that root
share the file. A kind that is new is on.

On the desktop, **General** includes **Restart when built** and **Get things
ready in the background** ([home.md](home.md#in-the-background)). **Assistant**
chooses who answers new conversations, opens Connections and shares
**Work in a copy** with the [Assistant pane](agent-api/studio-tools.md#a-copy-of-its-own).
The scope picker on each [skill or server](assistant.md#skills) sets where it
is available. Open More or right-click the name for its other actions. For
servers and imported skills the menu can copy the source or remove the entry.
A server key is entered separately and kept in the system keychain.

**Pictures** shares the [local pack](design/upscale.md) with the Library.
Choose the size, colour detail and kinds of picture. **Check space and time**
counts the disc pictures, estimates additional disk space and shows the
largest level's graphics and unpacked memory costs. The disk and unpacked
values show their share of available disk space and total system memory
when those capacities are known. Check again after changing the choices.
**On this computer** shows the running build with its original settings.
One checked pack can wait behind it, with free space checked again when
it starts. **Stop** cancels the queued build as well. **Show queue** opens
Upscale on the sample picture when one is available. The draggable sample
uses a local Sharpen crop from the disc. Automatic selection skips the disc's
fallback textures. Packs stay on this computer.
The browser explains which settings need the desktop app.
