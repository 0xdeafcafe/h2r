# Studio agent

Status: Design. Nothing here is built; the Console's Rush chat ([studio-rush-chat.md](studio-rush-chat.md)) and the Chat panel ([Chat](agent-api/agent-api-media.md#chat)) are what exists.
Code: `crates/apps/studio/src/api/scope.rs` (new: `Scope`, `Api::call_as`), `api/agent.rs` (new: `agent.*`), `app/agent_home.rs` (new: the home's files), `ui/agent.rs` (new: the view), `crates/apps/studio/src/bin/h2-editor` (`mcp`, `agent-hook`). Tests: the `agent_` and `scope_` tests in those files.
Switch: none. The view is on for every owner who has Rush.

The Studio agent is a Rush session that works inside Studio: it makes a project, edits it, builds it, plays it and shows its renders, in a view of its own. It reaches Studio through one door, an MCP bridge to this window's agent socket, and Studio gives that connection a scope. The rule that must hold: a call from the agent's connection changes nothing outside the session's project, gives no owner verdict and spends nothing past its cap, whatever the agent's harness allows.

## The view

Agent is a dock panel in every scope: right side by default, wide enough to read, and it can be dragged out as a document tab. View > Agent and the toolbar's Agent button open it. The tab shows a dot when the session needs the owner.

```text
┌ Agent ── Courtyard ─ claude · sonnet ─ [Ask|Edit|Auto] ─ $0.42 of $2 ─ ⋯ ┐
│ CONVERSATION                              │ NEEDS YOU (2)                │
│                                           │ ▸ Play Courtyard?   Allow Deny│
│  you   block out a two-base map with a    │ ▸ plan_read #12 → Review     │
│        centre tower                       ├──────────────────────────────┤
│  agent I made the map and placed 14       │ CHANGES   turn 3      Undo turn│
│        brushes. Render below.             │  blockout.add ×14  → Block-out│
│        ▸ map.new Courtyard                │  scenario.add ×16  → spawns  │
│        ▸ blockout.add ×14                 │  package.build     courtyard │
│        ▸ blockout.render → [thumb]        │ turn 2                       │
│                                           │  map.new           → Courtyard│
│                                           ├──────────────────────────────┤
│                                           │ RENDERS                      │
│                                           │ [thumb][thumb][thumb]        │
│ ┌───────────────────────────────────────┐ ├──────────────────────────────┤
│ │ message…                         Send │ │ REFUSED (1)                  │
│ └───────────────────────────────────────┘ │  plan.accept  the owner's    │
└───────────────────────────────────────────┴──────────────────────────────┘
```

| Part | Shows | Source |
|---|---|---|
| Header | project (the session's packages and maps), agent kind and model, mode, spend against the cap, a menu (New session, Stop turn, Open in Rush, Reveal home) | `agent.status` |
| Conversation | Rush's own bare view of the session: messages, tool rows, Rush's questions and permission prompts, its subagent rows | `rush open <short id> --hosted --bare` in the Console's PTY and painter (`ui/console/chat.rs`) |
| Needs you | calls Studio holds for the owner (Allow, Deny, or "Add package X to this session"), review items the agent left, and Rush's own `needs` | `agent.pending`, `review.list`, `needsYou` of `rush session info <short id> --json` |
| Changes | one row per edit, grouped by turn, newest first; a click goes to the thing in the frame; Undo turn | `agent.changes`, `nav.go` |
| Renders | every picture a call answered under the session's out folder; a click opens it, a drag puts it on a review | `agent.calls` rows with `pictures` |
| Refused | what the scope turned away, with the reason the agent read | `agent.calls` rows with `refused` |

The conversation column is Rush's view, not a redraw of it: Rush already draws approvals, questions and subagents, and keeps drawing them right as Rush changes. The rail is Studio's own data and needs nothing from Rush but turn ends.

The view replaces both older chats.

| Surface | Fate |
|---|---|
| Console drawer's Chat tab (`rush open` in the drawer) | removed; its `Chat`, `Plan` and PTY code become the view's conversation column |
| Chat panel in the bottom dock (`chat.*`, `ai/session.rs`, an OpenAI key) | removed when the view's approvals land (slice 6); its approval row and Log wording move to the view |
| `H2_STUDIO_CHAT=read-only`, `H2_STUDIO_READS` | removed; the Ask mode is the read-only session, enforced |

## Setup

Studio checks Rush each time the view opens, on a thread, and shows the first row that fails.

| Check | How | Failure the view shows |
|---|---|---|
| Rush installed | the `rush` search of `ui/console/chat.rs` (PATH, Homebrew, `~/.local/bin`, `~/.cargo/bin`) | "Rush is not installed" with the install line and Retry |
| Rush new enough | `rush --version` at or above 0.1.0-beta.41 (`--bare`) | "Update Rush" with `rush update` |
| Agent available and signed in | `rush session start` for the chosen kind; a non-zero exit's text is shown whole | Rush's own words, with Open Rush |
| Home written | `agent_home::write` succeeded and its stamp matches this Studio | the path and the I/O error |
| Bridge bound | the session's MCP bridge called `session.bind` within 20 s of its first turn | "The agent has no Studio tools": the session is stopped from the view's side (no sends), with Reveal home |
| Permission mode | `permissionMode` of `rush session info <short id> --json` is `default` | "Unfenced": the scope drops to Ask and names the mode |
| Hook live | `agent.hello {hook: true}` arrived from the home's hook before the bind | "Unfenced": the scope drops to Ask and says why |

Rush 0.1.0-beta.41 has no profiles or folder rules: `--profile` names a provider and `--agent` names the kind. Rush's default permission mode for Claude is the user's choice and may be `bypassPermissions`, so Studio always passes `--permission-mode default`.

### The agent home

The session's working folder is `<data>/studio/agent/`, never a checkout. Studio owns every file in it and rewrites them from templates built into the binary when `stamp` differs from the running Studio's.

| File | Holds |
|---|---|
| `CLAUDE.md`, `AGENTS.md` (same text) | what the agent is (Studio's in-app agent), the one door (`mcp__studio__*`), the scope's rules in words, the review and verdict rule, where renders go, `@notes.md` |
| `notes.md` | the owner's own standing instructions; the one file Studio never overwrites |
| `.claude/settings.json` | the permissions and hooks under [Fence 2](#fence-2-the-harness) |
| `.mcp.json` | one server, `studio`: `h2-editor mcp` |
| `.claude/skills/` | copies of `h2-studio-content`, `h2-art-bible`, `h2-rules`, rewritten to name MCP calls instead of `h2 studio` |
| `studio.json` | this window's socket path and Studio's version, rewritten at each launch; the bridge reads it, so a restarted Studio is found |
| `out/<session>/` | the session's renders and captures; pruned with the session |
| `sessions/<session>/scope.json`, `calls.jsonl` | the scope as granted (token hash, never the token) and the journal of every call |
| `stamp` | the Studio build that wrote the home |

### Starting the session

```mermaid
sequenceDiagram
    participant V as Studio (Agent view)
    participant R as rush
    participant A as agent (claude)
    participant B as h2-editor mcp
    participant S as Studio socket
    V->>V: agent_home::write, new token, scope.json
    V->>R: rush session start --cwd <home> --agent claude --permission-mode default --session-id <id> --name Studio --meta studio=agent --env H2_STUDIO_AGENT=<token> --json
    V->>R: PTY: rush open <short id> --hosted --bare
    R->>A: start in <home>: CLAUDE.md, settings.json, .mcp.json
    A->>B: spawn (stdio MCP)
    B->>S: session.bind {token}
    S-->>B: {scope, project, mode}
    A->>B: studio_call {method, params}
    B->>S: method (on the bound connection)
    S-->>V: journal row, rail redraws
```

| Choice | Where | Default |
|---|---|---|
| Agent kind | header menu; only supported kinds are listed | `claude` |
| Model, effort | header menu, passed as `--model`, `--effort` | Rush's default |
| Mode | header: Ask, Edit, Auto | Edit |
| Project | the package that is the edit target and the open map when the session starts; packages the session makes are added | the edit target |

The session id, kind, model and mode are `agent` in `<data>/studio/session.json`, in place of `rush_chat`.

## Limiting it to Studio

Three fences, each for a different question.

```text
 ┌ Fence 1: cwd = <data>/studio/agent ─────────────────────────────────┐
 │  ┌ Fence 2: harness (settings.json deny + default-deny hook) ─────┐ │
 │  │   agent ──► mcp__studio__*  ──► h2-editor mcp ──┐              │ │
 │  │   agent ──► Read under home, packages, maps     │              │ │
 │  │   agent ──X Bash, Write, Edit, Web*, mcp__rush__*, other MCP   │ │
 │  └─────────────────────────────────────────────────│──────────────┘ │
 └────────────────────────────────────────────────────│────────────────┘
                                                      ▼
                         ┌ Fence 3: Studio scope (bound connection) ┐
                         │ class · project · owner-only · caps · log│
                         └──────────────────────────────────────────┘
```

| Question | Fence that answers it | Standing |
|---|---|---|
| What can the agent do inside Studio? | 3, the scope | the guarantee: Studio's code, Studio's tests, the same for every agent kind |
| What can the agent touch outside Studio (files, shell, network, other agents)? | 2, the harness | the guarantee for supported kinds only; Studio cannot enforce it, so it detects it (Bridge bound, Hook live) |
| Can the agent reach the socket around the bridge? | 2 (no shell), then the peer check of fence 3 | defence in depth |
| What does the agent see by default? | 1, the home | defence in depth, and the reason no repo `CLAUDE.md`, memory of a checkout or source tree is in its context |

The token is a mark, not a key: an unbound connection keeps the owner's full authority, as `h2 studio` and lane agents have. A leaked token grants less than no token. Processes of the same user with a shell are the owner; nothing here claims otherwise.

### Fence 1: the home

`--cwd <home>`. The home holds no code and no project. The agent's reads of project files go through the API or through `Read` rules that name the data folders.

### Fence 2: the harness

`.claude/settings.json`, written by `agent_home::write` with absolute paths:

| Key | Value |
|---|---|
| `permissions.allow` | `mcp__studio__*`, `Read(//<home>/**)`, `Read(//<data>/packages/**)`, `Read(//<data>/maps/**)`, `Glob`, `Grep`, `Skill`, `TodoWrite` |
| `permissions.deny` | `Bash`, `Write`, `Edit`, `NotebookEdit`, `WebFetch`, `WebSearch`, `Agent`, `mcp__rush__*`, `Read(//<data>/studio/agent/sessions/**)`, `Read(~/.ssh/**)`, `Read(~/.config/**)` |
| `enabledMcpjsonServers` | `["studio"]` |
| `hooks.PreToolUse` (matcher `*`) | `h2-editor agent-hook pre`: default deny |
| `hooks.SessionStart` | `h2-editor agent-hook start`: sends `agent.hello {hook: true}` |

The hook is the default-deny: it reads the tool call on stdin and allows only `mcp__studio__*`, and `Read`, `Glob` and `Grep` whose path resolves (symlinks followed) under the home, `<data>/packages` or `<data>/maps`. Anything else, including MCP servers and tools the owner's user settings or Rush add, is denied with the text in [Refusals](#refusals). Deny rules beat an allow from any settings level, and a hook runs in every permission mode.

`mcp__rush__*` is denied because Rush gives its sessions tools that start other agents (`spawn_agent`, `start_agent`) in other harnesses with other fences. `Agent` is denied so no subagent runs with a different tool set.

The bridge offers four tools, not one per method, so the method table costs no context.

| Tool | Does |
|---|---|
| `studio_call {method, params}` | one socket call on the bound connection; the answer, or the refusal |
| `studio_methods {query?, namespace?}` | `session.methods` filtered, with each method's class and whether this scope allows it |
| `studio_look {path}` | a picture under `out/<session>/` as MCP image content, so the agent sees its renders |
| `studio_wait {ticket?, review?, job?, timeout_ms?}` | holds for an owner answer, a verdict or a job (`agent.wait`, `review.wait`, `job.list`) |

| Agent kind (`rush session start --agent`) | Standing | Why |
|---|---|---|
| `claude` | supported | project settings, deny rules, hooks and `.mcp.json` in the cwd |
| `codex` | planned (slice 10) | has MCP and a sandbox; Studio must be able to write and verify its config from the home first |
| `copilot`, `gemini`, `kimi`, `opencode`, `vibe` | not offered | no fence 2 that Studio can write and detect; fence 3 alone would leave shell and network open |

### Fence 3: the scope

The socket gives each connection an id and its peer's pid (`api/server.rs`: `Incoming {request, reply, conn, peer}`). `session.bind {token}` ties the connection to a `Scope`; `Api::pump` then runs its calls through `Api::call_as(app, actor, method, params)`. A connection whose peer descends from the session's Rush host is given the session's scope without a token (macOS `LOCAL_PEERPID`, then parent pids up to `hostPid` of `rush session info --json`), so a shell the agent should not have still lands inside the scope.

Every `MethodDef` carries a class. A method with no class is refused to a scoped connection.

| Class | Examples | Ask | Edit | Auto |
|---|---|---|---|---|
| `read` | `*.list`, `*.read`, `*.get`, `session.*`, `problems.list`, `check.run` | run | run | run |
| `view` | `nav.go`, `view.camera`, `doc.open`, `tag.view`, `shell.open`, `inspect.mode` | run | run | run |
| `render` | `model.render`, `ui.render`, `hud.render`, `blockout.render`, `view.snapshot`, `shell.capture` (out forced under `out/<session>/`) | run | run | run |
| `edit` | `blockout.add`, `scenario.set`, `tag.set`, `script.*` edits, `rules.set`, `plan.sketch`, `plan.draft` | refused | run, in project | run, in project |
| `write` | `doc.save`, `package.build`, `package.item.add`, `map.new`, `package.new`, `rules.save`, `ground.build` | refused | run, in project | run, in project |
| `run` | `game.start`, `game.play`, `package.play`, `project.play`, `game.preview`, `game.audio`, `playtest.run`, `world.lighting`, `world.sun`, `clouds.set`, `game.vr`, `game.grip` | refused | held for the owner | run |
| `spend` | `image.generate`, `concept.generate`, `look.generate`, `ai.generate`, `voice.say` (paid providers) | refused | run under the caps, else held | same |
| `owner` | `plan.accept`, `look.accept`, `image.accept`, `image.apply`, `review.resolve`, `ai.accept`, `ai.budget.set`, `agent.approve`, `agent.mode`, `agent.undo`, `package.enable`, `package.export`, `history.commit`, `history.restore`, `workspace.prune`, `studio.update`, `studio.restart`, `job.start` | refused | refused | refused |
| `host` | `source.open`, `doc.save_as`, `tag.export`, `import.*`, `package.import`, `workspace.extract` with a path outside the project | refused | held: the owner picks the path | held |

| Check | Rule | Where |
|---|---|---|
| Class | the table above, by the scope's mode | `scope::admit`, before `Api::call` |
| Project | a `write` or `edit` names, or resolves to, a package or map in `scope.project`; `map.new` and `package.new` add what they make | `scope::admit` for params; the package store's write seam checks the actor again, so a method that writes somewhere its params did not say is refused |
| Paths | a param marked as a path (`out`, `path`, `dir`, `file`, `dest`) resolves under the project's folders or `out/<session>/`; render outs are rewritten there | `scope::admit` |
| Owner-only | class `owner` always; `review.resolve` keeps its own refusal for every socket | `scope::admit`, `api/review.rs` |
| Caps | per session: paid spend (default 2 USD, `ai/budget.rs` holds count), calls a minute (120), game starts a turn (3). The provider's monthly cap still applies | `scope::admit`, `ai/budget.rs` |
| Journal | every call, admitted or not: time, turn, method, params digest, class, verdict, target, undo step, pictures | `sessions/<id>/calls.jsonl`, the Log (`Agent called <method>`) |

### Refusals

A refusal is the socket's `REFUSED` with `data: {scope: "agent", why, hint, ticket?}`. The bridge returns it as the tool's result, so the agent reads it and carries on.

| `why` | Text the agent reads | In the view |
|---|---|---|
| `owner_only` | `plan.accept is the owner's. Leave it for review (review.add) and read the verdict with studio_wait` | a Refused row; the review item, if left, is under Needs you |
| `mode` | `tag.set edits, and this session is in Ask. The owner can switch it to Edit` | a Refused row with Switch to Edit |
| `outside_project` | `package "pogo" is not in this session's project (courtyard). Ask the owner to add it` | Needs you: Add pogo to this session, Deny |
| `needs_owner` | `game.play waits for the owner: ticket 7. Call studio_wait {ticket: 7}` | Needs you: Allow, Deny; Allow runs the held call and answers the wait |
| `over_cap` | `this session has spent 2.00 of 2.00 USD. The owner can raise the cap` | Needs you: Raise to…, Deny |
| `unclassified` | `<method> is not open to the agent session` | a Refused row |
| hook (fence 2) | `Studio's agent works only through the studio tools. Bash is not available here; say what you need and the owner can do it` | Rush's own tool row in the conversation |

## Capabilities

Each row is a route through the API as it stands, and what has no method. A missing method belongs to the design named; this page only says the agent will call it. Proposed names are placeholders for that design's choice.

| Capability | Route today | Class | Missing |
|---|---|---|---|
| Make a project | `map.new {name, kind, template}`, `package.new`, `package.target`, `history.start` | write | none |
| Block-out and plan | `blockout.*`, `plan.sketch`, `plan.draft`, `plan.generate {draft}`, `plan.check`, `ground.build`; `plan.accept` is the owner's | edit, write | none |
| Concepts and look | `concept.estimate`, `concept.generate`, `concept.result`, `look.measure`, `look.suggest`, `look.draft`, `look.generate`; picks and Accept are the owner's ([concepts.md](concepts.md)) | spend | none |
| Tags | `tag.*`, `asset.*`, `edits.*`, `patches.*` into the edit target | edit | none |
| Scenario | `scenario.*`, `volume.*`, `markers.*`, `forge.*` | edit | none |
| Scripts and rules | `script.*`, `rules.open`, `rules.set`, `rules.save`, `rules.run`, `rules.reload` | edit, write, run | none |
| Content | `model.*`, `import.*`, `sound.*`, `bitmap.*`, `pixels.*`, `ui.*`, `hud.*`, `shader.*` | edit, host | none |
| Build and check | `package.check`, `package.build`, `project.build`, `check.run`, `problems.list` | write, read | none |
| Play and preview | `package.play`, `project.play`, `game.start`, `game.connect`, `game.preview`, `game.audio`, `playtest.run`, `stage.*` | run | none |
| Renders | `model.render`, `ui.render`, `hud.render`, `blockout.render`, `card.render`, `view.snapshot`, `shell.capture` | render | none |
| Lighting: view | `view.lighting` (the Draft), `world.lighting {retail, vibey, dynamic}`, `inspect.mode {lightmap, lightmap_density, lightmap_seams, lights}` | view, run | none |
| Lighting: sun and clouds | `world.sun {yaw, pitch, scale, sweep, reset}`, `clouds.params`, `clouds.set` on the paired game | run | saving a tuned sun or cloud layer into the package (`clouds.save`, `world.sun.save`) |
| Lighting: bake | `map.new` bakes a starter lightmap inside its build | write | a bake of the open map as a job (`light.bake`, with `job.list` progress) |
| Halo 1 and Halo 3 imports | the CLI's `h2 import halo1` and `h2 import halo3`; `source.open` opens a converted Halo 1 map; `workspace.import` is planned | host | an import as a Studio job (`import.game {game, map}`) |
| A tag's source format | `asset.list` rows carry `format` (`halo2`, `halo1`, `halo3`) and `label` (`bipd·h1`) ([source-formats.md](../../formats/tags/source-formats.md)) | read | `format` on `tag.read` and `tag.list` |
| A tag's engine capabilities | none | read | what Halo 1, 2 and 3 data a tag carries and which engine path runs it (`tag.engines {tag}`) |
| A Halo 1-only, 2-only or 3-only map | `map.new` builds over the open Halo 2 source only; a level takes a sandbox through the `game.sandbox` setting (`content/*/sandboxes/*.sandbox.yaml`) | write | `map.new {sandbox}` and a read of the sandboxes (`sandbox.list`) |
| Per-engine sandbox settings from rules | `rules.*` edits and runs a script; no `movement` field or capability is in the sandbox files or `h2 rules caps` of this checkout | edit | the sandbox's `movement: halo1, halo2, halo3` field, its rules capability, and `sandbox.get`, `sandbox.set` |
| Physics across engines | `model.physics.shapes`, `model.physics.set`, `collision.at`, `collision.surfaces`, `collision.objects` | read, edit | a view of one engine's movement and collision model on the bench (`bench.physics {engine}`) |
| First-person models across engines | `model.read`, `model.render`, `stage.*` on one tag | render | the first-person set per engine for a weapon or biped (`model.fp {tag, engine}`) |
| VR across engines | `game.vr`, `game.grip`, `model.grip_draft`, `vr.bench.*` | run, edit | an engine argument on `vr.bench.weapons` and `vr.bench.hold` |

### Live edits and undo

A scoped call runs through `Api::call`, between frames, like any socket call: the owner sees each edit land in the open document.

| Rule | How |
|---|---|
| An agent edit is an undo step in the document's own stack, labelled `Agent: <method>` | `Api::call_as` passes the actor to the document's commit |
| The owner's undo key undoes it like any step | no separate stack |
| Undo turn undoes a turn's steps, newest first, in each document they touched | `agent.undo {turn}`; refused for a document where a step of the owner's sits above the agent's, naming it |
| A turn is the calls between two turn ends | `rush session wait <id> --until turn` on a thread, numbered by `turn` of `rush session info --json`; with no answer, a 30 s gap |
| Files a turn wrote (a build, a new map) are listed, not undone | the Changes row carries the path and Reveal |
| The agent cannot undo the owner | `doc.undo` from a scoped connection undoes only a step labelled as this session's |

## Interfaces

| Method | Class | Params | Answers |
|---|---|---|---|
| `session.bind` | read | `token` | `{session, mode, project, caps}`; an unknown token is `REFUSED` and the connection is closed |
| `agent.hello` | read | `hook` | `{}`; marks the session's hook as live |
| `agent.status` | read | none | `{setup: [{check, ok, why}], session, kind, model, mode, project, bound, hook, spend, caps, turn, needs}` |
| `agent.start` | owner | `kind?, model?, effort?, mode?, project?` | `{session}`; writes the home, starts the Rush session |
| `agent.send` | owner | `text` | `{turn}`; `rush session send <id>` with the text on stdin |
| `agent.stop` | owner | none | `{interrupted}`; `rush session interrupt <id>`. Never `rush session stop` |
| `agent.mode` | owner | `mode` | `{mode}` |
| `agent.project` | owner | `add?, remove?` | `{project}` |
| `agent.calls` | read | `since?, limit?` | journal rows `{i, turn, method, class, verdict, why?, target?, goto?, pictures?, usd?}`, `next` |
| `agent.changes` | read | `turn?` | `{turns: [{turn, rows: [{doc, method, count, goto, undoable}], files}]}` |
| `agent.pending` | read | none | `[{ticket, method, params, why, asks}]` |
| `agent.approve` | owner | `ticket, allow, add_project?, cap_usd?` | `{resolved}`; the held call runs at the next frame |
| `agent.wait` | read | `ticket, timeout_ms?` | the held call's answer, or `{resolved: false}`; holds its connection as `review.wait` does |
| `agent.undo` | owner | `turn` | `{undone: [{doc, steps}], refused: [{doc, why}]}` |

`session.methods` rows gain `class`. The `owner` class is refused to a scoped connection only; the window and an unbound socket call them as before.

| Command | Does |
|---|---|
| `h2-editor mcp` | the stdio MCP bridge: reads `studio.json` and `H2_STUDIO_AGENT`, binds, serves the four tools |
| `h2-editor agent-hook pre`, `start` | the hook of fence 2 |

## Slices

| # | Slice | Proof |
|---|---|---|
| 1 | Method classes: `MethodDef::class` on every method, `class` in `session.methods` | `scope_every_method_has_a_class`; a snapshot of method to class that a new method fails until classed |
| 2 | Connection identity and scope: `conn` and `peer` on `Incoming`, `session.bind`, `Api::call_as`, `scope::admit`, the journal | `scope_ask_refuses_every_edit`, `scope_write_outside_the_project_is_refused`, `scope_owner_methods_are_refused_in_every_mode`, `scope_path_params_stay_in_the_project`, `scope_unbound_socket_is_unchanged`, `scope_unknown_token_closes_the_connection` |
| 3 | The write seam checks the actor | `scope_a_method_that_writes_another_package_is_refused_at_the_store` over every `write` method with a fake store |
| 4 | Agent home and setup: `agent_home::write`, the start line, the setup checks against a fake `rush` | `agent_home_files_match_their_goldens`, `agent_start_args_use_the_home_and_default_mode`, `agent_setup_reports_each_failure`, `agent_notes_md_is_never_overwritten` |
| 5 | Bridge and hook: `h2-editor mcp`, `h2-editor agent-hook` | `agent_bridge_binds_before_its_first_call`, `agent_hook_denies_everything_but_the_studio_tools` (Bash, Write, `mcp__rush__spawn_agent`, a symlinked Read), `agent_bridge_look_answers_only_session_pictures` |
| 6 | The view: conversation column, rail, held calls (`agent.pending`, `agent.approve`, `agent.wait`); the Chat panel and the Console's Chat tab removed | `agent_held_call_runs_once_allowed`, `agent_denied_call_answers_the_wait`, rail rows from a journal fixture, a `shell.capture` of the view |
| 7 | Turns and undo: actor labels, `agent.changes`, `agent.undo` | `agent_turn_undoes_as_the_owners_steps`, `agent_undo_stops_at_the_owners_step`, `agent_cannot_undo_the_owner` |
| 8 | Caps: session spend, call rate, game starts | `scope_spend_past_the_cap_is_held`, `scope_holds_count_against_the_cap` with the fake provider |
| 9 | Peer check: a descendant of the session's host is scoped without a token | `scope_descendant_of_the_host_is_scoped` with a spawned child |
| 10 | Codex: its home files, its detection | as slices 4 and 5 for `codex` |
| 11 | Live proof on a windowed Studio with Rush | the run under [Not verified](#not-verified), recorded in `notes/` |

Slices 1 to 3 close the "scoped agent session" that [concepts.md](concepts.md) names and stand without Rush. Slices 4 to 6 are the smallest agent the owner can use.

## Rules and limits

| Rule | Why |
|---|---|
| A scoped connection is default-deny: no class, no call | a new method is closed to the agent until someone classes it |
| The scope is enforced where the call is dispatched and again where a package is written | a method's params are not proof of where it writes |
| Verdicts stay the owner's in every mode | Auto widens `run`, never `owner` |
| Studio never runs `rush session stop`, and never edits Rush's config | the conversation outlives the view; Rush is the owner's tool |
| Studio does not offer an agent kind whose harness it cannot fence and detect | fence 3 does not cover shell or network |
| The home is rewritten, not merged | the fence's files cannot drift; `notes.md` is the owner's |
| An unbound socket keeps full authority | `h2 studio`, lanes and tests are the owner's own clients |

| Risk | Answer |
|---|---|
| Rush or Claude Code does not load the home's settings, hook or `.mcp.json` when hosted headless | the Bridge bound and Hook live checks; unfenced means Ask |
| No single package write seam exists | slice 3 makes one; until it lands the project check rests on params alone and Edit mode says so in the header |
| The owner's user-level Claude settings allow tools or add MCP servers | project deny rules and the default-deny hook |
| The agent reads a prompt injection in a tag string, a script or an imported file | it can still only call scoped methods; `owner`, `host` and `run` wait for the owner |
| `--env` is fixed at the session's first start | the bridge reads `studio.json` for the socket; the token's hash is in `scope.json`, so a restarted Studio knows the session |
| Game starts and builds peg the machine | the `run` class is held in Edit, capped a turn in Auto |
| Rush's JSON shapes change | the view parses none of the conversation; it reads `needsYou`, `turn`, `permissionMode` and `hostPid` of `rush session info --json` and the exit of `wait` |

## Decisions

| # | Question | Pick | Other choices |
|---|---|---|---|
| 1 | The conversation | Rush's bare view in a PTY, with a native rail | a native conversation drawn from `rush session watch --json` |
| 2 | The older chats | remove both the Console's Chat tab and the Chat panel | keep the Chat panel for owners without Rush |
| 3 | The agent's door | an MCP bridge with four tools and no shell | `Bash(h2-editor call:*)` allowed; one MCP tool per method |
| 4 | Default mode | Edit: edits run, games and paths wait | Ask; Auto |
| 5 | Project | the edit target and open map, plus what the session makes | the whole data folder; one package only |
| 6 | Session spend cap | 2 USD, raised from Needs you | none beyond the monthly cap; every paid call asks |
| 7 | Agent kinds | `claude` only, `codex` after slice 10 | every kind Rush has, with an "unfenced" warning |
| 8 | Unbound socket | unchanged, full authority | every client needs a grant |
| 9 | Owner instructions | `notes.md` in the home | the repo's `AGENTS.md` and skills as they are |
| 10 | `job.start` and CLI imports | `owner` until each has its own method | let the agent start named jobs |

## Not verified

- **S** Claude Code hosted by Rush loads `.claude/settings.json`, hooks and `.mcp.json` from the session's cwd, and `enabledMcpjsonServers` skips the server prompt. Verify: slice 11's first step.
- **S** `--permission-mode default` on `rush session start` overrides Rush's own default mode for Claude (the Permission mode check reads the result), and deny rules hold in `bypassPermissions`. Verify: a canary session asked to run `ls`.
- **S** The pid `LOCAL_PEERPID` gives for the bridge descends from `hostPid`. Verify: `rush session info --json` beside `ps -o ppid`.
- **S** The values `needsYou` takes for a held permission prompt, and the exit states of `rush session wait --until turn` (0, 2, 3 by its help). Verify: read them from a session that waits.
- The live run: a new session asked to run a shell command, write a file in the home folder, accept its own plan, edit a package outside the project and spend past the cap (each refused, each in the rail); then to make a map, block it out, render it, build it and play it, with Undo turn after.

## Related

- [Studio Rush chat](studio-rush-chat.md): the session, PTY and `rush` command lines this view takes over.
- [Editor agent API](agent-api/agent-api.md), [Chat](agent-api/agent-api-media.md#chat), [Reviews](agent-api/agent-api-media.md#reviews).
- [Concepts](concepts.md): owner-only verdicts and the scoped session it asks for.
- [Studio flow](studio-flow.md), [editor.md](editor.md): packages, the edit target, New maps.
- [Source formats](../../formats/tags/source-formats.md): the `bipd·h1` marker.
