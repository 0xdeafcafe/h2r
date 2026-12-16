# Studio Home

Status: Built. Halo 3 levels open once installed, as the tag store builds them. Games lists retail Halo PC and Halo 2 Vista files without offering to open them. Headless tests cover the picker's empty state and Continue's way back after a failed open.
Code: `crates/apps/studio/src/ui/workspace/get_started.rs` (Home), `theme/welcome.rs` (its hero, cards, posters, tiles and headings), `ui/controls/page.rs` (`notice`, `repair_band`), `app/home_attention.rs` (problems and repairs), `ui/workspace.rs` (`first_start`), `ui/chain_row.rs` (the level picker and its empty state), `app/restore.rs` (the held session, `App::continue_check`, `App::continue_session`, `App::settle_continue`), `app/level_catalog.rs` (`App::content_summary`), `ui/workspace/devices.rs` and `devices/found.rs` (Devices), `device_discovery.rs` (the device and content lookup), `device_build.rs` (the recipe and its carry step), `ui/games_page.rs` (the Games page), `app/content_library.rs` (the tabs' cards), `app/content_sources.rs` (the scan worker, `App::open_content`), `app/jobs/install.rs` (the install job), `crates/apps/ark-install` (the installer). Tests: `headless/frame_sidebar_shots.rs`, `app/home_attention.rs`, `theme/welcome.rs`, `app/restore.rs`, `app/level_catalog_tests.rs` (`home_counts_…`), `ui/workspace.rs` (`home_…`, `open_level_is_the_level_picker_…`, `home_shows_the_disc_folder_by_game`, `the_games_page_rows_show_each_package_list`, `headless/games_tab_shots.rs`), `app/content_library_tests.rs`, `api/tests/gate1_tests.rs`, `api/tests/content_tests.rs`, `device_discovery_tests.rs`, `api/tests/jobs_tests.rs` (`device_build_resolves_destinations_and_carries_imports_from_the_last_lookup`).
Switch: `H2_DISC` names the disc folder (its folder when it names a file), else the checkout's `disc/`.

## Home

Home is pinned first in the strip (`LinkPage::Home`, key `home`).
It opens in front on an ordinary launch and when the last other page
closes. Cmd+W, Close others and middle-click leave Home in the strip.
**Go → Home** (Cmd+1) brings it forward without closing any work.

The [tag library sidebar](frame.md#the-tag-library-sidebar) on the left
offers **Set up tag library** when needed. The page is one
column, centred, as wide as the work area less 24 pt each side and at
most 1400 pt (`theme::welcome::HOME_MAX_W`).

```text
 ick  │  HALO 2 EDITING KIT
 [====------] Opening ascension (4.2 s): the structure            Cancel
 ┃ⓘ Studio did not close properly last time                  [Start safe]
 ┃  Nothing was reopened and no game started. Continue shows ...
 NEEDS ATTENTION ────────────────────────────────────────────────────────
 ┃ Halo 3 disc: 3 maps could not be converted              [Open Imports]
 ┃◉ 2 sources available to convert                         [View in Games]
 ┃  Custom Edition, Halo 3 disc
 ┏━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
 ┃ (the level's picture, full bleed, under a scrim dark at the left)    ┃
 ┃ CONTINUE · HALO 2 · MULTIPLAYER                  ┌─────────────────┐ ┃
 ┃ Ascension                                        │ the picture,    │ ┃
 ┃ A sky bridge ... (its own description)           │ framed, 16:10   │ ┃
 ┃ halo2.iso · Scenario · 2 level tabs · layout     │                 │ ┃
 ┃ ✓ Checked: everything it reopens is there.       └─────────────────┘ ┃
 ┃ [ Continue ]  Forget  Return to editor                               ┃
 ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
 RECENT LEVELS ──────────────────────────────────────────── More levels…
 ┌──────────┐ ┌──────────┐ ┌──────────┐ ┌──────────┐ ┌──────────┐
 │ picture  │ │░poster░◇░│ │ picture  │ │░poster░◇░│ │ picture  │
 │   2h ago │ │Hang 'Em  │ │ Open now │ │Blood     │ │yesterday │
 │          │ │High      │ │          │ │Gulch     │ │          │
 │Lockout   │ │Hang 'Em H│ │Ascension │ │Blood Gulc│ │Midship   │
 │Halo 2 · …│ │Halo 1 · …│ │Halo 2 · …│ │Halo 1 · …│ │Halo 2 · …│
 └──────────┘ └──────────┘ └──────────┘ └──────────┘ └──────────┘
 START ─────────────────────────────────────────────────────────────────
 ┌[▣] Open level   ›┐ ┌[▣] New scenario ›┐ ┌[▣] Devices      ›┐ ┌[▣] Packages  ›┐
 │Pick a level from │ │Name a scenario,  │ │Build, install and│ │Packages, pat… │
 └──────────────────┘ └──────────────────┘ └──────────────────┘ └───────────────┘
 ┌[▣] Game content ›┐ ┌[▣] Games       ›┐
 └──────────────────┘ └──────────────────┘
```

| Part | Does |
|---|---|
| Heading | The ick wordmark and, when it fits, “Halo 2 Editing Kit”. The icon’s Cortana portrait appears beside the name when the banner has a level picture or is under 640 pt wide. Otherwise she appears in the banner. The bundled still needs no disc or open level |
| Opening | An open in flight past 750 ms: its bar, the level, the time and the stage it waits on, and **Cancel**. It stays until the open ends |
| Safe start | After a run that did not end: a calm blue band (`controls::notice`) saying Studio did not close properly, with **Start safe** at its right. With no session left it says so and withdraws the offer |
| [Needs attention](#needs-attention) | One line per current problem, with a repair button. Hidden when there are no problems |
| Unsaved text | Strings a run that did not end left unsaved, apart from Continue: a band, then each with its text, map, language, key, package and when it changed, with **Restore** and **Discard**, and **Restore all** and **Discard all** for more than one ([Recover unsaved text](#recover-unsaved-text)) |
| Install state | `App::content_summary` (`StartState`) reports a scan, an empty install or an install in progress. Home names and counts sources available for a first conversion. **View in Games** lists just those sources with the first selected. **Show all sources** restores the full list |
| Hero | One of three, each with one primary action. **Continue** while a session is held (below). **Return to editor** (`workspace-resume`) when Home is shown over an open level: that level, and "Your tabs and edits are as you left them". Else the welcome. With a level opened before, it picks up the last one over its picture ("Pick up Beaver Creek", "Or open another level ..."): **Open <level>** (`get-started-pick-up`) opens it, **Open level** beside it. With none, it says what the install needs next alongside Cortana or over the compact Halo 2 poster, and **Open level** is its action |
| Hero look | The level's picture full bleed, cropped to fill (`welcome::cover`), a step darker and softened across 16 pt so a small picture shows no pixels (`welcome::backdrop`, `HERO_BACKDROP`, `HERO_BLUR`), under a scrim dark where the words are (`HERO_SCRIM`); on a hero 720 pt or wider the picture again, framed at the right. Without a picture, Cortana leans down from the top of a dark blue banner at 640 pt and up. A narrower banner uses the poster. A 3 pt rail in the banner’s accent at the left, an eyebrow of tracked capitals (`Continue · Halo 2 · Multiplayer`), the name in SemiBold 34, the game's description of the level, then the status lines and the actions. Its height is 22 % of its width between 196 and 260 pt, growing on a tall page (`welcome::tallness`, 720 to 1000 pt) to 26 % and 340 pt, or what its words need; the framed picture never makes it taller |
| **Open level** | The one level picker (the bar's, `shell.dialog {id: "scenarios"}`). It imports sources and opens levels. Campaign Evolved IoStore levels open their read-only inventory (`campaign-evolved-view`). With nothing to list, its empty state takes a path, or **Choose disc or map…** (which has the focus as the picker opens) and **Choose maps folder…** side by side. A typed path is checked before it opens (`chain_row::source_problem`: not found, or not a disc image or map); a path that does not open stays in the field with why under it, and the picker stays open (`App::take_source_outcome`). It is in the welcome hero, else the first start tile; one `get-started-open` is drawn either way |
| **New scenario** | The New scenario dialog |
| **Continue** | The session the last run left, held, not applied. The hero names the level (its game's name, else the level, package or tool), the source, tool and level tabs, and its check (`App::continue_check`). "Checked" is said only when the level is found: in the open source, the Map Pack, the tag store, or the saved folder's or loose map's own list of maps (`LevelCheck::Found`). A disc image that is not open, or a folder that does not list it, gives "Found its folder; <level> is checked when it opens" (`LevelCheck::Unchecked`, `ContinuePlan::check_line`); the open then checks it and a level that does not land brings Home back with why. Blockers carry a red glyph, a failed Continue an amber one |
| Recent levels | The levels last opened (`app::tags_side::resolve`) as a gallery: cards at least 184 pt wide, up to six a row, 12 pt apart, in whole rows only: one row when they fill it, else at most two full rows (`welcome::whole_rows`), never a card alone. **More levels…** (`get-started-more-levels`) at the heading's end opens the level picker. A menu or shared map goes by its own name (`mainmenu` is **Main menu**, `map_cards::shared_map_name`), on the card and in the picker. Each is a 16:9 picture over its name and `game · file` line, with when it was opened on a pill (**Open now**, and an accent border, for the open level); the tooltip has its description. A level with no picture gets a poster, the one placeholder the Open level picker and the Games page draw too (`welcome::poster`, `poster_of`) |
| Poster | A designed stand-in, never a lone glyph: a wash from its tone's lit top to its deep foot, a sheen, a ring's arc on its horizon, the level kind's glyph faint at the top right and its name in SemiBold 20 at the foot. The tone is its game and mode (`welcome::POSTER_*`): Halo 2 blue and bronze, Halo 1 teal and olive, Halo 3 violet and rose, campaign and multiplayer; slate for anything else |
| Start | Tiles, at least 184 pt wide, up to six a row (one row at 1400 pt) and the rows as even as they fall (`welcome::balanced`): **Open level** (unless the hero holds it), **New scenario**, **Devices**, **Packages** (packages, patches and their load order), **Game content** (the game types, scripts, variants, map variants and films), **Games** (the Games page below). Each is one raised target: an icon badge in its accent, its title, a chevron, what it opens under them, and a wash of the accent at its top left |

### Needs attention

Home reads the same reports and checks as the pages that can put things
right (`App::home_attention`). A source with a conversion report gets
one row even if its installation also failed. Levels awaiting their first
conversion and expected losses do not count as errors.

| Problem | Where it comes from | Action |
|---|---|---|
| A map failed to convert, has errors or has refused tags | The [Imports](imports.md) report, grouped by source | **Open Imports** selects the game and the most serious affected map, clears the search and shows problems only |
| An installation failed | The last install result | **Retry** selects the source in Games and starts the install again |
| Studio could not check an installation | The Games source check | **Retry** selects the source in Games and repeats the check. **Install** is a separate action in Games |
| An installation is out of date | The Games source check | **Update** selects the source in Games and installs the update |
| The disc folder is missing or unreadable | The folder scan | **Choose folder…** opens the same picker as Games |
| A package check failed | Current package errors in Problems | **Open package** shows the package and selects the affected item when the check names one |
| A rules script has errors | The editor's analysis of the current text | **Open script** goes to the first error |

If several discs have the same kind, the row includes the path within
the disc folder. **Retry** and **Update** wait until the current install
finishes.

Home keeps its usual tab mark. The rows disappear as the checks clear.
Job history stays in Jobs. Agents can read the same list with
[`get_started.read`](agent-api/agent-api.md#get_startedread-and-get_startedcontinue).

### Continue

| Check | Result |
|---|---|
| The source is gone, the level is not in the open source or the tag store, the package is not in the data folder, the file is not a session | A blocker: **Continue** is off with why, and nothing applies |
| An unknown tool, an unreadable navigation history, a cinematic draft no longer saved, the game's own window | Left out and named; the rest applies |

Continue never starts the game or reopens its window. The session stays
held, and on disk, until its level lands. A level that does not land
brings Home back with why (`App::settle_continue`, each frame),
so Continue can be tried again.

**Forget** drops the held session.
Opening anything else makes that the session saved at the next close.

### Recover unsaved text

A window run journals its unsaved string drafts as they change to
`<data>/studio/drafts.json` (`app/draft_journal.rs`,
`StringDrafts::persist`): each with its map, package, language, key, text
and when it changed. The workspace session is written only at a clean
close, so the journal is what carries typed text past a crash.

| Step | Result |
|---|---|
| Next run starts (`App::begin_run`) | A journal with drafts is set aside as `<data>/studio/recovered/drafts-<newest change>.json`; an empty one is removed. This run journals afresh |
| Home | Lists every set-aside draft, newest first, apart from Continue |
| **Restore** | Puts the draft back among the unsaved strings with its own time (`App::settle_recovered`). Nothing is written to a package until it is saved |
| **Discard** | Drops it |
| Either | Takes it out of its file; the file goes with its last draft. A draft left unanswered is offered again at the next start |

A second Studio on the same data folder (its run marker alive) neither
sets the journal aside nor journals.

A start that names what to show (`--map`, `--disc`, `--tool`, ...) opens that page
in front of Home. A restart's `--restore` applies at once. Agents read the
page with `get_started.read` and run Continue with `get_started.continue`
([agent API](agent-api/agent-api.md#get_startedread-and-get_startedcontinue)).
The safe start and saving are in [frame.md](frame.md#the-session-and-a-safe-start).

**Go → Home** (Cmd+1) brings Home back while the map and its edits
stay open. Imported levels reopen from their tag store, using the disc
only for shared data. A loose map of the same name keeps its own source.

### Device builds

**Devices** in the global bar opens the Devices page from anywhere in
Studio: a page of the strip of its own, one of it, over whatever was in
front ([frame.md](frame.md#pages-and-focus)). You can also use **Home →
Devices**, **File → Device builds**, **Quest builds** in VR status
or `shell.open {page: "devices"}`. The document that was in front keeps
its unsaved edits, and its tab brings it back.

The page takes the whole work area: the device list at the left, the
selected device's steps beside it (`ui/workspace/devices.rs`).

```text
 Devices          [Refresh] │ iPhone & iPad   iOS · iPadOS · builds H2iOS.app · Built 2 h ago
 ────────────────────────── │ Destination [Pocket · iPhone 18.0 ▾] Enter manually (Pocket · connected)
  Apple                     │  Steps ──────────────────────────────────── Next: Install
▌[▭] iPhone & iPad ● Install│  ▸ ✓ Setup                          Xcode.app found   [Set up Xcode tools]
     Pocket · Built 2 h ago │  ▾ ◎ Content          Halo 2 · Map Pack · 2 custom maps · Bundled
 [▭] Apple TV         Build │      Halo 2    [disc/halo2.iso      ] (Default · 4.2 GB) Choose… Clear
     Not found · Not built  │  ▸ ✓ Build                            Built 2 h ago   [Build unsigned app]
  Meta Quest                │  ▸ ⛁ Install  Next           Not installed from ick   [Build, install and launch]
  …                         │  ▸ ▶ Run                         Launches the app   [Launch installed app]
                            │  More ─────────────────────────────────────────────────────
                            │  ▸ ⌨ Debug           Launch the app with its console   [Launch with console]
```

| Part | What it shows |
|---|---|
| Device list (`devices/rail.rs`) | Each device under its vendor's mark: its portrait, its name, the connection dot, the next step in the accent (faint while the device is not there), and under the name whether it is connected and what is on it. A running job sweeps a bar along its row's foot. Hover over a vendor's mark for its owner and icon credit ([Studio device marks](../../../THIRD_PARTIES.md#studio-device-marks)) |
| Connection (`devices/status.rs`, `link`) | Apple: the device the last look found and its state, **Not found**, or why it cannot take a job (**not paired**). Quest: **USB headset · not listed**. Xbox: the console address, or **No console address** |
| What is on it | **Installed 2 h ago · 1a2b3c4** for an install from this Studio this session, with **behind** when the checkout has moved on since; else the build output's age (**Built 2 h ago**, **older than the checkout** when it predates the checkout's last commit); else **Not built**. Studio does not read what another tool put on the device |
| Header | The device, what it builds and what is on it; the output path and the checkout on hover. **Destination** under it |
| Steps | **Setup**, **Content**, **Build**, **Install**, **Run**: a row each with its state at the right and its one button. The next step's button is the primary and its row says **Next**. A click on a row folds its details: the step's settings, why its button is off, **Show command**, and the job's log |
| More | **Debug**, **Data** (Apple and Quest) and **Reload** (Apple and Xbox), rows in the same shape with a secondary button |

The next step goes in order: **Setup** while its tools are missing, then
**Content** while the Halo 2 disc is missing, then **Run** when this
session's install is current, else **Install** when the device is there,
else **Build** when there is no current build. A step that cannot start
yet stands open and says why.

| Step | State | Details |
|---|---|---|
| Setup | Xcode (`xcode-select -p` names an Xcode app) or the Android SDK (`adb` under `ANDROID_HOME`, `~/Library/Android/sdk` or `PATH`) found or missing, read when the page opens and after each job. Xbox has no setup recipe | What the recipe sets up and what it may ask |
| Content | The sources going and the packaging, or **Halo 2 disc missing** | The source rows, the packaging choice and the detected content (below) |
| Build | The build output's age against the checkout's last commit (`device_build::head`) | The output path and the signing controls |
| Install | This session's install, its commit and whether it is current (`DeviceBuild::done`) | What the install needs on the device and the signing in use, with **Change signing** |
| Run | This session's last launch | |

**Show command** unfolds the exact root command in the code face on one
line that scrolls sideways, never wrapped, with **Copy command**. Studio
runs the [root command](../cli/building.md) in the local checkout. Only a
step's button starts a job. On macOS Studio uses Homebrew to install
`just` if needed.

While a job runs, its row says **Running 1:23** with a
**Cancel** button and the footer's activity shows it
([activity.md](activity.md)); every other button is off with why. You can
pick another device meanwhile.

| Target | Content | Device |
|---|---|---|
| iPhone & iPad | All maps from the Halo 2 disc and the Multiplayer Map Pack when present | Paired name or UDID |
| Apple TV | Same as iPhone & iPad | Paired name or UDID |
| Quest | Local game on a room-anchored screen | ADB serial |
| Quest viewer | Stereo stream from the Mac, no game disc on the headset | ADB serial |
| [Xbox](../uwp-host/xbox.md) | Full disc and the Map Pack when present | Console IP address or `H2_XBOX` |

**Destination**, under the device's name, picks from the devices Studio found, without typing, and its chip says the connection:

| Source | Listed as |
|---|---|
| `xcrun devicectl list devices` | Paired iPhones, iPads and Apple TVs. A pick fills the destination with the UDID, which stays the same across renames and refreshes. |
| `xcrun simctl list devices` | Simulators, greyed: the Apple recipes build for device hardware and `h2_device` (`scripts/just.sh`) skips simulated devices (`Target::takes_simulator`). |
| `H2_XBOX` | The Xbox console Studio was started with. The address field stays in view for another console. |

A device that cannot take the job is greyed with why: not paired, unavailable
(locked or off the network), a simulator, or hardware no recipe builds for.
**Refresh**, at the head of the device list, looks again on a worker
thread, so the page never waits. For Apple, **Enter manually** shows the
typed fallback. Quest headsets are not listed; their serial field stays
in view.

Before a job starts, the destination is checked against the last look the
way the recipe checks it (`device_discovery::destination`):

| Destination | Result |
|---|---|
| Blank, one available device | `device=` is that device's UDID. |
| Blank, two or more available | Refused: pick one. |
| A name, identifier or UDID of an available device | `device=` is its UDID. |
| Unavailable now, or not in the last look (stale) | Refused with why. Refresh, or pick another. |
| devicectl did not answer | Sent as typed. |

The **Content** step (`devices/content.rs`) holds what goes on the device:

| Part | What it shows |
|---|---|
| Sources | **Halo 2** (required), **Map Pack**, **Halo 1** and **Halo 3**, a row each: the path, a chip (**Found · 4.2 GB**, **Default · 4.2 GB** for a blank Halo 2 with `disc/halo2.iso` there, **Auto** for a blank Map Pack, **Off**, **Not included**, **Missing**), **Choose…** and **Clear** |
| Packaging | Apple only: **Bundled** or **ISO in Files** (**Separate ISO** on Apple TV), with a sentence on what the choice means |
| Detected content | What the last look found under one head with its count and total size, in folded groups: **Disc images**, **Halo 1 levels**, **Halo 3 levels**, **Custom maps**, a group per map mode (**Firefight kits**, **… variants**, by `[package] mode`) and **Content packages**. A group's row has its count and size; open, its rows give each name bright and its size or why dim. Content hashes leave the names (`status::readable`) and go to the row's tooltip with the files and path |

The look arrives under the sources, which stay put. Detected content
lists the Halo 2, Map Pack, Halo 1 and Halo 3 disc images in the disc
folder; picking one fills its source. Halo 1 and Halo 3
levels already imported into the tag store are carried by **Carry imported
levels** (`Options::carry` in `device_build.rs`): it fills a blank `halo1=`
or `halo3=` with the disc image the store's `sources.txt` names, found in
the disc folder, and the recipe's pack step (`ship/platform/pack-content.sh`)
imports them again for the device. The device takes only a fresh import
(`crates/apps/h2host/src/maps/imports.rs`), never a copy of this Mac's
store.

Custom maps, the packages Studio made (File > New scenario, block-out
builds) or imported under `<data>/maps`, are picked by clicking their
rows (`device_discovery::custom_map`); a picked row is selected with a
tick. A row says its size and lightmap bundles; its tooltip lists what goes:

| Goes to the device | Stays on the Mac |
|---|---|
| `manifest.toml` and every file it names (the map or its layers, variants, Forge files, the preview image) | Studio's receipt, `report.json` and `sources/` |
| the newest `.h2lm` bundle of each BSP in `<data>/lightmaps/<map>-bsp<N>` | older bundles |

The picks go to the recipe as `custom=` (package names) and `customdata=`
(this data root), checked against the last look first
(`device_discovery::custom_picks`):

| Pick | Result |
|---|---|
| Listed, every named file there and matching its manifest's hash | Sent. |
| Listed with why: stale (a file changed since its manifest was written), a named file missing, no `manifest.toml`, a manifest that does not read | Refused with that why. Build or save the map again in Studio, then Refresh. |
| Not in the last look | Refused as missing. |

The picks the last look does not offer, listed with why or not at all
(`device_discovery::missing_picks`), are named above the content list
whatever the look found, even nothing. **Remove missing map** drops them,
there and beside the refusal, and **Clear selection** drops every pick.

The pack step and the device check the same again, so a map changed after
the look still stops the build. Levels whose disc image is not in the disc
folder, folders of maps, loose `.map` files and content packages
(`<data>/packages`) are listed with why they stay on the Mac. A Separate
ISO build carries no levels or custom maps; use Data after installing.
When the look finds no custom map, Content says what makes one
(a map package from **New scenario** or a block-out build, then
**Refresh**) with a **New scenario…** button.
The same data is
[`devices.list`](agent-api/agent-api-workspace.md#deviceslist).

Choose disc images or type their paths. Blank fields use the root
recipe defaults for Halo 2 and the Map Pack, including `disc/halo2.iso`
and optional `disc/mappack.iso`. Enter `off` to omit the Map Pack.

**Halo 1** and **Halo 3** take optional, absolute ISO paths. The device
packer imports Halo 1 levels, Halo 3 multiplayer maps and experimental
Halo 3 campaign missions for the Halo 2
engine. Conversion and installation need space for the generated store
and a second copy on the device. With **ISO in Files** or **Separate ISO**
the extra sources stay listed, marked **Sent with Data after installing**.

With one matching paired Apple device or one USB headset, leave **Device**
blank. To target an iPad when an iPhone is also connected, enter the iPad's
name or UDID. The two Quest apps share the headset selection.
For Xbox, set up Device Portal in Developer Mode.

| Step or action | Result |
|---|---|
| Setup | Checks Xcode or Android tooling and installs missing components. Follow any sign-in, license or first-launch prompts locally. |
| Build | Creates an Apple app, a Quest APK or a signed Xbox MSIX. No device needed. |
| Install | Builds, signs, installs and launches. Choose an Apple team or use the project team. Allow USB debugging on Quest. Keep the headset awake while Standalone checks for a first frame. |
| Run | Launches the installed app without rebuilding. |
| Debug | Launches the installed Apple app with its console. On Quest, open the app first to follow its logs. Xbox reads the package, startup report and available runtime diagnostics. |
| Data | Stages Apple disc images and maps for an external build, or copies the standalone Quest pack. The installed app stays in place. |
| Reload | Sends a UI screen to a running Apple or Xbox development build. The change appears the next time the screen opens. |

**Apple signing.** Choose an Apple Development identity’s team, use the
Xcode project team for installation, or enter a team ID. **Refresh**
reads the public signing metadata again. A build without a selected
team is unsigned. Xcode handles provisioning for signed builds.

**Xbox signing.** Use the default signing location or pick an empty
directory outside Git to generate a development certificate. Select the
same folder for updates. Studio never needs the private key text.

**Android signing.** Quest APKs are signed with this Mac's Android debug
key, `~/.android/debug.keystore`, and the Build step shows the start of
its SHA-256. A headset keeps H2 Standalone's saves only for updates signed
with the key that installed it (`device_build::android_key`). To build
updates on another Mac, **Export key** there and **Import key** here.

The export copies the key to a file outside Git. **Import key** checks
that the file opens as a debug key and asks **Replace key** before it takes
the place of this Mac's, which is kept beside it as `debug.keystore.backup`.
Other Android debug apps on this Mac that the previous key signed then
need installing again. When an install is refused with
`INSTALL_FAILED_UPDATE_INCOMPATIBLE`, the app on the device was signed with

An agent asks the same way with `device.signing`: the call puts the
export or the import in the Review panel, and its **Accept** there does
what these buttons do
([Device builds](agent-api/agent-api-workspace.md#devicesigning)).

Apple builds default to **Bundled**. For a smaller app, choose **ISO in
Files** on iPhone or iPad, or **Separate ISO** on Apple TV. Both use
`maps=external` and need the game disc to generate code. **Install**
launches the app without transferring the images.

Close the app, open **Data** under **More** and send the game disc, the optional Map
Pack and the custom maps picked. On iPhone and iPad you can also open the
ISO from Files.

Data copies files into the app's Incoming folder
(`ship/platform/apple/data.sh`), which only an external build reads: a
Bundled app reads its own bundle and skips Incoming
(`crates/apps/h2host/src/layout.rs`). Studio checks the mode before it
sends (`device_build::data_refusal`):

| Installed app | Data |
|---|---|
| Installed by this Studio (a successful **Install** to that device) | Uses the mode it was built with. |
| Not installed from here | Asks **How was the installed app built?** (**Not sure**, **Bundled**, **ISO in Files** or **Separate ISO**). Off until answered. |
| Bundled | Off: the app ignores transferred files. **Install with these maps** opens the **Install** step with **Bundled** packaging and the disc and maps picked kept. |
| External | Shows what it sends and the total, each part with its size (`device_build::payload`); a part sized only by the pack step (an auto-detected Map Pack, imported levels) makes the total "at least". |

A finished transfer reads **Staged on the device**: the files are in
Incoming, and the app accepts them only when it next opens. Choose
**Run**, then look for the maps in the game; **Debug** shows the app's
console.

On **Quest**, close H2 Standalone and use **Data** to copy the existing
pack over USB. Use the pack built with the installed APK. To change the
disc, choose **Install** to rebuild and send both together.

To try a UI edit without restarting, save the screen, open **Reload**
under **More** and use **Screen** to pick its `.yaml` file from `content/ui/screens/`.
Choose **Reload screen**, then reopen that screen in the game. Xbox
requires a running [agent](../uwp-host/xbox.md#remote-control) with
`agent-on` enabled on a trusted network.

The Devices badge and the footer's activity show job status while you
edit. The running step's details show the elapsed time, **Copy log** with
its command and last 200 lines, and the log; **Cancel** is on its row.
**Reveal build** shows the local output after a successful Build or
Install. A step that failed stands open on its log.

| Widget id | What it is |
|---|---|
| `{device}###device-target-{i}` | A device row, 0 to 4 in the list's order |
| `{Step}###device-step-{setup,content,build,install,run}` | A step's row; a click folds its details |
| `{Tool}###device-tool-{debug,data,reload}` | A row under More |
| `###device-start-{action}` | A step's or tool's button (`Action::name`) |
| `###device-cancel` | Cancel on the running row |
| `##device-iso`, `##device-mappack`, `##device-halo1`, `##device-halo3`, `##device-screen` | The source fields; `###…-browse` and `###…-clear` their buttons |
| `###device-content-{0,1}` | Bundled, ISO in Files |
| `##device-pick`, `###device-manual`, `##device-destination` | The Apple device menu, Enter manually and the typed destination |
| `###device-group-{key}`, `###device-found-{i}`, `###device-custom-{i}` | Detected content groups and rows |
| `###device-command-{action}-copy` | Copy command under Show command |
| `###device-key-export`, `###device-key-import`, `###device-key-replace-yes`, `###device-key-replace-no` | Export key and Import key under Build's Android signing, and Replace key and Cancel in the dialog that asks before a key replaces this Mac's |

`shell.menu {"item":"device-builds"}` opens the page in the window.
[`device.build`](agent-api/agent-api-workspace.md#device-builds) controls
the same job from the Studio agent API, and
[`device.signing`](agent-api/agent-api-workspace.md#devicesigning) reports
the Android debug key.

## The Games page

**Games** is a tab of its own (`LinkPage::Games`, key `games`, body id
`page:games`, drawn by `ui/games_page.rs`). It opens from the Games tile on Home, **File > Sources > Games**, the Imports page's **Open
Games** and `shell.open {"page":"games"}`. Opening a level leaves Games
in the strip beside Home. Cmd+W closes Games while it is in front.

Everything ick can open, as a source list on the left and the picked
source on the right (`app::content_library`, `app::content_sources`).

```text
 Games                                  [ Search ] Change... Rescan
 ~/disc
 +------------------+ +------------------------------------------+
 | Disc folder      | | Halo 2 (Xbox disc)  4.1 GB · 33 maps     |
 | > Halo 2   [ok]  | | [Installed]                              |
 |   Map Pack [old] | | [ Lockout ] [ Ascension ] [ Midship ] .. |
 |   Vista    [new] | |                                          |
 | Halo 1           | |                                          |
 |   CE       [new] | |                                          |
 | Halo 3     [new] | |                                          |
 | Packages         | |                                          |
 |   Mine · 3       | |                                          |
 |   Downloaded · 1 | |                                          |
 |   Converted · 2  | |                                          |
 |   Unread files   | |                                          |
 +------------------+ +------------------------------------------+
```

| Part | Shows |
|---|---|
| Head | the title, the disc folder path as its subtitle, the search, **Change...** (a folder picker; its tooltip has the full path) and **Rescan** |
| Source list | 260 pt wide (220 under 760 pt of page). The disc folder's sources appear by game (Halo 2, Halo 1, Halo 3), with folder or disc names beside repeated names and a state mark on each row, then **My content**, **Downloaded**, **Converted from Halo 1** and **Unread files**. When only unread files exist, their row stands alone |
| Default pick | Keep the last pick while it is listed. Otherwise choose the first failed source, then the first out of date, then the first new, then the first row. A folder with no sources or unread files shows its own state |
| Detail | a source: its name, size and map count, its chip (**Installed**, **Out of date**, **Not installed**, **Installing**, **Probe failed**, **Not supported**), **Install**, **Update**, **Retry** or **Cancel**, the install's progress and last error (**Show log** opens the Jobs drawer), **Reveal in Finder**, then its map cards (150 x 30 wells, a picture, the map's name and its Campaign or Multiplayer mode). A package list: its cards, or an empty state (**New scenario** for Mine, what lands there for Downloaded). Unread files: each file and why it was not read |
| Halo 3 | cards read **Install Halo 3 first** while the source is not installed |
| Search | filters every row's cards at once, grouped under the row's name; a typed path that exists gives an **Open <path>** row |
| Disc folder states | **Looking in ...** while scanning, **No disc folder yet** with **Choose folder...**, **Nothing found in ...** |

A map card keeps the map name and file name below its picture. If the
picture is missing, the illustration above them has no lettering.

A card opens its map in the editor (`Action::OpenContent`); a content
package opens the Packages page and a game type script the Game Types
hub. **Install** and **Update** run the installer `h2 import` runs.
After **Probe failed**, **Retry** rescans the disc folder without installing
anything. After **Install failed**, **Retry** repeats the installation.

**File → Imports...** lists Halo 1 and Halo 3 maps with their state,
errors and gaps ([imports.md](imports.md)). Opening a Campaign Evolved
container folder starts a read-only background inventory there.

Keys (the page draws its own focus ring, `theme::key_ring`):

| Key | Does |
|---|---|
| Tab, Shift+Tab | move forwards or backwards through the search, the source list, the detail's action button and the cards, skipping absent controls |
| Up, Down | in the list, the previous or next source; in the cards, a row up or down, across groups by column |
| Left, Right | in the cards, the previous or next card |
| Enter | move from a source to its cards, run the focused button or open the focused card |
| Cmd+F | focus the Games search unless the tag sidebar has the keyboard |
| typing | in the list or cards, jump to the name starting with the typed letters |
| Escape | clear the search first. With an empty search, return from the field, button or cards to the source list |
| Cmd+W | closes the tab |

## How it works

```text
App::poll_content (each frame, content.sources)
   |  first time: spawn "studio-content"
   v
watch(folder, data)                                   worker thread
   |  Snapshot::gather(folder, None), Scan::fingerprint()
   |  differs from the last sent (or asked):
   |     ark_install::Ark::from_snapshot(snapshot, data) -> each kind's Install state
   |  mpsc -> Found { snapshot, states }
   |  wait 5 s, or a Rescan / Folder ask
   v
App::content() -> ui::games_page::draw
```

1. **Scan.** The worker looks at the folder at start and every 5 seconds.
   Only a look whose fingerprint (each source's kind, path, size and
   mtime) differs from the last one sent reaches the UI, with each kind's
   install state read by a dry run of its converter (`Ark::from_snapshot`, the same
   status `h2 import --list` prints). A new ISO, a touched map or a new
   Custom Edition folder shows within the 5 seconds.
2. **Open.** A card is `Action::OpenContent { kind, path, map }`
   (`App::open_content`). The source opens first when it is not the open
   one (`App::open_source`), then the map opens as a pick from the list
   does: a Halo 2 disc or DLC folder's map with `SelectMap`, a Halo 1
   Xbox or Custom Edition map read-only with `SelectHalo1Map`, a Map Pack
   map with `OpenMapPack`, over the folder's Halo 2 disc (opened first
   when no Halo 2 source is open). The level reads on the worker
   ([loading.md](loading.md)).
3. **Install.** **Install** and **Update** are
   `Action::InstallContent(id)`: the background job `install-content`
   (`app/jobs/catalog.rs`) with the source's id. The job runs
   `ark_install::Ark::for_source` with the selected row and its snapshot.
   The installer rechecks the inputs before writing on a
   `studio-install` thread (`app/jobs/install.rs`): the Halo 2 store
   extract for the disc and its DLC, the converters for the Map Pack,
   Halo 1 and Halo 3, then the finishing steps
   ([import](../cli/import.md#discovery-and-execution)). Its events are the job's log lines
   and the row's progress. When it ends the worker looks again, so the
   chip follows.

## Interfaces

| Who | Does |
|---|---|
| `ui::games_page::draw`, `GamesUi` | the head, the source list, the detail and the cards, and the page's keys; its state lives in `Workspace.games` |
| `app::content_library::items`, `matches`, `picture` | a tab's cards, the search, a card's picture; no UI |
| `App::content`, `content_state`, `content_progress`, `content_last_install` | what the page draws |
| `App::set_content_folder`, `content_wait` | look in another folder; block for the first look (the agent API, tests) |
| `App::content_install` | starts `install-content`; refused while another install runs, for an unsupported source, for one up to date, or for one the folder does not hold |
| `content.sources`, `content.list`, `content.install` | the agent API ([The disc folder](agent-api/agent-api-workspace.md#the-disc-folder)) |
| `ark_install::Ark` | the installer shared with `h2 import`. Its converters also run for `h2 package prepare` |

## Rules and limits

- One install at a time. An install cannot be stopped part way: `job.stop`
  on it is refused.
- A source's id is its kind's slug and its path (`ce:/disc/ce`); a kind's
  slug alone names it when the folder holds one source of that kind.
- A Halo 3 level opens from the tag store once installed
  (`app::store_levels`). The agent API opens a level of the tag store as
  the game plays it with `doc.open {"level": "halo3:guardian"}`, and a
  Halo 1 level with `"halo1:a10"` (the card opens Halo 1 in its own
  read-only viewer instead).
- Games shows a file list for retail Halo PC and Halo 2 Vista sources.
  Studio cannot open those maps, so the detail offers no Install button.
  The command line can convert them for the game
  ([vista-import.md](../../formats/map/vista-import.md)).
- The install state is per converter, as `h2 import` reads it: the three
  Halo 1 kinds share one state, and the Halo 2 disc and its DLC share the
  store's ([import](../cli/import.md#discovery-and-execution)).
- Tests read no folder until they name one (`set_content_folder`).

## Not verified

- An install from the page on a full disc folder: the timings, and the
  window staying live through a Halo 1 import. Check by hand.

## Related

- [import](../cli/import.md): the scan, the kinds and the installs.
- [loading.md](loading.md): levels read off the UI thread.
- [studio-console.md](studio-console.md): the background jobs.
- [frame.md](frame.md): the frame Home leads into, the session and the safe start.
