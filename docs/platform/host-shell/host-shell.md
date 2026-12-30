# The host's own services

Status: **Built** (`crates/platform/host-shell`).

What an app asks of the desktop or the browser it runs in, behind one typed
interface. An app never names a platform itself: it asks `host()` for a word
or `can(offer)` for a service, and one of the platform files answers.

| Ask | macOS (`mac.rs`) | Windows (`windows.rs`) | Linux (`linux.rs`) | Browser (`web.rs`) |
|---|---|---|---|---|
| `machine()`: cores, load, memory, power, heat | `getloadavg`, `kern.memorystatus_level`, IOKit power sources, Low Power Mode, the thermal state | `GlobalMemoryStatusEx`, `GetSystemPowerStatus` | `/proc/loadavg`, `/proc/meminfo`, `/sys/class/power_supply` | cores only |
| `notice`: a notification, and its press | UserNotifications | toast, by an AppUserModelID | `org.freedesktop.Notifications` on the session bus (`dbus.rs`) | Notification API |
| `notice::nudge()` | the Dock icon jumps | the taskbar button flashes | none | none |
| `progress` | a badge on the Dock icon | the taskbar button | the launcher entry | the tab's title (`titled`) |
| `power::stay_awake()` | a process activity | an execution state | the desktop portal's inhibitor | a wake lock |
| `files::open_link`, `open` | `open` | the shell | `xdg-open` | a tab for a link; no files |
| `files::reveal` | `open -R` | Explorer, with the file picked | the file manager, or its folder | none: a download shows itself |
| `dialog` (feature `dialogs`) | rfd | rfd | rfd | none: the page has its own pickers |
| `look()`: reduced motion, dark, accent | yes | yes | the desktop portal | motion and dark |
| `device_picture()`: a device by its model's code | the system's icon for the model, drawn when it is asked for and never kept in a file | none | none | none |
| `clipboard`: a PNG | the pasteboard | the clipboard's `PNG` | none | none |
| `vault`: this app's secret, or a key the user put there | the login Keychain | Credential Manager, a generic credential named for the service | none | none |
| `process`: a child and all it started, a command that runs after everything else | process group, `nice` | job object, idle priority | process group, `nice` | none |
| `thread::stand()`: a worker behind the window, or behind everything | a quality of service, utility or background | thread priority, lowest or idle | `nice` 15 for both: a thread may not go back | none |
| `files::room()`: bytes free on a folder's disk | `statvfs` | `GetDiskFreeSpaceExW` | `statvfs` | none |
| `program`: a program by name | `NAME` | `NAME.exe`, then `NAME.cmd` | `NAME` | none |
| `random` | `/dev/urandom` | `BCryptGenRandom` | `/dev/urandom` | what the page lends it (`lend_random`: `crypto.getRandomValues`) |
| `clock`: the local date, time and zone | `localtime_r` | `localtime_s` | `localtime_r` | `Date` |
| `words` | Finder, Cmd, Option, this Mac | Explorer, Ctrl, Alt, this PC | file manager, Ctrl, Alt, this computer | the visitor's keys, this computer |

`can(offer)` answers `Ok(())`, or why not in words that fit a tooltip. A
control the platform lacks is off with those words, or is not there.

## Notices (`notice.rs`)

| Rule | How |
|---|---|
| No person's name and no path | `Notice` has two `&'static str`, so nothing made at run time fits. The system sees a number; the key of what it is about stays in the process |
| Asked for on a press alone | `ask()` is for a press. `show()` in a browser that was not asked shows nothing and says so |
| Never a silent failure | `standing()` is `Allowed`, `Unasked`, `Refused` or `Lacking(why)`, and `show()` errs with the reason |
| A press goes somewhere | `pressed()` answers the keys, and `on_press` wakes a loop that sleeps |

macOS gives notifications to a program inside an app's bundle, whatever started
it. `ick.app` holds its own `h2studio` for that
([building.md](../../apps/cli/building.md#ick-in-the-dock)). One run from an
install or build folder has no bundle, and asking macOS for its notification
centre would raise, so `standing()` is `Lacking` there; the Dock icon still
jumps.

## Words (`words.rs`)

Text is written as a Mac says it. `keys("Shift+Cmd+Z")` is `⇧⌘Z` or
`Shift+Ctrl+Z`. `say()` puts a sentence in this platform's words: "this Mac",
"the Finder", "Show in Finder", "the Keychain", and Cmd and Option where they
stand as words. `fixed()` does it for a text of the program's own that is
kept. On a Mac all three hand back what they were given. `this_computer()`,
`secrets()`, `file_manager()` and `command()` are the words alone, for a
sentence that is put together. `vault::add_command()` is the command that
keeps a secret by hand.

| Studio's text | Who says it |
|---|---|
| What a screen draws | the kit (`plain::shown`) |
| A method's description and shapes | the table of methods, as it is made (`MethodTable::extend`, `api/mod.rs`) |
| An answer, an error, a job's line | the line that writes it, with `fixed()` or a word alone |
| A name written into a package ("This Mac" made a voice line) | kept as it is in the file, and said where it is shown |

## Kept apart (`lib.rs`)

`keep_apart()` leaves the rest of the machine alone for the life of the process:
no file or link is opened, nothing is shown in the file manager or as a notice,
and the vault and the clipboard's picture are neither read nor written. `can()`
answers as before, so a control is on where it would be. It is for a test that
presses every control ([ui-hits.md](../../apps/studio/ui-hits.md)).
`turned_away()` hands over what was asked for since and not done, in words
(`open https://...`, `reveal /a/file`), so that the test can tell a press that
opens a link from one that does nothing.

## The machine (`machine.rs`)

`Machine` is plain values, read on the calling thread once a second at most,
with no process and no thread. `None`, `Pressure::Unknown` and `Heat::Unknown` mean the
platform doesn't say, which is never a reason to wait. Memory pressure and
the memory's size come from `mem_watch`; on Windows the pressure is high with
nine tenths of the memory in use. Deciding what to do about a busy
machine belongs to the caller.

## Rules

- Only the platform files, and the few the test
  `the_platforms_are_told_apart_in_their_own_files` names, tell platforms
  apart.
- A call that is safe on one thread only says so: progress, notices and
  `stay_awake` belong to the thread that has the window.
- Studio's own check is `platform_tests` in `crates/apps/studio/src`: a new
  `cfg` for a platform in `ui/`, `app/` or `theme/` fails it, and so does a
  text outside the screens that has a Mac's word and is not said.

## Not verified

- No platform's notices, progress or keep-awake have been seen on a screen.
- Windows, Linux and the browser have been read, not run.
