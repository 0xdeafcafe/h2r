# Notes for coding agents

## No Python

No Python in this repo: not for tools, checks, hooks, test drivers,
probes or throwaways. Write it as an `xtask` subcommand (Rust) when it
belongs to the project's tooling, a Go program when it stands alone, or
shell for a few lines of glue. Don't extend an existing `.py` file: port
it. `scripts/agent-no-python.sh` refuses new `.py` files and
any `python`, `pip` or `uv` command for agents, one-liners included.

## Subagents and searches

- **Choose whether a helper needs your history.** In Codex, `spawn_agent`
  copies your whole conversation unless you pass `fork_turns="none"`, and
  the helper resends it with every request. Decide each time:
  - **Fork (`"all"`)** when the job depends on what you have already read or
    decided and explaining it would take longer than doing it: a short
    follow-up, a second look at the same code, or when your conversation is
    still small.
  - **Start fresh (`"none"`)** when the job stands alone, will take many
    steps, or is one of several running at once, above all when your
    conversation is long. Give it a brief: the goal, the files, the
    rules that apply, how to check it and what to report.
- **Search with `rg -n <pattern> <path>` or `git grep -n`.** Recursive
  `grep` is refused.
- **More than 15 words to find:** write them to a file, one per line, and
  run one pass, `rg -n -F -w -f words.txt <path>`. Long `a|b|c` patterns
  and one search per word are refused.

## Use the agent API

When you need to see, drive or check the running game or the editor, use
the agent API. Don't screen-scrape, read process memory by hand, drive the
UI with synthetic input, or add one-off debug hooks.

- The game: `h2 agent` ([docs/extensions/agent/agent-api.md](docs/extensions/agent/agent-api.md)).
- The editor: `h2studio`'s socket API ([docs/apps/studio/agent-api/agent-api.md](docs/apps/studio/agent-api/agent-api.md)).

`session.methods` lists every method each API offers.

See the [Studio agent skill](.claude/skills/h2-studio-agent/SKILL.md) to drive Studio as an agent: attach, call, read refusals and held calls, and leave owner verdicts (Accept, Key, settle, approve) to the owner, stopping at `review.add`.

See the [block-out skill](.claude/skills/h2-blockout/SKILL.md) to start a map from a committed sketch (`plan.*`, `blockout.*`) up to the owner's Accept.

See the [concepts and look skill](.claude/skills/h2-concepts-look/SKILL.md) for concept boards (`concept.*`, Codex by default) and the material look (`look.*`).

See the [agent API skill](.claude/skills/h2-agent-api/SKILL.md) for running-game checks and the [lab skill](.claude/skills/h2-lab/SKILL.md) for runs on another Mac.

Content (models, weapons, objects, sounds, UI screens, HUD pieces) goes
through Studio, the content workbench: open it there, render it
(`model.render`, `ui.render`, `hud.render`), run `check.run`, and preview
it on a running game with `pair.preview` and `pair.audio`. A content
lane's report attaches the render paths, the check output and the
preview results. See the [Studio content skill](.claude/skills/h2-studio-content/SKILL.md).

Original geometry, plans, materials and pictures meant to look like Halo 2
take a brief from the visual bible first (`reference.brief`), cite the
cards used and stop cards at `proposed`. Agents never send disc pictures by
themselves. A person who picks one in Studio can send it by pressing Make.
See the [art bible skill](.claude/skills/h2-art-bible/SKILL.md).

See the [rules skill](.claude/skills/h2-rules/SKILL.md) to write, check, test and ship a game type script (`h2 rules`, `h2 variants port`); scenarios are its test, not the game.

If the API can't do what you need, don't route around it. Decide whether
the API should be expanded to cover it:

- **Expand it** when the need will come up again: a new view of game or
  editor state, a new action, or a new check. Add the method with its
  params, result and tests, and document it in the API's doc. Then use it.
- **Don't expand it** only for a genuine one-off that no later agent or
  test will need. Say in your report why the API wasn't used and why it
  wasn't expanded.

In both cases, record the decision in your report or commit message.

Use the agent API whenever it can do the job, before anything else.

## Other games (Halo 1, Halo 3, later)

Code for one game other than Halo 2 goes in a new crate at
`crates/games/<game>-<role>` (`h1-render`, `h3-convert`), plugs into the
engine through a seam (a trait and registry in the engine crate, called
from the app), and is listed under `[games]` in
`scripts/crate-domains.toml`. Engine crates never name a game: no
`h1_`/`h3_` modules, no game crate dependency, no per-game tables. Don't
add to the existing `h1*`/`h3*` code in engine crates; it moves later.
See [docs/dev/multi-game.md](docs/dev/multi-game.md).

## Build fast

- **Concurrent agent builds.** Run `scripts/agent-build --status` for the
  current job budget. Prefix local agent builds, checks and tests with
  `scripts/agent-build`, as in `scripts/agent-build cargo check -p cli --tests`
  or `scripts/agent-build cargo xtask test -p cli`. Run one build at a time
  in each worktree. Run standalone compilers, replays and other CPU-heavy
  helpers with `scripts/agent-build --worker COMMAND [ARGS...]`. Give each
  concurrent worker its own invocation. Leave the owner's direct builds
  and play commands alone.
- **Idle lab.** To check the CLI and game image on another machine, use
  `h2 lab build --host NAME --branch NAME --build-env H2_OPT=2 --wait`
  with the idle host and a local branch containing the changes. Check the
  reported commit. Local uncommitted edits stay here.
  For a focused type check on an updated host, use
  `h2 lab build --host NAME --branch NAME --check PACKAGE --wait`.
  Repeat `--check` for each package. This compiles test sources without
  running tests or building an image.
- **Game image (`h2 build`):** set `H2_OBJ_CACHE=~/Library/Caches/h2recomp/obj`
  on every `h2 build`/`h2 emit`. Clang objects are then reused across output
  dirs and worktrees. Without it, each new `--out` recompiles all ~1000
  shards (about 16 minutes at `H2_OPT=2`); with it, only the shards whose
  C changed are rebuilt. Reuse the same `--out` for repeated builds too, so
  the emit receipt skips lifting and C emission
  ([docs/recompiler/emit/build-cache.md](docs/recompiler/emit/build-cache.md)).
- **Game checks run on the clang tier, the game players run.** `.claude/settings.json`
  sets `H2_TIER=clang` and `H2_OBJ_CACHE` for every agent command, so
  `h2 run`, `h2 sim`, `h2 serve` and `h2 build` use clang's module, rebuilt
  only for the shards whose C changed. Don't use the fast (Cranelift) tier
  for checks or measurements: it runs the game differently (no direct
  calls) and its numbers don't carry to the real game
  ([docs/recompiler/clif/cranelift-tier.md](docs/recompiler/clif/cranelift-tier.md)).
  Agents in other harnesses set `H2_TIER=clang` themselves.
- **Incremental is off for agents.** `.claude/settings.json` sets
  `CARGO_INCREMENTAL=0`: kache's incremental state was 10 to 26 GB a target
  and filled the Builds volume. `cargo xtask test` deletes its test
  executables after the run. Agents in other harnesses set it themselves.
- **`H2_OPT` must match** between `h2 build` and `h2 run`/`h2 sim`, or the
  image silently recompiles.
- **Rust:** kache is the machine-wide `rustc-wrapper` (`~/.cargo/config.toml`),
  so compiles are shared between target dirs. Keep one target dir per
  worktree for a whole session, rather than deleting it between runs. Check
  before testing (`cargo check -p <crate> --tests`), and test only the crates
  a change touches (`cargo xtask test -p a -p b`).
- **Forced for agents:** `scripts/agent-hook cargo-guard` (a hook in
  `.claude/settings.json`) refuses `cargo test`, `cargo install` and cache
  overrides; test with `cargo xtask test -p <crate>`
  ([docs/dev/build-speed.md](docs/dev/build-speed.md), "6. Agents and the caches").
- **Headless host:** `cargo check -p cli --no-default-features --features host`
  covers the Linux host's feature set without a cross build.
- **Parallel work:** hand separate pieces to several subagents, then build
  and test their branches together in one pass.

## Keep the docs current

Docs state the current design. Git has the history. When your change
alters behaviour, an interface, a switch, an environment variable or a
path that a doc names, update that doc in the same branch.

- Find the docs: `git grep -n '<symbol, switch or path>' -- docs`, and the
  `docs/...` paths in the comments of the code you changed.
- Edit the page so it reads as if it had always been this way: present
  tense, the code path cited, no "now", "previously" or dates, no
  changelog, no "as built" section. Delete what is no longer true.
- Measurements, experiment results and research records go in
  `docs/<area>/notes/`, dated, with the commit and how to reproduce them.
  A design page links to the note for its numbers. An experiment that
  lost gets a row in the area's `notes/not-adopted.md`.
- A page lives at `docs/<group>/<crate>/` for the crate that owns it, with
  topic folders below a crate that has many pages. Move one only with
  `cargo xtask docs-move` (dry run, then `--apply`), which repoints every
  citation. Don't rename a heading that code comments cite. For a new
  page, copy the template in `docs/meta/docs-style.md` and add one line
  to `docs/README.md`.
- Switches and environment variables are listed once, in
  `docs/runtime/switches.md`.
- A lane's contract, handoff or checklist for the coordinator goes in
  your report, not in `docs/`.
- Run `cargo xtask docs-check <the docs you touched>`. Clear what
  it prints, or say in your report why a finding stands.
