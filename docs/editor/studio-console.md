# Studio Console

Status: Built. Code: `crates/apps/studio/src/ui/console.rs`, `crates/apps/studio/src/app/jobs.rs`, `crates/apps/cli/build.rs`.
Switch: none.

| In the bottom Console tab | Action |
|---|---|
| Shell | Type a command or press Tab to complete an `h2` argument. The shell keeps its working directory when switching scopes. |
| Run job... | Choose a job, fill in its fields and select Run. Cmd+R opens the form. |
| Job list | Select a job to follow its output, stop it, copy the displayed output or open the saved log. |
| Problems | Open a job diagnostic to highlight its output line. Older lines open from the saved log. |

## How it works

```text
Shell keystrokes --> PTY <--> interactive shell
                      |
                      +--> vt100 screen --> Dear ImGui cells

Run job / job.start --> job catalogue --> h2 child or Studio operation
                                              |
                                      timestamped lines
                                       /      |      \
                               recent log   JSONL   Problems
```

Each scope has a Console tab. The window owns one shell session across the five tabs. The PTY gives the foreground command its terminal dimensions and carries control keys, including Ctrl+C. Bash, Zsh and Fish use their own line editor with a completion function for `h2`.

The CLI generates its completion forms from its command declarations and the tools it forwards to. Studio supplies tag names for the active workspace. For example, `h2 complete -- tags project ''` lists the next words after `h2 tags project `. An empty final argument places the cursor after the space.

## Interfaces

| Studio agent method | Request | Result |
|---|---|---|
| `job.list` | `{}` | `catalog` lists the forms with their field names, hints and required fields. `jobs` lists this session's jobs in start order. |
| `job.start` | `{"key":"h2-help"}` or a key with a `params` object | The new job's numeric `id`. Pass each form field as a string. |
| `job.log` | `{"id":1,"after":0}` | `lines` in sequence order with `seq`, `at` (Unix milliseconds), `stream` and `text`. Pass `next` as the next request's exclusive `after`. |
| `job.stop` | `{"id":1}` | The job ID. Read its state with `job.list`. |
| `problems.list` | `{"source":"build"}` | Job diagnostics have area `jobs`. |

## Rules and limits

| Resource | Lifetime |
|---|---|
| Job history | Up to 50 jobs per session. Running jobs keep their place. |
| Output ring | 1,024 lines per job. A `first` sequence greater than `after + 1` means older output has left the ring. |
| Full output | One JSON Lines file per job under the Studio data directory's `jobs/`. The job's `log_path` names it. |
| Interactive shell | Starts on opening Shell. Exit returns to a screen with a New shell button. Shell commands use the PTY and have separate output from catalogue jobs. |

## Evidence

| Check | Source |
|---|---|
| **Test**. Completion resolves nested commands in both executables. | `completion_follows_desktop_forwarded_and_nested_command_tables` |
| **Code**. UI and API validate job fields against one catalogue. | `crates/apps/studio/src/app/jobs/catalog.rs` |
| **Test**. A failed child writes both streams and publishes a diagnostic. | `child_streams_finish_before_terminal_state_and_errors_reach_problems` |
| **Test**. A slow reader can detect overwritten output and resume at the cursor. | `ring_eviction_and_exclusive_cursors` |

## Not verified

Interactive shell focus, completion against a disc tag tree and PTY resize need a windowed run.

## Related

- [Editor agent API](agent-api.md)
- [The Studio shell](studio-redesign.md#the-shell)
