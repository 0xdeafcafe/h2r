import { watchHeaderEmblems } from "./lib/emblem";
import { lazy } from "solid-js";
import { render } from "solid-js/web";
import { Navigate, Route, Router, useLocation, useParams } from "@solidjs/router";
import { RoomDoor } from "./RoomDoor";
import "./shared/theme.css";
import "./styles/app.css";
import "./styles/dash.css";
import "./styles/stats.css";
import Dashboard from "./dash/Dashboard";
import Veil from "./dash/Veil";
import StatsLayout, { Title } from "./stats/Layout";
import { live } from "./state/live";
import { startGameArt } from "./state/gameart";
import { ThemeColor } from "./themeColor";
import { GAMES_ROOT, LIVE_ADMIN, OLD_STATS_ROOT, PLAY_ROOT, ROOMS, STATS_ROOT, STUDIO_PAGE, movedPlayPath, movedStatsPath, movedTheaterPath, statsPath } from "./routes";

// The dashboard (the front page) is in the main chunk; the stats pages,
// admin and sign-in are chunks of their own that come in once the browser
// is idle, so moving to them waits on nothing. The 3D view, with
// three.js, loads only when opened.
const parts = {
  game: () => import("./stats/Game"),
  games: () => import("./stats/Games"),
  home: () => import("./stats/Home"),
  players: () => import("./stats/Players"),
  player: () => import("./stats/Player"),
  campaign: () => import("./stats/CampaignRecord"),
  events: () => import("./stats/Events"),
  clans: () => import("./stats/Clans"),
  ranks: () => import("./stats/Ranks"),
  mods: () => import("./stats/Mods"),
  rules: () => import("./stats/Rules"),
  gameType: () => import("./stats/GameType"),
  mapVariants: () => import("./stats/MapVariants"),
  admin: () => import("./admin/Admin"),
  signin: () => import("./signin/SignIn"),
  liveAdmin: () => import("./deck/AdminPage"),
  deckStyle: () => import("./deck/StylePage"),
  usage: () => import("./deck/UsagePage"),
  eventLog: () => import("./dash/EventLog"),
};
const Game = lazy(parts.game);
const Games = lazy(parts.games);
const Home = lazy(parts.home);
const Players = lazy(parts.players);
const ServiceRecordPage = lazy(() => parts.player().then((m) => ({ default: m.ServiceRecordPage })));
const HistoryPage = lazy(() => parts.player().then((m) => ({ default: m.HistoryPage })));
const CareerPage = lazy(() => parts.player().then((m) => ({ default: m.CareerPage })));
const CampaignRecordPage = lazy(parts.campaign);
const FilmsPage = lazy(() => parts.player().then((m) => ({ default: m.FilmsPage })));
const Events = lazy(parts.events);
const Ranks = lazy(parts.ranks);
const PlayerRanksPage = lazy(() => parts.ranks().then((m) => ({ default: m.PlayerRanksPage })));
const Clans = lazy(parts.clans);
const ClanPage = lazy(() => parts.clans().then((m) => ({ default: m.ClanPage })));
const Mods = lazy(parts.mods);
const ModPackPage = lazy(() => parts.mods().then((m) => ({ default: m.ModPackPage })));
const ModPage = lazy(() => parts.mods().then((m) => ({ default: m.ModPage })));
const Rules = lazy(parts.rules);
const GameType = lazy(parts.gameType);
const MapVariants = lazy(parts.mapVariants);
const MapVariantPage = lazy(() => parts.mapVariants().then((m) => ({ default: m.MapVariantPage })));
const Admin = lazy(parts.admin);
const SignIn = lazy(parts.signin);
const LiveAdmin = lazy(parts.liveAdmin);
const DeckStyle = lazy(parts.deckStyle);
const Usage = lazy(parts.usage);
const EventLog = lazy(parts.eventLog);
// h2r in the browser (src/halo2/): three.js, the room and its workers, so
// a chunk that loads only when its route opens, never with `parts`. The
// page fills the window over the app's own layer (halo2/styles.css, `.h2p`).
const Play = lazy(() => import("./halo2/Page"));
/** An old link to the page under PLAY_ROOT: Studio's is a page of its own
 *  (a full load), the room's a route. */
function OldPlay() {
  const to = movedPlayPath(useLocation().pathname);
  if (to === STUDIO_PAGE) { location.replace(to); return null; }
  return <Navigate href={to} />;
}
/** The app at Studio's address: `/ick/` where no server redirects it, or
 *  `/ick` on a server whose build has no Studio page, which goes home. */
function NoStudio() {
  if (location.pathname !== STUDIO_PAGE) { location.replace(STUDIO_PAGE); return null; }
  return <Navigate href="/" />;
}

const idle = (f: () => void) =>
  "requestIdleCallback" in globalThis ? requestIdleCallback(f, { timeout: 3000 }) : setTimeout(f, 1500);
// A page that lands on the 3D view lets the level and its pictures come
// first: the route chunks share the connection with them, so they wait for
// the viewer's `h2-viewer:textured` mark (or 20 seconds) before they load.
// ...and the viewer's own chunk starts at once, not when the game page has
// its data (the snapshot is most of a megabyte) and mounts it.
if (new URLSearchParams(location.search).get("view") === "3d") void import("./viewer/Viewer3D");
const loadParts = () => idle(() => { for (const load of Object.values(parts)) void load(); });
addEventListener("load", () => {
  if (new URLSearchParams(location.search).get("view") !== "3d") return loadParts();
  let done = false;
  const go = () => { if (!done) { done = true; observer?.disconnect(); loadParts(); } };
  const observer = typeof PerformanceObserver === "undefined" ? undefined : new PerformanceObserver((list) => {
    if (list.getEntries().some((e) => e.name === "h2-viewer:textured")) go();
  });
  try { observer?.observe({ type: "mark", buffered: true }); } catch { /* no mark observer: the timer does it */ }
  setTimeout(go, 20_000);
});

live.start();
startGameArt();

function NotFound() {
  return <div class="s-full"><Title class="s-title--bar">Page Not Found</Title><p class="s-pad">That page isn't here. Try the links above.</p></div>;
}

const OldGame = () => <Navigate href={statsPath(`/games/${useParams().id}`)} />;
// The 3D view had a pop-out window of its own here; it is in the game page
// now: the same game with the 3D view showing (its `cam`, `cut`, `see` and
// `ao` settings kept), which brings the viewer into view.
const Old3dView = () => {
  const at = useLocation();
  const q = new URLSearchParams(at.search);
  q.set("view", "3d");
  return <Navigate href={`${statsPath(`/games/${useParams().id}`)}?${q}`} />;
};
// Clans were called teams here first (the protocol still says team).
const OldTeam = () => <Navigate href={statsPath(`/clans/${useParams().id}`)} />;
const OldPlayer = () => <Navigate href={statsPath(`/players/${useParams().tag}`)} />;
const OldTheater = () => {
  const at = useLocation();
  return <Navigate href={movedTheaterPath(at.pathname, at.search) ?? statsPath("/games")} />;
};

// The stats site was at /stats first: the same page where it is now, in
// place of the old entry (the servers answer these with a 301 too).
const OldStats = () => {
  const at = useLocation();
  return <Navigate href={`${movedStatsPath(at.pathname) ?? STATS_ROOT}${at.search}${at.hash}`} />;
};

watchHeaderEmblems(document);
render(
  () => (
    <Router root={(p) => <><ThemeColor /><RoomDoor /><Veil {...p} /></>}>
      <Route path="/dash/clans" component={() => <Navigate href="/dash/teams" />} />
      <Route path="/dash/clans/:tag" component={() => <Navigate href={`/dash/teams/${useParams().tag}`} />} />
      <Route path={`${LIVE_ADMIN}/style`} component={DeckStyle} />
      <Route path={`${LIVE_ADMIN}/usage`} component={Usage} />
      <Route path={`${LIVE_ADMIN}/hosts`} component={lazy(() => import("./deck/HostsPage"))} />
      <Route path={`${LIVE_ADMIN}/events`} component={EventLog} />
      <Route path={`${LIVE_ADMIN}/screenshots`} component={lazy(() => import("./deck/ScreenshotsPage"))} />
      <Route path={LIVE_ADMIN} component={LiveAdmin} />
      <Route path={["/", "/dash/:section", "/dash/:section/:tag"]} component={Dashboard} />
      <Route path={STATS_ROOT} component={StatsLayout}>
        <Route path="/" component={Home} />
        <Route path="/games" component={Games} />
        <Route path="/games/:id" component={Game} />
        <Route path="/players" component={Players} />
        <Route path="/players/:tag" component={ServiceRecordPage} />
        <Route path="/players/:tag/history" component={HistoryPage} />
        <Route path="/players/:tag/career" component={CareerPage} />
        <Route path="/players/:tag/campaign" component={CampaignRecordPage} />
        <Route path="/players/:tag/films" component={FilmsPage} />
        <Route path="/players/:tag/ranks" component={PlayerRanksPage} />
        <Route path={["/ranks", "/ranks/:playlist"]} component={Ranks} />
        <Route path="/clans" component={Clans} />
        <Route path="/clans/:id" component={ClanPage} />
        <Route path="/teams" component={() => <Navigate href={statsPath("/clans")} />} />
        <Route path="/teams/:id" component={OldTeam} />
        <Route path="/mods" component={Mods} />
        <Route path="/mods/packs/:id" component={ModPackPage} />
        <Route path="/mods/:id" component={ModPage} />
        <Route path="/rules" component={Rules} />
        <Route path="/game-types/:hash" component={GameType} />
        <Route path={["/map-variants", "/maps/:map"]} component={MapVariants} />
        <Route path="/map-variants/:id" component={MapVariantPage} />
        <Route path="/events" component={Events} />
        <Route path="/admin" component={Admin} />
        <Route path="*404" component={NotFound} />
      </Route>
      <Route path="/theater/:id" component={OldTheater} />
      <Route path="/theater/:id/clip" component={StatsLayout}>
        <Route path="/:clip" component={Game} />
      </Route>
      <Route path={statsPath("/games/:id/3d")} component={Old3dView} />
      <Route path={[OLD_STATS_ROOT, `${OLD_STATS_ROOT}/*rest`]} component={OldStats} />
      <Route path={GAMES_ROOT} component={() => <Navigate href={STATS_ROOT} />} />
      <Route path="/signin" component={SignIn} />
      <Route path={ROOMS.flatMap((r) => [r, `${r}/*rest`])} component={Play} />
      <Route path={STUDIO_PAGE} component={NoStudio} />
      <Route path={[PLAY_ROOT.slice(0, -1), `${PLAY_ROOT}*rest`]} component={OldPlay} />
      <Route path="/games/:id" component={OldGame} />
      <Route path="/players/:tag" component={OldPlayer} />
      <Route path="/players" component={() => <Navigate href="/dash/players" />} />
      <Route path="/events" component={() => <Navigate href={statsPath("/events")} />} />
      <Route path="*404" component={() => <Navigate href="/" />} />
    </Router>
  ),
  document.getElementById("root")!,
);
