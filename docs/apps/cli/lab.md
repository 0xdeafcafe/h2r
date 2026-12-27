# The lab: runs on another Mac over the LAN

Status: Built. See [Not verified](#not-verified) for live Mac coverage.
Code: `crates/apps/h2-lab/src/` (the `h2-lab` binary and the host), `crates/apps/h2-lab-client/src/` (the driver). Tests: `crates/apps/h2-lab/tests/lab.rs`, `crates/apps/h2-lab-client/src/client/wire_tests.rs`.
Switch: [Switches](../../runtime/switches.md#tools).

`h2 lab` lets a driving Mac start levels on a second Mac, replay input
recordings there, and collect frame stats, profiles and logs. The lab host
runs in the playing Mac's graphical session so games can open a window
and use Metal.

The lab is its own binary, `h2-lab`. `h2 lab <command>` runs the `h2-lab`
beside `h2` with the same words (`crates/apps/cli/src/tools.rs`); `h2` does
not link it. It is separate so the `h2` a player installs holds no
remote-access listener: no TLS or LAN listener, discovery, transfer or
takeover client. Build it only on the machines that host or drive lab jobs.

| Crate | Builds on | Holds |
|---|---|---|
| `h2-lab-client` | Windows, macOS, Linux | the driver: finds a host, pairs, sends jobs, fetches results, relays Studio's sessions; and the protocol both ends speak |
| `h2-lab` | the driver's commands everywhere, the host on Unix | the job host, its listener, pairing and consent |

On Windows `h2-lab.exe` is a driver only: `h2 lab host` is refused in words.

```text
driving Mac                         playing Mac (logged-in desktop)
h2 lab run --name City ...    --TLS-->  h2 lab host (Aqua LaunchAgent)
                                          |-- one detached worktree, FIFO job queue
                                          |-- cargo build, h2 build (cached)
                                          `-- h2 play --level ... (a window)
h2 lab fetch <id>              <--TLS--  archive of runs/<id>
h2 lab logs current --follow   <--TLS--  job and LaunchAgent logs
h2 lab agent <id> <call>        --TLS-->  h2 agent <call> --socket a/<id>.sock
h2 lab studio <id|player>       --TLS-->  one agent session on that game
```

## Pages

| Page | Holds |
|---|---|
| [The lab: player consent, game opens and memory limits](lab-consent.md) | When a job waits for the player, what happens when the player opens a game, and the memory limits. |
| [The lab: lightmap bakes](lab-bakes.md) | `h2 lab bake`: lightmap bundles baked on the host into its own data root, resumable. |
| [The lab: driving runs, hosts, benchmarks and recordings](lab-runs.md) | The agent API on a run, own-data play, the dedicated System Link host, sim benchmarks, build-time benchmarks, test runs, Theater runs and recordings. |

## Setting up the laptop

1. Clone the repository on the laptop, put your disc at
   `disc/halo2.iso` in the checkout, and build `h2` and `h2-lab` once.

   ```sh
   cargo build --release -p cli --bin h2
   cargo build --release -p h2-lab
   ```

2. From a Terminal on the laptop's logged-in desktop, install the host.
   When macOS Firewall first prompts for `h2-lab`, allow incoming connections.
   Both Macs need to be able to reach each other on the LAN.

   ```sh
   target/release/h2-lab host install --name laptop
   ```

   Install prints the pairing code only once the host serves
   ([Install checks and repairs](#install-checks-and-repairs)).

3. On the driving Mac, pair using the code printed by install. Then check
   the host status.

   ```sh
   h2 lab pair laptop 'PASTE_CODE_HERE'
   h2 lab status --host laptop
   ```

The installed host listens on `0.0.0.0:29422` by default and advertises
`_h2lab._tcp` over Bonjour. The name defaults to the Mac's LocalHostName.
`--listen IP:PORT` selects an address and port. A client can also connect
directly to a paired host by IP or `IP:PORT`. The host must present the
TLS public key saved at pairing. An entry saved for that exact address
takes precedence over pairings saved under other names.

How a driver turns `--host` into an address (`discovery::resolve`):

| `--host` | Looked up by |
|---|---|
| an IP, `IP:PORT` | nothing: used as it is, on every system |
| `NAME:PORT` | the system's resolver; off macOS, a `.local` name by the query below |
| a lab's name, on macOS | the system's Bonjour |
| a lab's name, elsewhere | one multicast DNS question on each IPv4 network the machine is on (`discovery/mdns.rs`), for up to 4 s |

A lookup yields an address and no trust: the pinned key decides who is
there. The query finds IPv4 addresses only. Type the address when a host
listens on IPv6, or when a network or firewall drops multicasts.

The code pins the host's TLS public key and authorizes a single pairing
for ten minutes. Every LAN connection proves possession of the saved
driver key inside TLS. The host caps pending handshakes per IP and
rate-limits failed attempts. To issue another code, run
`h2 lab host pair-code` on the laptop. It issues one only while a host
serves the root: the LaunchAgent when one is installed for it, else a
foreground host on `--socket` (default `$H2_LAB_SOCKET`, else `lab.sock`).
The code pins the key that host presents (its status reply's `lan_pin`).
A host that is down gets the diagnosis `host status` gives, and no code.
A successful
pairing replaces the previous driver. Run `h2 lab host unpair` on the
laptop to revoke that key and any unused code. Host credentials live under
`<root>/auth/` and the driver stores its pinned peer in `lab/peers/` of the
config directory: `~/Library/Application Support/h2recomp/lab/peers/` on a
Mac, `%APPDATA%\h2recomp\lab\peers` on Windows. Key files have mode
0600; on Windows they have the access list of the user's profile. Give a
code only to a driver you trust to send and build source code on the laptop.

### Running and updating the LaunchAgent

`install` writes
`~/Library/LaunchAgents/com.0xdeafcafe.h2recomp.lab.plist` and loads it
into the user's GUI session. The Aqua LaunchAgent starts when the user
logs in after reboot and launchd restarts it if it exits. Keep the user
logged in and the laptop awake for remote runs. With the lid open, you
can run `caffeinate -i` on the laptop to prevent idle sleep while that
command runs.

While a game job runs, the host wakes the display and holds
it awake (`caffeinate -d -i -w <game pid>`, `keep_display_awake` in
`crates/apps/h2-lab/src/host.rs`): with the display asleep the window
gets no drawables, so every frame is dropped, `host.screenshot` repeats the
last image and `render.capture` fails with "replaced by a newer one".

`h2 lab host status` prints JSON:

| Field | What |
|---|---|
| `installed`, `loaded`, `running`, `pid` | the plist, launchd's job and its process |
| `answering`, `serving` | the process answers on its socket; it also has its LAN listener bound |
| `version`, `build_commit` | the running build |
| `listen`, `lan_addresses` | the bound LAN address, and for `0.0.0.0` each interface address a driver can pair with |
| `launchd` | `launchctl print`'s `state`, `job_state`, `last_exit`, `last_exit_reason` and `properties` |
| `problem`, `likely_causes`, `stderr_log`, `stderr_tail` | only while an installed host does not serve: why, and the last 20 lines of `logs/host.stderr.log` |

`h2 lab host uninstall` revokes pairing, unloads the idle job and removes
the plist.
`h2 lab host` runs in the foreground for a Terminal session and serves
the private Unix socket. Add `--listen IP:PORT` to enable LAN access for
a foreground host, and use `h2 lab host pair-code` to issue a code. Pass
the foreground host's `--root` and `--socket` to `pair-code` when it uses
custom ones.

The LaunchAgent runs a stable copy of `h2-lab` at `<root>/bin/h2-lab`, with
the `h2` it plays games with beside it at `<root>/bin/h2` (unless `--h2` names
one). Every 15 seconds while idle, it checks `<repo>/target/release/h2-lab` in
the installed checkout, and installs `<repo>/target/release/h2` with it.
It validates and atomically adopts a newer compatible build when the
executable's contents change, then exits so launchd starts the copy.
`h2 lab host update` on the laptop and `h2 lab update --host laptop`
on the driver run `git pull --ff-only` on the checkout's tracked branch.
They then build the checkout's new `HEAD` commit the way an image job
builds a commit: the commit is checked out in `src/current/` and
`cargo build --release -p cli --bin h2` runs there into the lab's
`target/`. Updates and image jobs share one source tree and one Cargo
target, so a commit that both of them build compiles once. Uncommitted
changes in the checkout are not part of an update. The update then
swaps the stable copy and restarts the service with
launchctl. Both commands require a running, idle LaunchAgent. A build or
run in progress blocks updates, and maintenance refuses new jobs until
it finishes. Automatic and explicit restarts finish in-flight fetches,
uploads and branch syncs before restarting. The host closes stalled
connections after two minutes without socket I/O progress.

### Install checks and repairs

`install` (`install` in `crates/apps/h2-lab/src/service.rs`) leaves a
host that serves or fails with why. launchd starts nothing it cannot
find: a missing or unexecutable program, or a missing working
directory, ends each spawn with exit 78 (`EX_CONFIG`) before the host
writes a line, and a missing or unexecutable program puts the job in
launchd's penalty box, where it stays. The plist names no working
directory: the host changes to its checkout itself, so a checkout
renamed under it shows in `logs/host.stderr.log`. So install:

| Step | What |
|---|---|
| Check the paths (`settle_paths`) | The checkout (`--repo`) exists. The log dir is made. A `--h2` that is missing or not executable is replaced by `<repo>/target/release/h2` when that is built (put at `<root>/bin/h2` when `--h2` names that path), else refused by name. |
| Check the program (`program_problem`) | `<root>/bin/h2-lab` exists, is executable and answers `host service-abi`, else install copies itself there. |
| Reuse a serving host | A loaded job with the same settings that serves gets a code and nothing else. One with other settings that serves is refused: uninstall it first. |
| Replace a broken one | A loaded job that does not serve is diagnosed, booted out, its plist written again and loaded again. |
| Refuse a busy port | Something else accepting on the LAN address (a foreground host, an older install) is refused, naming `lsof -nP -iTCP:<port> -sTCP:LISTEN`. |
| Wait | Up to 15 s for launchd's process to answer on the socket with its LAN listener bound. |
| Retry once | Still down: print the diagnosis, boot the job out and load it again, wait again. |
| Code | Only a serving host's root and key get a code. Still down: the diagnosis, exit 1, no code; the LaunchAgent stays installed. |

The diagnosis (`diagnosis`) names what launchd says (state, last exit,
penalty box), the likely cause (the program or working directory it
cannot use, a refused code signature, the LAN port held by another
process, an exit with the stderr log's reason) and the stderr log's last
20 lines. `--repo` defaults to the checkout holding the running
`h2-lab`, so a checkout renamed since the CLI was built still resolves.

### Host files and flags

The host keeps its files under `--root`, by default
`~/Library/Caches/h2recomp/lab`.

| Path | What |
|---|---|
| `bin/h2-lab`, `bin/h2` | stable LaunchAgent executable and the game binary it runs |
| `logs/` | LaunchAgent stdout and stderr, host updates, and pairing offers, successful pairings and revocations. Each log has a current file and one rotated copy of up to 8 MiB each. |
| `auth/` | TLS identity and pairing state |
| `runs/<id>/` | one job: `meta.json`, `build.log`, `run.log`, `frames.csv`, `profile/`, `traces/`, `flights/`, `inputs/`, `mem/`; a sim job has `sim/` and `sim-summary.*` instead of the frame files |
| `a/<id>.sock` | the run's game's agent API socket, removed when the run ends |
| `takeover-declined-until` | the player's consent cool-down, kept across lab host restarts |
| `recordings/<name>/` | `manifest.json` and `input.bin` |
| `pgo/<name>` | PGO profiles uploaded with `h2 lab put --pgo` |
| `src/current/` | the detached Git worktree shared by branch builds and host updates |
| `target/` | the cargo target directory those builds share |
| `variants/<key>/` | one build variant's image work directory: the built `h2`, game module, generated sources, object pins and build stamp (`image.json`) |
| `../obj/` | `H2_OBJ_CACHE` for every image build: `obj` beside the root, which for the default root is `~/Library/Caches/h2recomp/obj`, the object cache the Mac's own `h2 build`s use ([AGENTS.md](../../../AGENTS.md)) |
| `data/` | the data root runs use unless they pass `--own-data`; `data/films/` is the film library `theater.play` reads |
| `scratch/<id>/data` | the empty data root of a `--fresh-data` run, removed when it ends |

Host and install flags take the same paths. `--repo` sets the checkout
and defaults to `$H2_REPO_ROOT`, then the checkout holding the running
`h2-lab`, then the one used to build the CLI, then the current
directory's checkout (`default_repo` in `crates/apps/h2-lab/src/lib.rs`). `--disc` defaults to
`$H2_DISC`, then the checkout's `disc/halo2.iso`. `--h2` and `--out`
select the binary and image for `--current` runs. The folder holding
`--disc` is the lab's disc folder: before a bake, an `--own-data`, `--serve`
or `bench` run (not a dedicated host or a sim), the host runs
`h2 import --disc <folder> --yes` on the job's image
([lab-runs.md](lab-runs.md#installing-the-disc-folder)), and `h2 lab status`
lists the folder's contents as `disc_folder`. They default to the
host executable and the usual `h2 play` image directory. `--data` sets
the persistent data root and `--cargo` selects the cargo executable.
`--max-jobs 1` is accepted for compatibility; any other cap is refused
because the host runs one job at a time. Install saves the Terminal's
`PATH` for the build tools.

The local socket is `~/Library/Caches/h2recomp/lab.sock` (mode 0600),
or a path set by `--socket` or the lab socket environment setting in
[Switches](../../runtime/switches.md#tools). To stop a foreground host, stop the
active and queued jobs (`h2 lab stop <id>`), then press Ctrl-C. During startup, the
host waits for exclusive access to the lab root before marking any
unfinished jobs failed.

### Watching jobs

Run `h2 lab host watch [--root DIR]` on the laptop. The watcher reads
`runs/<id>/meta.json`, `build.log`, `run.log` and the logs in `logs/`
directly from the lab root, so it works while the host is busy or
restarting. On attachment it shows every active job, or the latest job
when the host is idle. It follows each new job and keeps streaming older
jobs until they finish. Each job shows its build log before its run log.
State changes include the job ID, kind, level, short commit, elapsed time
and note. A job using the host's own image shows `commit=current`. Host events
use the `[host]` prefix and include pairing offers, successful pairings,
revocations and updates. On attachment the watcher starts with up to 16
KiB per log, then prints new lines as the files grow. Prefix
colour is enabled on a terminal. See `crates/apps/h2-lab/src/watch.rs`
and `crates/apps/h2-lab/src/service.rs`.

On the driving Mac, use the paired connection:

```sh
h2 lab logs current --follow --host laptop
h2 lab logs 0007 --follow --host laptop
h2 lab logs 0007 --host laptop
```

`current --follow` follows the same feed as `host watch`. A named job
shows its own state and logs, and `--follow` keeps the stream open until
that job finishes, fails, is skipped or is cancelled. Omit `--follow`
for a snapshot of the current feed or a named job. Run the command again
to resume following after a host restart. The stream uses the existing lab
connection and transfer framing, with at most 64 KiB of payload per
frame. See `crates/apps/h2-lab-client/src/proto.rs`,
`crates/apps/h2-lab/src/host.rs` and `crates/apps/h2-lab-client/src/transfer.rs`.

## The agent's side

Every client command takes `--host NAME|IP[:PORT]|local`. LAN commands
use the paired TCP connection for the lab protocol and file transfers.
`--host local` uses the private Unix socket on the playing Mac. Follow
it with `--socket PATH` if the local host uses a custom socket.

```sh
h2 lab status --host laptop
h2 lab run --name "City baseline" --host laptop --level 03a_oldmombasa --difficulty heroic \
    --frames 3000 --stats-from 600 --build-env H2_OPT=2 --wait
h2 lab runs --host laptop
h2 lab fetch --host laptop 0007
```

### Builds go by branch

A run (and `h2 lab build`) names what to build:

- **`--branch NAME`**, or nothing: this checkout's current branch. The
  client sends committed objects in a Git bundle and updates the
  laptop's `lab/NAME` branch. It then asks for that exact commit. The
  client reports uncommitted changes, which stay on the driving Mac.
  `--no-sync` uses the existing `lab/NAME` branch.
- **`--rev REV`** names a commit or branch the laptop already has. The host resolves it to a commit when accepting the request, including when the job must queue.
- **`--current`**: no build: the host's own `h2` and image as they are.

`h2 lab sync [--branch NAME]...` transfers branches without starting a
run. It can import a branch while a game job runs. A branch with a file
built from the player's disc in any commit it would send is refused, and so
is such a file given to `h2 lab put`
([Built from your disc](../studio/structure-pack.md#built-from-your-disc)).

For a commit, the host switches its detached `src/current/` worktree to
the requested revision. Cargo and the image compiler run at nice level
+15 with a worker budget of the available CPU count minus two (minimum
one). Code: `ensure_image` in `crates/apps/h2-lab/src/host.rs` and
`crates/apps/h2-lab/src/build_cache.rs`.

**Git LFS content.** The lab's git calls skip the LFS smudge filter (a
branch import must not fetch), so a checkout holds pointer text for every
LFS file (the `content/ui` art among them). After each checkout of a
build, a build-time run and a host update, the host runs `git lfs pull` in
`src/current` (`lfs_command` in `build_cache.rs`), fetching from the host
repo's remote. The sync carries no LFS objects, so a commit whose LFS
files were never pushed to that remote stays pointers; the job logs
`git lfs pull failed`, and `boot`'s `build.rs` leaves each package that
holds a pointer out of the baked content with a `cargo:warning` naming the
package, the pointer file and `git lfs pull`; the build goes on. A
non-baking (`debug`/`play`) build reads `content/` loose instead, and the
loader (`workspace::baked`) leaves such a package out the same way and
lists it in its problems, so `packages:` logs say why.

### Offload a package check

Use an idle paired host to check committed changes while another
worktree compiles locally. Check the queue, player hold and free space
first. The client syncs the local branch tip. Compare the job's commit
with the one you intended to check.

```sh
h2 lab status --host lab-mac
h2 lab build --host lab-mac --branch master --check cmd-import --check ark-install --wait
```

Each repeated `--check` adds one package to a single
`cargo check --locked --tests` in the shared checkout. The host disables
incremental compilation for the check. Job kind `check` uses the normal
queue, consent and build log. It always runs, even at a commit with a
cached image, and leaves the image receipt alone.

The check compiles tests without executing them. A skipped check returns
a failure status. Supply one to 32 distinct package names and
omit image features and build variables. Older hosts reject the request.

### Run tests on the host

`h2 lab test` runs the repository's test runner, `cargo xtask test`, on
the host's checkout at a commit, in the same checkout and target as a
check. `--disc` adds the disc tier with the host's disc, for suites that
need the retail XBE or ISO. Job kind `test` uses the normal queue,
consent and player hold. The job's `test.log` holds the output, and
`meta.json` holds a summary: passed, failed and ignored counts and each
failed test with its panic message. `--wait` prints the summary and exits
1 when a test failed. Detail: [Test runs](lab-runs.md#test-runs).

```sh
h2 lab test --host lab-mac --name "map suite" --branch master -p map --wait
h2 lab test --host lab-mac --name "disc tier" -p engine --disc --wait --to /tmp/lab
```

### Compiler cache maintenance

`h2 lab status` reports the configured Rust wrapper and its source,
the target and object budgets and the disk floor. For a separate probe
of the host user's installation, use `h2 lab kache status`.
The probe reports the package version, daemon state, configured local
size limit and whether an upgrade is supported. An unavailable daemon
probe or implicit limit appears as `null`.

```sh
h2 lab kache status --host lab-mac
h2 lab kache limit 8 --host lab-mac
h2 lab kache update --host lab-mac
```

The last two commands require an idle installed host and no player hold.
Status and budget changes use a client in `~/.cargo/bin`, `~/.local/bin`
or a standard Homebrew installation. The limit sets the host user's
global kache budget in GiB and reads it back. The store can take time
to shrink. A standalone client can report status and set a limit even
when `update_supported` is false.

An upgrade requires a
verified Cargo receipt for both crates.io binaries. It runs a locked
install in a private temporary directory with two build jobs and a
20-minute timeout. The host checks free disk before compiling.

Neither command restarts a running daemon. The response includes the before and
after values. To upgrade the lab service itself, use `h2 lab update`.

### Image builds

**The Rust build.** Every image build and every host update runs
`cargo build --release -p cli --bin h2` in `src/current/` into the one
`target/`. One source tree has one target, so Cargo's fingerprints stay
valid between builds, and a commit already built (by a job or an update)
is fresh. The `--feature` list is the only per-job input.

The host's own
`H2_*` variables are dropped and the job's build variables are not
passed, because they pick the game image, not the Rust build. Cargo reads
its configuration as it does in a Terminal, so a machine-wide
`build.rustc-wrapper` such as kache in `~/.cargo/config.toml` applies to
lab builds too.

Image builds, checks and host updates disable incremental
state. Build-time benchmarks follow the selected profile. The lab never sets `RUSTC_WRAPPER` itself
([Rust dependency builds](../../recompiler/emit/build-cache.md#rust-dependency-builds)).

**The game image.** Each build variant has its own work directory,
`variants/<key>/`. The key hashes the sorted features, the build
variables and the content hash of the selected PGO profile: everything
that picks an image except the commit. Every commit of a variant passes
the same `--out` to `h2 build`, with `H2_OBJ_CACHE` set to the shared
object cache beside the root. Emission rewrites only the C files that
changed, clang compiles only those shards (the rest come from the work
directory's pins or the shared cache, including objects the Mac's own
builds made) and the analysis comes from the boot cache
([The `h2 build` and `h2 play` path](../../recompiler/emit/build-cache.md#the-h2-build-and-h2-play-path)).
That path has no emission receipt: lifting and emission run on every
build, which takes seconds when nothing changed, and the work they skip
is the file writes and clang.
Another `H2_OPT`, feature set or profile builds in another directory.
The work directory is also the published image: the host reuses it when
its binary, module and matching `image.json` stamp are present. The
stamp identifies the commit as well as the variant. Switching one variant
from commit A to B and back to A rebuilds twice, each time reusing the
unchanged C, Cargo artifacts and compiler objects. Alternating two
variants on one commit builds each once. The host invalidates the stamp
before a replacement and publishes a new one after the build and cache
cleanup succeed. A build holds `lab-build.lock` in its work directory,
so a second builder of the same directory is refused even though the
activity lock already allows one build at a time. Each run receives the
build's environment. A job's `meta.json` records its commit, image key,
cache hit or miss, and build variables.

The job's `build.log` says what each build reused: whether the work
directory is new or which commit it last held, how many crates Cargo
compiled and the rustc wrapper in effect (and where it is configured),
and from `h2 build`'s phase lines whether the analysis was cached, how
many C files were rewritten and how many shards clang reused, for example
`lab: image reuse: analysis cached, emit rewrote 12/1043 C files, clang
reused 1031/1043 shards (12 compiled)`.

After each build attempt the host removes least recently used objects
above the object-cache budget (8 GiB by default). The cache is shared
with the Mac's own builds, so the budget bounds them too, and objects
they add during pruning are logged rather than failing the job. Each
build's pins keep its own objects linkable.

The shared Cargo target has its own budget (32 GiB by default).
The host counts hard links to the same file once.

It drops inactive profiles
oldest first, then the selected profile's disposable incremental state.
Only a target still over budget is cleared as a unit. A held Cargo lock
skips target cleanup.

Published images remain usable. Both budgets support zero. It keeps the four image
work directories used last (by their stamp's time, which a cache hit
renews) and removes older ones. The host and install flags are in
[Switches](../../runtime/switches.md#tools).

### The free-disk floor and `h2 lab clean`

Every cache above lives on the laptop's disk, and a nearly full macOS
disk starves swap, which would otherwise show as memory pressure. The host
keeps a floor of free space on the lab root's volume (20 GiB by default;
`--disk-floor SIZE`, zero turns it off). `h2 lab status` reports the volume
as `disk: {free_bytes, total_bytes}` beside `disk_floor_bytes`, and each
job's `meta.json` records `disk_free_bytes_at_start`.

Before an uncached image build or a host update's build, if the free space
is under the floor, the host prunes in this order and stops at the first
step that clears it (`reclaim` in `crates/apps/h2-lab/src/build_cache.rs`):

1. finished job runs past the newest 30 (oldest first; a run whose job is
   not final is never removed);
2. image work directories, least recently used first, never the one being
   built;
3. the object cache down to half its budget;
4. inactive Cargo profiles, selected-profile incremental state, then the
   remaining target if still necessary, checking free space at each step;
5. kache's local compile store (`kache clean --cache`), which nothing else
   trims and which grows with every commit built.

If the space is still under the floor the build log names the largest
folders under the host user's caches and the job fails, before any compile
starts (so `h2 lab bench` and `h2 lab run` report it up front), with
`disk below the floor: X GiB free, floor Y GiB` in `job.error` and
`build.log`. A job stopped by machine memory pressure while the disk is under
the floor gets the same reason, since the disk is the cause.

`h2 lab clean --host NAME [--all]` runs that prune on request, through the
host's socket with the same pairing as `h2 lab stop`. Without `--all` it
removes everything the floor's order can: runs past the newest 30, every
image work directory but the one used last, the object cache down to half
its budget, the Cargo target and kache's store. `--all` empties them
completely, also removes the source checkout and names the largest cache
folders; recordings, PGO profiles, the data root and
the host's `bin/h2-lab` and `bin/h2` stay. The reply lists the bytes freed per category
(`freed`, `freed_bytes`), `disk_before` and `disk_after`, and the log lines.
While a job is active only finished runs are removed, and the reply's
`skipped` says so: the active job's image, caches, checkout and run
directory are in use. A clean holds the activity lock, so a job submitted
meanwhile is refused as busy.

At startup the host takes the build/run activity lock and refuses to start
while an interrupted job still has children writing its logs; it then
recovers the unfinished jobs. Job results and recordings are kept.

`H2_PGO=use:NAME` names a profile uploaded with
`h2 lab put FILE --pgo --as NAME`.

### Runs

Every game job (`run`, `bench` and `record`) requires `--name TEXT`, a
printable label of up to 60 characters. Leading and trailing spaces are
trimmed. The window title reads `h2 · lab <id> · <name> · <short commit>`.
Status, runs, the job log and memory reports carry the name even when
the game has no window. Use `--note` for additional context.

`h2 lab run` flags:

| Flag | Becomes |
|---|---|
| `--name TEXT` | Required job label, kept in the metadata and window title |
| `--level MAP [--difficulty D]` | `h2 play --level MAP --difficulty D`; `MAP` may name its source (`halo2/zanzibar`) where the disc and the store both hold the name, and may be a Firefight kit map (`firefight-coagulation`) |
| `--frames N` | `H2_BOOT_STOP_AT_PRESENT=N` |
| `--stats-from N` | `H2_FRAME_STATS_FROM=N` |
| (always, unless `--no-stats`) | `H2_FRAME_STATS=1`, `H2_FRAME_STATS_CSV=runs/<id>/frames.csv` |
| (always) | `H2_AGENT=<root>/a/<id>.sock` (see [Driving a run](#driving-a-run-the-agent-api)) |
| `--serve` | the same run with no frame limit (`--frames` is refused): it runs until `h2 lab stop`, for `lab agent`. A multiplayer `--level` game never ends by itself: with no `--time-limit` the run adds `h2 play --endless` (no time limit, no score to win); a campaign level is unchanged |
| `--variant NAME` | with `--level`, `h2 play --variant NAME`: a stock game type (`slayer`, `oddball`, `juggernaut`, `king`, `ctf`, `assault`, `territories`) on a multiplayer level. Without `--dedicated` it is the level game's type; with `--dedicated --map` it is the lobby's variant |
| `--time-limit SECS` | with `--level`, `h2 play --time-limit SECS`; `0` is `h2 play --endless` (no time limit and no score to win) |
| `--dedicated` | a headless System Link host instead of a game window (see [Dedicated System Link host](#dedicated-system-link-host)) |
| `--bots N --map MAP` | a rendered Clankers custom game: `h2 bots test` on the host (see [Bot games](#bot-games)) |
| `--replay NAME` | `H2_INPUT_REPLAY=recordings/NAME/input.bin`; level and difficulty from its manifest unless given |
| `--record NAME` | `H2_INPUT_RECORD=recordings/NAME/input.bin` and its manifest |
| `--film NAME` | `h2 play --film <data root>/films/NAME.h2film`: the run records a film into the film library its game plays from (see [Theater runs](lab-runs.md#theater-runs)) |
| `--perf` | `H2_PROFILE=runs/<id>/profile`, `H2_PERF_FROM=level`, and the `perf` feature |
| `--env KEY=VALUE` | one of `H2_FRAME_STATS`, `H2_FRAME_STATS_FROM`, `H2_BOOT_STOP_AT_PRESENT`, `H2_PERF_FROM`, `H2_PROFILE_HZ`, `H2_HOST_PERF`, `H2_AUDIO_STATS`, `H2_FPS`, `H2_RESOLUTION`, `H2_HUD_POSITION`, `H2_LOD_DISTANCE`, `H2_RENDER_SCALE`, `H2_WATERMARK`, `H2_MAPPACK`, `H2_HALO1`, `H2_FEATURES`, `H2_LOCKSTEP_TICKS`, `H2_ICONS`, `H2_SKIP_CUTSCENES` (skip every skippable cutscene; or `-- --set game.skip_cutscenes=true`), `H2_SIM_NEST` (a sim report's `tick_phases.nest`), `H2_MEM_SAMPLE`, `H2_PREWARM_PROGRAMS`, `H2_LIGHTING_BACKGROUND_REBUILD` (`on`: the launch's lighting rebuild runs, with the `lighting.background_rebuild` setting on); `H2_PIPELINE_CACHE=off` (no pipeline cache) or `H2_PIPELINE_CACHE=fresh` (an empty one at `runs/<id>/pipeline-cache.jsonl`), never a path |
| `-- FLAGS` | `h2 play` flags from a fixed list: `--no-audio`, `--no-vsync`, `--unpaced`, `--fps N`, `--set KEY=VALUE`, ... |
| `--fresh-data` | an empty data root for this run, removed after it |
| `--own-data` | play on this Mac's own data: no `--data`, so the game takes the default data root, its `settings.toml` and Live accounts as `h2 play` there would (see [Playing on your own data](lab-runs.md#playing-on-your-own-data)); refused with `--fresh-data` |
| `--wait [--to DIR]` | wait for the end, then fetch |

Anything else is refused: no other variables (paths the game writes are
the host's to choose), no `h2 play` flags that take paths or reach the
network, no names with `/` or a leading `.`. The host also drops every
`H2_*` variable of its own environment from the game's, so a run means the
same regardless of the host's environment. A paired driver can send
source code for the host to build and run as the logged-in user.

One activity lock covers each job from build through game exit, so the
host never builds while a game runs and never runs two builds or two
games at once. New run and build requests receive job IDs immediately
and wait in arrival order. `h2 lab status` shows the active job in
`active` and again as the only entry of `jobs_active`, the queued IDs in
`queued`, and `max_jobs`, which is always 1. `--max-jobs` accepts only 1.
`h2 lab wait <id> [--timeout S]` exits 0 when the job completes
or is skipped, 1 when it fails or is stopped, and 3 when it is still
going. With `--until running` it returns once the job runs instead: for a
run that recorded an agent socket, once its game accepts a connection
there. It then exits 0, 1 when the job ended first (failed, stopped,
skipped or done) and 3 at the timeout; the answer carries `running`
(`wait_running` and `until_running`, `crates/apps/h2-lab/src/host.rs`). `h2 lab stop <id>` stops a pending request or sends SIGTERM to
the job's process group, then SIGKILL 5 s later.

A lab game closes its window when its guest thread returns, whether at the
`--frames` limit or on a crash, and the job ends when the process exits
(`close_on_guest_exit`, `crates/apps/cli/src/play_cmd.rs`). As a backstop,
the host watches the run log for the shell's `app: guest thread exited:`
line. A game still running 60 s after that line gets the same SIGTERM and
SIGKILL as `h2 lab stop`, and the job ends with the outcome the line gave: `done` for `Returned`, else `failed` with exit 1.
A note in the job's metadata and log records the stop (`wait_game`,
`crates/apps/h2-lab/src/host.rs`).

`h2 lab runs` lists jobs with their name, state, exit, duration, commit, level
and the frame stats report from the log: the last `frame stats:` line,
the three worst frames and the `outcome:` line. `h2 lab fetch <id>` copies
`runs/<id>` here as `<DIR>/<id>` (`--to DIR`; default `$RUSH_KEEP/lab`,
else `./lab`) using an archive streamed over the lab connection.
The host sets the game's [agent output root](../../runtime/switches.md#tools) to
`runs/<id>`. The archive includes the game's `traces/` from `trace.start`,
`flights/` from `flight.dump` and `inputs/` from `input.record`. Each job
gets its own directories, so jobs can reuse the same file names.
Use `trace.stop` and `input.stop` to finish writing before stopping the
job or fetching its files.

## Player consent before a job

Before the lab starts a run or an uncached build, it checks the playing Mac for a game window. Detail: [The lab: player consent, game opens and memory limits](lab-consent.md).

## When the player opens a game

The player comes first. Detail: [The lab: player consent, game opens and memory limits](lab-consent.md).

## Memory limits and reports

The host samples the running game's physical footprint at launch and every two seconds. Detail: [The lab: player consent, game opens and memory limits](lab-consent.md#memory-limits-and-reports).

## Driving a run: the agent API

See [The lab: driving runs, hosts, benchmarks and recordings](lab-runs.md).

### The player's own game

`h2 lab games --host H` lists the games the player started on the host, and
`h2 lab agent --host H player <call>` (with `--pid N` among several) looks at
one over the paired link. It is no job: no consent prompt, and it works while
the queue is held for the player or the disk is under the floor. Calls that
claim control or change the game need `--act`. Detail:
[lab-runs.md](lab-runs.md#looking-at-the-players-own-game).

### Studio over the lab

`h2 lab studio --host H <ID|player>` relays agent API requests on stdin to
one game on the host and prints the responses, so a tool on the driving Mac
works with a headset game on the other one. Reads only, unless `--act`.
Detail: [lab-runs.md](lab-runs.md#studio-over-the-lab).

### The player's sessions

`h2 lab player-data --host H [--last N] [--to DIR]` fetches the log, summary
and memory files of the player's newest `h2 play` sessions after they close
the game, with no consent. Detail:
[lab-runs.md](lab-runs.md#the-players-sessions).

### Playing on your own data

A lab run plays on the host's `data/`, not the player's. Detail: [The lab: driving runs, hosts, benchmarks and recordings](lab-runs.md#playing-on-your-own-data).

## Dedicated System Link host

`h2 lab run --dedicated` starts a dedicated System Link host on the lab Mac. Detail: [The lab: driving runs, hosts, benchmarks and recordings](lab-runs.md).

## Bot games

`h2 lab run --name T --bots N --map M` runs a rendered Clankers custom game on the lab host, so bot games are benchmarked on the quiet Mac. `--level zanzibar` can't do this: it boots a local game that phantoms can't join. The host runs the flow of [`h2 bots test`](../../live/bots/bots.md) (`bots_test_cmd.rs`): an embedded Live server, the Tester account, Clankers On with Count N, and the scripted menu drive to the map.

```sh
h2 lab run --host laptop --name "bots 7" --branch my-work --bots 7 --map lockout \
  --frames 6000 --stats-from 1500 --build-env H2_OPT=2
```

The host's command line is `<image h2> bots test --disc D --count N --map M --root <scratch>/<id>/bots --logs runs/<id>/bots --agent-socket <root>/a/<id>.sock --title ... --settings-from <data> [--out IMAGE] [--keep]`, with the run's `frames.csv`, frame limit and `--perf` variables in its environment, which the game inherits. `fetch` brings back `frames.csv`, `bots/bots.log`, `bots/progress.json` and the game's log. `--serve` adds `--keep`: the game stays open after the verdict until `h2 lab stop`, and `h2 lab agent` drives it. `N` is 1 to 15. `--dedicated`, `--level`, `--difficulty`, `--replay`, `--record` and `--film` are refused with `--bots`.

## Sim benchmarks

`h2 lab sim` runs [`h2 sim`](../../live/sim-bench/sim.md) on the lab host and keeps its reports, so a headless bot match's speed is measured on the quiet second Mac rather than on the driving Mac. Detail: [The lab: driving runs, hosts, benchmarks and recordings](lab-runs.md).

## Build-time benchmarks

`h2 lab buildtime` times Rust edit-loop builds of `cli` per revision on the lab host: a no-op build and one-line edits at named anchors, each timed after an untimed settle, with a TSV and Cargo timing reports kept in `runs/<id>`. Detail: [The lab: driving runs, hosts, benchmarks and recordings](lab-runs.md#build-time-benchmarks).

## Lightmap bakes

`h2 lab bake --map MAP... | --all [--tier standard|final]` bakes lightmap bundles on the lab host into the host Mac's own data root, where its `h2 play` reads them: one BSP at a time, resumable, stoppable, with progress in `run.log` and a row a BSP in `bake.tsv`. Detail: [The lab: lightmap bakes](lab-bakes.md).

## Not verified

The test suite exercises the Unix socket and paired TLS on loopback,
job lifecycle, the image cache, Git bundle sync, artifact transfers, and
`lab agent`, `bench` and `sim` against a fake game and a fake `h2 sim`
that hands out staged reports. No test runs the real `h2 sim` through the
lab, or a real `h2 lab buildtime` build loop on a host: its arguments,
edit, result rows, request checks and Cargo command are unit tested. No test runs a real `h2 lab bake`: its request checks, command line, consent request and summary are unit tested. No test runs a real `cargo xtask test` through `h2 lab test`: a fake cargo stands in for it, and the summary parser is unit tested on hand-written nextest and libtest output. Unit tests cover pairing
expiry, single use, rejected keys and replays, and LaunchAgent generation
and lifecycle commands through a fake controller. Synthetic log feed tests
cover job transitions, overlapping jobs, log growth and rotation, and
stream framing.
Unit tests cover install's path checks and the diagnosis of a
spawn-failed job from fake `launchctl print` output; install's wait,
bootout and retry against the real launchd are not exercised by a test.

`h2-lab-client`'s tests run the driver's calls, branch sync, fetches and
Studio relay against a host in memory, its pairing against one on loopback,
and its multicast DNS query on made-up packets. No test asks a real network.

Live checks remaining include Bonjour across two Macs, the multicast DNS
query from Windows or Linux to a Mac, macOS Firewall,
LaunchAgent startup after login, and the game's window, Metal device and
agent API under the service.

## Related

- [sim.md](../../live/sim-bench/sim.md): `h2 sim`, the match and batch files, the report
- [agent-api.md](../../extensions/agent/agent-api.md): the running game's own API (`h2 serve`,
  `h2 agent`)
- [level-boot.md](../app/level-boot.md): `--level`, `H2_PERF_FROM=level`
- [BOOT.md](../../runtime/boot.md): the environment variables
- [gameplay-budget.md](../../live/sim-bench/notes/gameplay-budget.md): reading frame stats
- [profiling.md](../../tools/perf/profiling.md): the profiler (`--features perf`)
- [high-framerate.md](../../extensions/game/high-framerate.md): `lockstep` and `xapi::tap`
- [BUILD-CACHE.md](../../recompiler/emit/build-cache.md): `H2_OBJ_CACHE`
