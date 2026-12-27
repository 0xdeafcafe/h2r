# Studio Chat

Status: Built. Studio draws native conversations with Claude and Codex. Rush keeps the history. Each agent uses the Studio Chat socket, which reserves review decisions for the owner.
Code: `crates/apps/studio/src/ui/console/chat.rs` (`Chat`, the sign-in card, `pump`, `link`), `crates/apps/studio/src/ui/console/chat/native.rs` (the transcript, history and the bar's row), `crates/apps/studio/src/ui/palette.rs` (the command pane's Ask row and sending card), `crates/apps/studio/src/api/command.rs` (`route`, `names`, `shell.command`), `crates/apps/studio/src/app/chat_session.rs` (command lines, sign-in state, binding, first message, session id, `script_edit_message`, the outbox, `send_to_agent`, `ChatLink`, `ChatSend`), `crates/apps/studio/src/ui/screens/script/ask.rs` (Ask AI), `crates/apps/studio/src/ui/console/ask.rs` (Ask Agent's box and request card), `crates/apps/studio/src/app/agent_edit.rs` (Agent requests: gate, attribution, comparison, grouping, rollback), `crates/apps/studio/src/api/scope.rs` (`Actor::Chat`, `OWNER_ONLY`, `chat_refusal`), `api/server.rs` (`Listener::chat`). Tests: the `chat_` tests in `ui/console/chat.rs` and `app/chat_session.rs`, `shell_command_runs_a_match_and_sends_anything_else_to_the_agent` (`api/tests/shell_tests.rs`), `the_bar_runs_a_row_that_names_the_text_and_sends_the_rest` (`api/command.rs`), the Ask row tests in `ui/palette.rs`, `several_words_each_start_a_word_of_the_row` (`app/commands/bar.rs`), `chat_command_run_of_an_owners_verdict_is_refused` (`api/tests/chat_scope_tests.rs`), the captures of the `the_one_bar_` tests (`headless/frame_shots.rs`), `app/agent_edit_tests.rs`, the tests in `ui/console/ask.rs`, and `crates/apps/studio/src/api/tests/chat_scope_tests.rs`.
Switch: none. The environment Studio gives the session is under Interfaces; Studio reads none of it.

Open the **Chat** pane and choose Claude or Codex for a new conversation,
or select a previous Studio session. Opening an empty history sends no
prompt. Studio remembers the selected session in the workspace. Closing
the pane leaves the Rush host running.

| Control | Action |
|---|---|
| History | Reopen a session for this checkout, data directory and Chat socket. Each entry shows the provider, state, time and short id. |
| New chat | Pick Claude or Codex. Finish a draft, send or active edit request before switching. |
| The bar's button | **Ask in the command pane** (a button with the bar's key beside it) opens the command pane, the one place to type ([One bar](#one-bar)); what it does not run goes to this conversation through Rush. The native transcript shows the last 80 entries, including tool failures, and the reply. |
| Rush view | Answer questions and permissions, inspect subagents or read the complete conversation. **Messages** returns to the native transcript. |
| History → Close chat | Puts the Chat away. The Rush session remains available. |

`ui/console/chat/native.rs` reads a snapshot on a worker while the view
is visible. Studio filters Rush sessions by the checkout and a digest of
the tool socket and data directory. A response for a previous session
cannot populate another session's view. Studio stores no transcript or
provider key.

## One bar

There is one place to type: the command pane (`ui/palette.rs`). The Agent
panel has no text box of its own: the button at its foot, **Ask in the
command pane** with the bar's key beside it (`native::bar_button`,
`App::open_bar_for_agent`), opens the bar on it, and so does the same
button on the start view.

```text
+--------------------------------------------------------------------+
| make the grunts on the bridge more aggressive                      |
+--------------------------------------------------------------------+
| Agent                                    | * Ask the agent         |
| > * Ask the agent  "make the grunts..."  |   "make the grunts ..." |
|                                          |   Goes to the agent     |
|                                          |   session 0f1e2d3c in   |
|                                          |   the Chat ...          |
|                                          | ⏎ Send to the agent     |
+--------------------------------------------------------------------+
```

| The text | Enter |
|---|---|
| The first row names it: each word is in that row's label or shortcut, a destination's place (a tag's path) or a field's crumbs and value (`api::command::names`) | runs that row as it always has; the **Ask the agent** row sits under the results |
| It starts with `>` `#` `@` `:` `=` `/` or `?` | runs the first row of that kind |
| Anything else: no row, or a first row that holds the words only in a command's description | the Ask row comes first, so Enter sends the text to the agent; the results still list beneath it |
| The bar was opened from the Chat (`shell.dialog` mode `agent`) | the Ask row comes first whatever matches |

Several words are a phrase, not letters to scatter: with more than one
word, a row (fields and tags keep their own matching) is listed only
when each word starts a word of its label, detail or shortcut
(`app::commands::bar::starts_words`); one word still
matches by letters (`brfl` finds `battle_rifle`). The API's methods wait
behind one **Show N API methods** row. The Ask row's side reads its
heading, the text, where it goes, then **Send to the agent**.

`api::command::route` decides, for the bar and for `shell.command`
alike; the first row is the first that is not a recent place, a key or an
API method, as the pane lists those last.

**Sending.** The Ask row calls `App::send_to_agent`: it names a session
when there is none (a new UUID the Chat starts under, as for a forgotten
one), queues the text as `ask_chat` does and opens the Chat. The
bar then shows the message and how its send stands, from `App::chat_sent`
(written by `Chat::pump`) and `App::chat_link` (written by the pane each
frame it draws):

| State | The bar says |
|---|---|
| Queued while the session starts | Starting agent session `<short id>`… |
| `rush session send` runs | Sending to session `<short id>`… |
| Rush took it | nothing: the bar closes on the Chat, where the reply opens |
| Signed out, or no `rush` | Waiting: sign in (or install Rush) in the Chat, and the message goes |
| The panel stopped on an error | the error; the message waits for the panel's Try again |
| The send failed | Not sent, in Rush's words; the message is kept and the panel's Try again sends it |

**Open the Chat** and **Close** leave the card; Esc closes it and the
message still goes. The Ask row is off while the session waits on a
question or an approval in Rush view (`ChatLink::NeedsYou`).

`shell.command {text}` is the bar's Enter for a client of the socket
([agent-api.md](agent-api/agent-api.md#command-pane)): it answers
`{ran, label, kind, result}` or `{sent: {session, short, new, queued,
panel}}`. The Chat's own socket is refused it (`why: owner_bar`): its
text would come back to the same session, and a row would run past an
Agent request's gate. The owner's gates do not move: Agent requests,
`OWNER_ONLY`, `chat_refusal` and review verdicts stay as below.

## Ask Agent

A button that sends one bounded edit of what the owner is looking at to the Chat. The box names its subject, map, package and scope over the request. These are captured when it opens and carried in the message (`chat_session::EditContext`), so the request stays about them after the owner moves on.

| Subject | Where | The message asks the session to |
|---|---|---|
| The tag in front (its tab, else the Tags tool's selection), when it can be edited | `ui::console::TagRequest` | read it, stage with `tag.set`, show `doc.diff` (and `package.diff` with an edit target), run `check.run`, stop at `review.add` |
| The selected squad, or a selected spawn's squad | the [Squad](encounters.md) pane | read it with `encounters.list`, stage with `encounters.edit`, show the diff, run `encounters.check`, stop at `review.add` |

A box opened on one subject does not send once another is in front (another tag, squad, map or package): it says what is in front now and offers to ask about that instead.

## Agent requests

Send makes an **Agent request** (`app::agent_edit`), numbered, and its message names it (`Agent request #N`). Studio holds it until the owner rolls it back or ends it, or a newer request ends it. One request is open at a time.

```text
 Send ──► Working ──review.add──► Proposed ──Roll back──► Rolled back
             │                       │
             └──────── End ──────────┴──► Ended (edits stay)
```

**The gate.** While a request is open, each of the Chat's calls (`api::Api::take`, [`Actor::Chat`](#scope)) passes `App::agent_gate` before it runs. A refusal is `REFUSED` with `data: {why: "agent_request", request, reason}`:

| reason | Refused |
|---|---|
| `stale` | an edit or `review.add` once Studio has another map or package open, the subject tag is gone, or the subject squad's index holds another name (`stale_reason`, `App::agent_fresh`) |
| `scope` | Calls outside the request, including edits to another tag or squad, removing the requested squad, history commands, document undo or redo and further edits after a proposal goes to review |
| `save` | `doc.save`, `doc.save_as` |
| `empty` | `review.add` before anything is staged |

The request allows a specific set of inspection and check calls. The
gate resolves numeric tag IDs as well as paths before a write. Each
successful edit records its undo steps against the request. A proposal
locks further changes through Chat until the request ends.

A squad request names its squad by index and name. The Chat's own rename
(`encounters.edit` `set` with `name`) carries the request to the new name
(`App::agent_attribute`), so `review.add` still goes through; the owner's
rename, or anything else that puts another name at that index, is stale.
The Chat may remove the squad's starting locations, not the squad: the
next squad would take its index.

**The comparison.** The tag's fields when Send was pressed (`tag.read`'s `fields`) against its fields now, one row per field path (`parts[1].value  4 → 6`, a block's count as `2 elements → 3 elements`), at most 64. It is drawn in the Ask Agent box where it was asked (the tag header, the Encounters inspector) and summed up by the chip beside the button (`#3 Proposed · 2 changed · review 12 pending`). It warns when the owner edited the tag since Send: the rows then include those edits.

**Grouping.** The Chat's `review.add` links the review to the request and makes its steps one undo step named `Agent #N: <request>` (`TagDoc::squash`), unless an edit of the owner's sits between them; then they stay separate and the card says so. One undo step does the same by hand.

**The owner's buttons.** Open review shows the item in the Review panel, where Accept, Comment and Discard stay. Roll back all undoes exactly the Chat's steps of the tag, newest first; it is off while an edit of the owner's to the tag is newer than the Chat's oldest, or while the request is stale. When it finishes it discards a pending linked review with the comment "Rolled back in the window"; a partial rollback says how many steps it undid and why it stopped. End request stops the gate and keeps the edits. Nothing here accepts a review.

A squad's edits are steps of the map's own undo (`encounters.edit`): they are gated and counted, not compared field by field, grouped or rolled back here. Undo them in Encounters.

## Sign-in

```text
┌ Console ─ Terminal | Agent ──────────── ────────────────────────── ┐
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
| One or both signed in | The session opens (How it works). An explicit choice requires that account. For an automatic request with no selection, Studio uses the sole signed-in agent or the user's Rush profile when both are available. |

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
            S->>R: rush session start --cwd <dir> [--agent a] --session-id <id> --name Studio --prompt-file start.md --meta studio=chat --meta studioBinding=<digest> --env ... --json
            R->>H: start the host (own process session)
        end
        S->>R: rush session read <short id> --last 80 --json
        opt Rush view
            S->>R: PTY: rush open <short id> --hosted --bare
        end
    end
    Note over S,R: Close chat drops the PTY: rush open gets SIGHUP; H keeps running
```

1. `Chat::draw` builds a `Plan` (`ui/console/chat.rs`): the `rush` executable (`rush_bin::search_dirs`: `/opt/homebrew/bin`, `~/.local/bin`, PATH, `/usr/local/bin`, `~/.cargo/bin`, so the Rush a shell runs wins over another install on the app's PATH), the id, the working folder, the binding and the first message's path. No `rush` is the install card.
2. `check` runs on a thread so a slow `rush` never holds a frame. It first runs `rush --version` once (`rush_bin::check_output`). A Rush older than 0.1.0-beta.41 (no `--bare`) or a version it cannot read stops there: the Chat tab says the version found, the path and `brew upgrade rush`, and `--bare` is never dropped. `accounts` reads the two status runs (`Harness::signed_in`: Claude's JSON `loggedIn`; Codex's `Logged in` line and exit 0). Neither is the sign-in card. Otherwise `prepare`: a stored id that Rush knows is opened as it is (`rush open` shows a stopped session and resumes it with the next message). A new id, or one Rush has forgotten, is started under the same id, never with `--resume`.
3. The optional Rush view is a `terminal::Program::Command`: the same `Terminal`, `Session`, Decline backend and painter as the Shell, without the shell's `h2` completion. A sign-in runs the same way.
4. `Chat::close` drops the `Terminal`. `Session`'s drop sends SIGHUP to the PTY's foreground group and kills `rush open`. The Rush host was started in its own process session by `rush session start`, so it keeps running.

`rush open` and `rush session info` take Rush's short id: the first eight hex digits of the UUID (`chat_session::short_id`). `rush session start` takes the whole UUID.

## Ask AI

Studio has no text model of its own. The script editor's **Ask AI** (`ui/screens/script/ask.rs`) sends the Chat a message and opens the Console on the Chat, signing in or starting it as any open does.

| Step | Where |
|---|---|
| **Send to Chat** | `ScriptAction::AskChat`: `App::ask_chat` queues the message (`chat_outbox`) and asks the window to open the Chat (`command_panel`). |
| The message | `chat_session::script_edit_message`: the definition's kind, name and map, the editor's text, the request, and the steps: `script.source`, then `script.compile` with no `apply` as the check, then `script.compile` with `apply: true` (one undo step; `script.undo` or **Undo compile** takes it back), and a one-line report of the change and the check. |
| Delivery | `Chat::pump`, once the session runs: `rush session send <short id>` with the message on stdin, one at a time on a thread. A failed send is logged, the message is kept and the Chat shows its Try again card. |

The edit lands in the open map, so the editor's draft is replaced by the map's new text. The `openai` key is for image generation only.

## Scope

The session drives the whole app: every method the owner's ordinary socket answers, but what is [the owner's to do](agent-api/studio-tools.md#the-owners-gates).

```text
Rush session ── h2 studio / h2studio call ──► studio-chat.sock (Listener::chat)
                                                      │ Actor::Chat
                                                      ▼
                                 Api::take: on OWNER_ONLY? ── yes ──► REFUSED owner_only
                                                      │ no
                                                      ▼
                         an open Agent request refuses? ── yes ──► REFUSED agent_request
                                                      │ no
                                                      ▼
                       publishing, paid, saving over, deleting? ── yes ──► REFUSED owner
                                                      │ no
                                                      ▼
                                       the owner's API (review.wait parks as usual)
                                                      │
                                                      ▼
                            agent_attribute: the call's steps go to the request
```

| Part | Rule |
|---|---|
| Socket | `chat_session::chat_socket`: `studio-chat.sock` beside the ordinary socket (`studio.sock` gives `studio-chat.sock`), mode 0600, on the ordinary socket's queue. The window opens it with the ordinary one (`main.rs`); `--no-listen` and `--serve` open neither. |
| Owner's verdicts | `scope::OWNER_ONLY`: `plan.accept`, `look.accept`, `concept.settle`, `review.resolve`, `image.accept`, `image.apply`, `make.like.keep`, `make.code.keep`, `asset.new.keep`, `codex.sign_in`, `codex.sign_out`, `package.enable`, `package.export`, `director.start`, `director.act`, `director.incursion.act`, `director.terrain`, `director.site`, `director.template`, `director.rate`. `scope::chat_call_refusal` reserves `start` and `stop` for the owner on both `director.incursion` and `director.expedition`. Only the owner may call [Incursion](director.md#incursion-api) actions `compose` and `geometry`. Chat may read `status` and run the offline `check`. Refused before the handler with `REFUSED`, `data: {scope: "chat", why: "owner_only", method}`. Key, picks, Keep and spend confirmations are the Review panel's and the handlers' own refusals ([studio-agent.md](studio-agent.md), [Studio agent skill](../../../.claude/skills/h2-studio-agent/SKILL.md)). |
| Agent request | While one is open, its gate and attribution ([Agent requests](#agent-requests)). |
| The owner's bar | `shell.command` is refused (`scope::chat_call_refusal`, `REFUSED`, `data: {scope: "chat", why: "owner_bar", method}`): the Chat calls `command.run` or the method itself ([One bar](#one-bar)). The method a `command.run` row runs passes the same check as the Chat's own call of it (`CommandBar::chat`, set by `Api::take`), so `command.run` of an owner's verdict answers `owner_only` too. |
| The owner's gates | Publishing, what may cost money, saving over a file, deleting and taking the window away are refused in `Api::call_now` with `data: {scope: "owner", why, button, owner, method, params}` ([The owner's gates](agent-api/studio-tools.md#the-owners-gates)). |
| Tools | `tools.call` runs the ten tools an AI starts with ([Studio's tools for an AI](agent-api/studio-tools.md)); each call a tool makes passes the same checks. |
| Everything else | Runs as the owner's call: edits, builds, renders, checks and play, with each handler's own refusals and confirmations. |
| Refused and held calls | The agent's tool call shows the `REFUSED` answer in the conversation, and the first message asks it to say each refusal and each pending review id in its reply. A `review.wait` parks until the owner's verdict in the Review panel. |

The socket is the fence for the session Studio starts. It is not a fence against a process that finds the ordinary socket: that is the owner's API.

## Interfaces

| Command | Built by |
|---|---|
| `rush spawn claude auth status --json`, `rush spawn codex login status` | `Harness::status_args` |
| `rush spawn claude auth login`, `rush spawn codex login` (in the PTY) | `Harness::sign_in_args` |
| `rush session info <short id> --json` | `chat_session::info_args` |
| `rush session start --cwd <dir> [--agent claude\|codex] --session-id <uuid> --name Studio --prompt-file <data>/studio/chat/start.md --meta studio=chat --meta studioBinding=<digest> --env K=V ... --json` | `chat_session::start_args`, through `rush_run::SessionSpec::args` |
| `rush session list --meta studio=chat --json` | `chat::native::read` (`rush_run::list_args` builds the same line) |
| `rush session read <short id> --last 80 --json` | `chat::native::read` |
| `rush open <short id> --hosted --bare` | `chat_session::open_args` |
| `rush session send <short id>` (message on stdin) | `chat_session::send_args` |

| Session `--env` | Value |
|---|---|
| `H2_STUDIO` | This window's Chat socket (`App::chat_binding`), so the agent's `h2 studio` and `h2studio call` reach this editor through the Chat's scope. Absent with `--no-listen`. |
| `H2_DATA` | Studio's data root. |
| `H2_STUDIO_SOURCE`, `H2_STUDIO_MAP`, `H2_STUDIO_PACKAGE` | The source, level and package open when the session started, each only when open. |
| `H2_STUDIO_EDITOR` | This Studio's executable, whose `call` reaches the socket when no `h2` is on PATH. |
| `H2_STUDIO_CHAT` | `full`: the whole API but the owner's verdicts. |

The first message (`chat_session::start_prompt`) says what the session is, the socket and the owner's verdicts, asks it to report refusals and pending reviews, and carries the [Studio agent skill](../../../.claude/skills/h2-studio-agent/SKILL.md) (compiled in with `include_str!`, frontmatter dropped). It asks for one line naming the open map and package, then a wait for the owner. The working folder is the checkout Studio was built from (`App::project_roots`), else Studio's working directory, so a session there also finds the repo's other skills.

The `rush` plumbing is shared with the Director in `crates/apps/studio/src/app/rush_run.rs`: `find_rush`, `path_env`, `Invocation`, `Runner` and `system_runner` (which runs a command), `check_version`, `accounts`, `probe`, `SessionSpec` and the `wait_args`, `needs_args`, `answer_args`, `interrupt_args`, `stop_args`, `list_args` and `read_args` builders. The Chat uses everything up to `check_version` and `accounts`, plus `SessionSpec`; it builds none of `stop_args`.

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
| **Test**. A box opened on another subject does not send. | `a_box_opened_on_another_subject_does_not_send` (`ui/console/ask.rs`) |
| **Test**. The gate: stale map or package, scope of a tag and of a squad, saves, an empty review. | `a_request_is_stale_once_another_map_or_package_is_open`, `a_tag_request_admits_only_its_tag`, `a_squad_request_admits_only_edits_of_its_squad`, `a_stale_request_refuses_the_chats_edit` |
| **Test**. A Chat edit is compared, grouped at `review.add` and rolled back with its review discarded; an edit of another tag is undone; the owner's later edit holds the rollback back. | `a_chat_edit_is_compared_grouped_and_rolled_back_with_its_review`, `an_edit_of_another_tag_is_refused_before_the_write`, `the_owners_later_edit_holds_back_the_rollback` (`app/agent_edit_tests.rs`) |
| **Test**. The Chat's own rename keeps a squad request; the owner's makes it stale; the squad is not removed. | `the_chats_own_rename_keeps_the_squad_request`, `the_owners_rename_of_the_squad_still_makes_the_request_stale`, `the_chat_cannot_remove_the_requested_squad`, `a_squad_request_may_remove_its_spawns_but_not_the_squad` (`app/agent_edit_tests.rs`) |
| **Test**. The bar runs a row that names the text and sends the rest; `shell.command` answers which, and the Chat's socket may not call it. | `the_bar_runs_a_row_that_names_the_text_and_sends_the_rest` (`api/command.rs`), `shell_command_runs_a_match_and_sends_anything_else_to_the_agent` (`api/tests/shell_tests.rs`) |
| **Test**. Where the Ask row sits and what the sending card says. | `the_ask_row_comes_first_unless_the_first_row_names_the_text`, `the_sending_card_says_where_the_message_stands` (`ui/palette.rs`) |
| **Capture**. The bar with a match, with none, while sending, failed, signed out, long and narrow, and the Chat with the reply under the bar's row. | the `the_one_bar_` tests (`headless/frame_shots.rs`, PNGs in `<temp>/studio-one-bar-shots/`) |
| **Code**. The Rush host starts in its own process session. | Rush's `rush-host` client (`setsid` before exec) |

## Not verified

An Agent request end to end with a real Chat session over the socket, and its card in a windowed Studio. The Chat in a windowed Studio: the card, a sign-in through `rush spawn` in the PTY, the view's painting and keys, resize and focus. A Studio opened from Finder finding `rush` and Rush finding its agents with a short PATH.

## Related

- [Studio agent](studio-agent.md): the scoped agent listener and grants, for sessions narrower than the Chat.
- [Studio Console](studio-console.md)
- [Editor agent API](agent-api/agent-api.md)
