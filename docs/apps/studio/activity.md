| An Extract run (`App::extract_progress`, [extract.md](extract.md)) | `extract`, `Extracting`, step the tag being written | `n of m tags` |
# Background activity

Status: Built.
Code: `crates/apps/studio/src/app/activity.rs` (`App::activity`), `crates/apps/studio/src/ui/frame/footer.rs` (`draw_slot`), `crates/apps/studio/src/ui/console.rs` (`ConsoleUi::output`). Tests: `ui::frame::footer::tests`, `app::activity::tests`.
Switch: none.

Everything Studio does in the background is one list of tasks,
`App::activity`. The footer's activity element, the Jobs drawer and
`job.list`'s `activity` all read that list, so the three always agree.
A task has a name, a step, an amount, and its Jobs entry when it is one.

## How it works

```text
footer, right end:
 ⚠ package did not open        ×  [▬▬▬───  Reading the disc · ascension  12 of 41 maps  and 2 more]  [Cancel]
 └ unseen error, ERROR_SOFT    └ dismiss   └ SELECT fill, accent bar and share                └ opens only
```

| Producer | Task (`key`, name) | Amount |
|---|---|---|
| A level opening, after 750 ms (`Loads::progress`) | `open`, `Opening <level>`, step the stage | the stages read: the bar fills, no number (design-standards.md, "Editor words") |
| The disc read (`Workspace::extraction`) | `disc`, `Reading the disc`, step the last map | `n of m maps`; none before the plan counts them |
| The tag library's build (`App::index_status`) | `index`, `Building the tag library` | `n of m maps read` |
| The palettes' catalogue (`App::palettes_read`, [level-palettes.md](level-palettes.md)) | `palettes`, `Reading the disc for the palettes`, step the last map | `n of m`; none before the maps are counted |
| A running job (`Jobs::running`) | `job:<id>`, its label, step its last output line | none |
| … a lightmap bake (`App::light_bake_status`) | `<label>: <map>`, step `Baking BSP 2 (1 done) · 12 s`, with `map 2 of 5` in a Generate lightmaps queue | the BSPs done of all, as a share |
| … a content install, an import (`App::content_progress`) | `<label>: <source>`, step the installer's line | the installer's gauge |
| … a package build (`build-project`, `check-package`) | its label and last line | none |
| A Campaign Evolved import | `import:<id>`, `Importing <level>`, step the stage | stages done of 5 |
| A device build (`DeviceBuild`) | `device`, `Device <action> (<target>)`, step its last line | none |
| A window capture past 750 ms (`WindowCapture::running_for`) | `capture`, `Capturing the window` | none |
| An AI job (`ai::Hub::jobs`) | `ai:<id>`, `Generating <kind>`, step its note | its progress once above 0 |

An amount is a share (`42%`), a count (`3 of 41 maps`), steps (the bar
only) or unknown. Unknown draws an indeterminate bar: an accent segment
sweeping the track (`drawer::bar`).

### The footer's status slot

`draw_slot` fills the slot from its right edge leftwards:

1. **Cancel** for a level opening (a close tool where the slot is short).
2. The activity element: the lead task (the opening first, then the list's
   order) in the select fill with the accent bar, `name · step`, the share
   or count in the accent and `and n more`. What does not fit goes first
   the line (cut at its end), then `and n more`, then the share; the bar
   stays. A click opens Jobs at the lead task (`Jobs::focus`), or the
   [Imports page](imports.md) when the lead is a conversion: a content
   install or a Campaign Evolved import (`App::imports_task`), or the
   [Extract page](extract.md) when the lead is an Extract run. Hovering
   it lists every task with its own bar and where the click goes.
3. An error nobody has seen (`App::unseen_error`): the error fill, the
   error glyph, the line and a ×. It stays until a click opens the
   Console, the × or **Dismiss** in its context menu clears it, or the
   Console is in front (`App::error_seen`). The same error logged again
   shows again.
4. A quiet line in the room left: a recent message (`App::status_bar`,
   a click opens the Console) or the pointer's hint, in the faint ink
   with no glyph or fill. With no room it is not drawn; it never takes
   the work's or the error's place.

The tabs go compact earlier while work runs (`WORK_RESERVE`, 240 pt)
so the element has room.

### The Jobs drawer

The head counts every task running. Tasks with no Jobs entry are rows
under **Running in ick** above the jobs (`jobs::task_row`), each with
its amount at the right and its bar along its foot. Picking one shows its
name, step, a pane-wide bar and, for an opening, **Cancel**
(`jobs::task_view`). A running job's row fills its foot bar to its share
and names its step on hover; one with no share sweeps.

## Interfaces

`job.list` answers `activity`: `[{key, name, step, share, done, total,
text, job}]`. `share` is 0 to 1, or null for work with no fraction;
`done` and `total` are set for counted or stepped work; `text` is what
the footer shows (`42%`, `3 of 41 maps`); `job` is the Jobs id or null.

## Rules and limits

- `App::activity` only reads: it starts and polls nothing.
- An opening and a capture show only past 750 ms, so a quick one never
  flashes.

## Evidence

| Check | Source |
|---|---|
| **Test**. Running work shows over a hint; the hint takes only the room left. | `running_work_shows_over_a_hint_and_the_hint_takes_only_the_room_left` |
| **Test**. Several tasks lead with the first and say `and 2 more`. | `several_tasks_lead_with_the_first_and_count_the_rest` |
| **Test**. A task with no fraction draws an indeterminate bar. | `a_task_with_no_fraction_gets_an_indeterminate_bar` |
| **Test**. An error stays beside the work until seen or dismissed. | `an_error_stays_beside_the_work_until_seen_or_dismissed` |
| **Test**. The opening keeps its Cancel on a narrow window. | `the_opening_keeps_its_cancel_in_the_slot_even_on_a_narrow_window` |
| **Test**. A running job is a task with its id. | `an_idle_studio_runs_nothing_and_a_running_job_is_a_task` |

## Not verified

The look in a window (fills, the sweep, the hover list) needs a windowed run.

## Related

- [Console and Jobs](studio-console.md)
- [Design standards](design-standards.md#drawer-panels)
- [Studio content and workspace controls](frame-content.md#drawer)
