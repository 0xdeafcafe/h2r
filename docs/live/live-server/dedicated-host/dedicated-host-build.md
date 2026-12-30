# Dedicated hosts: the build plan and its contracts

This is the shared contract for the parallel dedicated-host build
(2026-11-19). Twenty lanes write code at once, each on its own branch
off `dh-base`. Lanes **write code only**.

They don't run cargo, bun,
tsc, tests, builds, Docker or the game. The coordinator merges every
branch onto one integration branch and runs one combined pass.

Read [dedicated-host.md](dedicated-host.md) first for the why. This file
fixes the seams so lanes don't block on each other. If a lane needs a
seam this file doesn't define, it defines the smallest one it can inside
the files it owns and says so in its report.

It doesn't edit another
lane's files.

## What we're building

A Live match can run on a **dedicated host**: a light, headless game
process with no local player. It's started **ad hoc** when matchmaking
forms a lobby and stopped when the match ends. It's never always on.

Cost scales with play.

The same host profile runs **sim matches**: a sim match is a light host
whose seats are bots.

Every piece runs in both homes ([live-two-homes]):

- **Local:** the Live server spawns `h2 host run` as a child process on this machine.
- **Cloudflare:** the Worker starts a Linux container through a Durable Object.
- **Fly Machines** is the second cloud provider behind the same trait. We pick between Fly and Cloudflare after real route timings.

The game data never goes in git or a public image. A host gets the
owner's game data from the owner's private bucket at start and checks
its hash.

```
 matchmaker forms a cohort ──► HostProvider.start(lease) ──► host process
   (SBMM, ping-aware)              local | cf | fly            h2 host run
          │                                                         │
          │◄──── HostReady{endpoint} (host registers itself) ◄──────┤
          ▼                                                         │
 clients get Queue::Join{session_id} + endpoint ──► join over UDP or tunnel
                                                                    │
 match ends / last client leaves / idle 120 s ──► HostEnded ──► process exits
```

## Slim host

The slim profile keeps the guest functions observed in the light host
as native code and uses the boot interpreter for omitted owners. It
preserves the full clang plan's entry and resume routes, including HLE
overrides and returns into an interpreted caller. A coverage miss logs
`fallback: slim host h2fn_<owner> at <selector>, hits=N` on the first hit
and on powers of two.

Shutdown logs the exact counts per owner and
selector. `h2 agent fallbacks` reports the interpreter totals and the
number of coverage misses while the process is up.

### Record the coverage

Build a full clang module locally from the same XBE and checkout used for
the candidate. Set `H2_DISC` and `H2_DATA` to the owner's local paths and
choose separate directories for `full_image` and `slim_image`.

```sh
env -u H2_HOST_MODULE H2_OPT=2 h2 build "$H2_DISC" --tier clang --out "$full_image"
```

Install the owned map packs and each deployed mod map, and prepare their
bot navigation files. The existing [light host corpus](../../../runtime/sim-examples/light-host-corpus.toml)
runs the 23 stock and map-pack multiplayer maps, all seven game types
and three seeds. Add deployed mod maps and targeted matches for
objective, weapon, equipment, vehicle and player join/leave paths.

Run
against the original map caches to keep training and map pruning
independent.

```sh
env -u H2_HOST_MODULE -u H2_SERVER_MAP_DIR H2_OPT=2 \
  h2 sim batch docs/runtime/sim-examples/light-host-corpus.toml \
  --disc "$H2_DISC" --out "$full_image" --tier clang \
  --data "$H2_DATA" --parallel 4 --pace unpaced
```

Record real light host matches as well, since the sim boots straight
into the game. Give each process a separate `H2_HOST_AUDIT` output path.
Use `h2 agent hostaudit` against the host's socket for a live read and
retain the final report after a clean stop.

Include lobby creation,
peer join, match start, postgame and lobby close. The existing
[host audit agent method](../../../extensions/agent/agent-api.md) supplies this data.

Check `audit-missing.json` and the equipment gap report before exporting.
`audit-coverage` verifies that inputs share a full clang image and registry,
have completed ticks and have no reported missing runs, hooks or unmapped
selectors. The audit counts guest code a second executor runs on a
copy of guest RAM (the phantom bots' input, aim assist and vehicle entry
searches) as well as the main runtime's. It writes two eight-digit guest
addresses per line, the owner and the entry or continuation that ran.

It sorts and deduplicates the
pairs. Keep this small list with the matching XBE revision and corpus
description. The audit JSON and all disc-derived build artifacts stay
private.

```sh
h2 sim audit-coverage "$H2_HOST_COVERAGE" "$H2_SIM_AUDIT" "$H2_LOBBY_AUDIT"
```

### Build and stage

Build a local candidate for sim or LAN checks. A host build always keeps
the complete body and validated selectors for each observed owner.

```sh
H2_OPT=2 h2 build "$H2_DISC" --tier clang --profile host \
  --coverage "$H2_HOST_COVERAGE" --out "$slim_image"
```

For Linux, use the same options with `--arch x86_64-linux`, or stage it
through the script. Set `H2_LINUX_SYSROOT` to the bookworm amd64 sysroot
and `H2_BIN` to a Mac `h2` from this checkout if it is already installed.

```sh
ship/deploy/host/build.sh --module "$H2_DISC" --coverage "$H2_HOST_COVERAGE"
```

Without `--coverage`, the script reads `H2_HOST_COVERAGE`, then
`ship/deploy/host/host-coverage.txt` (ignored by Git), and stages the full
module only when neither is set. `--module` stages only the module, in
`ship/deploy/host/stage/image/`; `--h2` stages only the Linux `h2`, in
`ship/deploy/host/stage/h2`, from public code and with no disc; with neither
the script stages both. The module goes into the private host-data
bundle ([The game module](#the-game-module)); the image holds `h2` alone.

The Linux Rust binary uses the `host` Cargo feature without defaults.
It leaves out the Cranelift compiler and module build commands, native
render glue, headless draw recording and captures, local keyboard
scripts and button icon substitution, and DirectSound's PCM mixing,
resampling and output threads. The movie skip hook, guest sound clock
and completion events, descriptor-only D3D, XAPI and bot pads, and lobby
UI support remain in the host.

The stage strips both ELF files, and the
scratch image copies the ELF loader and runtime libraries, certificate
bundle and small entrypoint shell from bookworm.

[Build and package the image](../../../../ship/deploy/host/README.md). Build the
module with the code-generation settings the container runs with: it
sets no `H2_OPT`, so leave `H2_OPT` unset for a deployed module, or pass
the same value to the container. `h2 serve --system-link --host-light`
and `h2 sim run` accept the staged slim module by its stamp with no
separate coverage file. Use a distinct output directory for the full
module.

### The game module

The module (`libh2game.so` and `libh2game.so.stamp`) is compiled from
the owner's disc, so it never goes into the container image, CI or the
repository. It travels in the private host-data bundle as `image/`,
listed in `host-data.json` with its size and SHA-256 like every other
file (`crates/live/host-data/src/bundle/image.rs`). The image holds only
public code: CI builds the Linux `h2` and pushes the image on every push
to master ([Deploy from CI](../../live-worker/live-worker-deploy.md#deploy-from-ci)).

`h2 host run` installs the verified bundle under `H2_HOST_CACHE`, then
runs `<cache>/<bundle sha>/image` unless `--out` or `H2_IMAGE` names
another module directory (`image_dir`,
`crates/apps/cmd-host/src/host_cmd/supervisor.rs`). Before it starts a child
it makes the check `h2 serve` makes (`boot::tier::plan_light`): the
module's stamp must be the one this `h2` computes for the bundle's
`default.xbe`, its generator sources, IR passes, code generation, ABI
and compiler flags, with a slim module's coverage fingerprint after it.
It stops with a named error, and the lease ends `crashed`, when:

- the bundle carries no module and no `--out`/`H2_IMAGE` is set
  (`the host data bundle <sha> carries no game module`), or
- the module's stamp is not the one this `h2` runs
  (`the game module from the host data bundle (...) was not built for
  this h2 and this disc`).

There is no other module to fall back to.

The stamp ties the module to the revision of the generator that built
it. A push that changes the generator's sources (`GENERATOR_SOURCE_HASH`
in `crates/runtime/recomp/build.rs`: the XBE parser, analysis, IR, lift,
the passes, emit and its C, x87, the runtime ABI header and the boot
bridge), `runtime::cpu::ABI_VERSION` or the Linux compiler flags gives
CI's `h2` a stamp the bundled module no longer matches, and every host
refuses to start until the owner refreshes the module:

```sh
git checkout <the revision CI deployed>
ship/deploy/host/build.sh --module "$H2_DISC" --coverage "$H2_HOST_COVERAGE"
h2 host bundle --disc "$H2_DISC" --image ship/deploy/host/stage/image \
  --sim-stores "$stores" --out "$bundle" --force
```

Then upload `host-data.tar.zst` and `host-data.json` to the private
bucket and point Live at the new URL and SHA-256
([Upload to private R2](dedicated-host-ops.md#upload-to-private-r2)). Hosts provision the new bundle under its own digest beside
the old one; a packed host's matches already running keep theirs. A
change that leaves the generator alone (the Worker, the web, Live, the
supervisor) keeps the stamp, and the bundled module keeps working.

### Package recorded shared resources

The private bundle accepts stores built by `h2 sim store build` from the
owner’s recording. Supply either or both resource stores. The builder
checks the logical length, cache header and every recorded byte against
the disc before publishing the archive.

For a selected resource it ships
the store and the map’s cache header. The guest sees the original file
length. Reading an uncovered range reports `NotInStore` with its offset.

The menu and playable maps keep their ordinary files for native readers
that resolve level IDs and build navigation before guest code runs.

Run the full-image corpus one match at a time with map read recording
enabled to accumulate a single coverage file. Use the same file during
the dedicated lobby, join and end sequence. Calling `h2 agent hostaudit`
before stopping the auditing host also flushes its recorded reads.

```sh
H2_OPT=2 H2_SIM_STORE_RECORD="$reads" h2 sim batch "$corpus" \
  --disc "$H2_DISC" --out "$full_image" --tier clang \
  --data "$H2_DATA" --parallel 1 --pace unpaced
h2 sim store build all --disc "$H2_DISC" --out "$stores" --reads "$reads"
h2 host bundle --disc "$H2_DISC" --sim-stores "$stores" \
  --image ship/deploy/host/stage/image --out "$bundle"
wc -c "$bundle/host-data.tar.zst" ship/deploy/host/stage/image/libh2game.so
```

Both human and sim leases activate the stores listed in the provisioned
bundle on native Live and in the container. Each shared cache without a
store uses its regular map. Choose either a stripped map or a store for
each resource.

Use the same recorded corpus to check the provisioned DVD
directory with the slim image, and repeat the lobby sequence for a human
lease. Keep separate results directories for the full and slim runs.
Check every child log for unrecorded reads and slim fallback messages.

### Check size, memory and coverage

- Let `N` be the full Linux build's planned owner count and `K` the
  number of unique owners in the validated list. The build logs both.
  It compiles `K` native owners and omits `N - K`, a count reduction of
  `100 × (N - K) / N` percent. The macOS 18,647-function baseline only
  applies if the matched build has the same owner count.
- For a size estimate, let `F` be the measured bytes of all native
  bodies in a matched full build, and `O` the slim module's other
  bytes. Estimated slim bytes are `O + F × K / N` if retained owners
  are average-sized. With per-owner sizes, use `O + sum(bytes of retained
  owners)` for the estimate. Shard reuse, code layout and linker padding
  affect the final result. Use `wc -c` on both staged ELFs and
  `llvm-size -A` on the modules to measure disk and native text.
- The scratch root filesystem is the stripped `h2`, loader and
  libraries, certificates, shell and small configuration files. The
  module counts toward the bundle's download and its cache entry on the
  host's disk instead. A cold registry pull transfers the compressed rootfs layer size
  plus the manifest and config blobs. Read the layer descriptor sizes
  from the Linux/amd64 image manifest. Compare like-for-like stored or
  compressed bytes with the previous image.
- Use the same map, seed, options and match tick window on the full
  light and slim modules. Audit the full build first, then run both
  with auditing off. For a second pass of the corpus set `audit = false`
  in a copy of its batch TOML and give it a distinct results directory.
  Compare lobby and match completion, lockstep hashes, ms/tick, and the
  `profile.fallbacks` counters. Exercise a legal lobby path that missed
  the recording and check it continues after logging a coverage miss.
- On Linux, capture `docker stats --no-stream` when each lease is in the
  lobby and at the same steady portion of each match. On the Linux
  Docker host, find the game child's PID with `docker top` and compare
  its `/proc/<pid>/smaps_rollup` RSS and PSS. Sum `Rss` and `Pss` from
  the executable `libh2game.so` mappings in that child's `smaps` to
  isolate native text. On macOS, compare `vmmap -summary <pid>` for
  the sim child at the same points and use detailed `vmmap <pid>` to
  isolate the game's resident `__TEXT` from the rest of the process. The host's interpreter analyses and caches guest code as
  needed, so disk bytes and resident bytes should be reported separately.

## Contracts

### 1. Lease (live-proto, owned by lane `dh-lease`)

`crates/live/live-proto/src/hosts.rs`, re-exported as `live_proto::hosts`:

```rust
pub struct HostLease {
    pub id: String,                  // "hl-<base64url 16 bytes>"
    pub assignment_id: String,       // matchmaking Assignment.id, or "sim-<id>" / "custom-<id>"
    pub provider: ProviderKind,      // Local | Cloudflare | Fly
    pub region: Option<String>,      // provider region code, e.g. "lhr", "enam"
    pub class: HostClass,            // Small (1 vCPU, 2 GiB) | Large (2 vCPU, 4 GiB)
    pub map: String,                 // scenario name, e.g. "lockout"
    pub map_id: Option<String>,      // mod package hash, None for retail
    pub variant: Option<String>,     // game variant name
    pub hopper: Option<u32>,
    pub max_players: u8,             // 1..=16
    pub roster: Vec<Xuid>,           // empty for open custom games
    pub bots: Vec<String>,           // bot seat names; non-empty only for sim and bot fill
    pub transport: Transport,        // Udp | Tunnel
    pub idle_timeout_s: u32,         // default 120
    pub max_match_s: u32,            // hard stop, default 1800
    pub created_ms: i64,
}
pub enum ProviderKind { Local, Cloudflare, Fly }
pub enum HostClass { Small, Large }
pub enum Transport { Udp, Tunnel }

pub struct HostEndpoint {
    pub transport: Transport,
    pub udp: Option<String>,         // "203.0.113.4:31000", base port; game uses base..base+6
    pub tunnel_url: Option<String>,  // "wss://live.forbes.red/v1/hosts/<lease>/tunnel"
    pub xnaddr: String,              // hex of the host's XNADDR as the HLE advertises it
    pub session_id: Option<String>,  // Live session the host published
}

pub enum HostState { Requested, Booting, Joinable, Playing, Ended, Failed }
pub enum EndReason { MatchOver, Empty, Idle, MaxDuration, Stopped, BootTimeout, Crashed, Budget }
```

All types derive `Debug, Clone, PartialEq, Eq, Serialize, Deserialize`
with `#[serde(rename_all = "snake_case")]` on enums. `Assignment` gains:

```rust
#[serde(default, skip_serializing_if = "Option::is_none")]
pub host_lease: Option<String>,      // set when a dedicated host serves this assignment
```

### 2. Events (live-proto event types, owned by `dh-lease`)

Server-signed events on stream `hosts`. Payloads are JSON:

| type | data |
|---|---|
| `HostRequested` | `{ lease: HostLease, provider_ref? }`. Cloudflare's room address is known before allocation. |
| `HostBooting` | `{ lease_id, provider_ref }` (container id or machine id or pid) |
| `HostReady` | `{ lease_id, endpoint: HostEndpoint, boot_ms }` |
| `HostPlaying` | `{ lease_id, players }` |
| `HostEnded` | `{ lease_id, reason: EndReason, ran_ms, players_peak }` |
| `HostStopped` | `{ lease_id }`. The provider confirmed shutdown for a lease with a reserved address. |

Cost metering (`dh-cost`) and the admin page (`dh-web`) read only these
events. They don't call providers.

### 3. HostProvider trait (live-server, owned by `dh-provider`)

`crates/live/live-server/src/hosts.rs` (+ `hosts/` submodules):

```rust
#[async_trait(?Send)]   // match the crate's existing async trait style; wasm has no Send
pub trait HostProvider {
    fn kind(&self) -> ProviderKind;
    /// Start a host for `lease`. Returns the provider's own reference.
    async fn start(&self, lease: &HostLease, boot: &HostBoot) -> Result<String, HostError>;
    async fn stop(&self, lease_id: &str, provider_ref: &str) -> Result<(), HostError>;
    async fn alive(&self, provider_ref: &str) -> Result<bool, HostError>;
}

pub struct HostBoot {
    pub live_url: String,     // where the host registers, e.g. https://live.forbes.red
    pub token: String,        // host credential (contract 4)
    pub data_url: String,     // signed URL of the owner's game-data bundle (contract 7)
    pub data_sha256: String,
}
```

`hosts.rs` also owns the lifecycle in `Live`:

- `Live::request_host(assignment-ish input) -> HostLease`. It checks the budget guard first (contract 8), then emits `HostRequested` and calls `provider.start`.
- Then it moves through `Booting → Joinable → Playing → Ended`.
- **Boot timeout:** 60 s → `Failed(BootTimeout)`, plus the fallback.
- **Reaper:** on the existing alarm/tick, it stops hosts past `max_match_s` or idle past `idle_timeout_s`.
- **Max concurrent hosts:** `LIVE_MAX_HOSTS` defaults to 4. Both homes use the [fleet cap steps](host-halving.md#caps).

Providers:

| impl | file | owner |
|---|---|---|
| `LocalProvider`: spawns `h2 host run` with its own `--data` dir under the server's data root, or with `LIVE_HOST_PACK_MATCHES` set, `h2 host pack` processes routed by the shared `Pool` | `crates/live/live-server/src/hosts/local.rs` (native only, `cfg(not(target_arch = "wasm32"))`) | `dh-provider` |
| `CloudflareProvider`: a `HostRoom` Durable Object per lease, routed by a pool room to pack rooms that each own a Container running several matches ([Packed hosts](dedicated-host.md#packed-hosts)) | `crates/live/live-worker/src/hostroom.rs` + `wrangler.toml` `[[containers]]` | `dh-cf` |
| `FlyProvider`: Machines API, `auto_destroy`, region from the lease | `crates/live/live-server/src/hosts/fly.rs` (HTTP through the crate's existing fetch abstraction so it builds for both homes) | `dh-fly` |

### 4. Host credential and host-signed telemetry (owned by `dh-identity`)

A host signs in as a **service identity** scoped to one lease. The
token is a server-issued JWT with:

- `sub = "host:<lease_id>"`
- `lxm` in `hosts.register`, `hosts.report`, `sessions.publish`, `telemetry.ingest`
- an expiry of `max_match_s + 300`

`Live::issue_host_token(&HostLease) -> String` lives in
`crates/live/live-server/src/host_identity.rs`. The telemetry the host
uploads carries this identity. The ranks code counts a game for
Ranked only when the assigned host's lease signed it and its players
match the lease roster.

When a lease is active, clients don't upload frames for that game; the
host is the one source. A `frames_from_host: bool` field rides on
`Queue::Join`.

### 5. Host HTTP API (live-server http, owned by `dh-api`)

| route | auth | does |
|---|---|---|
| `POST /v1/hosts/{lease}/register` | host token | body `HostEndpoint`; → `HostReady`; answers the lease |
| `POST /v1/hosts/{lease}/report` | host token | body `{ state: "playing"\|"ended", players, reason? }` → `HostPlaying`/`HostEnded` |
| `GET /v1/hosts/{lease}` | admin or roster member | lease + state + endpoint |
| `GET /v1/admin/hosts` | admin | running + recent hosts with cost (contract 8) |
| `POST /v1/admin/hosts` | admin (`admin.write`) | starts a custom host by hand: `{lease}` when launched, `{lease, token}` with `launch: false` (the only route that returns the token) |
| `POST /v1/admin/hosts/{lease}/stop` | admin | stops it (`Stopped`) |
| `GET /v1/hosts/{lease}/tunnel` | roster member's `sessions.relay` bearer on upgrade (like the co-op relay) | WebSocket datagram tunnel (contract 6) |

The handlers call into `hosts.rs` (`Live::host_register`,
`Live::host_report`, `Live::host_get`, `Live::admin_hosts`,
`Live::admin_stop_host`). `dh-api` writes the routes and request types
against those names. `dh-provider` writes the methods.

### 6. Tunnel wire (live-proto, owned by `dh-tunnel-client`)

`crates/live/live-proto/src/tunnel.rs`. One WebSocket binary message is
one datagram:

```
u8  version = 1
u8  kind     0 = datagram, 1 = hello (client → host, once), 2 = bye
u16 port     game port offset 0..=6 (little-endian)
u32 peer     tunnel peer id assigned by the host in its hello reply; 0 from a client
..  payload  ≤ 1,264 bytes
```

The API:

- `pub fn encode(frame: &Frame) -> Vec<u8>`
- `pub fn decode(bytes: &[u8]) -> Result<Frame, TunnelError>`
- `pub struct Frame { pub kind: Kind, pub port: u16, pub peer: u32, pub payload: Vec<u8> }`

The host gives each tunnel peer a synthetic address `10.77.x.y`. The
game sees it as an ordinary XNet peer.

### 7. Game data bundle (owned by `dh-provision`)

The owner runs `h2 host bundle --disc <iso> --out <dir>`. It writes:

- `host-data.tar.zst`: only what a host needs. The menu and multiplayer maps come from the disc or the stripped-maps directory. A supplied shared resource store replaces the corresponding resource map's payload. Each multiplayer map's bot nav meshes and visibility grids go in `bots/`, and the host copies them into each child's data root. With `--image DIR`, the Linux game module and its stamp go in `image/`, and the host runs them ([The game module](#the-game-module)).
- `host-data.json`: the sha256 and the file list.

The owner uploads both to a **private** bucket. A host fetches the
bundle at start from `HostBoot.data_url` and checks the hash. It keeps
a per-machine cache keyed by hash.

The bundle is never baked into an
image or committed.

### 8. Cost and budget (owned by `dh-cost`)

`crates/live/live-server/src/host_costs.rs` folds the durable `hosts` stream
into per-lease cost estimates. The providers use the following rates.

- Price config is `LIVE_HOST_PRICES` as JSON, with defaults from [dedicated-host.md](dedicated-host.md).
- Cloudflare: USD per vCPU-second, GiB-second of memory, GB-second of
  disk and GB of estimated egress, plus a flat estimate per start.
- Fly: $/s per class.
- Local: zero.

Before a provider start, `Live::request_host` checks accrued spend, the
remaining commitments on open leases and the proposed lease against
`LIVE_HOST_BUDGET_USD`. The Worker defaults to $25 per UTC month and
native Live defaults to unlimited. A refusal lets matchmaking fall back
to a peer host.

A Worker-launched container keeps its reservation until
the provider confirms shutdown. The admin hosts inventory exposes
month-to-date spend and the configured cap.

### 9. Host process (owned by `dh-supervisor` and `dh-lobby`)

`h2 host run --lease <id> --live <url> --data-sha <h> [--region r]`
uses `H2_TOKEN` and `H2_DATA_URL` from the host environment
(`crates/apps/cmd-host/src/host_cmd.rs`, `dh-supervisor`).

1. Provision the data (contract 7).
2. Boot the light host: the same boot path as `h2 serve --system-link --host-light`, with no window and no local player.
3. Drive the lobby through the agent methods below.
4. Register the endpoint (contract 5) and report state.
5. Exit on match over, empty, idle or max duration. The exit code is 0 on a clean end.

Playerless lobby agent methods (`crates/extensions/game-core/src/host_lobby.rs` +
agent-proto entries, `dh-lobby`):

| method | params | result |
|---|---|---|
| `host.lobby.open` | `{ map, variant?, max_players, live: bool }` | `{ session_id? }` |
| `host.lobby.state` | `{}` | `{ phase: "menu"\|"lobby"\|"loading"\|"playing"\|"postgame", players: [..], ready }` |
| `host.lobby.start` | `{}` | `{}` |
| `host.lobby.close` | `{}` | `{}` |

`map` is a map's name or its scenario path. A bare name that maps of several
games have is Halo 2's own.

### 10. Linux x86-64 build (owned by `dh-linux-*`)

- The target triple is `x86_64-unknown-linux-gnu`.
- The game module is an ELF shared object loaded the way the macOS dylib is.
- The `h2` binary builds with `--no-default-features --features host` on Linux. It leaves out window, Metal, AVFoundation, input devices and app icons.
- The container image is `ship/deploy/host/Dockerfile` for `linux/amd64`: a scratch rootfs with bookworm libraries and `h2`, and no module or game data. The module comes with the bundle (contract 7).
