# The Live web app

Status: Built. A SolidJS front end for the Xbox Live replacement, served by `h2 live serve` or the Worker.
Code: `web/` (`web/src/`, the dev mock in `web/mock/`; h2r in the browser is its `/couch` and `/sofa` route, `web/src/halo2/`, [web-play.md](../../apps/h2-web/web-play.md)). Tests: `web/test/`, run with `bun test` (which also runs the halo2 page's, `web/test/halo2/`).
Switch: the `H2_MOCK_*` knobs below and `H2_AGENT_RELAY_PORT` (the agent relay's port), read only by the dev mock and the dev server (`web/mock/`), so they are not in [switches.md](../../runtime/switches.md).

The web front end for h2recomp's Xbox Live replacement (`crates/live/live-server`).
It shows everyone who has signed up, who is online, the games they are
playing as they happen (live top-down map, scoreboard, kill feed), replays of
finished games, and the raw event log with signature checks. It is built
against the contract in [live-api.md](../live-server/api/live-api.md) and
[live-security.md](../live-security.md).

How to run it and its scripts are in
[web/README.md](../../../web/README.md).

Stack: TypeScript, SolidJS, @solidjs/router, Vite, plain CSS. Bun is the
package manager and test runner.

## Running against a server

`bun run dev` starts the mock on :8075 and Vite on http://localhost:5174, and
Vite proxies `/v1` (including the WebSockets), `/healthz` and `/.well-known`
to the mock. Vite also runs the agent relay (`h2-agent-relay`,
`web/mock/agentRelay.ts`, under Bun, on 127.0.0.1:5175 or
`H2_AGENT_RELAY_PORT`, proxied at `/__h2/agent`), with the mock or with
`--live`: the browser game on localhost then answers `h2 agent`
([agent-api.md](../../extensions/agent/agent-api.md#the-browser-game)).

### Against the real server

`h2 live serve` serves `web/dist` at `/`, so
build and open the server's URL. To use Vite's dev server with a real
server instead of the mock, run `H2_LIVE_URL=http://127.0.0.1:8074 bunx vite`.
`bun run dev --live` (`web/mock/dev.ts`) starts Vite alone against
live.forbes.red (or `H2_LIVE_URL`), its game art too; an https target is
proxied with its own Host (`changeOrigin`, `web/vite.config.ts`), so the
server's well-known names live.forbes.red, not localhost.
You can also point any running copy of the app at any server from the
dashboard's "server" item, or with a deep link: `?server=https://live.example.net`.
The choice and recent servers are kept in localStorage.

## Mock server

`mock/` is the dev server (`bun run mock`; the port is `H2_MOCK_PORT`, default 8075). `mock/` is a Bun server implementing the read and write
endpoints, both WebSockets, discovery and real Ed25519 signing (server key
plus one key per account, batch JWS for kill+score pairs, hash chain). A
small simulation signs people in and out and runs 1 to 3 concurrent games on
three made-up maps (one without an outline) with players walking between
waypoints, kills, scores, endings and new games.

### Knobs

- `H2_MOCK_HISTORY_MIN`: minutes of simulated history at boot, default 20.
- `H2_MOCK_TAMPER=<n>`: corrupt every nth event's data so the "bad signature" state shows up.
- `H2_MOCK_STATIC=<dir>`: also serve a built app with SPA fallback, as `h2 live serve` does: `bun run build && H2_MOCK_STATIC=$PWD/dist bun run mock`.
- `H2_MOCK_GAME_ART=1`: serve a stand-in `/art/game` manifest so the game-art path runs (see [web-viewer.md](web-viewer.md), "Game art"). Without it `/art/game` has no pictures, like a server with no game art.
- `H2_MOCK_MAP_GEOMETRY=0`: turn off the mock's own map geometry, which is otherwise served either way; `/art/game` then answers 404.
- `H2_MOCK_SESSIONS=<n>`: how many open sessions the mock keeps for the stats home's Open Games table (default 5; 0 shows the empty state).
- `H2_MOCK_QUIET=1`: end the games in progress after the history is seeded and start no more, so the stats home's Live Now panel shows the last game on a loop (with `H2_MOCK_HISTORY_MIN=0` too, no games at all: the map montage).
- `H2_MOCK_ACTORS=1`: put the mock campaign's AI and vehicles (`mock/campaign.ts`: about thirty actors, two vehicles in use and three parked empty, and a `bsp` zone that changes every 25 s, added by a frame hook) into every game's frames; without it only games whose mode is `campaign` get them.
- `H2_MOCK_INDOOR=1`: shut each arena's glb inside a busy building (an inward-facing shell, partition walls, an upper floor, pillars and two "machines", over two `bsp_<n>` zones and a `machines` node, plus a third zone marked cinematic-only and a `backdrop` of far hills), for trying the 3D view's cutaways and zones.
- `H2_MOCK_MODELS=1`: add stand-in player and weapon models (block figures, `mock/models.ts`) to the art manifest, so the 3D view's model path runs; the bipeds are skinned and carry a dozen clips (models version 2). `H2_MOCK_MODELS=static` makes them the static version 1 kind. Without it players are capsules, as on a server with no models.
- `H2_MOCK_ACTION=0`: leave out the stances, speeds, actions and hits that every game's frames otherwise carry (`mock/action.ts`: players jump, crouch, throw grenades, swing, reload, and hit who they fire at), like a sender from before they existed.
- `H2_MOCK_FURNITURE=0`: leave out each arena's furniture (`mock/fixtures.ts`): a lift platform that rides up and down and a walking thing with no node in the glb (both in the frames' `machines`), two pairs of teleporters with their links and a gravity lift (in the glb's extras).
- `H2_MOCK_ADMIN=1`: make every account signed up in the browser an admin, so the dashboard's server screen shows "your server" and its invites, accounts and import screens, and the stats site shows the Halo admin area (`mock/admin.ts`).
- `H2_MOCK_RULES=0`: answer every `/v1/game-types` route with the 404 of a server from before the script tools, so the Game Types page shows its "no script tools" state (`mock/rules.ts`).
- `H2_MOCK_HOPPER=1`: serve a stand-in playlist file (invented playlists, plain numbers) so the Halo admin's playlist builder has something to edit; without it that tab says nothing has been imported yet.
- `H2_MOCK_CUSTOM_MAPS=0`, `H2_MOCK_STATS_ARCHIVE=0`, `H2_GAME_ART_URL`: described under "Custom maps" and "Server stats" below and "Game art" in [web-viewer.md](web-viewer.md).

## Two sides

### The dashboard

The dashboard (`/`, `/dash/:section`, `/dash/players/:tag`, `src/dash/`) is the "live" side.
Its main menu is the replica of the original Xbox dashboard's
([xdash.md](xdash.md)), drawn on a canvas that fills the window
(`src/dash/XdashMenu.tsx`), with the page's own buttons unseen over its
bars for the pointer and screen readers. The other screens keep the site's
glass orb, wireframe tunnel and recessed panels.

Signed out the menu is sign in, create account, games and escape, the
retail four item layout. Signed in it is games, friends, messages,
settings and escape, the five item layout (`menuFor`, `src/dash/menu.ts`).
Up and down stop at the ends, as the original's do. When the items change
the selection stays on the same item, else the section's home or the first
(`keptItem`; [main-menu.md](xdash/main-menu.md), "The selection's owner").

Escape reads LIFE'S SHORT on the site and PLAY MORE on the room's TV
(`menuWords`, `ROOM_ESCAPE`): seen from the couch, the slogan's second half.
The one word crossfades into the other while the camera passes the glass,
so neither side of the handover shows the other's.

Escape leaves for the
room through the TV (`throughTheTv`, `src/RoomDoor.tsx`), and so does B on
the main menu (`back`, `src/dash/Dashboard.tsx`): the room's first frame is
inside the TV's glass with the menu on it framed as this page framed it,
and it morphs to the TV's 4:3 framing as the camera pulls out to the TV,
which is driven, as it was when the visitor went in. Going in from the
room it morphs the other way to this page's main menu, which then opens
the item picked on the TV as A here does
([web-room-tv.md](../../apps/h2-web/web-room-tv.md), "The aspect's morph"). Live games and
sessions sit under games, players and clans under friends, and the
account, profile and server (`/dash/server`: service admin) under
settings.

The dashboard has no header: the replica fills the window. Under
its orb (`orb()`, `src/xdash/scene.ts`), and following it, are the server's
name, its live games and players online, and the message of the day.

The orb is the retail X with nothing in its glass, and is no button. GAMES
flies to the Games screen, the one place Halo 2 is played from: with a disc
remembered (`last`, `web/src/halo2/remember.ts`), A on its disc tile asks
the browser to read the disc again (`grant`), then goes through the TV to
the game's address (`throughTheTv` to `/couch/halo2`, `src/RoomDoor.tsx`):
the camera stays inside the glass, and the TV's dashboard flies from the
Games screen to the Audio CD player, where the install shows
([web-room-install.md](../../apps/h2-web/web-room-install.md), "Every way in").
Server admins open **Live admin** (`/dash/admin`) from Settings for usage,
dedicated hosts, the raw event log and the style sample.

On these
pages, the Back link, B, Escape and Backspace go to the previous page
when opened from the dashboard or another admin page. Direct visits fall
back to Settings, Server or the Live Admin hub. The **Live admin** breadcrumb opens the hub.

In Usage, select a gamertag in **Top Accounts** to open its dashboard
profile (`/dash/players/:tag`).
Open **Games** (`/dash/games`) and select **Halo 2** to see recent games and,
when signed in, your service record. Its link to the stats site (named by
`STATS_NAME` in `src/brand.ts`) opens `/games/halo2`.

The Halo admin area (MOTD, playlists, custom content, Clanker Training) is on the stats site
at `/games/halo2/admin` ([docs/live/live-server/admin/live-admin.md](../live-server/admin/live-admin.md)).

### Browser notifications

Signed-in players can open **Settings → notifications** to turn on alerts
for games with friends or games with other players. Both start off. The
browser stores the switches per server and account.

Select **allow browser
notifications** on that screen to let the browser show alerts in the
background. A visible tab shows a dashboard toast regardless of browser
permission. Both alerts open the session detail, and clicking a browser
notification also asks the browser to focus the tab.

`web/src/state/notifications.ts` follows session changes on the app's live
stream. For those changes it reads the open sessions as the current account,
so endpoint and visibility checks match the server's listing. A host or
reported roster member can trigger a join alert while the game has a public
seat and its visibility allows the reader to join.

Session advertisements
supply the lobby and its seats. Presence alone can also describe a solo
game or a game without a current advertisement. Initial and reconnect reads
establish a silent baseline.

A tab alerts once per session and shows at most
one alert every eight seconds. The mock streams changes to its seeded sessions
so the settings and alerts work against the mock.

Direct-message alerts need a message model with recipient-only events, stable
message IDs and unread state. The current mailbox carries game invitations.
See [Game-invite mailboxes](../live-server/api/live-api-social.md#game-invite-mailboxes) and the
[retail Live boundary](../../retail/live-boundary.md).

#### Offline delivery (not built)

A service worker would subscribe through Web Push after the player opts in,
display incoming alerts and open or focus the appropriate page. The
`live-server` would add authenticated subscription registration and removal
per account and browser, retain the endpoint and encryption keys privately,
and check visibility and preferences when dispatching an event. Each server
identity would have a dedicated P-256 VAPID key pair.

Discovery would publish
the public key, and the private key would live with the native server identity
or in a Worker secret. An event-driven sender would deduplicate deliveries,
retry transient failures and remove expired subscriptions. Native and
Cloudflare deployments would share the subscription API, dispatch rules and
parity tests, with storage and scheduled delivery behind their respective
bindings. [Live Worker architecture](../live-worker/live-worker.md)

### Clanker Training

Clanker Training is available there with an admin account
(`/games/halo2/admin?tab=training`). It lists opt-in
[`h2 sim --upload` recordings](../sim-bench/sim.md#watching-on-h2-live)
and batches. Filter by map, tuning or batch, select two matches to compare
their summaries, or open a match for its report, bot stats and the shared
game viewer.

Running streams follow the live edge. The **Live** control
returns to it after a seek. The training page shows the measured simulation
speed and the same viewer switches to replay at the end.

Keyboard: arrows move, Enter (or `a`) selects,
Escape / Backspace / ArrowLeft (or `b`) goes back; the mouse works too.

### Gamepads

A pad works too, in one tab at a time. A browser hands a pad's input to
every visible tab, so the tab used last (focused, clicked or typed in)
claims the pads over a BroadcastChannel (`h2r.pads`) and every other tab
reads them as unplugged until it is used again (`ownedPads` in
`src/lib/pads.ts`, which every reader of `navigator.getGamepads` goes
through).

### The stats site

Moved to [Web app: the pages](web-app-pages.md#the-stats-site).

### Open Games

Moved to [Web app: the pages](web-app-pages.md#open-games).

### Custom maps

Moved to [Web app: the pages](web-app-pages.md#custom-maps).

### Mods

Moved to [Web app: the pages](web-app-pages.md#mods).

### Game types

Moved to [Web app: the pages](web-app-pages.md#game-types).

### Game type scripts

Moved to [Web app: the pages](web-app-pages.md#game-type-scripts).

### Server stats

Moved to [Web app: the pages](web-app-pages.md#server-stats).

### Derived stats

Moved to [Web app: the pages](web-app-pages.md#derived-stats).

### Medals

Moved to [Web app: the pages](web-app-pages.md#medals).

### Sign up in the browser

Moved to [Web app: the pages](web-app-pages.md#sign-up-in-the-browser).

### Friends and clans

Moved to [Web app: the pages](web-app-pages.md#friends-and-clans).

### Fonts

Moved to [Web app: the pages](web-app-pages.md#fonts).

### Artwork

Moved to [Web app: the pages](web-app-pages.md#artwork).

## Names, icons and link previews

### Names

`src/brand.ts` holds the product names: `DASH_NAME` ("Live
Dashboard", /dash: the page titles, the header, the installed app's name),
and `STATS_NAME` (the stats site, "h2 live", which is the service's own
name: its page titles, link previews and header), plus the
two sides' theme colours. Renaming is a one-line
change there; routes never change with a name. `vite.config.ts` writes the
names into `index.html` (`%H2_DASH_NAME%`, `%H2_STATS_NAME%`), and the
server reads them back out of the built HTML (`h2-dash-name`, `h2-stats-name`) for link previews.

### Icons

`bun run brand` (`brand/plan.ts`, `brand/run.ts`) draws the favicons (`favicon.ico` at 16, 32 and
48 from the hand-tuned micro icon, `favicon.svg`), the Apple touch icon,
the manifest's 192, 512 and maskable 512 icons and `manifest.webmanifest`
into `public/`, from the project's own icon art (`content/app-icon/`, the
iOS and Mac exports; `brand/plan.ts` lists them), and the link-preview
cards ("Link previews"). A headless Chrome draws them. Rerun it when the
art, the dashboard's main menu or a name changes and commit the results.

### Link previews

The app renders in the browser and crawlers run no
script, so the server writes each page's `<title>`, description, theme
colour, Open Graph and Twitter card tags into `index.html` in place of the
block between `<!-- page-meta -->` and `<!-- /page-meta -->`
(`crates/live/live-server/src/page_meta.rs`). A player's page gets their record
(games, wins, kills, K/D from the public stats), a game's its variant, map,
score, winner and players, a clan's its name, members and motto; other
pages their section. Only what an anonymous reader may see is used: a
hidden game or a private server gives the section's preview.

The machine's
server does it in its SPA fallback; the Worker for the paths
`wrangler.toml` sends it first, reading `index.html` through the `ASSETS`
binding and asking the hub (`GET /v1/page-meta?path=`) only for a page that
names a player, game or clan. Pages stay `no-cache`. The editor's page has
HTML of its own (`ick.html`) with the same block, filled in the same way.

`Side::card` in `page_meta.rs` says which card a page shows. Each is a
1200 x 630 JPEG in `public/og/`, made by `bun run brand`:

| Pages | Card | `og:site_name` | How it is made |
|---|---|---|---|
| `/ick` | `ick.jpg` | ick | `brand/page.html`: the editor's window, Cortana's face written in script |
| `/games/halo2` and the rest of the stats site, shared clips | `h2-live.jpg` | h2 live | `brand/card-live.html`: "h2 live" in Inter SemiBold over the strip's metal (`public/art/stats/header-shell@2x.webp`) |
| `/`, `/dash`, the rooms, anything else | `dash.jpg` | Live Dashboard | `brand/card-dash.html`: the orb of the dashboard's own scene (`src/xdash/`), its menu hidden |

`test/brand.test.ts` holds `brand/plan.ts`'s list and `page_meta.rs`'s together.

Planned: per-game and
per-player cards (a game's map picture, score and players; a player's
emblem and record) drawn on request at `/og/game/{id}.png` and
`/og/player/{tag}.png`, in Rust so both homes share it (a small rasteriser
such as `resvg`/`tiny-skia` with an OFL font embedded, built for wasm32 as
well), the map picture fetched from the published game art
(`H2_LIVE_GAME_ART_URL`, never from the repository), and the result kept
by the CDN under a key that includes the game's log position (an ended
game's card never changes). The open questions are the Worker's wasm size
and CPU budget for a 1200 x 630 render.

### The game page's header, pre-rendered

Both homes write the game's title, map, status, result and standings into
the `game-header-source` template in the initial HTML. The Worker gets the
same model from its `GET /v1/page-meta` call to the hub. `Game.tsx` mounts the
matching template content as the hero below the site header and
breadcrumbs. The template stays inert on other routes. Each player's
16×16 image uses the same appearance URL as the game report, with the
original art pack as a fallback.

The embedded JSON model lets the client keep the hero markup when its own
model matches. It replaces the markup when the game or score changes.
The TypeScript and Rust renderers share the goldens in
`test/fixtures/game-header.{json,html}`.

Regenerate them with
`bun test/fixtures/gen-game-header.ts`. The PNG
pixel and palette fixtures are generated by
`H2_UPDATE_EMBLEM_GOLDEN=1 bun test test/emblem.test.ts`.

## Architecture

### Snapshot, then one stream

`src/state/live.ts` discovers the server
(`/.well-known/h2live.json`, resolving a relative `api`), loads REST
snapshots (`state/snapshot.ts`: accounts, presence, live and recent games
with their details, and the last few hundred log events for the event page),
then opens a single `/v1/stream?from=<position>&exclude=GameFrame` WebSocket
(`StreamClient` in `state/stream.ts`) for the whole app. Every read reports
the log position it was taken at; the stream starts after the oldest one,
and `state/reducer.ts` is written so the overlap is harmless (a known game
isn't restarted, kills are deduplicated by position, scores are absolute).
If the server reports no positions, the client replays the whole log from 0
instead.

The reducer is pure (`applyEvent`, plus `apply*Snapshot`) and runs
inside Solid's `produce` and on plain objects in tests. On a dropped
connection the client reconnects with exponential backoff and jitter and
resumes after the last applied position (`from` is exclusive), so pages
update without polling. The event reducer also flushes in hidden tabs for
browser notifications.

Games outside the snapshot (deep links, older
games on a profile) are fetched on demand.

### Frames are not reactive

Live frames (up to 15 Hz per game) go into
`FrameHub`/`FrameBuffer` (`state/frames.ts`), plain objects that the canvases
read directly. Each buffer keeps a smoothed wall-clock-to-tick mapping and
renders about 5 ticks behind the newest frame, interpolating positions and
yaw (short way round) between the two samples around the render tick (a
frame's, or a player's own from the tick before it) and
snapping on respawns. The mapping runs at the stream's measured pace
(`streamPace`): 1 for a real-time game, and the sim's own rate (rounded to a
half, up to 32×) for an unpaced sim streaming faster than real time, with
the delay scaled by the same pace.

All canvases share one `requestAnimationFrame` loop
(`map/scheduler.ts`), skip drawing when off screen, and the draw code
(`map/render.ts`) uses the uploaded map outline when there is one, or an
auto-fitted grid from the bounds seen so far. A map without an outline
answers 404 by design; the miss is remembered for five minutes
(`state/outlines.ts`) so pages don't keep asking. On the stats site the
canvas is transparent over a tiled map texture, and finished games get a
still thumbnail of where their knockouts fell.

### Replays

Replays fetch `/v1/games/{id}/frames` (1 Hz, following cursors) and the game stream's
events from `/v1/events?stream=game-<id>`; `ReplayTimeline` samples
positions, kills and the scoreboard at any tick and `ReplayClock` handles
play, pause, speed and seek (`state/replay.ts`).

### Signatures

Every event is queued to a `Verifier` (`state/verify.ts`)
that checks the compact JWS with WebCrypto Ed25519 in batches, yielding
between batches, and checks the per-stream hash chain where it has
consecutive versions. Keys come from `/.well-known/h2live.json` (server) and
`/v1/accounts/by-xuid/{xuid}/keys` (accounts, valid between log positions), cached by `kid`. Results land in
a separate store keyed by position, so rendering never waits on crypto.

### Styling

`src/shared/theme.css` (shared with the halo2 page) holds the tokens: `--s-*` for the
stats site, `--d-*` for the dashboard, and the map palette (the renderer
reads its colours from them; `.dash` swaps in a green map). `app.css` has
the shared pieces, `stats.css` and `dash.css` the two sides. The dashboard's
shell (tunnel, orb, menu, prompts, transitions) is in `dash-shell.css`; the
orb, pods, bars and prompts are drawn in CSS and SVG, not images.

## Related

- [live-api.md](../live-server/api/live-api.md): the contract the app is built against, including the optional game art.
- [live-security.md](../live-security.md): signing and verification.
- [web-boundary.md](web-boundary.md): what goes on the dashboard and what on the stats site.
- [live-admin.md](../live-server/admin/live-admin.md): the Halo admin area.
- [web-viewer.md](web-viewer.md): the optional game art and the 3D game viewer.
- [live-art.md](../live-server/art/live-art.md): extracting the game art the app can use.
