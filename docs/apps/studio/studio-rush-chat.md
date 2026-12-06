# Studio Rush chat

Status: Partly built. The chat is read-only by agreement: the session is told which methods read, and nothing refuses a write. The [Studio agent](studio-agent.md) design takes over this session, PTY and binding as its conversation column and adds the enforced scope.
Code: `crates/apps/studio/src/ui/console/chat.rs` (`Chat`), `crates/apps/studio/src/app/rush_chat.rs` (command lines, binding, session id). Tests: the `rush_chat_` tests in both files.
Switch: none. The environment Studio gives the session is under Interfaces; Studio reads none of it.

The Rush chat shows the user's Rush session inside Studio as the real Rush view, cut down: `rush open <id> --hosted --bare` runs in its own PTY with the Console's Decline backend and painting ([studio-console.md](studio-console.md)). The bare view (Rush v0.1.0-beta.41 and later) draws a one-line strip with the session's name and state, one row per agent the session started (`ctrl+6` shows them all, a click opens one to answer it), then the conversation and its box; none of Rush's header, tabs or other sessions. Studio starts the session once, keeps its id in the workspace, and binds it to this window's agent socket. Closing the view ends the `rush open` child only; Studio never runs `rush session stop`.

| Where | Action |
|---|---|
| View > Rush chat | Open the Console drawer on the chat, or close the chat's view. Closed by default. |
| Console: Shell, Chat | Switch the Console between the shell and the chat. The tabs show only while the chat is open. |
| Console: New chat | Start a new Rush session and keep its id. The old session keeps running in Rush. |
| Console: Close chat | Close the view. The session keeps running in Rush. |

## How it works

```mermaid
sequenceDiagram
    participant S as Studio (Chat)
    participant R as rush
    participant H as Rush host
    S->>S: id = workspace rush_chat, else a new UUID
    alt stored id
        S->>R: rush session info <short id> --json
        R-->>S: exit 0 (known) or 1 (not found)
    end
    opt new chat, or not found
        S->>R: rush session start --cwd <dir> --session-id <id> --name Studio --meta studio=chat --env ... --json
        R->>H: start the host (own process session)
    end
    S->>R: PTY: rush open <short id> --hosted --bare
    Note over S,R: Close chat drops the PTY: rush open gets SIGHUP; H keeps running
```

1. `Chat::draw` builds a `Plan` (`ui/console/chat.rs`): the `rush` executable (PATH, then `/opt/homebrew/bin`, `/usr/local/bin`, `~/.local/bin`, `~/.cargo/bin`), the id, the working folder and the binding.
2. `prepare` runs on a thread so a slow `rush` never holds a frame. A stored id that Rush knows is opened as it is: `rush open` shows a stopped session and resumes it with the next message. A new id, or one Rush has forgotten, is started under the same id, never with `--resume`.
3. The view is a `terminal::Program::Command`: the same `Terminal`, `Session`, Decline backend and painter as the Shell, without the shell's `h2` completion.
4. `Chat::close` drops the `Terminal`. `Session`'s drop sends SIGHUP to the PTY's foreground group and kills `rush open`. The Rush host was started in its own process session by `rush session start`, so it keeps running.

`rush open` and `rush session info` take Rush's short id: the first eight hex digits of the UUID (`rush_chat::short_id`). `rush session start` takes the whole UUID.

## Interfaces

| Command | Built by |
|---|---|
| `rush session info <short id> --json` | `rush_chat::info_args` |
| `rush session start --cwd <dir> --session-id <uuid> --name Studio --meta studio=chat --env K=V ... --json` | `rush_chat::start_args` |
| `rush open <short id> --hosted --bare` | `rush_chat::open_args` |

| Session `--env` | Value |
|---|---|
| `H2_STUDIO` | This window's agent socket (`App::agent_socket`), so the agent's `h2 studio` and `h2-editor call` reach this editor. Absent with `--no-listen`. |
| `H2_DATA` | Studio's data root. |
| `H2_STUDIO_SOURCE`, `H2_STUDIO_MAP`, `H2_STUDIO_PACKAGE` | The source, level and package open when the session started, each only when open. |
| `H2_STUDIO_CHAT` | `read-only`. |
| `H2_STUDIO_READS` | The read methods as patterns: `*.methods *.status *.list *.get *.read *.diff *.tree *.objects *.uses *.where_used *.state *.log *.result *.history *.search *.find *.docs` (`rush_chat::READ_VERBS`). |

The `rush` children get PATH with `rush`'s folder first. The working folder is the checkout Studio was built from (`App::project_roots`), else Studio's working directory.

The id is stored as `rush_chat` in `<data>/studio/session.json` (`App::restore_snapshot`, `app/restore.rs`), written when the window closes. A value that is not a UUID is dropped on restore. The same id opens in the standalone view: `rush open <short id>`.

## Rules and limits

| Rule | Why |
|---|---|
| No `rush session stop` is ever built. | The conversation outlives the view, Studio and a New chat. |
| The binding is set once, at `rush session start`. | Rush keeps `--env` for every start of the agent. A later Studio on another socket, or another open level, is not told; the agent asks `h2 studio status`. |
| Read-only is a statement, not a gate. | No write routing yet: an agent that calls a write method on the socket is answered as any client is. |
| An id made but not yet saved is lost if Studio does not close cleanly. | `session.json` is written at a clean close. The next open starts a new chat. |

## Evidence

| Check | Source |
|---|---|
| **Test**. Start, info and open command lines and the env binding. | `rush_chat_start_args_bind_the_session_to_this_editor`, `rush_chat_env_without_a_socket_names_no_editor`, `rush_chat_open_and_info_take_the_short_id`, `rush_chat_view_is_rush_open_hosted` |
| **Test**. The session id survives a restart through `session.json`. | `rush_chat_session_survives_a_restart` |
| **Test**. A known id opens without a start; a new or forgotten one starts under its id. | `rush_chat_known_session_opens_without_a_start`, `rush_chat_forgotten_or_new_session_is_started_under_its_id` |
| **Test**. Closing the view runs no `stop`. | `rush_chat_closing_the_dock_never_stops_the_session` |
| **Code**. The Rush host starts in its own process session. | Rush's `rush-host` client (`setsid` before exec) |

## Not verified

The chat in a windowed Studio: the view's painting and keys, resize, focus, and that the host survives SIGHUP to `rush open`. A Studio opened from Finder finding `rush` and Rush finding its agents with a short PATH.

## Related

- [Studio agent](studio-agent.md): the design that replaces the Console's Chat tab with an Agent view and a scope the socket enforces.
- [Studio Console](studio-console.md)
- [Editor agent API](agent-api/agent-api.md)
