| An Extract run (`App::extract_progress`, [extract.md](extract.md)) | `extract`, `Extracting`, step the tag being written | `n of m tags` |
# Background activity

Status: Built.
Code: `crates/apps/studio/src/app/activity.rs` (`App::activity`), `crates/apps/studio/src/ui/shell/foot.rs` (`work_cells`), `crates/apps/studio/src/ui/console.rs` (`ConsoleUi::output`). Tests: `ui::shell::foot::tests`, `app::activity::tests`.
Switch: none.

Everything Studio does in the background is one list of tasks,
`App::activity`. The status bar's work cell, the Output pane and
`job.list`'s `activity` all read that list, so the three always agree.
A task has a name, a step, an amount, and its Jobs entry when it is one.

## How it works

```text
status bar, after the hint:
 [=== Reading your disc, 12 of 41 levels  and 2 more] [Cancel] [(x) package did not open] [x]
 the lead task, its bar and its amount                         opening   unseen error              dismiss
```

| Producer | Task (`key`, name) | Amount |
|---|---|---|
| A desktop source opening (`App::opening_source`) | `source-open`, `Opening <source>`, step the stage | the preparation steps |
| A level opening, after 750 ms (`Loads::progress`) | `open`, `Opening <level>`, step the stage | the stages read: the bar fills, no number (design-standards.md, "Editor words") |
| The disc read (`Workspace::extraction`) | `disc`, `Reading your disc`, step the last map | `n of m levels`; none before the plan counts them |
| A scan for installed games (`App::content_scanning`) | `games-scan`, `Looking for games` | none |
| The tag library's build (`App::index_status`) | `index`, `Reading your disc`, or `Listing the tags` once the levels are off it. A press on either opens [Getting ready](home.md#getting-ready) | `n of m levels` |
| The palettes' catalogue (`App::palettes_read`, [level-palettes.md](level-palettes.md)) | `palettes`, `Reading the disc for the palettes`, step the last map | `n of m`; none before the maps are counted |
| What else is made of the disc (`ReadyWork::goes_on`, [home.md](home.md#in-the-background)) | `ready`, `Getting ready`, step the kind and what it is at. A press opens the tab. Not there while the work waits or is paused | `n of m`; none before it is counted |
| A level building (`App::new_map_running`), also with its waiting box put away | `new-map`, `Building <title>`, step `Building the map` | none |
| A map being shared (`App::sharing`, [shared-recipes.md](shared-recipes.md)) | `share`, `Sharing <map>`, step what is being built | none |
| A running job (`Jobs::running`) | `job:<id>`, its label, step its last output line | none |
| … a lightmap bake (`App::light_bake_status`) | `<label>: <map>`, step `Baking BSP 2 (1 done) · 12 s`, with `map 2 of 5` in a Generate lightmaps queue | the BSPs done of all, as a share |
| … a content install, an import (`App::content_progress`) | `Converting Halo: Blood Gulch`, the game and the level it is on (`App::converting_words`), step the installer's line | the levels done of all, once there is one |
| … a package build (`build-project`, `check-package`) | its label and last line | none |
| A Campaign Evolved import | `import:<id>`, `Importing <level>`, step the stage | stages done of 5 |

While a source opens, the Open dialog shows its current stage and progress.
**Carry on behind** closes the dialog while opening continues. **Stop** cancels
the read. Both the status bar and Output report the same task.
| A device build (`DeviceBuild`) | `device`, `Device <action> (<target>)`, step its last line | none |
| A package on its way into the level (`Pairing::package_build`) | `package-build`, `Building <package> into <level>, <n> s` | none |
| The game on its way to a device (`Board::runs`, [Devices](design/devices.md#getting-there)) | `on-device:<id>`, `Playing on <name>`, step what is happening. A press opens the page at that device | stages done of 6 |
| A window capture past 750 ms (`WindowCapture::running_for`) | `capture`, `Capturing the window` | none |
| An AI job (`ai::Hub::jobs`) | `ai:<id>`, `Generating <kind>`, step its note | its progress once above 0 |

An amount is a share (`42%`), a count (`3 of 41 maps`), steps (the bar
only) or unknown. Unknown draws an indeterminate bar: an accent segment
sweeping the track (`feedback::progress_at`).

### The status bar's cells

What Play waits for is left out: the status bar's line has it, and the box
beside Play ([frame.md](frame.md#the-play-button)).

`status_bar` (`ui/shell/foot.rs`) puts them in this order, left to right. The
first three are `work_cells` and `error_cells`:

1. The work: the lead task (the opening first, then the list's order),
   `name · step`, its share or count and `and n more`, over a bar. A press
   opens Output at the lead task (`Jobs::focus`), or the
   [Games page](design/games.md) when the lead is a conversion: a content
   install or a Campaign Evolved import (`App::imports_task`), or the
   [Extract page](extract.md) when the lead is an Extract run. The tooltip
   lists every task.
2. **Cancel** for a cancellable lead task. A source or level opening,
   listing games, extracting a disc and converting content each supply
   a tooltip for their Cancel button. `App::cancel_work` routes it to
   the task it describes.
3. An error nobody has seen (`App::footer_error`; one of the open level,
   `App::level_notice`, only on the level and its own pages), in up to 640 points of a
   wide window and 320 of a narrow one (`bar::error_room`). It leaves when a
   press opens the Console, the cross beside it puts it away, the Console is
   in front (`App::error_seen`), a level opens, or after 30 seconds
   (`log::STATUS_ERROR_SECS`). The Console keeps it. The same error logged
   again shows again.

4. The screen's own cells, then the game's ([frame.md](frame.md#the-status-bar)).
5. Last, against the window's edge, Guilty Spark's place
   ([spark.md](spark.md#his-place-in-the-corner)). The others are fitted
   before it.

A quiet line, a recent message (`App::status_bar`) or the pointer's hint, is
the bar's hint at the left and never takes the work's or the error's place.

### The Output pane

The head counts every task running. Tasks with no Jobs entry are rows
under **Running in the window** above **Jobs** (`ui/console/output.rs`), each with
its amount at the right and its bar along its foot. Picking one shows its
name, step, a pane-wide bar and **Cancel** when the task can stop
(`jobs::task_view`). A running job's row fills its foot bar to its share
and names its step on hover; one with no share sweeps.

## Interfaces

`job.list` answers `activity`: `[{key, name, step, share, done, total,
text, job, can_cancel}]`. `share` is 0 to 1, or null for work with no fraction;
`done` and `total` are set for counted or stepped work; `text` is what
the status bar shows (`42%`, `3 of 41 maps`); `job` is the Jobs id or null.

## Rules and limits

- `App::activity` only reads: it starts and polls nothing.
- A cancelled source opening leaves the open source and level available.
- A cancelled game listing leaves the displayed list available. A disc
  extraction or conversion keeps complete maps and files. A full reset
  of an existing tag store completes as one operation once it begins.
- A level opening and a capture show only past 750 ms, so a quick one
  never flashes.

## Evidence

| Check | Source |
|---|---|
| **Test**. Several tasks lead with the first, say `and 2 more`, and an opening has Cancel. | `the_first_task_leads_and_the_rest_are_counted` |
| **Test**. An error stays until it is seen. | `an_error_stays_until_it_is_seen` |
| **Test**. The cells stay in a narrow window and never overlap. | `the_foot_stays_in_the_window` |
| **Test**. A running job is a task with its id. | `an_idle_studio_runs_nothing_and_a_running_job_is_a_task` |

## Not verified

The look in a window (the bar, the sweep) needs a windowed run.

## Related

- [Console and Jobs](studio-console.md)
- [Design standards](design-standards.md#drawer-panels)
- [Studio content and workspace controls](frame-content.md#the-panes-at-the-foot)
