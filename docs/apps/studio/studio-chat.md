# Studio Chat

Status: Built. The Chat is Studio's one conversation: a Rush session on the user's own Claude or Codex sign-in that drives the whole app through the Chat's socket, which refuses only the owner's verdicts.
Code: `crates/apps/studio/src/ui/console/chat.rs` (`Chat`, the sign-in card, `pump`), `crates/apps/studio/src/app/chat_session.rs` (command lines, sign-in state, binding, first message, session id, `script_edit_message`, the outbox), `crates/apps/studio/src/ui/script_ai.rs` (Ask AI), `crates/apps/studio/src/api/scope.rs` (`Actor::Chat`, `OWNER_ONLY`, `chat_refusal`), `api/server.rs` (`Listener::chat`). Tests: the `chat_` tests in `ui/console/chat.rs` and `app/chat_session.rs`, and `crates/apps/studio/src/api/tests/chat_scope_tests.rs`.
Switch: none. The environment Studio gives the session is under Interfaces; Studio reads none of it.

The Chat shows the user's Rush session inside Studio as the real Rush view, cut down: `rush open <id> --hosted --bare` runs in its own PTY with the Console's Decline backend and painting ([studio-console.md](studio-console.md)). The bare view (Rush v0.1.0-beta.41 and later) draws a one-line strip with the session's name and state, one row per agent the session started (`ctrl+6` shows them all, a click opens one to answer it), then the conversation and its box.

Studio starts the session once, keeps its id in the workspace and binds it to this window's Chat socket. Studio keeps no key: the account is the one signed in to Rush. Closing the view ends the `rush open` child only; Studio never runs `rush session stop`.

| Where | Action |
|---|---|
| View > Chat | Open the Console drawer on the Chat, or close the Chat's view. Closed by default. The command bar's Chat panel opens it too. |
| Console: Shell, Chat | Switch the Console between the shell and the Chat. The tabs show only while the Chat is open. |
| Console: New chat | Start a new Rush session and keep its id. The old session keeps running in Rush. |
| Console: Close chat | Close the view. The session keeps running in Rush. |

## Sign-in

```text
┌ Console ─ Shell | Chat ───────────────────── New chat  Close chat ┐
│ Sign in to Claude or Codex in Rush                                │
│ The Chat runs on your own Claude or Codex account, signed in      │
│ through Rush, and drives Studio for you. Studio keeps no key.     │
│ [Sign in to Claude] [Sign in to Codex]  Check again               │
└───────────────────────────────────────────────────────────────────┘
```

| State | The pane |
|---|---|
| No `rush` found | The card, why, an **Install Rush** link (`chat_session::INSTALL_URL`), `brew install 0xdeafcafe/tap/rush`, and Check again. |
| Neither Claude nor Codex signed in to Rush | The card. **Sign in to Claude** runs `rush spawn claude auth login` in the PTY; **Sign in to Codex** runs `rush spawn codex login`. When the sign-in exits, or on **Done**, the check runs again. |
| One or both signed in | The session opens (How it works). With one, the session runs on it (`--agent`); with both, the user's Rush profile picks. |

Rush 0.1.0-beta.41 has no sign-in or account command of its own (`rush --help`, `rush session help`). Rush runs each agent's own sign-in and status through `rush spawn <agent>`, the command its shims use, and its own messages name the same commands (`claude auth login`, `codex login`). The check runs on every open, so a lapsed sign-in shows the card again.

## How it works

```mermaid
sequenceDiagram
    participant S as Studio (Chat)
    participant R as rush
    participant H as Rush host
    S->>R: rush spawn claude auth status --json
    S->>R: rush spawn codex login status
    alt neither signed in
        S->>S: the sign-in card
    else signed in
        S->>S: id = workspace chat, else a new UUID
        opt stored id
            S->>R: rush session info <short id> --json
            R-->>S: exit 0 (known) or 1 (not found)
        end
        opt new chat, or not found
            S->>S: write <data>/studio/chat/start.md
            S->>R: rush session start --cwd <dir> [--agent a] --session-id <id> --name Studio --prompt-file start.md --meta studio=chat --env ... --json
            R->>H: start the host (own process session)
        end
        S->>R: PTY: rush open <short id> --hosted --bare
    end
    Note over S,R: Close chat drops the PTY: rush open gets SIGHUP; H keeps running
```

1. `Chat::draw` builds a `Plan` (`ui/console/chat.rs`): the `rush` executable (`rush_bin::search_dirs`: `/opt/homebrew/bin`, `~/.local/bin`, PATH, `/usr/local/bin`, `~/.cargo/bin`, so the Rush a shell runs wins over another install on the app's PATH), the id, the working folder, the binding and the first message's path. No `rush` is the install card.
2. `check` runs on a thread so a slow `rush` never holds a frame. It first runs `rush --version` once (`rush_bin::check_output`). A Rush older than 0.1.0-beta.41 (no `--bare`) or a version it cannot read stops there: the Chat tab says the version found, the path and `brew upgrade rush`, and `--bare` is never dropped. `accounts` reads the two status runs (`Harness::signed_in`: Claude's JSON `loggedIn`; Codex's `Logged in` line and exit 0). Neither is the sign-in card. Otherwise `prepare`: a stored id that Rush knows is opened as it is (`rush open` shows a stopped session and resumes it with the next message). A new id, or one Rush has forgotten, is started under the same id, never with `--resume`.
3. The view is a `terminal::Program::Command`: the same `Terminal`, `Session`, Decline backend and painter as the Shell, without the shell's `h2` completion. A sign-in runs the same way.
4. `Chat::close` drops the `Terminal`. `Session`'s drop sends SIGHUP to the PTY's foreground group and kills `rush open`. The Rush host was started in its own process session by `rush session start`, so it keeps running.

`rush open` and `rush session info` take Rush's short id: the first eight hex digits of the UUID (`chat_session::short_id`). `rush session start` takes the whole UUID.

## Ask AI

Studio has no text model of its own. The script editor's **Ask AI** (`ui/script_ai.rs`) sends the Chat a message and opens the Console on the Chat, signing in or starting it as any open does.

| Step | Where |
|---|---|
| **Send to Chat** | `ScriptAction::AskChat`: `App::ask_chat` queues the message (`chat_outbox`) and asks the window to open the Chat (`command_panel`). |
| The message | `chat_session::script_edit_message`: the definition's kind, name and map, the editor's text, the request, and the steps: `script.source`, then `script.compile` with no `apply` as the check, then `script.compile` with `apply: true` (one undo step; `script.undo` or **Undo compile** takes it back), and a one-line report of the change and the check. |
| Delivery | `Chat::pump`, once the session runs: `rush session send <short id>` with the message on stdin, one at a time on a thread. A failed send is logged, the message is kept and the Chat shows its Try again card. |

The edit lands in the open map, so the editor's draft is replaced by the map's new text. The `openai` key is for image generation only.

## Scope

The session drives the whole app: every method the owner's ordinary socket answers, but the owner's verdicts.

```text
Rush session ── h2 studio / h2-editor call ──► studio-chat.sock (Listener::chat)
                                                      │ Actor::Chat
                                                      ▼
                                 Api::take: on OWNER_ONLY? ── yes ──► REFUSED owner_only
                                                      │ no
                                                      ▼
                                       the owner's API (review.wait parks as usual)
```

| Part | Rule |
|---|---|
| Socket | `chat_session::chat_socket`: `studio-chat.sock` beside the ordinary socket (`studio.sock` gives `studio-chat.sock`), mode 0600, on the ordinary socket's queue. The window opens it with the ordinary one (`main.rs`); `--no-listen` and `--serve` open neither. |
| Owner's verdicts | `scope::OWNER_ONLY`: `plan.accept`, `look.accept`, `concept.settle`, `review.resolve`, `image.accept`, `image.apply`, `make.like.keep`, `make.code.keep`, `asset.new.keep`, `codex.sign_in`, `codex.sign_out`, `package.enable`, `package.export`. Refused before the handler with `REFUSED`, `data: {scope: "chat", why: "owner_only", method}`. Key, picks, Keep and spend confirmations are the Review panel's and the handlers' own refusals ([studio-agent.md](studio-agent.md), [Studio agent skill](../../../.claude/skills/h2-studio-agent/SKILL.md)). |
| Everything else | Runs as the owner's call: edits, builds, renders, checks, play and paid generation with each handler's own refusals and confirmations. |
| Refused and held calls | The agent's tool call shows the `REFUSED` answer in the conversation, and the first message asks it to say each refusal and each pending review id in its reply. A `review.wait` parks until the owner's verdict in the Review panel. |

The socket is the fence for the session Studio starts. It is not a fence against a process that finds the ordinary socket: that is the owner's API.

## Interfaces

| Command | Built by |
|---|---|
| `rush spawn claude auth status --json`, `rush spawn codex login status` | `Harness::status_args` |
| `rush spawn claude auth login`, `rush spawn codex login` (in the PTY) | `Harness::sign_in_args` |
| `rush session info <short id> --json` | `chat_session::info_args` |
| `rush session start --cwd <dir> [--agent claude\|codex] --session-id <uuid> --name Studio --prompt-file <data>/studio/chat/start.md --meta studio=chat --env K=V ... --json` | `chat_session::start_args` |
| `rush open <short id> --hosted --bare` | `chat_session::open_args` |
| `rush session send <short id>` (message on stdin) | `chat_session::send_args` |

| Session `--env` | Value |
|---|---|
| `H2_STUDIO` | This window's Chat socket (`App::chat_binding`), so the agent's `h2 studio` and `h2-editor call` reach this editor through the Chat's scope. Absent with `--no-listen`. |
| `H2_DATA` | Studio's data root. |
| `H2_STUDIO_SOURCE`, `H2_STUDIO_MAP`, `H2_STUDIO_PACKAGE` | The source, level and package open when the session started, each only when open. |
| `H2_STUDIO_EDITOR` | This Studio's executable, whose `call` reaches the socket when no `h2` is on PATH. |
| `H2_STUDIO_CHAT` | `full`: the whole API but the owner's verdicts. |

The first message (`chat_session::start_prompt`) says what the session is, the socket and the owner's verdicts, asks it to report refusals and pending reviews, and carries the [Studio agent skill](../../../.claude/skills/h2-studio-agent/SKILL.md) (compiled in with `include_str!`, frontmatter dropped). It asks for one line naming the open map and package, then a wait for the owner. The working folder is the checkout Studio was built from (`App::project_roots`), else Studio's working directory, so a session there also finds the repo's other skills.

The `rush` children get PATH with `rush`'s folder first, and never an agent's own `RUSH_*` or `CLAUDE*` variables (`chat_session::inherited_agent_env`).

The id is stored as `chat` in `<data>/studio/session.json` (`App::restore_snapshot`, `app/restore.rs`), written when the window closes. A value that is not a UUID is dropped on restore. The same id opens in the standalone view: `rush open <short id>`.

## Rules and limits

| Rule | Why |
|---|---|
| No `rush session stop` is ever built. | The conversation outlives the view, Studio and a New chat. |
| Studio stores no key and asks for none. | The account is the user's Rush sign-in. |
| The binding is set once, at `rush session start`. | Rush keeps `--env` for every start of the agent. A later Studio on another socket, or another open level, is not told; the agent asks `h2 studio status`. The Chat socket's path is stable, so a restarted Studio is found again. |
| An id made but not yet saved is lost if Studio does not close cleanly. | `session.json` is written at a clean close. The next open starts a new chat. |

## Evidence

| Check | Source |
|---|---|
| **Test**. Start command line: the whole scope (`H2_STUDIO_CHAT=full`, no read list), `--agent`, `--prompt-file`, the env binding. | `chat_start_args_give_the_session_the_whole_app_and_the_skill`, `chat_env_without_a_socket_names_no_editor` |
| **Test**. The first message carries the skill and the owner's verdicts. | `chat_start_prompt_carries_the_studio_agent_skill_and_the_owners_verdicts` |
| **Test**. Sign-in state is parsed from Rush's runs; the sign-in buttons run Rush's sign-in. | `chat_sign_in_state_is_read_from_rush`, `chat_with_no_sign_in_asks_for_one_and_starts_nothing` |
| **Test**. A known id opens without a start; a new or forgotten one starts under its id with the skill. | `chat_known_session_opens_without_a_start`, `chat_forgotten_or_new_session_is_started_under_its_id_with_the_skill` |
| **Test**. The Chat socket refuses the owner's verdicts and answers the rest; no `chat.*` method is registered. | `crates/apps/studio/src/api/tests/chat_scope_tests.rs` |
| **Test**. Closing the view runs no `stop`; the id survives a restart. | `chat_closing_the_dock_never_stops_the_session`, `chat_session_survives_a_restart` |
| **Code**. The Rush host starts in its own process session. | Rush's `rush-host` client (`setsid` before exec) |

## Not verified

The Chat in a windowed Studio: the card, a sign-in through `rush spawn` in the PTY, the view's painting and keys, resize and focus. A Studio opened from Finder finding `rush` and Rush finding its agents with a short PATH.

## Related

- [Studio agent](studio-agent.md): the scoped agent listener and grants, for sessions narrower than the Chat.
- [Studio Console](studio-console.md)
- [Editor agent API](agent-api/agent-api.md)
