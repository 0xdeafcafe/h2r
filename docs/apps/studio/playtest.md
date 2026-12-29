# Playtests and simulations: headless matches on the map being edited

Status: Design, in part built. `h2 sim`, its match and batch files, its reports, the spatial trace and its measures, and the bots are built ([sim.md](../../live/sim-bench/sim.md), "The spatial trace"; [bots.md](../../live/bots/bots.md)), and so are the static checks and `playtest.static`, and the runner's logic and `playtest.run`, `status`, `result` and `cancel` over a `Source` (the build, the bots' mesh and the sim) that tests fake. The overlays and the panel are built over the result the runner publishes, and so are `playtest.compare` and the difference layers. The real `Source` is built (`SimSource`: a headless `h2 sim batch` child), so `playtest.run` plays a saved map; the run on save and the pool are not built.
Code: `crates/apps/studio/src/app/playtest_static.rs` (the static checks), `crates/apps/studio/src/api/playtest.rs`, `crates/live/sim-bench/src/spatial.rs` (the trace and its measures), `crates/extensions/game-core/src/sim_glue.rs` (the observers), `crates/apps/studio/src/app/playtest.rs` (the runner, its `Source`, the baseline and `compare_runs`), `crates/apps/studio/src/app/playtest_sim.rs` (the real `Source`), `crates/live/sim-bench/src/spatial/compare.rs` (the comparison), `crates/apps/studio/src/app/playtest_shown.rs` (the result on show), `crates/apps/studio/src/viewport/playtest.rs` (the overlays), `crates/apps/studio/src/ui/screens/training/` (the pages of a result and of the superbounce simulation), `crates/apps/studio/src/app/playtest_ask.rs` (what the page asks for), `crates/apps/studio/src/app/playtest_words.rs` (a result in words), `crates/apps/studio/src/ui/screens/world/playtest.rs` (the World's pane) and `crates/apps/studio/src/app/simulation.rs` (the superbounce simulation). Tests: `app::playtest_static::tests`, `api::tests::playtest_tests`, `sim::spatial::tests`, `app::playtest::tests`, `app::playtest_sim::tests`, `sim::spatial::compare::tests`, `viewport::playtest::tests`, `app::playtest_ask::tests`, `app::playtest_words::tests`, `app::simulation::tests`, `app::simulation::said::tests`, `ui::screens::training::tests`, `ui::screens::world::playtest::tests`.
Switch: none.

While a map is being made, Studio plays it: bot matches on the current
build, with no window, many at once and faster than real time. What
happened in them comes back as layers over the viewport: where players
die, which spawns are unfair, where they walk and where they never go,
how far apart they fight, which weapons are left lying, where a bot got
stuck. An edit makes the result stale and a new run compares itself
with the last. The rule that must hold: a result names the map build,
the match file and the seeds it came from, and the same three give the
same result, so a difference between two results is the edit's and not
the dice's.

**Level checks** opens [the installed level ledger](level-checks.md) and its saved fault, physics and campaign reports.

## Play setup

**Sandbox and loadout** in the toolbar's **Played as** list edits
one choice per open map for the session. Pick [Map native](editor-play.md#sandbox)
or one game's preset. **Physics** is one game's for everything that moves in the
match, or the level's own
([physics.md](../../games/h1/physics.md#one-physics-for-the-match)). **Mix sources** opens the mixer. Multiplayer and
Campaign each have Gameplay, Weapons, Vehicles, Players, AI characters and
HUD, and both share one Physics. Map follows the level. Own lists installed alternatives. A row's tip
names what follows it. **Try mix** plays the level once. In the Mixes pane's
options menu, **Use for Play** changes the session's setup. **Next load**
marks differences from a connected Studio launch, and **Reload to use them**
applies the draft and starts play.
The backdrop uses the open level's picture while its HUD source changes.

Type a **Name** in Properties to save the choices as a mix in the working
package. The Mixes pane has **New mix**, **Duplicate** and **Delete**. A
saved mix with changes has a star until you save it with **Save**, and
typing another name renames it. Undo takes back each of these. Bind the saved mix to that package, its
map variant or a game type. An explicit setup takes priority. Forge checks
the selected variant and Play checks the game type before the package.
The package journal covers changes to `sandbox-mixes.json`. Equivalent
choices may reopen as inherited when they have the same canonical ID.

On multiplayer maps, choose a primary, secondary and starting grenades
or leave each to the game mode. Long lists open a searchable picker with
weapons and game settings in groups. The preview names the selection,
with its stock tag path where Studio knows it. **Use it** stages the
choice. A script can replace these choices on spawn.

**Apply** ends Studio's game for that map. With live World on, Studio
prepares the new setup at rest. **Defaults** stages a reset, and is off when the choices are the game's own, and **Cancel**
leaves the current setup alone. The source variant and player settings
stay unchanged.

These choices apply to interactive Play and to a game type played from the
World's Playtest pane. Recorded matches and the superbounce simulation keep
their own match inputs.
See [the agent interface](agent-api/agent-api-pairing.md) for `game.settings`.

`shell.dialog {id:"play-setup"}` queues the popup, which opens under
**Played as** once the panes stand. Use `shell.capture` with the default
settling frames to
inspect the form without starting Play.

## How it works

### What a run is

`playtest.run` refuses at once what can be told at once (a bad number, a
script that does not build, unsaved edits, no `h2`), enters the run and
answers with its name. The rest goes on behind the answer
(`api::playtest::Playtest::prepare`), a step each time the run is looked
at: the page and an open window look at it every tenth of a second, an
agent through `playtest.status`. Its `preparing` says what is being done,
and its `why` what kept the matches from beginning. With `wait` the call
answers once the matches have begun. In order (`app::playtest::Runner`):

1. **Build.** The open project is built
   ([tag-workspace.md](../../tools/workspace/tag-workspace.md), "Projects"). Its build key
   names the map.
2. **Static checks** (below), once the bots' mesh is loaded, on a thread
   of their own (`App::check_apart`): each pair of opposing starts is held
   against every triangle of the level. A map that cannot be played says
   why and nothing is started.
3. **Nav.** The bots' mesh for this build is made if none is current
   (`h2 bots nav`'s builder, the one `nav.bots` runs in memory), keyed
   by the build key.
4. **Batch.** A match file and a batch file are written under
   `<cache>/playtest/<run>/` and `h2 sim batch` is started on them
   ([sim.md](../../live/sim-bench/sim.md), "Parallel runs, A/B and tuning"): one
   child process per seed and game type, each with its own data
   directory and report, the map being the project's package.
5. **Gather.** As each child ends, its report and its spatial trace are
   read and folded into the run's result. Partial results show while
   the rest play.

The seats are phantoms, as every bot is. The match file is the sim's
own; a run's preset fills it:

| Preset | Matches | Length | For |
|---|---|---|---|
| `probe` | 4 seeds of the map's first game type | 2 game minutes | every save |
| `standard` | 8 seeds per game type the map is ready for | 5 game minutes | a look before sharing |
| `soak` | 32 seeds, sides swapped | to the score limit | balance |

The runner is `app::playtest::Runner`, driven through a `Source`: its
`build` gives the build key and the map's name, `nav` makes the mesh,
`start` takes the written `Batch` (the batch file, the match file and
the jobs: game type, seed and which leg), and `poll` gives each match
that ended with its `Trace` or why it failed. `Runner::start` chooses
the game types (the preset's among the ready ones, or those named, each
of which must be ready), builds, marks runs of another build stale,
answers from the cache when a finished run with no failed match has the
same key (build, map, image, bots' version, game types, seed count,
legs, length and seats), otherwise cancels a running run, makes the mesh
and writes `match.json` (`detail = "spatial"`, `bot_threads = "off"`,
`max_ticks` from the minutes) and `batch.json` (`arm_swap` with two
arms for `soak`) under `<cache>/playtest/<run>/`, in the sim's own
formats. `pump` folds in each ended match, once; a run is done when
every match ended, and failed when none gave a trace. A result is
`sim_bench::spatial::measure` over the traces of one game type so far.

### The real source

`app::playtest_sim::SimSource` is the `Source` of a running Studio, opened
at the first `playtest.run`. A playtest is headless on purpose: the World
is the game's one picture, and a launched game owns it, so a batch of bot
matches at many times real speed cannot run in it. They run in `h2 sim
batch` children with no window, beside the game, which a playtest never
touches.

| Step | What it does |
|---|---|
| open | finds `h2` (`play::launch::find_h2`) and the disc (`App::play_disc`: the open source, retained Halo 2 source, then configured disc discovery); refused when either is missing |
| `prepare` | reads the open map's name; refused while the document has unsaved edits, because the child plays the saved map by name from the disc and the data root |
| `build` | the build key is the map's name |
| `nav` | nothing: the sim makes the bots' mesh for the map when a match starts (`bots_nav::ensure`) |
| `start` | runs `h2 sim batch <batch.json> --disc --data --parallel N` in a process group of its own, its output in `<run>/batch.log`; the files are under `<cache>/studio/playtest/<editor pid>/<run>/` |
| `poll` | a match is over when `results/runs/<id>/spatial.bin` and `report.json` both read whole (`<id>` is `<map>-<game type>-s<seed>`, with `-swapped` on a second leg); a batch that exits first fails every match without a result, with the last lines of its log |
| `cancel` | ends the process group |

The run's `playtest.status`, `result`, `compare`, `matches` and `watch` pump
`poll` on each call.

A match opens no window and draws no frame. Whether it still builds what a
frame would need is the game's side, in
[sim-render-split.md](../../engine/sim-bridge/sim-render-split.md).

### What runs with no picture

`app::sim_work::ALL` lists what Studio has the simulation do on its own, each
with the call that starts it or what this build lacks. `playtest.kinds` gives
it. What the running `h2` or game does not have is found out when it is asked,
and refused in one plain line (`Lack`).

| Kind | Started by |
|---|---|
| Matches of bots (`matches`) | `playtest.run` |
| Whether the level starts and can be walked (`walk`) | `playtest.run` with one seed and one minute, then `walked` of `playtest.matches` |
| Matches of a rules script (`script`) | `playtest.run {script}` |
| A script's own scenarios (`scenarios`) | `rules.scenarios.run` |
| Superbounce practice (`superbounce`) | `playtest.run {game_types: ["superbounce"]}` |
| Training a clanker (`clankers`) | `train.start` |
| A campaign level, a look at it, its pace (`campaign`, `snapshot`, `pace`) | `playtest.level {action}` |
| Squads against each other, a shot and its damage, an object let go (`squads`, `damage`, `physics`) | `playtest.level` with `place`, `shoot` or `drop` |
| A look at a match, and another pace, while it is played (`match_now`, `match_pace`) | `playtest.watch` |

| Kind | This build can't yet, because |
|---|---|
| The shots, effects and sounds of a moment (`events`) | a look says where things are, not what happened |

### A campaign level with no picture

`play::apart` runs one campaign level by itself: `h2 serve --campaign-light`,
with no window, no drawing and no sound, beside the game in the World.
**Game > Run a mission with no picture** starts and ends it, as does
**Mission without a picture** in the Session pane; `playtest.level` is the
method. The saved level is run, so unsaved edits are refused.

| Asked | Call of the game | Without it |
|---|---|---|
| Start | `h2 serve --campaign-light LEVEL` | the older `h2` ends at once, and `ended` says the build can't do that yet |
| Pace: real time, 2, 4 or 8 times, or no limit | `match.pace {pace}` | refused; the pace stays |
| Look | `live.snapshot {}`, once a press | refused; nothing is drawn |
| Follow | `live.snapshot {}`, one after another | refused; nothing is drawn |
| Its squads, and some of one put down | `sim.ai.squads`, `sim.ai.place` | refused |
| An object let go | `sim.spawn` | refused |
| A shot at a character or a vehicle | `probe.hit` | refused |
| How far and how fast | `session.status`, once a second: `speed` is its ticks against the clock | |

A look is asked for only by a person or a method, and only while the level is
the one in the World. The renderer draws everything in it with its own model
([a run of the simulation](level-view.md#a-run-of-the-simulation)). What has
no model there is marked (`viewport::apart_marks`): a character or vehicle as
a post in its team's colour, with a tick at each joint of its pose, anything
else as a small cross. `clipped_nodes` counts what had more joints than a look
carries.

**Follow it** asks for the next look 50 ms after the last came, and things move
between the two for as long as the two were apart. It stops asking a second
after the World was last on screen. Shots, effects and sounds are not in a
look, and it cannot be played on from. The last one stays until **Put the look
away**.

**Put something in it** sets the mission up while it runs, then looks at it:

| Row | Does |
|---|---|
| Squad, How many, Team, **Put them down** | 1 to 16 of a squad's characters where the middle of the World's picture is, for its own team or another. Two squads of two teams near each other fight |
| **Drop the picked object** | a copy of what is picked in the World falls there |
| Projectile, **Shoot at it** | a shot from where you look at the character or vehicle of the last look nearest the middle of the picture. The game answers with its health and shield before and after |

None of it is saved in the level.

The process has a data folder of its own, which goes with it. So the player's
saves are not touched, and two games never write one cache. It asks for the
processor after everything else, as matches do.

### Playing a rules script

`playtest.run {script}` plays a script in place of a game type, over Slayer in
two teams: `open` for the one in the rules editor, a built-in's name, or a
`.rules` file. **The script in the rules editor** is a game type of Setup.
The text as it is then goes to `<run>/script.rules` beside the match file, so
a later edit does not reach a match that is being played.

A script that does not build plays nothing and says why. The readiness list is
not asked: what a script needs of the level only the script knows. The run
ends on its `minutes`, or after the practice's length when none are named.

### What a match leaves

Each match leaves a report and a spatial trace. `playtest.matches` reads both
(`app::playtest::outcome`), and the **Playtest** view lists the matches with
their score, length and speed.

| Given | From |
|---|---|
| How it ended, the winner, the scores, each player | the report |
| `speed`: times real time, while the match itself played | the report's `wall` |
| `digest`: one over every tick's state | the report's `state_digest_v1` |
| `walked`: world units all the bots went | the trace; 0 when nobody could move |
| Each death with when, where, from where and by whom | the trace |

A line the report lacks is null, never a number.

### Watching a match

A press of a match, or `playtest.watch {match}`, goes over it in the World
with no game. It is what [a round](design/training.md#watching-a-round) of a
clanker's training is shown with, so it has the same pane and keys. The pane
lists each bot with its kills and deaths up to then. `at` takes an event's
`at`.

| The match left | In the World |
|---|---|
| A film | everything that moves with its own model, posed as it was at each tick, bots in the colours of their rows ([a run of the simulation](level-view.md#a-run-of-the-simulation)) |
| A trace alone | a post for each bot with the way it looks: a trace has a stand of each five times a second, and no pose or weapon |

**Films** in Setup, or `films` of `playtest.run`, says which matches leave one:
the first of each game type and side (the default), every match, or none.
Superbounce practice never does. The sim writes it beside the trace as
`match.h2film` (`h2 sim batch`,
[Following a run](../../live/sim-bench/sim-parallel.md#following-a-run)).

A film counts its ticks from the start of the process and a trace from the
start of the match. `app::training::reel` lays one against the other by where
the bots walk, and a film that fits nowhere is refused in the pane.

#### While it is played

A match with a film can be watched before it ends: **Being played** on the
page lists those, and `playtest.matches` gives them as `now`. What there is of
it grows. A film is written 150 ticks at a time, so its end is up to 5 s of the
match's time behind, and it goes by from one end to the next: at real time
without a stop, and faster where the match is played faster. Going back leaves
the newest, and **Newest** (End) follows it again.

**Pace** in the pane, or `playtest.watch {pace}`, has the match go in real
time, 2, 4 or 8 times that, or as fast as it can (`match.pace` on the match's
own socket). It is refused where the `h2` opened no socket. A match that ends
while it is watched stays on show as its film had it, and a press of it on the
page has its report's names and scores.

### Superbounce as a game type

The **Playtest** view of [Bots and training](design/training.md) runs
**Superbounce practice** over 1–256 seeds with 2–16 bots for 1–120 game
minutes each, on the saved level. **Stop** keeps the finished matches.

`game_types: ["superbounce"]` plays the bounce practice on the map: the
match file has `[rules] script = "superbounce"`, `team_play`, a tick limit
(the minutes, 10 when a soak names none) and every bot at its best skill, so
the bots practise the map's spots instead of fighting. It is played alone,
on the map's spots the bots know (`playtest.static`'s `superbounce.known`),
never by a preset's default, and a soak does not swap its sides.

The Playtest view and `playtest.result`'s `bounce` block pool
[practice reports](../../live/sim-bench/sim-bounce.md#bounce-practice)
by batch and stand point. Failed matches appear separately.

| Measure | How to read it |
| --- | --- |
| `bounce_rate` | Completed tries with a medal bounce divided by all completed tries. One such try proves the site. A site with no completed tries stays out of `sites_tried` |
| `seeds_bounced` / `seeds_tried` | Seeds with a bounced try out of those with completed attempts. Fewer than eight tried seeds make the run coarse |
| `failed_tries`, `why` | Tries without a medal bounce and the bots' own route failure counts. The two can disagree |
| Chains and launches | Awards, chains by length, longest chain, launch heights and follow-up links planned, tried and made. `chain_link_rate` divides links made by links tried. Both rates are `null` without a denominator |
| Monsters | Awards and attempts aimed at Monster sites are separate counts |

### What is measured

The sim's tally has scores, the kill log, shots, hits and each bot's
stuck ticks and repaths ([sim.md](../../live/sim-bench/sim.md), "Metrics"). It
has no places. `detail = "spatial"` adds a trace beside the report,
taken by the observers the tally already uses:

- every player's position and facing five times a second;
- each spawn: the starting location, the nearest enemy and whether one
  had a line to it;
- each damage and each kill: both places, the weapon, the distance;
- each pickup: the item's placement and the time since it appeared;
- each tick a bot is stuck or a path fails: where, and where it was
  going.

`sim::spatial` turns traces into measures, each a pure function tested
on invented traces:

| Measure | From | Overlay |
|---|---|---|
| Kills and deaths | kill events, binned on the nav mesh's polygons | two heat layers, by team or weapon |
| Spawn fairness | per starting location: uses, seconds lived, deaths within 3 s, enemies in sight at spawn | each spawn coloured, with its numbers; spawn kills as marks |
| Traffic and flow | position samples: time per polygon, and crossings of polygon edges with their direction | a density layer and flow lines; polygons never entered are hatched |
| Sightlines and engagement distance | damage and kill segments | the longest and the commonest lines drawn; a distance histogram per weapon in the panel |
| Time to first engagement | per life, spawn to the first damage given or taken | per spawn, and the match's opening as one number per team |
| Team balance | wins, score difference and first-engagement side, with sides swapped | a panel table; no layer |
| Weapon use | per item placement: pickups a minute, time to first pickup, kills made with it | each placement sized by use; never-picked items ringed |
| Stuck spots and nav holes | stuck and failed-path events; mesh islands no spawn reaches | marks at the spots; the unreachable islands outlined |

### The layers and the page

**Code**, `viewport::playtest`, `app::playtest_words` and
`ui::screens::training`'s `matches`. Each `playtest.*` call
publishes the newest run's measures for one game type to
`App::playtest` (`app::playtest_shown::Shown`); the viewport draws a
layer from them when it is shown, in the colour of `theme::playtest_color`:

| Layer | Marks |
|---|---|
| `playtest_kills`, `playtest_deaths` | a square and a post a bin, larger and brighter with its count |
| `playtest_spawns` | a diamond and post a starting location, green to red by the larger of its spawn-death share and its seen share, grey if unused; a red cross a spawn kill |
| `playtest_traffic` | a square a bin by time spent |
| `playtest_flow` | an arrow a crossing, brighter the more crossed; the 200 most |
| `playtest_unvisited` | each polygon the players never entered, outlined and hatched on the bots' mesh |
| `playtest_sightlines` | the longest lines in gold, the commonest in white |
| `playtest_weapon_use` | a diamond a placement sized by pickups a minute; a never-picked one red and crossed |
| `playtest_stuck` | a cross, post and arrow to where it was going a stuck spot; the unreached islands outlined red |

A polygon is the bots' mesh polygon of the trace's index, so those layers
draw only once the mesh has loaded (showing a playtest layer loads it).
A measure refused for too few events draws nothing and `view.layers`
gives its text in `refused`. A result marked stale keeps its marks at
40% strength.

The **Playtest** view of [Bots and training](design/training.md) lists
the run, its flags, each refusal, the spawn rows, the distance histogram
per weapon and a summary of flow, items and stuck, and the matches that
failed. A run of several game types has a list to pick whose result is on
show. The World's **Playtest** pane has a switch for each layer, with how
many marks it has, under **Marks of the matches**. A layer's marks are the bins of the measure, not the game's
polygons, so a bin off the mesh still draws at its mean place.

### Map Review

**Map Review** is a band of the World's **Playtest** pane. Opening it runs the
review, without starting a game, writing a map or baking lightmaps. A press
of a finding frames it. They are listed under **Starts**, **Surfaces**,
**Light** and **Ways through**, errors first.

**Review again** refreshes the results after an edit.

| Check | What the result means |
|---|---|
| Player starts | The first 512 current placements are checked for overlap, missing or steep floors, a high drop, low ceilings and nearby walls. Rays test level collision. Objects such as scenery and crates can change the result in play. |
| Surfaces | Collision surfaces with missing, invalid, degenerate or warped geometry are grouped by BSP. The review also flags unreadable sections and nonfinite render vertices. It uses the loaded BSP. Unsaved mesh edits need a save and reopen before measurement. |
| Navigation | The [static checks](#static-checks) supply reachability and off-floor findings. A missing mesh leaves this check incomplete. Game type requirements are listed under **Game types**. |
| Dark areas | Up to 50,000 floor samples use the stored lightmap pages. A patch needs at least four square world units and a brightness below both 0.06 and a quarter of the level median. A low median also gets a level warning. Starts use local floor samples. |

Dark areas are places to inspect. These thresholds are heuristics.
Dynamic lights, exposure, fog, custom bake bundles and object lighting
can change what a player sees. **Not checked** lists missing inputs.

The editor and `map.review` share `app/map_review.rs`.
`map_review/geometry.rs` and `map_review/light.rs` run on a worker.
Changing the map, placements, tag data or mesh revision invalidates jumps
to old findings. The review never blocks Play.

### Static checks

**Code**, `app::playtest_static`. Some of this needs no match and runs
on the open map as edited, saved or not (`playtest.static`;
[agent-api.md](agent-api/agent-api.md), "Playtest's static checks"). `check` is
pure: it takes a `Layout` (the starting locations, netgame items and
netgame flags with their teams, the bots' mesh, the level collision's
triangles and the start gate's census) and gives each problem with its
target, and each game type's readiness:

- the bots' mesh is there (`app::bot_nav`'s load, read or built in
  memory), and every starting location stands on it: over a polygon, from
  0.1 units under its floor to 1 over it, or within 1 unit beside its
  outline (`locate`; the mesh stops short of walls and retail starts hug
  them). An item or flag off the floor is info;
- a starting location cut off from every other (no link either way) is a
  problem. One the others cannot walk to but that links to one (a ledge,
  a pit a drop leads into) is info;
- islands of the mesh no starting location reaches, grouped by their
  links (`MIN_ISLAND_AREA`, 1 square unit or more), and links from the
  reached mesh into polygons with no way back (a drop off a ledge into a
  pit). A retail map has both by design, so they are info. An island
  with a netgame flag on it is a problem;
- lines between the eyes (0.6 units up) of starting locations of two
  different teams (a neutral start is on no side), at most 40 units
  apart, through the level collision's triangles. Retail maps put
  opposing starts in sight (Headlong has 1768 pairs), so these are info.

`Report::info` holds what a retail map has by design: never a problem,
not in the panel, a dim blue dot in the viewport.
- what each built-in game type needs that the map lacks: the start
  gate's check on the census of the scenario's flags and starting
  locations for teams 0 and 1 ([rules-start-gate.md](../../formats/rules/rules-start-gate.md);
  `Census::of_game` with no Forge document, so no tag paths), two
  starting locations on the mesh, and for Capture the Flag and Assault
  what `ctf.rules` declares with no least count since one script serves
  both: a `ctf_flag_spawn` flag per team, an `assault_bomb_spawn` per
  team (or a neutral one) and an `assault_bomb_return` per team. No game
  type needs a spawn per team: the game's spawn chooser reads no team
  (`0x14ef00` weighs every starting location by position) and every
  retail map puts all its starts on team 0 or on none. Territory markers
  that share an identifier are one territory (Coagulation's nine markers
  are four), so the script's 1 to 8 limit counts identifiers. The count
  is made in `forge_doc::labelled` (`FlagRow::identifier`, the flag's
  `+0x14`), so the game's start gate, the lobby and Studio agree. The disc
  tests `app::playtest_static::retail_tests` hold every retail map to it.

The sight lines ignore the placed objects' collision. The thresholds
are constants of `app::playtest_static`; none is measured yet.

### Level readiness

**Code**, `ui::screens::world::playtest` (the pane), `app::playtest_static::Readiness`
(when it runs) and `viewport::readiness` (the marks). The World's
**Playtest** pane is the level check, in plain words:

```text
 again | matches superbounces                 physics
 ! Ready for 6 of 9 game types, 4 things to look at
 v Game types                               6 of 9 ready
   x Capture the Flag                          Can't run
     x No flag for the Red team
       Add one
   / Slayer                                   Ready  [>]
 v In the level                                        4
   Spawns in sight of an enemy spawn: 2
   ! A spawn that sees an enemy spawn 22 units away
 > Map Review
 > Marks of the matches                         run r3
```

| Part | What it shows |
|---|---|
| Summary | game types ready out of all built-in ones, and how many findings; when the check ran. **Check again** is the pane's first tool |
| Row, one per built-in game type | **Can't run**: a need the start gate refuses, or an objective a match cannot be won without. **Needs work**: only the bots' needs (the walkable floor, two spawns on it). **Ready**: nothing missing. Those that can't run come first |
| Play | the play button of a **Ready** row launches the level in that game type (`game.play {mode: "launch", variant}`, `App::launch_game_type`), as the Play bar's Launch does; a refusal is logged |
| A need | a line in plain words with its technical text (the gate's, the script's error) under it, and a link when one placement fixes it |
| Findings | a group per kind with its count, a row each, up to 40; a press flies the camera there (a placement is selected and framed, a place on the floor framed 3 units round) |
| Viewport | a dot per finding in its kind's colour (red: in sight, no floor; amber: off the floor, cut off; blue: floor the map has by design, dimmer); the picked one ringed with its line beside it |

Superbounce has a row beside the game types (`Superbounce` in
`app::playtest_static`; `Report::superbounce`, `playtest.static`'s
`superbounce`). It is no built-in game type, so the summary does not count
it. It reads the bots' spot files: the spots known (the scan and the
files) and the spots proven (a verified run or a hand-measured one). It is
**Ready** with a spot proven, and **Needs work** with none known or none
proven; the bots' mesh must have loaded.

A netgame flag the game leaves out (`app::flag_rules`) does not count as
present; its need's button puts it in play instead of adding another.

A fix button (`Fix`: **Add flag**, **Add bomb**, **Add plate**,
**Add spawn**, ...) adds the netgame flag of that type and team, or the
starting location, as one undo step (`Session::add_entry_with`), on the
ground under the middle of that team's spawns (all spawns with no team,
the camera's target with none), selects and frames it.

The check runs on its own: after the map has sat unedited for 0.4 s
(`SETTLE`), keyed on the map, its world and its placement revision, so
a selection alone does not run it. It waits while the bots' mesh loads.
The plain words live beside the agent API's: `Problem::plain`,
`Need::text`, `Kind::heading`.

### The superbounce simulation

The **Superbounce** view of [Bots and training](design/training.md) has a
game of its own try the open level's spots. Pick **Selected spot** for one seam,
**Unproven spots** for discovery or **All known spots** to retest.
Drops, Chains and Monster cover both single creases and two-joint slots.
`app::simulation` plans the run, `app::simulation::said` puts it in words and
`ui::screens::training`'s `proving` draws it.
| Kind | Trials per spot | What to look for |
|---|---:|---|
| Drops | 15 | Five offsets at heights 3.40, 3.45 and 3.50 |
| Chains | 21 | Seven offsets including ±0.024 at the three drop heights, then steer the same Spartan for 2–6 launches |
| Monster | 75 | Highest predicted launch first, five heights and five offsets at three points along the edge |
| Crouch | 6 | Three approach angles at two distances, testing the prime |

Drop trials carry 0.38 units/s across the strip going into first contact.
The game sets the initial prime. Each subsequent launch requires a
continuous flight.

A Monster award requires an actual launch above
16 units/s. The run counts starts, linked launches and Monster awards
separately. A proven start can still miss the requested chain.

**Run** answers at once. When where the bots can walk is not read yet, it is
read behind it (`App::sim_ask`), and Stop calls that off too.

It launches Superbounce with up to 15 seated bots. Each starting spot
belongs to one seat. Studio reuses a playing game on this level with bots
at the selected speed.

After **Stop** with **Keep the game loaded**, Run launches a fresh game
even at 1x because the warm game has stopped ticking.
If the launch fails, Studio shows the reason and leaves the batch unstarted.

Choose **1x**, **2x** or **4x** before Run. The
game's `--speed` changes pacing and keeps 30 physics ticks per game
second. Throughput depends on the machine. Stop the accelerated game
to return to ordinary Play.

Set **Spots at a time** to 2 for a 30-drop check on two strips. Its most is
the largest batch that fits 32,768 trials.

In a multi-page **Unproven spots**
run the list stays fixed as results come in. **Leave out those now proven**
starts at page one and removes saved successes. Replacing an unsaved run
restores the previous map colours.

Studio asks for one scan match per stand and shows unmatched spots. It polls `superbounce.verify_status`
every 400 ms.

The **Bot superbounce spots** layer marks training, proven
and failed spots. Select a result to frame it. Setup errors do not count
as failed landings.

The height graph replays measured samples from the longest chain,
breaking ties by peak launch. The final ascent runs to the apex or 600 ticks.

Scrub, pause or replay at 1x, 2x or 4x.
Graph speed is independent of game speed.

**Stop** cancels the trials.
Only **Save** writes a finished run's verdicts to the verified file.
A failed retest leaves a proven spot intact.

Studio waits for the map to finish loading before it requests trials.
A missing spot scan gets at least two minutes from the first request.
Retries keep the same deadline.

If the link drops, Studio keeps the job and any pending Stop or Save
through Play's 30-second reconnect window. Polling resumes when the
same game reports the same map. A disconnect, timeout or replacement
ends the pending work. Studio checks the game instance and map before
sending a request or applying a reply because another game can reuse
the same job number.

### Where a run died

A crash names where it happened. Both kinds of playtest keep a record that
outlives the failure.

| Playtest | Record | Where |
|---|---|---|
| Live simulation | `Trail` (`app/simulation.rs`), rewritten by each `superbounce.verify_status` reply and by `fail` | `playtest.simulation` result `trail` |
| Batch match | `Died` (`app/playtest.rs`), one per failed match, built by `SimSource::poll` (`app/playtest_sim.rs`) | `playtest.status` `failed[].died` |

The live `trail` is `{job, trial, tick, phase, done, total, outcome,
seen_s}`:

- `job` is the game's job number, `trial` the newest trial any seat ran.
- `tick` is the last tick of the `trace` trial when the game sent one, else
  null; `phase` is the phase (`in`, `release`, `fall`, ...) of the seat that
  `trial` names, or the trial's `current`.
- `outcome` is the game's state (`running`, `done`, `cancelled`) or
  `failed: <why>` once Studio gives up on the run: the game lost, the map
  changed, `LOST` unreadable or failed polls. The trail then still holds the
  last job, trial and phase seen, with `seen_s` the seconds into the run.
- Run starts with an empty trail.

A batch `died` is `{run, trial, tick, phase, outcome, wall_s}`: `run` is the
sim's run directory, `trial` the match (`slayer s3`, `slayer s3 swapped`),
`tick` the last event of its `spatial.bin` when one was written, `phase` how
far it got (`not started`, `playing`, `writing`, `report`, `bounce block`) and
`outcome` the child's exit status or the file error. The log tail stays in
`why`.

The trail's `trial` and `phase` come from one seat: the seat on the newest
trial (the first of equals), with that seat's phase (`Trail::position` in
`app/simulation.rs`). When that seat has no phase, the report's `current`
stands in, then the phase last seen on the same trial; another seat's phase
is never borrowed. `tick` belongs to the `trace` trial, which the run asks
for apart from the seats.

#### Failure details

Both views say the short error and list the record under it. A field the
record does not know is left out.

| View | Short error | The record | Code |
|---|---|---|---|
| Superbounce simulation (a failed live run) | The status line; the seat rows go away | Kind, job, trial, phase, tick, trials done of planned, seconds into the run | `failure_details` (`app/simulation/said.rs`) |
| Playtest (failed matches) | **Why**, in **Matches that failed**. Practice also has `Seed 3 failed · <game type> · swapped leg · <why>` among its lines | Per match, named `slayer s3` or `slayer s3 swapped`: phase, tick, outcome, run directory, seconds from the batch's start | `failure_details`, `failures` (`app/playtest_words.rs`) |

The practice rows name the game type and the swapped leg, so two failed legs
of one seed read apart. A phase of `ended` (a source that said only why) and
an outcome that repeats `why` are left out.

### How an edit gets in

A sim match plays one build from its first tick, so an edit never goes
into a running match. A save changes the build key, marks the result stale
and dims its layers. With **Playtest on save** on,
a `probe` starts after the save's build, and a newer save cancels it.

A live edit to Studio’s game ([game-view.md](game-view.md)) changes no
result until it is saved. The static checks follow every edit, saved or
not.

### How many and how fast

One match is one process: the guest's tick on one thread, with `bot_threads`
off so each match keeps to one core. It waits for no clock: a match goes as
fast as the machine lets it. The view and `playtest.status` say how fast that
is, as times real time.

How many go at once is `play::room::matches`, asked when a run starts:

| What | Rule |
|---|---|
| Cores | half of them, at most 8 |
| Memory | what is free over the 4 GiB, or the quarter, the machine keeps; a match counts for the most one of this session held, or 4 GiB before one has ended |
| A machine with no room, or one that is busy | one after the other |
| A system that does not say what is free | at most two |

They go after everything else on the machine: a `nice` of 10 on macOS and
Linux, the below normal priority class on Windows. **Stop** (X) or
`playtest.cancel` ends them. What came back stays.

A tick with bots costs between a third and a
half of real time on the retail maps measured
([sim.md](../../live/sim-bench/sim.md), "Bot navigation performance";
[sim-budget.md](../../live/sim-bench/sim-budget.md)), so one process plays about two
to three game minutes a minute, and eight of them about twenty. The
[sim rewrite](../../engine/sim-rewrite.md) lowers the tick and this page
gains from it with no change.

The fixed cost is the start: a sim process boots and sets up its lobby
before the first tick, some twenty seconds in the reports. Two things
cut it. Children are kept after their match and given the next one
(`match.start` on a waiting sim, new), so a run pays the boot once per
process and a later run not at all while the pool lives. And a `probe`
is sized so its matches outlast their set-up.

Targets until `notes/playtest.md` (new) records them (**S**): static
checks under a second; a `probe` back in under a minute with a warm
pool; a `standard` run of one game type in under five.

### Seeds and determinism

The same image, switches, match file and bot parameters give the same
match tick for tick ([sim.md](../../live/sim-bench/sim.md), "Determinism"). A run
adds the build key. So:

- a preset's seeds are fixed (1 to N); a result is cached by build
  key, match file, seeds, the bots' version and the image's stamp, and
  asking again reads the cache;
- the nav mesh is built before the batch and read on the game thread,
  as sim mode requires;
- matches end on `max_ticks` or the game's own end, never on the wall
  clock.

### Before and after

An edit changes the map, so the two builds' matches differ from the
first tick and are not compared tick by tick. `playtest.compare {a, b}`
compares results over the same seeds and match file (two runs that
differ in seeds, length, seats or sides are refused):

- each scalar measure (`deaths_per_min`, `kills_per_min`,
  `spawn_kills_per_min`, `mean_life_s`, `mean_in_sight`,
  `pickups_per_min`, `stuck_ticks_per_min`, `sight_median`) is taken per
  seed, a seed's swapped leg counting with it, and averaged; a change is
  called out only when the two means differ by more than the larger of
  the sides' standard deviations across seeds. A side with fewer than two
  seeds that could tell has no spread and calls nothing out;
- each layer as a difference layer (`sim-bench/src/spatial/compare.rs`):
  a mark where the count per trace moved by more than two standard
  deviations of a counted event (of a share, for a spawn's fairness),
  the most changed first. Kills, deaths, traffic, flow lines, the spawns'
  fairness, the weapons' pickups and the stuck spots are compared by
  place; the never-entered polygons by index, which is refused when the
  two meshes differ in size. The sightlines have no difference layer. A
  layer whose measure was refused on either side says so;
- what the static checks gained or lost: the problems each run started
  under, as `kind: text`.

The first run of a session with a match that ended is kept as the
baseline (`baseline`); any two runs can be compared by id. `playtest.run
{compare_to}` names the run a result is compared with by default, and
`view.layers {diff}` draws the difference layers, red where there is more
and blue where there is less (a polygon opened is green). Eight seeds is
the least that gives a spread worth trusting, which is why `probe`
results are marked coarse.

### On a map of ours

A retail map with edits has everything a match needs. A fresh map (the
stage, a level made in Studio) needs, and the static checks name what
is missing:

- collision the bots' mesh builder accepts: floors, with the level
  closed or bounded by kill volumes so a fall ends;
- starting locations for each team, enough for the seats, on the mesh;
- weapons and equipment as netgame items; the game type's objectives
  and the labels its script declares;
- a nav mesh that links its parts: the builder's jump and drop links,
  and for lifts and teleporters the links the bots learn or are given
  ([bots.md](../../live/bots/bots.md));
- a build the sim can load: a package, the light host's map reads, and
  no tag the headless run faults on.

The game's own pathfinding data in the `sbsp` is not needed: phantoms
steer by the bots' mesh. The stage is the first fresh map run this
way; its ramps, steps and ledges are known shapes for the mesh builder
and the stuck-spot measure to be tested against.

## Interfaces

| Method | Access | Params | Result |
|---|---|---|---|
| `playtest.static` (**Code**) | read | `{wait?}` | `{ok, nav, problems: [{kind, text, target, at, plain}], ready: [{game_type, engine, ok, verdict, missing, needs: [{text, blocks, fix}]}]}`; `verdict` is `ready`, `needs_work` or `cant_run`; a `fix` is `{add: netgame_flag, type, team}` or `{add: starting_location, team}`; a placement `target` goes to `nav.go`, a polygon's to `nav.pick`. It checks the open map; a project param comes with the workspace's projects |
| `playtest.run` (**Code**) | act | `{preset?, game_types?, script?, seeds?, minutes?, bots?, films?, compare_to?, wait?}` | `{run, build, state, preparing, why, matches, parallel, cached}` at once; `matches` and `parallel` are null until the matches are chosen, which `wait` waits for |
| `playtest.status` (**Code**) | read | `{run?}` | `{run, state, preparing, why, answered_by, preset, script, build, done, total, speedup, stale, coarse, failed: [{game_type, seed, swapped, why, died}]}`; `died` is [Where a run died](#where-a-run-died) |
| `playtest.result` (**Code**) | read | `{run?, game_type?, measure?}` | the run's build, match file and seeds, and the measures each `ok` or refused; or one in full with its bins |
| `playtest.compare` (**Code**) | read | `{a?, b?, game_type?}`: `a` is the run's `compare_to`, else `baseline`; `b` the newest run | `{compared, a, b, game_type, measures: [{name, a, b, spread, n_a, n_b, changed}], changed, traces, layers: {layer: {marks, top, refused?}}, static: {gained, lost}}`; `{compared: false, why}` with nothing to compare |
| `playtest.matches` (**Code**) | read | `{run?, match?}`; a match is `slayer-s3`, or `slayer-s3-swapped` | `{run, state, script, matches: [{match, game_type, seed, swapped, seconds, ticks, deaths, walked, end, winner, teams, speed, digest}], now, match}`: `now` has those still played that can be watched, `match` is the one named, with its `players` and `events` |
| `playtest.watch` (**Code**) | act | `{run?, match?, play?, at?, speed?, kill?, newest?, pace?, close?}` | `{watching: {run, match, map, at, long, playing, speed, open, live, film, drawn, game, bots}}` at once; `film` is null for a match that left none, `drawn` how many things have their model in the World, `game` the match's own `{tick, speed, pace, refused}` while it is played |
| `playtest.level` (**Code**) | act | `{action?, level?, pace?, on?, squad?, count?, team?, at?, tag?, yaw?, projectile?, target?, from?, to?}`: `status` (default), `start`, `pace`, `look`, `follow`, `squads`, `place`, `drop`, `shoot`, `forget`, `stop` | `{level, state, tick, speed, pace, memory, refused, ended, follows, squads, came, look}` at once; read `status` for what a start or a look came to, and `came` for what the game answered to the last `place`, `drop` or `shoot` |
| `playtest.kinds` (**Code**) | read | `{}` | `{kinds: [{id, name, method, params, lacks}], at_once}` |
| `playtest.cancel` (**Code**) | act | `{run?}` | `{cancelled}` |
| `view.layers` (**Code**) | act | the playtest layers by name (`playtest_kills`, `playtest_deaths`, `playtest_spawns`, `playtest_traffic`, `playtest_flow`, `playtest_unvisited`, `playtest_sightlines`, `playtest_weapon_use`, `playtest_stuck`), the `playtest` preset; `diff` (`true`, a run id, `baseline`, or `false`) | as now, and `diff: {a, b, game_type}` or null; a playtest row's `count` is its marks (the difference's with `diff`) and its `refused` the refusal |
| `match.start` | act (the sim) | `{file}` on a sim whose match is over | `{queued}` |

`h2 sim` takes `detail = "spatial"` and writes `spatial.bin` beside the
report ([sim.md](../../live/sim-bench/sim.md), "The spatial trace").
A match in the pool can be watched: the viewport's live mirror takes a
child's world stream as it takes a paired game's.

## Rules and limits

- A run starts `h2 sim` processes of its own. It never uses a game the
  user started and never builds an image; with none current it refuses
  with the command that builds one.
- Results, traces and pools live under the cache directory. A run is
  refused when the free space is under its estimate.
- The bots are the players. What a layer shows is how these bots play
  this map; the panel says which bots, skill and count.
- A measure with too few events says so instead of drawing a layer.
- Only game types the static checks call ready are run. A rules script is run
  whatever they say.
- The page in a browser has no Playtest: it starts no process, and a match is
  one.

## Evidence

- The match file, the batch, per-run data directories, reports and the
  A/B comparison exist (**Code**, `crates/live/sim-bench`, `crates/apps/cli/src/sim_cmd.rs`).
- The tally's kill log has attacker, victim and tick, and the bots'
  stuck ticks and repaths are counted (**Code**, `crates/live/sim-bench/src/metrics.rs`).
- A sim match names an installed package as its map (**Code**, the
  Firefight match in [sim.md](../../live/sim-bench/sim.md), "Firefight").
- Studio builds the bots' mesh in memory for a map with no cache
  (**Test**, `api::tests::nav_bots_builds_the_mesh_when_there_is_no_cache`).
- A change inside the spread is not called out and one outside it is; each layer's marks are the places that moved beyond counting noise; a spawn that became unfair, a polygon opened and a resized mesh are found or refused (**Test**, `sim::spatial::compare::tests`).
- The baseline, a run compared with it over the same seeds, the problems gained and lost, other seeds refused, `compare_to`, `view.layers {diff}` counting and refusing, and the difference marks' colours (**Test**, `app::playtest::tests`; `api::tests::playtest_tests`; `viewport::playtest::tests`).
- A run's files are the sim's: the batch planner reads them and plans
  every match (**Test**, `app::playtest::tests`).
- Partial results, a failed match, a cancel, a stale mark on a new build
  key, a cache hit and a newer run replacing one going, over a fake sim
  (**Test**, `app::playtest::tests`; `api::tests::playtest_tests`).
- The speed figures are arithmetic on the cited measurements, not a
  measurement of a batch (**S**: PT7's note).

## Not verified

- That the real `Source` (the build, the mesh, `h2 sim batch`) gives the runner what the fake does.
- That `h2 sim batch` ends a child's trace file before reporting it, and that a cancel stops its children.
- That the bots' mesh builder accepts a hand-made level's collision.
- That a sim process can take a second match without a restart.
- The number of processes a machine runs before they slow each other.
- How fast a real match plays at the lower priority, and what it holds.
- That a real script's match plays from its file.
- A match watched in a window, with its models or its marks.
- What a film takes on the disc and of a match's speed, and that a match with
  one goes the same way as without.
- A match watched and re-paced while it is played.
- A campaign level with no picture: that it comes up, its pace, its look, and
  that it takes squads, objects and shots. The tests give the replies.
- That it ends when Studio is killed outright: `h2 serve` does not watch for
  that, where `h2 play` does.
- That matches with `bot_threads` off are the matches with it on.
- How many seeds make each measure's spread small enough to act on.
- That the difference layers' two-deviation rule calls out the changes a person would on a real edit, such as a moved spawn.

## Build slices

| # | Slice | Owns | Tests | Accepted when |
|---|---|---|---|---|
| PT1 | Static checks and `playtest.static` | `studio/src/app/playtest_static.rs`, `studio/src/api/playtest.rs`, [agent-api.md](agent-api/agent-api.md) | on the invented map with sectors: an off-mesh spawn, an island, two spawns in sight and a missing flag are each found | the checks list the stage's layout as ready for Slayer |
| PT2 | The spatial trace: `detail = "spatial"`, the observers, the file | `crates/live/sim-bench/src/{spatial.rs, config.rs}`, `crates/extensions/game-core/src/sim_glue.rs`, [sim.md](../../live/sim-bench/sim.md) | the file round-trips; over fake guest memory each event is written once with its places; the tally is unchanged with the trace on | a sim match writes a trace whose kills are the report's |
| PT3 | The measures | `sim-bench/src/spatial/{heat.rs, spawns.rs, flow.rs, sight.rs, items.rs, stuck.rs}` | each measure on invented traces, with too few events refused | `h2 sim` prints the measures of a trace |
| PT4 (the runner, its API, its tests and its real `Source` are built; the save hook is not) | The runner: build, nav, the batch, the gather, the cache, `playtest.run`, `status`, `result`, `cancel`, on save | `studio/src/app/playtest.rs`, `studio/src/api/playtest.rs` | a fake batch: the files written, partial results, a cancel, a stale mark on a new build key, a cache hit | `playtest.run` on a retail map gives a result |
| PT5 (built) | The overlays and the page | `studio/src/viewport/playtest.rs`, `studio/src/app/playtest_words.rs`, `view.layers` | each layer counts its marks and changes the snapshot's pixels on an invented result | the layers draw over a map in the window |
| PT6 (built) | Before and after: `playtest.compare`, difference layers, the baseline, swapped sides | `sim-bench/src/spatial/compare.rs`, `studio/src/app/playtest.rs` | two invented results: a change inside the spread is not called out and one outside it is | moving a spawn shows its fairness change |
| PT7 | The pool: `match.start`, kept children, the sizing, the measured speeds | `crates/extensions/game-core/src/sim_glue.rs`, `crates/apps/cli/src/sim_cmd.rs`, `studio/src/app/playtest.rs`, `docs/editor/notes/playtest.md` | a second match on a fake sim starts from a clean tally; the pool is sized from cores and memory | the note has matches a minute, cold and warm |
| PT8 | Fresh maps: the readiness list, the mesh on a hand-made level, the stage as the test | `studio/src/app/playtest_static.rs`, the bots' mesh builder, `content-kit` (its `stage` module) (a playable bay) | the stage's ramps and ledges give the links the layout expects | a probe plays on the stage |

PT1, PT2 and PT3 need nothing. PT4 needs PT2 and the workspace's W2.
PT5 needs PT3, PT6 needs PT4 and PT5, and PT7 needs PT4. PT8 needs PT1
and the stage's S2.

## Related

- [sim.md](../../live/sim-bench/sim.md), [sim-budget.md](../../live/sim-bench/sim-budget.md), [sim-rewrite.md](../../engine/sim-rewrite.md): the sim, its cost and where the cost goes
- [bots.md](../../live/bots/bots.md): the players and their mesh
- [tag-workspace.md](../../tools/workspace/tag-workspace.md): the build a run plays
- [content-stage.md](content-stage.md): the first fresh map
- [game-view.md](game-view.md): the game played by hand, beside this
- [rules-start-gate.md](../../formats/rules/rules-start-gate.md): what a game type needs of a map
