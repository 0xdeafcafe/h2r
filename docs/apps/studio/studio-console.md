# Studio Console

Status: Built. Code: `crates/apps/studio/src/ui/console.rs`, `crates/apps/studio/src/app/jobs.rs`, `crates/apps/cli/build.rs`.
Switch: `decline` (default Studio Cargo feature).

| In the pane | Action |
|---|---|
| Game | Read a HaloScript expression from the connected game. Tab completes a name, arrows choose a match or recall a command, Return sends and Escape dismisses suggestions. **Run** is in the prompt's menu. The game field opens **Running game**. The prompt stays inactive with no game. The game supplies its level's signatures through `hs.builtins` and typed results through `hs.eval`. These read a snapshot. Object, AI and sound calls that require the game engine are refused. History belongs to the game session and level. |
| Terminal | Type a shell command or press Tab to complete an `h2` argument. Commands run in the interactive shell and their output stays in Terminal. The working directory and scrollback survive a switch to another view or scope. |
| Terminal history | Scroll the wheel to read earlier output. Drag over cells to select text. Cmd+C or Ctrl+Shift+C copies the selection, or the viewport when there is no selection. Typing returns to the live prompt. |
| Director | The Console's fourth view: the [Director](director.md) run's state, the Rush account row, pace line, zones, last decisions and meter (no dollars, no tokens), Watch, Policy and Director (on when Rush has a signed-in Claude or Codex, with a picker when both are), Stop and the rating buttons. It reads the run's own state, not the game. |
| Output | Choose **Run a job…** to start a monitored Studio task, even with no history. Work running inside Studio (a level opening, the disc read, the tag library build) is listed under **Running in the window** above **Jobs**, with its progress ([activity.md](activity.md)). The newest job opens by default. **All jobs** filters the list to running or failed jobs. Drag the divider to resize the list. A lighting job shows the steps announced by the baker, with their elapsed times, the available progress and the baker's estimate when it reports one. Return opens a step at its log line. The picture shows the level or a written lightmap. Space changes its size and **Show in Lightmaps** opens the corresponding area. Output lines abbreviate absolute paths to file names. Hover or copy to read the complete line. The form keeps separate inputs for each task. A narrow pane picks the job from a menu among its tools. A failed task shows the reason above its output. Pick a row to follow its output, stop a running job, copy lines or open its saved log. Pending game edits have a pane of their own, **Changes**. |
| Cmd/Ctrl+R | Open **Output** and the job form directly. Mesh edit mode reserves the shortcut for loop cut. Ctrl+R in a focused shell goes to the shell's history search. |
| Problems | Opening a job diagnostic shows **Output** at the requested line. Older lines open from the saved log. A failed lighting bake opens its own job log. |

## How it works

```text
Shell keystrokes --> PTY <--> interactive shell
                      |
                      +--> Terminal Decline --> viewport --> Dear ImGui

Run job / job.start --> job catalogue --> h2 child, Studio operation or install
                                              |
                                      timestamped lines
                                       /      |      \
                               recent log   JSONL   Problems
```

The window owns one shell session for every page. The PTY gives the foreground command its terminal dimensions and carries control keys, including Ctrl+C. Bash, Zsh, Fish and PowerShell use their own line editor with a completion function for `h2`. On Windows the shell is `pwsh` where it is installed, else Windows PowerShell (`console_shell.rs`): `cmd.exe` completes no program's words.

Studio embeds the MIT-licensed Rust core from [Terminal Decline v0.4.0](https://github.com/0xdeafcafe/terminal-decline/releases/tag/v0.4.0). The workspace pins its `vte` fork alongside `term-core`.

The PTY reader feeds byte chunks to `Term::advance` and sends terminal replies back to the foreground program. Dear ImGui draws glyphs, backgrounds, selection and cursor from a reusable viewport snapshot. The core retains up to 2,000 history rows. A selection follows its text into scrollback as new output arrives.

The shell draws in `Fonts::terminal` (`crates/apps/studio/src/theme.rs`): ProggyVector at the text size with Symbols Nerd Font Mono (MIT) merged in for `TERMINAL_SYMBOLS`, which covers Powerline, the Nerd Font private-use blocks, box drawing, block elements, arrows, geometric shapes, miscellaneous symbols and Braille. The font is bundled, cut to those ranges (`crates/apps/studio/assets/fonts/symbols-nerd-subset.ttf`, made as `README-symbols.txt` there says); `H2_TERMINAL_SYMBOLS_FONT` loads another file instead. A cell whose glyph no font has draws one hollow box (two for a wide glyph) rather than a `?`. Nerd Font codepoints above U+FFFF are drawn as that box.

On macOS, Terminal Decline’s `term-keys` encodes keyboard input using the active terminal modes. Other platforms use Studio’s xterm key mapping. Building `studio` with `--no-default-features` selects the `vt100` backend. Both backends use the same PTY, renderer and clipboard shortcuts.

The CLI generates its completion forms from its command declarations and the tools it forwards to. Studio supplies tag names for the active workspace. For example, `h2 complete -- tags project ''` lists the next words after `h2 tags project `. An empty final argument places the cursor after the space.

## Interfaces

| Studio agent method | Request | Result |
|---|---|---|
| `job.list` | `{}` | `catalog` lists the forms with their field names, hints and required fields. `jobs` lists this session's jobs in start order. `activity` lists everything running now, as the status bar and the Output pane show it ([activity.md](activity.md#interfaces)). |
| `job.start` | `{"key":"h2-help"}` or a key with a `params` object | The new job's numeric `id`. Pass each form field as a string; a switch field (`bake-lightmaps`'s `all`) is `"true"` or `"false"`. `bake-lightmaps` is the Light tool's bake ([light-lens.md](light-lens.md#bake)); it needs `map`, and a map that is not custom is refused before any job or log ([light-bake-background.md](light-bake-background.md#which-maps-bake)). `install-content` (`source`: a `content.sources` id) runs `h2 ark`'s installer in Studio on a worker thread (`app/jobs/install.rs`), as Home's Install does ([home.md](home.md)); it cannot be stopped. |
| `job.log` | `{"id":1,"after":0}` | `lines` in sequence order with `seq`, `at` (Unix milliseconds), `stream` and `text`. Pass `next` as the next request's exclusive `after`. |
| `job.stop` | `{"id":1}` | The job ID. Read its state with `job.list`. |
| `problems.list` | `{"source":"build"}` | Job diagnostics have area `jobs`; their `path` is the job's log file. |

## The job's log and its `h2`

| Where | Actions |
|---|---|
| Lines | A click picks a log line, Shift-click or a drag picks a run; a click on the one line picked, or Escape, lets it go. Cmd+C copies the picked lines (all when none), as the pane's one Copy does (**Copy 3 lines** while lines are picked, else **Copy all**), with a "Copied" toast. Each 16 pt line has its time in a column of its own and text coloured by severity; lines touch, so a picked run is one band (`kit::lines`). The app's log, the Console's **Log** view, works the same. |
| The jobs list | Jobs appear newest first, as rows: the state's icon, the name, and the state and elapsed time at the right. |
| The pane's tools | **Stop** and one Copy. The Copy menu's **Log file** offers **Show in Finder** (`Action::RevealPath`, in the words of the platform) and **Copy path** of the job's `log_path`. |
| The Output pane's list, right-click | Open log, Stop while running, Reveal and Copy path. Right-click a line to copy it. |
| The Problems pane, a job's row | A double click, Return or its link goes to the Output pane, at the row's line. **Show in Finder** and **Copy path** are in its menu. |

A child job's first log lines say which `h2` runs it (`using the h2 at <path>`)
and name each dangling `h2` link `launch::locate_h2_from` skipped. Before an
`h2 lighting` command (`bake-lightmaps`, `split-lighting`) starts, Studio runs
that binary's `h2 lighting --help` (at most 5 s, cached per path and
modification time, `app/jobs/h2.rs`) and fails the job in one line when the
command is not listed: `the h2 at <path> is older than this Studio: it has no
`h2 lighting lightmaps``. `game.status.h2` carries the path and the skipped
links.

## Rules and limits

| Resource | Lifetime |
|---|---|
| Job history | Up to 50 jobs per session. Running jobs keep their place. |
| Output ring | 1,024 lines per job. A `first` sequence greater than `after + 1` means older output has left the ring. |
| Full output | One JSON Lines file per job under the Studio data directory's `jobs/`. The job's `log_path` names it. |
| Interactive shell | Starts on opening Terminal. Exit returns to a screen with a New shell button. Shell commands use the PTY and have separate output from catalogue jobs. |

## Evidence

| Check | Source |
|---|---|
| **Test**. The shortcut opens Output with no prior jobs. | `run_job_docks_the_output_pane_even_with_no_previous_jobs` |
| **Test**. Split UTF-8 and escape sequences, cursor reports, colours, scrollback and resize across both backends. | `decline_terminal_contract`, `vt100_terminal_contract` |
| **Test**. Selected text stays attached to its history row and wide characters copy once. | `selection_follows_output_into_history_and_back_to_the_view`, `fallback_copies_wrapped_text_and_both_columns_of_a_wide_cell` |
| **Test**. Completion resolves nested commands in both executables. | `completion_follows_desktop_forwarded_and_nested_command_tables` |
| **Code**. UI and API validate job fields against one catalogue. | `crates/apps/studio/src/app/jobs/catalog.rs` |
| **Test**. A failed child writes both streams and publishes a diagnostic. | `child_streams_finish_before_terminal_state_and_errors_reach_problems` |
| **Test**. A stale `h2` fails the job without running it, and the log names the `h2`. | `app::jobs::tests::a_stale_h2_fails_the_job_in_one_line_and_never_runs`, `app::jobs::h2::tests` |
| **Test**. A slow reader can detect overwritten output and resume at the cursor. | `ring_eviction_and_exclusive_cursors` |

## Not verified

Interactive shell focus, completion against a disc tag tree and PTY resize need a windowed run.

## Related

- [Editor agent API](agent-api/agent-api.md)
- [The assistant](assistant.md)
- [The Studio shell](studio-redesign.md#the-shell)

## A failed job

A failed job's row in the job list shows why under its name: the last
error line the job's output printed, else its last stderr line, else the
editor's own (the exit status) (`jobs::log::Log::reason`, `reason` in
`jobs.list`). Clicking the row opens the job's log. A child process's
stderr is read like its stdout, into the same log.
