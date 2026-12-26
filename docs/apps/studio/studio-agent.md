# Studio agent

Status: Design, with the shared skills written (the three proposed skills exist and all seven are listed in `AGENTS.md`; the sketch proof run is not done and no code copies them into the home yet) and the [scoped read](#the-scoped-read) built: grants, the agent listener, binding in the common CLI, a positive list of two admitted methods and the journal. Nothing opens the agent listener or issues a grant yet; that is the panel's slice. The Agent panel and command policies are proposed. Studio has the [Chat](studio-chat.md) and a local CLI. The Chat's scope is the owner's whole API but the owner's verdicts, refused on its own socket (`scope::OWNER_ONLY`); the grants below are for a session narrower than that.
Code: `crates/apps/studio/src/api/scope.rs`, `api/server.rs`, `api/mod.rs`, `crates/apps/studio-proto/src/cli.rs`, `crates/apps/studio/src/app/chat_session.rs` and `ui/console/chat.rs`. Tests: `crates/apps/studio/src/api/tests/scope_tests.rs`, `studio-proto`'s `a_grant_without_an_agent_socket_never_tries_the_ordinary_socket`. Proposed checks appear under [Slices and proofs](#slices-and-proofs).
Switch: none.

```text
Agent panel        Rush conversation        Claude Code or Codex
     │                     └──────────────────────┘
     │                                      command policy
     │                               h2studio call / h2 studio
     │                                             │
     └── owner decisions ──► Studio ◄── bind then call on agent socket
                               │
                     project edits, checks, renders, play
```

The owner asks an agent to make a project, edit it and run it in Studio. Studio enforces the project, mode and review rules on every call admitted through the agent socket. Outside the app, an agent can use the same skills and CLI against a Studio window or headless server.

## The view

```text
Agent   Courtyard   Codex   Edit                       [Stop turn]
Shell access is limited by the harness command rules. Studio scopes calls on the agent socket.
┌ Conversation (Rush)                  ┬ Needs you               ┐
│ Block out a courtyard and play it.    │ Play Courtyard?         │
│                                      │ [Allow once] [Deny]     │
│ Made 14 brushes. The build is ready.  │ Review sketch read #12  │
│                                      │ [Open review]           │
│                                      ├ Changes · turn 3        │
│                                      │ 14 brushes   [Undo]     │
│                                      │ Map build    [Reveal]   │
│                                      ├ Renders                 │
│ message…                             │ Courtyard, top view     │
└──────────────────────────────────────┴─────────────────────────┘
```

Agent docks on the right, opens from View or the toolbar and can move to a document tab. Its header shows the project, kind, model, Ask/Edit/Auto and session controls. Setup and the panel both show the shell warning above.

| Surface | Behaviour |
|---|---|
| Conversation | Reuse the Console PTY and painter for Rush's hosted bare view, including its questions: the [Chat](studio-chat.md) is that view, and the built-in model chat with its tool and approval route is gone. Keep the Console shell. Studio's one place to type is the command pane: what it does not run goes to the conversation ([One bar](studio-chat.md#one-bar), `shell.command`); the native panel draws no input of its own. |
| Needs you | Show the affected map or package, proposed effect, reason and expiry. A Studio permission has Allow once and Deny. A review opens the native Review panel. A Rush question opens the conversation. A dot on the tab marks outstanding items. |
| Changes | Show admitted edits by document and turn, including committed partial work after Stop. A click selects the object. Builds, created files, game activity and provider charges have their own outcome. |
| Renders and refusals | Show session-owned pictures from Studio's journal. A refused call shows the same reason as the CLI. Keep denied, expired and failed requests distinguishable from completed work. |

## Existing interfaces

| Evidence | What exists |
|---|---|
| `ui/console/chat.rs` and `app/chat_session.rs` | `check` reads the Claude and Codex sign-ins through `rush spawn`, then `prepare` uses Rush info/start, then the PTY opens a hosted conversation; with no sign-in a card runs Rush's sign-in in the PTY. The saved `chat` UUID lives in the workspace snapshot. The command pane's Ask row and `shell.command` queue a message for that session (`App::send_to_agent`), naming one first when there is none. The binding points at the window's Chat socket, which refuses the owner's verdicts and answers the rest as the owner. Closing the tab drops the view child. [Studio Chat](studio-chat.md) |
| `crates/apps/studio/src/main.rs`, `crates/apps/cli/src/main.rs` | Both CLI spellings call `studio_proto::cli::run`. One invocation opens a local connection. The client also supports short forms, a stdin script and socket/timeout overrides. It has no bind handshake. |
| `api/server.rs::serve`, `api/mod.rs` | The socket thread answers `memory_serve` directly. Other requests queue as `Incoming {request, reply}`. The app pumps the queue, parks unresolved `review.wait` requests and calls providers or built-ins. Notifications can invoke methods. There is no connection actor. |
| `Api::methods`, `Api::call`, `api/seams.rs` | Registered providers replace definitions or add methods. `session.methods` reports ready/planned. A planned method returns `NOT_YET`. Readiness says nothing about permission or a particular map, GPU or game. [Editor API](agent-api/agent-api.md) |
| `api/review.rs`, `app/review.rs::Kind::owner_only`, `api/plan.rs`, `api/look.rs` | The socket refuses verdicts for `plan_read`, `concept_set`, `look_proposal` and `device_key`. Other review kinds can take a socket verdict. `look.accept` and `concept.settle` refuse the socket. Raw `plan.set`, `plan.accept` and image apply/accept routes exist. [Concepts](concepts.md) |

## Setup and Rush contract

| Step | Contract for Rush 0.1.0-beta.41 |
|---|---|
| Find | Reuse the PATH, Homebrew, local bin and Cargo bin search in `ui/console/chat.rs`. Check `rush --version`, `rush help` and `rush session help` for the required shape. Missing executable, incompatible CLI or disabled Studio listener gives a specific setup error. |
| Prepare | Make a private home per window/session outside the checkout. Install the skill bundle and harness policy before starting. Keep the journal, grant verifier and ledger outside the model's readable home. Preserve owner-authored `notes.md`. |
| Start | `rush session start --cwd <home> --agent <kind> --permission-mode <mode> --session-id <uuid> --name Studio --meta studio=agent --env H2_STUDIO=<agent-socket> --env H2_STUDIO_AGENT=<grant> --json`. Pass an argv vector, never a constructed shell line. Optional `--model` and `--effort` select supported values. |
| Mode | Explicitly select `claude` with `default`, or `codex` with `read-only`. These are harness modes. Studio Edit works under both. Rush supports profiles and folder rules. Its session start gives an explicit mode precedence over the stored and configured defaults. |
| Verify before input | Against the installed harness, check effective tool policy, expected session and mode, a successful bound read and a harmless disallowed tool call. Use an empty fixture and an inactive project grant for the probes. Missing trust, wrong mode, old client, no sign-in, missing hook or bind timeout leaves the session unavailable. Show a redacted diagnostic and Retry. Ask mode still requires a working command policy. |
| Open | `rush open <short-id> --hosted --bare`. Existing Studio code uses the first eight UUID hex digits for open/info and the full UUID at start. Compare the returned session identity before attaching. Never adopt the ordinary chat's UUID or credentials. |
| Observe | `rush session info <id> --json` exposes `sessionId`, `turn`, `permissionMode`, `hostPid`, `needsYou` and `lastReplyAt` in the installed build. `needsYou` is null or an object with kind, reason and text. PID and mode are diagnostics. Unknown or absent fields leave the corresponding state unknown. |
| Turn ends | `rush session wait <id> --until turn --since <cursor> --timeout <duration> --json` runs off the UI thread. Carry forward `next`. Exit 0 reports an event, 2 a timeout and 3 gone. A timeout never closes an edit group. `rush session send <id>` takes text on stdin and may steer a turn already running. |
| Stop and close | Stop turn revokes that turn's authority and cancels pending requests before `rush session interrupt <id>`. Closing the view releases the PTY. New session, editor exit and loss of policy revoke the grant. Keep the conversation in Rush. Reopen with a fresh grant after setup, using a fresh session if the saved startup environment still carries the old grant. |

Rush's `crates/rush/src/session.rs`, `rush-claude/src/{conn.rs,headless/mod.rs}` and `rush-codex/src/{conn.rs,grants.rs}` describe the launch paths. The help texts cover the CLI. Session info reports host state. Neither establishes which tool checks ran in the hosted process.

## Limiting it to Studio

| Boundary | What it controls |
|---|---|
| Working folder | Starts the session with Studio instructions, owner notes and the shared skills. A cwd grants no filesystem isolation. |
| Harness command rules | Admit only the two Studio CLI forms. These rules control shell, file and other tool access. A harness failure can expose the user's files, other sockets, processes or network. |
| Studio grant | On the agent listener, every operation starts with a valid scoped binding. Studio controls the effects it performs even if a caller sends arbitrary RPC there. |
| Chat socket | `studio-chat.sock` (`server::Listener::chat`): the Chat's session gets the ordinary API as `Actor::Chat`, and `Api::take` refuses `scope::OWNER_ONLY` before any handler ([studio-chat.md](studio-chat.md#scope)). No grant, no project fence. |
| Director socket | `studio-director.sock` (`server::Listener::director`): the Director's session is `Actor::Director`, and `Api::take` refuses every method but `scope::DIRECTOR_ADMITTED` (`director.act`, `director.obs`, `director.terrain`, `director.site`, `director.places`, `director.templates`) with `scope: "director"`, before any handler. The Chat's `agent_gate` and `agent_watch` steps do not run for it. No grant, no project fence. |
| Incursion socket | A fresh listener for each [Rush match](director.md#incursion-session-isolation) admits only `director.incursion.obs` and `director.incursion.act`. The listener binds the run. Both requests must identify that same active run. [Neural traversal](incursion-neural.md) opens no match listener. |
| Ordinary Studio socket | Outside agents and existing clients retain the ordinary API's full socket authority without a binding token, subject to the handlers' own refusals. A same-user process able to reach it can omit the grant. File mode 0600, hiding its path and a second listener do not isolate that process. |

The Studio guarantee covers the scoped endpoint. A system-wide promise about an arbitrary same-user shell also requires OS isolation from owner files, processes and ordinary listeners. The panel makes the narrower guarantee even when both harness checks pass.

### Fence 2: the harness

```sh
h2studio call session.methods '{}'
h2 studio blockout.add '{"kind":"box","at":[1,1,0]}'
```

The two accepted shapes are a literal executable, its fixed subcommand, a dotted method name and one literal JSON object. The first example discovers the parameter schema for the second. Resolve executables to Studio-approved absolute binaries through a fixed, read-only PATH. Use a clean non-interactive shell with startup files, aliases and functions disabled.

| Layer | Policy |
|---|---|
| Claude Code | In the session's trusted settings, allow `Bash(h2studio call *)` and `Bash(h2 studio *)`. Explicitly deny file tools, other interpreters, web, delegation and foreign tool servers. A blanket `deny Bash` would also deny the two permitted forms. A catch-all `PreToolUse` hook parses the complete shell request and explicitly denies every other operation. |
| Claude mode and trust | `bypassPermissions` can be the configured default. Rush forwards the requested `--permission-mode default` to headless Claude. Permission rules decide matching tools. A loaded pre-tool hook can independently deny a call. A skipped prompt, a deny rule or a `SessionStart` greeting is insufficient evidence of the other checks. Confirm the effective mode and hook behaviour on start and resume. [Permissions](https://code.claude.com/docs/en/permissions), [hooks](https://code.claude.com/docs/en/hooks) |
| Codex | Rush's `read-only` preset sends `approvalPolicy: on-request` and a read-only sandbox to its app server. `full-access` pairs `never` with unrestricted access. Use a trusted Studio config layer, with `prefix_rule` allows for the argv prefixes `["h2studio","call"]` and `["h2","studio"]`. Rules govern execution outside the sandbox. An unmatched command can still run inside it. Give the CLI access only to the scoped socket and explicitly pass the binding environment under Codex's shell environment policy. |
| Codex tool policy | Use a trusted catch-all `PreToolUse` hook for the same validator. Unified exec matches `Bash`. Disable hosted search, file edits, interactive stdin, extra tools and delegation. Rush can install an allow for `rush`, add trusted MCP and dynamic tools, and remember approvals. Forbid that command and exclude those tools and cached grants from the effective Studio session. Never offer approval escalation or a persistent rule amendment as a way to use another command. [Rules](https://developers.openai.com/codex/rules/), [hook coverage and trust](https://developers.openai.com/codex/hooks/) |
| Command validation | Parse a single simple command before shell expansion. Check exact word count, method syntax and decoded JSON. Accept quoted JSON punctuation as data. Reject pipelines, lists, multiple lines, redirection, substitutions, expansions, wrappers, env assignments/unsets, alternative binary paths, CLI switches, short forms and stdin scripts. Reject tool options that alter the shell, cwd, environment, startup mode, TTY or sandbox. |
| Effective policy | Use a Studio-supplied restricted shell for the two CLI forms when a hook failure can permit execution. It accepts the same grammar, rebuilds argv and a fixed environment, then execs only the pinned client. No general shell fallback. The proposed integration must also remove tool paths the hook cannot see. If the hosted adapter cannot do this, setup names that blocker before the first user prompt. |

A prefix check proves neither shell grammar nor tool coverage. Codex requires trust for non-managed hooks, and hook errors or timeouts can let a call run. The acceptance check uses the installed Rush adapter for **both** kinds, including shell commands that normally run without approval, hosted tools and a failed hook. [Codex hooks](https://developers.openai.com/codex/hooks/)

### Fence 3: the scope

```text
native window  ──────────────────────────── owner UI actions
ordinary CLI   ── ordinary socket ───────── existing API
agent CLI      ── agent socket ── bind ───► actor + project + mode
                                              │
                                        resolve actual target
                                              │
                                      check each effect at use
```

| Point | Required behaviour |
|---|---|
| Issue | Studio generates a high-entropy bearer grant tied to one window instance, session and expiry. Only the verifier and revocation state live in Studio. The session environment carries the raw grant and its agent socket path. Rush receives the environment in start argv and stores it in host configuration. Treat Rush's private state, the host and the session's processes as credential holders. |
| Bind | Both front ends use `studio_proto::cli::run`. With a grant, the client sends the proposed `session.bind {token}` as its first request, **on the same connection** as the application call. Studio returns the session, mode and project IDs. Each CLI invocation binds afresh. The agent listener closes on a missing, invalid, expired or wrong-window grant, a pre-bind call/notification or attempted rebind. A failed connect or bind never retries the default socket. |
| Lifetime | Check revocation on every call and again before a queued effect. Close connections, expire tickets and remove the private listener on grant retirement. Rotation invalidates the old token even if Rush keeps it for resume. Reject replay from a retired session. Possession of a live token conveys that session's rights until expiry or revocation. |
| Secrets | Private directories and socket permissions. Keep the raw token out of prompts, skill files, shell text, CLI output, Studio logs, screenshots and journals. Redact startup errors before display. Suppress extra tool servers before startup as well as at invocation: Rush's Codex adapter can forward session env to its own server. Strip the grant from downstream jobs and untrusted hooks. Never pass owner credentials into the session. |
| Peer identity | The peer of each connection is a short-lived CLI process. A kernel peer UID/PID where available can reject unexpected peers or aid diagnostics. Reparenting, PID reuse, rehost and other platforms make descent from Rush's `hostPid` unsuitable for a grant. Missing identity never promotes a client. |
| Dispatch | Carry an immutable actor from accept through `Incoming`, parked requests, provider dispatch and completion. Gate before the server's memory fast path, notifications and `review.wait` special case. Apply the same restrictions to nested dispatch, deferred window actions, jobs and game links. |
| Project | Pin explicit map, package and document identities and revisions. Resolve implicit targets again under the mutation lock. `package.target` can change shared `target.txt`. A scoped edit must not switch it. A new map or package gets a create-only destination and joins the grant only after publication. Refuse replacement, collisions and another window's unsaved document. |
| Files | Bind reads, writes, derived files, dependencies and outputs at the point of I/O. Use authorised directory handles, bounded relative names, no link traversal and atomic publication. Validate nested references and newly created leaves. Confine render output to a session directory. Keep journals, settings, credentials, shared target files and review receipts outside writable roots. Expose pictures by session-owned ID. Reads, search, logs and method results filter out other projects and secrets. Treat project strings and imported instructions as untrusted content. |
| Effects | Admit an exact method **and argument form** only after tracing its reads, writes, disclosure, network, billing and game effects. For example, `project.play` builds before loading, and `rules.save` can export to a path or reload a game. Bind an owned preview game's identity too. Keep generic `command.run`, `job.start`, chat forwarding, whole-window capture, arbitrary endpoints and unclassified operations closed. |
| Owner | Only the native window widens a grant, approves a held request or gives an agent's work a verdict. The agent can stage a draft and add a review. Exclude direct publication and equivalent file edits in review-gated flows, including raw `plan.set`, `plan.accept`, `image.apply`, `image.accept` and `review.resolve`. An Allow button never appears for a verdict. |

| Admitted operation | Ask | Edit (default) | Auto |
|---|---|---|---|
| Read granted project data, inspect a proposal, render privately | Run | Run | Run |
| Edit granted documents, create under an approved parent, build scoped output | Refuse | Run | Run |
| Run a game for this project | Refuse | Hold for owner | Run on the session's owned game |
| Access outside the project | Request owner selection | Hold | Hold |
| Paid generation with verified input and target | Refuse | Follow the provider's existing checks | Same |
| Owner action, unclassified operation or arbitrary host command | Refuse | Refuse | Refuse |

### The scoped read

The first slice of fence 3, in `crates/apps/studio/src/api/scope.rs`.

```text
h2 studio / h2studio call ─ H2_STUDIO_AGENT? ─ no ──► ordinary socket ──► Api::call (owner)
                                   │ yes
                                   ▼
             agent socket ($H2_STUDIO only) ─► scope::gate (connection thread)
                                   │   session.bind first, else refuse + close
                                   ▼
                       queue as Actor::Agent ─► Api::call_as (app thread)
                                   │   grant live? on ADMITTED? target in project?
                                   ▼
                          journal row, then Api::call
```

| Part | Rule |
|---|---|
| Grant | `Grants::issue {session, project, mode, ttl}` returns `h2sa.<window>.<secret>` once (32 random bytes). Studio keeps its SHA-256, the session, project (package ids), mode, expiry and a revoked mark. `Grants::revoke` retires every grant of a session. |
| Listener | `server::Listener::agent(path, grants)` beside the ordinary socket, mode 0600, one queue. Its connections never use the memory fast path. |
| Bind | The first request must be `session.bind {token}`, with an id. A missing, unknown, other window's, expired or revoked token, a call or notification before the bind, and a second bind are refused and close the connection. The answer is `{session, mode, project, window}`. |
| Every call | `gate` checks the grant again before queueing; `call_as` checks it again on the app thread, so a call queued before a revoke is refused. |
| Admitted | `scope::ADMITTED`: `session.bind`, `session.methods` (this list's entries only) and `project.read`. `project.read` runs when its `project` (and `level`) resolves to a package of the grant's project. Every other method is refused in every mode. |
| Ordinary socket | Unchanged for tokenless clients. `session.bind` there is `REFUSED`. |
| Journal | One row per verdict, before the call runs: `{i, at_ms, session, conn, method, verdict, why?, target?}`. Rows stay in memory (`Grants::journal`, the last 1024) and go to `<dir>/<session>.jsonl` (`unbound.jsonl` before a bind) when `Grants::set_journal_dir` names a directory. No row carries the token or the params. |

A refusal is `REFUSED` (11) with `data: {scope: "agent", why, method}`.

| `why` | Text the agent reads | Connection |
|---|---|---|
| `unbound` | `the agent socket answers only after session.bind {token}` | closed |
| `no_grant` | `session.bind needs the session's token ($H2_STUDIO_AGENT)` | closed |
| `unknown_grant` | `this token is not a grant of this Studio` | closed |
| `wrong_window` | `this token was granted by another Studio window` | closed |
| `expired` | `this session's grant has expired. The owner can start the session again` | closed |
| `revoked` | `this session's grant was revoked` | closed |
| `rebind` | `this connection is already bound` | closed |
| `notification` | none: a notification gets no answer | closed |
| `not_admitted` | `<method> is not open to the agent session` | open |
| `outside_project` | `project "<name>" is not in this session's project (<ids>). Ask the owner to add it`; a project that resolves nowhere reads the same | open |
| `params` | the method's own `INVALID_PARAMS` | open |

**Spend.** There is no agent session spend cap, cap override, spend ticket or claim about Rush inference costs. Keep each provider's existing accounting. Paid concepts reserve estimates per dispatch in `ai/budget.rs`; ordinary `image.generate` uses a different path. Display recorded charges or estimates with their source when available. Any existing provider confirmation stays with the owner. Never manufacture `confirm: true` or change the monthly cap on the agent's behalf.

**Load.** Apply the proposed 120 calls per rolling minute per session across connections, including denied attempts. Return a retry delay and coalesce repeated refusals. Bound outstanding tickets, waits, output bytes and concurrent builds. Count actual game launches from every admitted route, at most three per verified turn. Reconnects do not refill these limits. Stop and Deny remain available during throttling.

## Held calls and undo

| Event | Studio action |
|---|---|
| A call needs the owner | Return a ticket immediately with method, resolved target, exact effect, project revision and expiry. A reserved JSON member on a mutating CLI call carries a stable operation ID into its RPC envelope. The client strips that member before method-parameter validation. Journal it before dispatch: the same session, ID and arguments return the existing ticket or outcome. Changed arguments with that ID are refused. The rail names any external file, game or network destination. |
| Owner decides | Allow once claims the pending ticket atomically. For a file, the owner picks the actual input or destination. Adding a package is a separate, explicit grant change. Recheck mode, target, grant, revision, dirty state and resource availability immediately before execution. A stale call requires a fresh preview and decision. |
| Agent waits | Proposed `agent.wait {ticket,timeout_ms}` returns pending, done with the original result, denied, expired, cancelled or stale. A wait timeout leaves the ticket intact. Cap parked waits as for a bounded `review.wait`; the UI stays responsive. Only the issuing session and native window can read the ticket. Return a bounded wait before the CLI's default 120-second timeout. |
| Disconnect or Stop | A lost CLI connection never approves or repeats work. Stop, ended turn, project removal or session replacement cancels unclaimed tickets. A dispatched operation reports completion, cancellation or unknown outcome. Reconcile from its durable request ID before retry. A late approval cannot act on the next project. |
| Review | Show the pinned proposal, package and revision in Review. `review.wait` reports the owner's verdict. In headless Studio, leave the item pending for a window/owner and report how to open it. A missing owner or a timeout leaves it unpublished. |

| Edit history | Semantics |
|---|---|
| Attribution | Existing `api/docs.rs` routes undo to different tool stacks. At each supported mutation record session, Studio turn/group, operation ID, stable document ID, revision and inverse. Keep owner edits as distinct entries. Pin the group when work is dispatched, including a held call or delayed completion. |
| Turn identity | Match Rush's session and turn with the active grant before attributing calls. A PTY send can steer a running turn. On missed events, rehost, rewind or uncertain boundaries, keep affected edits visible individually and disable grouped undo until reconciled. No timer invents a turn. |
| Undo turn | The window preflights **all** reversible entries under document locks. Each affected stack must still end in exactly this group's steps, with matching revisions and file digests. Apply in reverse order as one recoverable operation. Restore the original document set on partial failure. On any owner edit, other session, closed/reopened or externally changed document that prevents verification, undo nothing and identify the conflict. |
| Other effects | List creations, builds, play, exports and charges separately before Undo. Only effects with a proven inverse are in its count. A plain agent cannot call generic undo/redo, restore history or undo the owner's Accept. The owner's ordinary undo key retains its tool's semantics. |

## Capabilities

The middle column describes the **ordinary API in this checkout**. The scoped CLI advertises the allowed parameter forms and whether a call runs, waits or needs a different mode. Each missing operation belongs in Studio's normal API so outside agents and the window can share it.

| Owner task | Existing route | Gap or restriction |
|---|---|---|
| Make a project | `package.new {id,name}` creates an empty local package. `map.new {name,kind?,template?}` builds and opens a derived starter map over the open Halo 2 source. A tag-workspace project is a package's map item. `project.read` resolves its layers. See `api/new_map.rs` and `api/projects.rs`. | Grant creation under the appropriate parent, including an empty-workspace start. A new empty package alone has no playable level. Guard dirty documents, collisions, build failure and `replace`. |
| Author a level | `blockout.add`, `blockout.set`, `blockout.get`, `blockout.build`, `scenario.add`, `scenario.set`, `ground.build`. Sketch work uses `plan.underlay`, `plan.sketch`, `plan.draft`, `plan.check` and `plan.generate {draft}`. | Author directly in an ordinary project. In a review-gated draft, pin the sketch and proposal and leave Accept to the window. [Block-out](blockout.md), [concepts](concepts.md) |
| Concepts and look | `concept.estimate`, `concept.generate`, `concept.result`, then `look.measure`, `look.suggest`, `look.draft`, `look.generate` and `look.result`. | Key, picks, Keep, settlement and Accept belong to the owner. Look generation makes a material proposal. Mood can steer concept generation. Look mood, sun and fill edits are still outside the implemented material draft. [Concepts](concepts.md) |
| Tags, scripts and content | `tag.read/set`, `asset.list`, `script.source`, `script.compile`, `rules.get/set/save`, `model.render`, `ui.render`, `hud.render`, sound/bitmap/model imports. See `api/seams.rs` and [method families](agent-api/agent-api-methods.md). | Authorise resolved documents, input handles and exact outputs. `edits.set` can write the shared workspace edits folder. Rendering may read an explicit map or overwrite an output. |
| Build, check and play | `package.check/build/play`, `project.build/play`, `check.run`, `problems.list`, `game.start`, `game.preview`, `game.audio`, `playtest.run` and `stage.run`. [Workspace](agent-api/agent-api-workspace.md), [pairing](agent-api/agent-api-pairing.md) | Scope each built level and its generated files. Report skipped checks and partial builds. Scope the game, resulting job and captures. An arbitrary `game.connect` address, or a request to answer the owner's game prompt, stays closed. |
| Inspect and tune lighting | `view.lighting` sets viewport shading. `world.lighting` selects retail/dynamic. `world.sun`, `inspect.mode`, `clouds.params/set` and `light.params/set` (every `render.param`, the Environment tool's dials), `env.get`/`env.set`/`env.sun` and `env.sky` (the map's Original sky or 3D sky and its bodies; the map's time of day, as the viewport's time bar and sun handle set it: hour, cycle type Static, Cycle or Scripted, speed, a dragged sun; saved per map and loaded with it in game; and the map's `clds` and `wrld` tags: `cloud_cover` and `world` are tag edits, live on a paired game), `view.pick` (what a viewport click at a point picks: the sun, the clouds, the sky or a placement; `select` picks it for the inspector's Sky, Clouds and Sun panels), `light.sets` (named dial sets, A\|B), `light.view` (term views) and `light.inspect` (a light picked or listed) address the game view; `clouds.save` plans, then with `write` writes, the `clds` tag's changes into its `content/sky` source (`add` gives a map with none its own); `env.set {save}` saves both tags' too. See `api/view.rs` and `api/world.rs`. | Separate read forms from setters. Game overrides can outlive a map load. Live sun, lightmap and bounce values have no write to a package yet. |
| Bake lighting | Starter maps include a lightmap. The job catalogue offers `split-lighting`. A package can carry a lightmap recipe. The full bake CLI is `h2 lighting lightmaps`. See `app/jobs/catalog.rs` and `workspace/src/lightmap.rs`. | Studio's proposed `lighting.bake` needs a recipe, map/BSP, tier, stale-input check, job progress and before/after render. Splitting a lightmap does not perform that bake. [GPU lightmaps](../../engine/native-render/lighting/gpu-lightmaps.md) |
| Import Halo 1 and Halo 3 | The CLI has `h2 import halo1` and `h2 import halo3` (`cmd-h1/src/h1_cmd.rs`). Studio lists a `convert-halo1` job, but its `h2 h1 convert` command is absent from `h1_cmd::run`. `source.open` opens existing sources. `imports.list`, `imports.log`, `imports.convert` and `imports.open` list each Halo 1 and Halo 3 map's conversion state, gaps and log, convert a source (the installer's console job) and open a converted map ([imports.md](imports.md)). `workspace.import` is a planned import-layer method. | A conversion converts a whole source, not one map, and cannot stop part way. Preview destination and affected shared assets, and say whether an import is reusable, before `imports.convert`; conversion is the owner's call. The skill never substitutes a raw CLI job. |
| Inspect a tag's engine capabilities | `asset.list` marks tag rows with source `format` and group `label` (`app/assets.rs::mark_formats`). `tag.kinds` describes editor/preview support by group. [Source formats](../../formats/tags/source-formats.md) | A format marker alone cannot say which H1/H2/H3 data, runtime behaviours and fallbacks this tag actually has. Expose that matrix with evidence or unknown per subsystem for the selected tag. |
| Make an H1-only, H2-only or H3-only map | `map.new` has kind/template and a Halo 2 base. The runtime can select/mix sandbox data when it opens a store level. Each game has a sandbox YAML. | Studio needs a per-map target persisted through authoring, build, validation and play. Show incompatible or substituted dependencies. Even an H2 starter is not an enforced engine-only map. A runtime preset alone cannot enforce the authored constraint. |
| Per-engine settings from rules | `rules.open/get/set/save` edits scripts, `rules.run` executes a scenario on the fake game and `rules.reload` queues it to the paired game. Runtime sandbox settings cover HUD, weapons, vehicles, bipeds and gameplay, plus an independent campaign setting. See `api/game_script.rs` and `game-core/src/setting_defs.rs`. | Expose supported per-engine choices, allowed overrides and effective values through the rules capability registry and host. `rules.get` reports a script's own settings. The registry in `crates/formats/rules/src/caps.rs` has no sandbox selector. Each proposed movement setting needs a runtime consumer and a scenario test. |
| Compare physics | `model.physics.shapes/set` reads or edits primitives and hulls of an open map's `phmo`. `collision.at/surfaces/objects` inspects map collision. See `api/geometry/physics.rs` and `api/collision.rs`. | Add a comparison of the resolved physics source, supported shapes and actual movement behaviour for each engine. A shape edit alone says nothing about movement parity. |
| Compare first-person models | `model.read` reports weapon first-person entries. `model.render` takes `view: first_person`, character, hands override, animation and frame. It can render posed hands and weapon from a specific map. See `api/models.rs`. | Resolve weapon, arms and graph for each requested engine, identify missing or substituted assets and compare the same pose. Reuse the renderer. [Models](agent-api/agent-api-models.md) |
| Compare VR | `model.grip_draft` renders contacts. `game.grip`, `game.vr` and `vr.bench.*` operate on a session. `vr.bench.weapons` lists grip items and `vr.bench.hold` tunes the active hold. See `api/game_link.rs` and `api/vr_bench.rs`. | Resolve weapon, FP rig and grip against each engine's loadout, then replay the same pose. Restrict file saves, device pairing and game control separately. Leave bench verdicts to the owner. |

## Shared skills

| Skill under `.claude/skills/` | Scope |
|---|---|
| `h2-studio-agent` (proposed) | Find the intended running Studio, attach to its window or `h2studio --serve`, check identity and `session.methods`, call one method with JSON, interpret readiness, refusals, held calls and review status. Explain bound and ordinary sockets. |
| `h2-blockout` (proposed in [Block-out](blockout.md#the-agent-skill)) | Committed sketch → underlay → calibrated read → staged plan → `review.add` for the read → owner's approval → generated proposal and checks → owner's Accept. Report geometry, spawns and the map build. |
| `h2-concepts-look` (proposed) | Prepare the board and estimate, generate candidates and offer a typed review. The owner selects the key, picks and kept set. Measure and suggest materials, stage the look, show the proposal and wait for Accept. Distinguish mood guidance from editable look fields. |
| `h2-studio-content` (existing) | Model, sound, UI and HUD content. Render, check and preview through Studio, then attach the evidence. |
| `h2-art-bible` (existing) | Get the brief, cite cards and submit proposed evidence. Owner approves cards. Keep retail pictures out of generation inputs. |
| `h2-agent-api` (existing) | Attach to the intended running editor or game and inspect it through its API. In the bound session, reach a game only through the admitted Studio pairing methods. |
| `h2-rules` (existing) | Write, check and exercise rules with scenarios, then preview an authorised reload. Use Studio's rules methods inside the panel. CLI workflows for repo sessions do not widen the panel's command policy. |

The repo owns the skill text. Add the three proposed paths beside the existing four in the root `AGENTS.md` so both Claude Code and Codex can find them. Setup **copies** the seven bundled skill directories from the installed build into `<home>/.claude/skills/`, preserving referenced resources and relative links.

Setup compares a manifest of paths and content digests and atomically refreshes managed files on mismatch. Owner notes live separately. Both harnesses receive the same skill index and can request indexed text or references through a read-only Studio call without general filesystem access.

**Outside Studio.** Without a binding token, both CLI spellings use the ordinary socket, with the owner's ordinary API authority. Even where a handler accepts a socket verdict, the skill stops at `review.add` or the proposal preview and hands the ID to the owner. A headless run hands off its sketch and proposal inputs to a window for review if the draft is held only in memory. Only an observed owner Accept and its receipt count as acceptance.

## Slices and proofs

| Slice | Smallest useful result | Required proof |
|---|---|---|
| Shared skills | Author the three proposed skills, list all seven in repo `AGENTS.md`, ship/copy the indexed bundle. The outside workflow can run against the existing API. | Start from an original committed sketch and follow the skill in a repo session. The owner approves the read and accepts the generated proposal in the window. Attach the report with sketch revision, proposal/review IDs, verdict, receipt, renders, checks and build outcome. Repeat from the installed home and compare file digests, including references. A denied or pending review produces no acceptance claim. |
| Scoped read (built: [the scoped read](#the-scoped-read)) | One agent listener, bind in the common CLI, one audited project read and discovery. Keep a positive list instead of classifying every method in Studio. | `scope_tests`: `scope_both_cli_spellings_bind_on_the_agent_socket`, `scope_a_tokenless_client_keeps_the_ordinary_socket`, `scope_the_agent_socket_refuses_an_unbound_connection`, `scope_a_method_off_the_list_is_refused_with_the_pages_text`, `scope_a_project_read_outside_the_project_is_refused`, `scope_session_methods_lists_only_admitted_methods`, `scope_journal_rows_record_admitted_and_refused_calls`, `scope_late_queued_work_is_refused_after_revocation`. Open: closing idle bound connections and removing the listener when a grant retires, whole-window output (no capture is admitted yet). The full proof list: cover both CLI spellings, tokenless ordinary clients, omitted/bad/wrong-window/expired grants, token reuse after revocation, pre-bind notifications, memory requests and late queued work. Verify other sessions' data and whole-window output stay private. |
| Panel and both harnesses | Hosted PTY, setup, shell warning, Stop and one exact command policy for Claude and Codex. Both kinds ship in the first usable panel. Remove the older chats with the panel. | In Rush, probe both adapters with both CLI spellings and a disallowed operation. Cover bypass/full-access defaults, stale or untrusted hooks, policy changes on resume, timeout, alternate tools, shell syntax and inherited environment. Check start failure, dead listener, second window, view close and stale-session restore. |
| Make, edit, play | One create-only starter, one reversible brush edit, a render, a build and one held play on its own game. Use native owner actions and a session journal. Add methods only when their actual effects can be scoped. | Windowed run for each kind. Switch the edit target during a request, race a symlink change and a second create, inject a build failure, deny play, approve twice, interrupt and reconnect. Verify file contents, one effective launch, responsive UI, retry delay and redacted journal. |
| History and more tools | Add group undo when each admitted edit supplies a stable inverse. Expand the table by owner task. Use provider accounting as supplied. | Two documents, two agents, intervening owner edit, external save, overlapping/late turns and partial publication. A conflict preserves every document. Test existing provider confirmation, duplicate paid dispatch and unknown outcome without rebilling. For each engine row, compare declared support with a project fixture and an observed result or explicit gap. |

## Decisions

| # | Owner choice | Consequence |
|---|---|---|
| 1 | CLI through the shell, exactly `h2studio call` and `h2 studio`, with the binding token in the session environment | Common client binds on every connection. A one-line warning explains the harness boundary. |
| 2a | Edit by default | In-project edits run immediately. Games and access outside the project wait for the owner. |
| 3a | Remove both previous chats | Agent owns the hosted conversation and native rail. Without Rush the panel shows setup. |
| 4 | People track their own spend | No agent session spend limit or approval row for raising one. Existing monthly caps, ledger and provider confirmations keep their semantics. |
| 5 | Claude Code and Codex from the start | Each has its own verified launch policy and the same CLI and Studio grants. |
| 6 | Project is the granted edit target/open map plus new creations | Widening the project is an explicit owner decision. |
| 7 | Ordinary clients keep ordinary socket authority | A dedicated agent listener always requires binding. Shell confinement outside it depends on the harness. |
| 8 | Owner instructions in `notes.md` and shared skills in the repo | Both contexts use identical skill text. Setup refreshes the bundled copy. |
| 9 | Generic jobs and raw import CLIs stay outside the agent's tool set | Add narrow Studio jobs for missing operations, with owner-selected inputs and scoped outputs. |

## Not verified

- **S** Both hosted harnesses can run the exact command policy, receive the binding environment at the pinned CLI, and exclude other execution paths. Prove under the supported versions, including an ordinary command that the sandbox permits, a missing hook, a Rush-injected tool and a resumed turn. A passing prefix-rule check alone proves only how argv matches.
- **S** Studio can correlate every effect with a Rush turn across delayed jobs, rehost and interruption. Prove with interleaved owner and agent edits before enabling Undo turn.
- The scoped read is proven over real sockets in unit tests only; no Rush session has bound through it. The installed skill copy, held-call UI and engine-specific gaps have no end-to-end implementation evidence. The sketch run and the two windowed harness runs above are acceptance criteria.

## Related

[Studio Chat](studio-chat.md) · [Editor agent API](agent-api/agent-api.md) · [Projects and edit targets](studio-flow.md) · [Concepts and owner verdicts](concepts.md)
