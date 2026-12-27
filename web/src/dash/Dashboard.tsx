// The "Live" side. Three kinds of screen, like the console dashboard it
// takes after:
//   - the main menu: the orb and a ring of pods and their bars, which
//     turns to bring the selected one into focus;
//   - list screens (live now, friends, players, settings): a tilted
//     panel of rows, a preview pod and an info plate;
//   - pod screens (a player, sign up, account, server, invites):
//     one big pod, four small ones around it and an info plate.
// Arrow keys (or the wheel) move, Enter (or a) selects, Escape /
// Backspace (or b) goes back; the mouse and touch work too.

import { gameMapTitle } from "../state/maps";
import { For, Match, Show, Switch, createEffect, createMemo, createSignal, on, onCleanup, onMount, untrack, type JSX } from "solid-js";
import { useLocation, useNavigate, useParams } from "@solidjs/router";
import { live } from "../state/live";
import { identity, download } from "../state/identity";
import { accountByGamertag, liveGames, standings, teamStandings, type GameState, type AccountState } from "../state/reducer";
import { OUTCOME_WORDS, campaignOutcome, campaignRecord, playedWith, serviceRecord } from "../state/derive";
import { campaignLabel, difficultyName, gameTypeLabel, gameTypeLine } from "../state/gametype";

/** A list row's type: "Custom Game", "Matchmaking: <playlist>", or the
 *  campaign label with its difficulty. The variant and when it ended are
 *  on the plate beside the list. */
function rowType(g: GameState): string {
  return isCampaign(g) ? [campaignLabel(g), difficultyName(g.difficulty)].filter(Boolean).join(" · ") : gameTypeLabel(g);
}
import { isCampaign } from "../state/reducer";
import { mapPicture } from "../components/MapPicture";
import { accountsFile, gamertagError, signUp, SignUpError } from "../state/account";
import { RecoverPlate, createRecovery, hasFreshRecovery, keepFreshRecovery } from "./Recovery";
import { fetchSignIns, OTHERS_KEY, signOutOne, signOutOthers, type SignIn } from "../state/signins";
import "../styles/dash-recovery.css";
import { defaultBase, fetchWellKnown, normalizeBase, recentServers } from "../api/server";
import { AccountsPlate, ConnectPlate, ImportPlate, InvitesPlate, ServerPlate, createServerInfo, type InviteControls } from "./Server";
import { ReportsQueue } from "./Reports";
import { BanControl, BanNotice, BansList } from "./Bans";
import { MuteButton, MutedList } from "./Mutes";
import { adminState } from "../admin/state";
import { DECK_ENTRY } from "../deck/back";
import type { BladeControls } from "./Blades";
import { fetchServerFacts, serverPods, writeInviteGrant } from "../admin/server";
import { InviteGrantControl, InviteSomeone, MY_INVITES } from "./InviteGrant";
import "../styles/dash-server.css";
import MapCanvas, { type MapFrame } from "../components/MapCanvas";
import Emblem from "../components/Emblem";
import { presenceKind } from "../components/bits";
import { ago, clock } from "../lib/format";
import { elapsedSeconds, liveFrameSource, rosterFor, teamName } from "../lib/game";
import { outlineFor } from "../state/outlines";
import { now } from "../lib/now";
import Tunnel, { type TunnelAim } from "./Tunnel";
import { BigPod, Glyph, Plate, Prompts, Tubes, type GlyphName } from "./parts";
import { sideOf } from "./cross";
import { inputMode, keyAction, watchGamepads, watchInput, type Action } from "./input";
import { crossTo, crossing } from "./Veil";
import "../styles/dash-pages.css";
import SocialScreen from "./Social";
import { createGamesModel, PICK } from "./gamesModel";
import { DISC } from "../xdash/games";
import { NotificationSettingsPlate, notificationRows, NotificationSession } from "./Notifications";
import { notifications } from "../state/notifications";
import "../styles/social.css";
import { useMotd } from "../state/motd";
import { motdHeader } from "../lib/motd";
import { MENU_WORDS, keepMenu, keptItem, keptMenu, menuFor, replicaRoute, settingsRows, type MenuId, type SectionId } from "./menu";
import XdashMenu, { type LiveInput, type XdashMenuApi } from "./XdashMenu";
import { ASK, KEYBOARD_TITLE, liveBack, messageDrafts, liveFollow, livePath, livePick, livePickIndex, liveResolve, liveView, notifyCues, notifySnapshot, type LiveData, type LivePick, type LiveState, type NotifySnapshot } from "./liveFlow";
import { canInvite, friendsRows, hostedSession, type PresenceInfo } from "../xdash/friendsModel";
import { emptyFriends, friendWrites } from "../api/social";
import { social } from "../state/social";
import { mailbox } from "../state/mailbox";
import { useSessions } from "../state/sessions";
import type { Session } from "../lib/sessions";
import { friendPresence } from "../stats/clanBits";
import { friendSession, joinHref, watchLaunch } from "../lib/join";
import { KEYBOARD_FIELDS } from "./keyboardInput";
import { rowAction, signInModel } from "./accountsModel";
import { arriveRow, CONTINUE_ROW, EMPTY_VALUES, FIELD_INPUTS, FIELDS, fieldEnter, fieldTyped, filled, keyboardDone, keyboardFor, recoverFailed, selectRow, shownValues, type FieldName, type FieldValues, type Step } from "./accountFlow";
import { afterBack, confirmAnswer, createFailed, createKeyboard, createKeyboardDone, EMPTY_CREATE, type CreateField, type CreateStep, type CreateValues } from "./accountFlow";
import { codeBack, codeButton, COPIED_MS, NEW_CODE_QUESTION, savedAnswer, type CodeStep } from "./accountFlow";
import { arriveButton, createConfirmView } from "../xdash/code";
import { recoverAccount } from "../state/recovery";
import type { AccountRow } from "../xdash/accounts";
import { emblemArt, packEmblem } from "../lib/art";
import { emblemPath } from "../lib/emblem";
import { appearanceOf } from "../state/appearance";
import { dashShown, takeFromRoom, takeOpening, throughTheTv } from "../RoomDoor";
import { canRemember, placePermission } from "../halo2/remember";
import { browserDisc, type DiscChoice } from "../halo2/browserDisc";
import { siteUrl } from "../halo2/siteBlobs";
import { dashboardPlayerHref, LIVE_ADMIN, ROOMS, roomPath, STATS_ROOT, STUDIO_PAGE, statsPath } from "../routes";

type ScreenId = "menu" | "games" | "accounts" | "live" | "list" | "player" | "signup" | "recover" | "server" | "social";

const LABELS: Record<SectionId, () => string> = {
  live: () => "live now",
  games: () => "games",
  friends: () => "friends",
  teams: () => "teams",
  players: () => "players",
  settings: () => "settings",
  session: () => "game session",
  signup: () => (identity.me() ? "profile" : "create account"),
  server: () => "server",
  signin: () => "sign in",
  recover: () => "sign in with a code",
  account: () => "account",
  messages: () => "messages",
};
const SECTION_IDS = Object.keys(LABELS) as SectionId[];

const menuItems = (): MenuId[] => menuFor(!!identity.me());
/** The menu item a section belongs under: live games and sessions under
 *  games, players and clans under friends (games signed out), the account,
 *  profile and server under settings (sign in signed out). */
function menuHome(s: SectionId): MenuId {
  const items = menuItems();
  if ((items as string[]).includes(s)) return s as MenuId;
  const signedIn = !!identity.me();
  if (s === "live" || s === "session") return "games";
  if (s === "players" || s === "teams" || s === "friends") return signedIn ? "friends" : "games";
  return signedIn ? "settings" : "signin";
}


interface Row { key: string; label: string; meta?: string; icon?: JSX.Element }
interface Sat { label: string; glyph: GlyphName; act?: () => void; lit?: boolean }

// Kept outside the component: the route remounts it between "/" and
// "/dash/...", and the menu should come back where it was left.
// The menu's place and whether the dashboard has booted last the tab's
// session too: coming back from the room (Back, a reload, the TV) lands on
// the main menu where it was left, with no boot.
const kept = keptMenu();
const [menuId, setMenuIdNow] = createSignal<MenuId>(kept ?? "games");
const setMenuId = (id: MenuId) => { setMenuIdNow(id); keepMenu(id); };
let menuTouched = !!kept;
const listSel: Partial<Record<SectionId, number>> = {};
let booted = !!kept;
let lastScreen: ScreenId | null = null;

const reducedMotion = () => typeof matchMedia !== "undefined" && matchMedia("(prefers-reduced-motion: reduce)").matches;

function presenceText(a: AccountState | undefined): string {
  switch (presenceKind(a)) {
    case "playing": {
      const g = a?.presence?.game_id ? live.state.games[a.presence.game_id] : undefined;
      return g ? `playing ${gameMapTitle(g)}` : "in a game";
    }
    case "online": return "online";
    case "away": return "away";
    default: return a?.last_seen ? `seen ${ago(a.last_seen, now())}` : "offline";
  }
}

function gameLine(g: GameState): string {
  if (g.team_play) return teamStandings(g).slice(0, 2).map((t) => `${teamName(t.team)} ${t.score}`).join(" - ");
  const top = standings(g)[0];
  return top ? `${top.name} ${top.score.score}` : "no score yet";
}

/** The open sessions polled while it is mounted (the Live level's FRIENDS
 *  and MESSAGES read them: join, invite, a game's map and players). */
function LiveSessions(props: { onItems: (items: Session[]) => void }) {
  const s = useSessions();
  createEffect(() => props.onItems(s.items()));
  return null;
}

const playerHref = (tag: string) => `${STATS_ROOT}/players/${encodeURIComponent(tag)}`;

/** A route segment as typed: the router hands it over still encoded. */
function safeDecode(s: string): string {
  try { return decodeURIComponent(s); } catch { return s; }
}

/** Seconds after the dashboard takes over from the room's TV before it
 * opens the item picked there: the view transition's crossfade is over
 * (as XdashMenu's FLY_AFTER for the Games screen). By eye. */
const OPEN_AFTER = 0.35;

export default function Dashboard() {
  const params = useParams<{ section?: string; tag?: string }>();
  const routed = useLocation();
  const navigate = useNavigate();

  const section = createMemo((): SectionId | null => SECTION_IDS.find((s) => s === params.section) ?? null);
  const playerTag = () => section() === "players" && params.tag ? safeDecode(params.tag) : null;
  const viewed = createMemo((): AccountState | null => {
    if (section() === "signup") { const me = identity.me(); return me ? live.state.accounts[me.xuid] ?? { xuid: me.xuid, gamertag: me.gamertag, created_at: "", online: false, presence: null, last_seen: null, bot: false } : null; }
    const tag = playerTag();
    return tag ? accountByGamertag(live.state, tag) ?? null : null;
  });
  // A link can name an account outside the local account snapshot.
  createEffect(on(() => [playerTag(), viewed()?.xuid, live.loadMode(), live.server()] as const, ([tag, xuid, mode]) => {
    if (!tag || xuid || mode === "snapshot") return;
    const abort = new AbortController();
    onCleanup(() => abort.abort());
    void live.api().account(tag, abort.signal).then((account) => {
      if (!abort.signal.aborted && !accountByGamertag(live.state, tag)) live.addAccounts([account]);
    }, () => {});
  }));
  const screen = createMemo((): ScreenId => {
    const s = section();
    if (!s) return "menu";
    // ACCOUNT (and under it SIGNED IN, /dash/account/signins), FRIENDS and
    // MESSAGES signed in: states of the replica's Live Today level
    // (XdashMenu, liveFlow.ts; docs/live/web/xdash/account.md, friends.md).
    if ((s === "account" || s === "friends" || s === "messages") && identity.me()) return "live";
    // Signed out, a mailbox has no owner: the sign-in List.
    if (s === "messages") return "accounts";
    if (s === "games") return "games";
    if (s === "server") return "server";
    if (s === "friends" || s === "teams") return "social";
    // /dash/recover (and the older /dash/signup/recover): a new device takes
    // an account over. Signed out, /dash/account is the sign-in list.
    if (s === "recover" || (s === "signup" && params.tag === "recover")) return "recover";
    // The sign-in list is the replica's account List (XdashMenu, accounts.ts).
    if (s === "signin" || s === "account") return "accounts";
    if (s === "signup") return identity.me() ? "player" : "signup";
    return viewed() ? "player" : "list";
  });

  createEffect(() => { const s = section(); if (s) { menuTouched = true; setMenuId(menuHome(s)); } });
  // The older /dash/signup/recovery, signed in: the ACCOUNT state.
  createEffect(() => { if (section() === "signup" && params.tag === "recovery" && identity.me()) navigate("/dash/account", { replace: true }); });
  const items = createMemo(menuItems);
  // Until someone moves it, the focus sits on the first item: "sign in"
  // signed out, "live now" signed in (the account loads a moment later).
  // Once moved, the items changing (signing in swaps the four for the five)
  // keep the same item while it is there, else take the section's home or
  // the first: by identity, so the highlight and the next up or down agree.
  createEffect(on(items, (it) => {
    if (!menuTouched) setMenuId(it[0]!);
    else if (!it.includes(menuId())) { const s = section(); setMenuId(keptItem(it, menuId(), s ? menuHome(s) : null)); }
  }));
  const menu = createMemo(() => Math.max(0, items().indexOf(menuId())));
  const setMenu = (i: number) => { const id = items()[i]; if (id) { menuTouched = true; setMenuId(id); } };

  // Transitions: the leaving screen plays out, then the route changes and
  // the new screen plays in. "deeper" zooms in, "back" zooms out.
  const [leaving, setLeaving] = createSignal(false);
  const [dir, setDir] = createSignal<"deeper" | "back">("deeper");
  const cameFrom = lastScreen;
  // Out of the room's TV (RoomDoor.tsx, `outOfTheRoom`): the picture is the
  // TV's as the camera went into its glass, so no attract.
  const fromTv = takeFromRoom();
  const boot = !booted && !params.section && !crossing() && !fromTv;
  // A screen of the page's own (not the replica's, which says when it has
  // drawn): the transition out of the room may show it once it is in place.
  onMount(() => { if (fromTv && screen() !== "menu" && screen() !== "games" && screen() !== "accounts" && screen() !== "live") dashShown(); });
  // An item picked on the room's TV: the menu shows first, as the TV had
  // it, and once the room's picture has crossfaded into this one the site
  // opens the item as its own A does (RoomDoor.tsx, `takeOpening`).
  const opening = fromTv ? takeOpening() : null;
  let openTimer: ReturnType<typeof setTimeout> | undefined;
  onMount(() => {
    const id = items().find((i) => i === opening);
    if (!id || screen() !== "menu") return;
    openTimer = setTimeout(() => { if (screen() === "menu" && !leaving()) openItem(id); }, OPEN_AFTER * 1000);
  });
  onCleanup(() => clearTimeout(openTimer));
  if (!booted) { booted = true; if (!kept) setMenuId(menuId()); }
  // The room's TV may have moved the menu since this module loaded (its
  // keys keep the place too, and PLAY MORE comes in on escape): take it up.
  { const now = keptMenu(); if (now && now !== menuId()) { menuTouched = true; setMenuIdNow(now); } }
  let timer: ReturnType<typeof setTimeout> | undefined;
  function go(href: string, d: "deeper" | "back", replace = false) {
    setDir(d);
    // Off to the stats site: the veil carries it (and plays this screen out).
    if (sideOf(href) === "stats") { crossTo(href, { replace }); return; }
    const state = !replace && (href === LIVE_ADMIN || href.startsWith(LIVE_ADMIN + "/")) ? DECK_ENTRY : undefined;
    if (reducedMotion()) { navigate(href, { replace, state }); return; }
    setLeaving(true);
    clearTimeout(timer);
    timer = setTimeout(() => { navigate(href, { replace, state }); setLeaving(false); }, 190);
  }
  onCleanup(() => clearTimeout(timer));
  createEffect(() => { lastScreen = screen(); });

  const online = createMemo(() => Object.values(live.state.accounts).filter((a) => a.online));
  const friends = createMemo(() => {
    const me = identity.me();
    return me
      ? playedWith(live.state, me.xuid).map((f) => live.state.accounts[f.xuid]).filter((a): a is AccountState => !!a)
          .sort((a, b) => Number(b.online) - Number(a.online))
      : online();
  });

  const notificationScreen = () => section() === "settings" && params.tag === "notifications" && !!identity.me();
  const settings = createMemo(() => settingsRows(!!identity.me(), adminState.isMeAdmin()));

  const rows = createMemo((): Row[] => {
    switch (section()) {
      case "settings": return notificationScreen() ? notificationRows() : settings();
      case "live":
        return liveGames(live.state).map((g) => ({ key: g.game_id, label: gameMapTitle(g), meta: `${rowType(g)} ${clock(elapsedSeconds(g, now()))}` }));
      case "friends":
        return friends().map((a) => ({ key: a.xuid, label: a.gamertag, meta: presenceText(a) }));
      case "players":
        return Object.values(live.state.accounts)
          .sort((a, b) => Number(b.online) - Number(a.online) || a.gamertag.localeCompare(b.gamertag))
          .map((a) => ({ key: a.xuid, label: a.gamertag, meta: presenceText(a) }));
      case "signin": case "account": {
        // The accounts this browser keeps for this server, then the other ways in.
        const me = identity.me();
        return [
          ...identity.accounts().map((a) => ({ key: a.xuid, label: a.gamertag, meta: me?.xuid === a.xuid ? "signed in" : "kept here" })),
          { key: "#recover", label: "sign in with a code", meta: "gamertag and code" },
          { key: "#create", label: "create account", meta: "new gamertag" },
          { key: "#import", label: "import account", meta: "account file" },
        ];
      }
      default:
        return [];
    }
  });

  const [sel, setSelRaw] = createSignal(0);
  const setSel = (i: number) => { setSelRaw(i); const s = section(); if (s && !notificationScreen()) listSel[s] = i; };
  createEffect(() => {
    const s = section();
    setSelRaw(notificationScreen() ? 0 : s ? listSel[s] ?? 0 : 0);
  });
  createEffect(() => { if (screen() === "list" && sel() >= rows().length) setSelRaw(Math.max(0, rows().length - 1)); });

  function openRow(i: number) {
    const r = rows()[i];
    const s = section();
    if (!r || !s) return;
    setSel(i);
    if (s === "signin" || s === "account") {
      if (r.key === "#recover") go("/dash/recover", "deeper");
      else if (r.key === "#create") go("/dash/signup", "deeper");
      else if (r.key === "#import") go("/dash/server/import", "deeper");
      else {
        const a = identity.accounts().find((x) => x.xuid === r.key);
        if (a) { identity.signIn(a); go("/", "back"); }
      }
      return;
    }
    if (notificationScreen()) {
      if (r.key === "friendGames" || r.key === "otherGames") notifications.toggle(r.key);
      else if (r.key === "permission") void notifications.requestPermission();
      return;
    }
    if (s === "settings") go(r.key, "deeper");
    else if (s === "live") go(`${STATS_ROOT}/games/${r.key}`, "deeper");
    else if (s === "players") go(dashboardPlayerHref(r.label), "deeper");
    else go(`/dash/${s}/${encodeURIComponent(r.label)}`, "deeper");
  }

  // The server screens (Server.tsx): /dash/server, and under it invites,
  // accounts, import and connect.
  const serverSub = () => (section() === "server" ? params.tag ?? null : null);
  const serverInfo = createServerInfo(() => section() === "server");
  // The plate's blades on the server screen in view (each binds its own; the
  // screen it was bound on is kept so a stale one never takes input).
  const [plateCtl, setPlateCtl] = createSignal<{ sub: string; ctl: BladeControls & Partial<Pick<InviteControls, "create" | "copy">> } | null>(null);
  const bindPlate = (sub: string) => (ctl: BladeControls) => setPlateCtl({ sub, ctl });
  const blades = () => { const p = plateCtl(); return p && p.sub === serverSub() ? p.ctl : null; };

  // The four small pods of a pod screen.
  const [sat, setSat] = createSignal(0);
  createEffect(() => { screen(); params.tag; setSat(0); });
  const sats = createMemo((): Sat[] => {
    switch (screen()) {
      case "player": {
        const a = viewed();
        if (!a) return [];
        const me = identity.me();
        const base: Sat[] = [
          { label: "service record", glyph: "record", act: () => go(playerHref(a.gamertag), "deeper") },
          { label: "game history", glyph: "history", act: () => go(`${playerHref(a.gamertag)}/history`, "deeper") },
        ];
        if (me && me.xuid === a.xuid) {
          return [...base,
            { label: "sign out", glyph: "exit", act: () => { identity.signOut(); } },
            { label: "download for h2", glyph: "download", act: () => download(`h2live-${me.gamertag.replace(/\s+/g, "-")}.json`, accountsFile(me)) },
          ];
        }
        return [...base,
          { label: me ? "compare" : "leaderboard", glyph: "compare", act: () => go(me ? `${playerHref(me.gamertag)}/career?compare=${encodeURIComponent(a.gamertag)}` : statsPath("/players"), "deeper") },
          { label: "career stats", glyph: "career", act: () => go(`${playerHref(a.gamertag)}/career`, "deeper") },
        ];
      }
      case "recover":
        return [
          { label: "new key", glyph: "key" }, { label: "your code", glyph: "sign" },
          { label: "this browser", glyph: "store" }, { label: "create account", glyph: "career", act: () => go("/dash/signup", "deeper") },
        ];
      case "signup":
        return [
          { label: "new key", glyph: "key" }, { label: "signed request", glyph: "sign" },
          { label: "h2 import", glyph: "download" }, { label: "this browser", glyph: "store" },
        ];
      case "server": {
        const sub = serverSub();
        if (sub === "my-invites") {
          return [{ label: "profile", glyph: "career", act: () => go("/dash/signup", "back") }];
        }
        if (sub !== "connect") {
          const view = sub === "invites" || sub === "accounts" || sub === "import" || sub === "reports" || sub === "bans" ? sub : "overview";
          return serverPods(view, serverInfo.admin()).map((p): Sat => ({
            label: p.label, glyph: p.glyph,
            act: p.run ? () => (p.run === "create" ? blades()?.create?.() : blades()?.copy?.()) : () => go(p.to!, p.back ? "back" : "deeper"),
          }));
        }
        const here = live.server().base;
        const list = [
          ...(here !== defaultBase() ? [{ base: defaultBase(), id: "this site" }] : []),
          ...recentServers().filter((r) => r.base !== here && r.base !== defaultBase()),
        ].slice(0, 4);
        const out: Sat[] = list.map((r) => ({ label: r.id ?? new URL(r.base).host, glyph: "server" as const, act: () => void useServer(r.base) }));
        while (out.length < 4) out.push({ label: `slot ${out.length + 1}`, glyph: "empty" });
        return out;
      }
      default:
        return [];
    }
  });

  // These screens manage selection and focus inside their own panels.
  let screenAct: ((a: Action) => boolean) | null = null;
  const ownInput = () => screen() === "games" || screen() === "social";

  const [serverErr, setServerErr] = createSignal<string | null>(null);
  const [serverBusy, setServerBusy] = createSignal(false);
  async function useServer(input: string) {
    setServerErr(null);
    let base: string;
    try { base = normalizeBase(input, location.protocol); } catch (x) { setServerErr((x as Error).message); return; }
    setServerBusy(true);
    try {
      await fetchWellKnown(base);
      await live.useServer(base);
      const u = new URL(location.href);
      if (base === defaultBase()) u.searchParams.delete("server"); else u.searchParams.set("server", base);
      history.replaceState(history.state, "", u);
    } catch (x) {
      setServerErr(`no h2 live server there: ${(x as Error).message}`);
    } finally { setServerBusy(false); }
  }

  /** Input on the Games screen (the replica's, XdashMenu): B goes back to the
   *  menu the way it came, A on the disc into the game. */
  function gamesAct(a: Action): boolean {
    const input = a === "up" || a === "down" || a === "left" || a === "right" || a === "select" || a === "back" ? a : null;
    if (!input || !xdash) return false;
    const out = xdash.games(input);
    if (out.kind === "back") navigate("/");
    else if (out.kind === "pick") {
      // The Halo 2 row's badges (gamesModel.ts, PICK); the cloud's row is read only.
      if (out.item === PICK.uplink) navigate(statsPath());
      else if (out.item === PICK.editor) void openEditor();
      else if (out.list === DISC) { if (disc()) void playDisc(); else void openIso(); }
    }
    return out.kind !== "none";
  }

  /** Input on the account List (the replica's, XdashMenu): B flies home,
   *  landing on SIGN IN; A takes the row's way (accountsModel.ts `rowAction`).
   *  On its field list B goes back to the rows and A runs the flow. */
  function accountsAct(a: Action): boolean {
    if (codeOpen()) return codeAct(a);
    if (inConfirm) return confirmAct(a);
    const input = a === "up" || a === "down" || a === "select" || a === "back" ? a : null;
    if (!input || !xdash) return false;
    const out = xdash.accounts(input);
    if (out.kind === "back") { if (inFields) leaveFields(); else navigate("/"); }
    else if (out.kind === "pick") openAccountRow(out.row);
    // A on a field with a keyboard or mouse: its input, to type in place; with a pad, its keyboard.
    else if (out.kind === "field" && xdash.typeIn(out.index)) return true;
    else if (out.kind === "field" || out.kind === "continue") runStep(selectRow(out.kind === "field" ? out.index : CONTINUE_ROW, codeValues));
    return out.kind !== "none";
  }
  function openAccountRow(row: AccountRow) {
    const to = rowAction(row);
    if (to.kind === "go") { go(to.href, "deeper"); return; }
    if (to.kind === "fields") { inFields = true; xdash?.showFields(shownValues(codeValues), arriveRow(codeValues), rawValues()); return; }
    if (to.kind === "create") { startCreate(); return; }
    const a = identity.accounts().find((x) => x.xuid === to.xuid);
    if (a) { identity.signIn(a); navigate("/"); }
  }

  // Sign in with a code on the List's field list (accountFlow.ts): the
  // values typed stay for this visit to the List.
  let codeValues: FieldValues = EMPTY_VALUES;
  let inFields = false;
  createEffect(on(screen, (s) => { if (s !== "accounts") { codeValues = EMPTY_VALUES; inFields = false; inConfirm = false; createValues = EMPTY_CREATE; setListRow(null); } }));
  function leaveFields() { inFields = false; xdash?.showList("#recover"); }
  const rawValues = () => [codeValues.gamertag, codeValues.code];
  function showValues(row: number) { xdash?.setFields(shownValues(codeValues), row, rawValues()); }
  /** Run one of the flow's steps against the replica and the site's API. */
  function runStep(step: Step) {
    if (!xdash) return;
    switch (step.kind) {
      case "fields": codeValues = step.values; showValues(step.row); return;
      case "keyboard": {
        const field: FieldName = step.field;
        xdash.keyboard({ title: step.title, text: step.text, field: step.keyboard }, (r) => { if (r.kind === "done") runStep(keyboardDone(field, r.text, codeValues)); });
        return;
      }
      case "tell":
        xdash.tell(step.text, () => {
          const t = step.then;
          if (t.kind === "fields") showValues(t.row);
          else if (t.kind === "keyboard") runStep(keyboardFor(t.field, codeValues));
          else leaveFields();
        });
        return;
      case "submit": void submitCode(step.gamertag, step.code);
    }
  }
  /** CONTINUE's checks passed: Wait, the site's recover call, then home signed in. */
  async function submitCode(gamertag: string, code: string) {
    xdash?.wait(true);
    try {
      const wk = live.wellKnown() ?? (await fetchWellKnown(live.server().base));
      const a = await recoverAccount(live.server().api, live.server().base, wk.id, gamertag, code);
      await identity.add(a);
      adminState.reset();
      xdash?.wait(false);
      codeValues = EMPTY_VALUES;
      inFields = false;
      navigate("/");
    } catch (x) {
      xdash?.wait(false);
      runStep(recoverFailed(x));
    }
  }
  // Create account (accountFlow.ts, the create path): the gamertag and
  // invite code typed stay until the List is left; CREATE ACCOUNT? is the
  // code level's `confirm` state.
  let createValues: CreateValues = EMPTY_CREATE;
  let inConfirm = false;
  let inviteOnly: boolean | null = null;
  const [listRow, setListRow] = createSignal<string | null>(null);
  /** NEW ACCOUNT on the List, or HOME's CREATE ACCOUNT once the camera has
   * landed on the List: the gamertag keyboard. The server's facts say whether
   * it needs an invite (an older server without them, or no answer yet, asks). */
  function startCreate() {
    createValues = EMPTY_CREATE;
    inviteOnly = null;
    fetchServerFacts(live.server().api).then((f) => { inviteOnly = f ? f.invite_only : null; }, () => {});
    runCreate(createKeyboard("gamertag", createValues));
  }
  /** HOME's CREATE ACCOUNT: fly to the List with NEW ACCOUNT highlighted,
   * then the gamertag keyboard at once [design]. */
  function createFromHome() {
    setListRow("#create");
    navigate("/dash/signin");
    xdash?.toList("#create", startCreate);
  }
  function showConfirm(selected: 0 | 1) {
    inConfirm = true;
    xdash?.confirm(createConfirmView(createValues.gamertag, selected));
  }
  function backToList(then?: () => void) {
    inConfirm = false;
    xdash?.toList("#create", then);
  }
  /** Run one of the create path's steps against the replica and the site's API. */
  function runCreate(step: CreateStep) {
    if (!xdash) return;
    switch (step.kind) {
      case "keyboard": {
        const field: CreateField = step.field;
        xdash.keyboard({ title: step.title, text: step.text, field: step.keyboard }, (r) => { if (r.kind === "done") runCreate(createKeyboardDone(field, r.text, createValues, inviteOnly)); });
        return;
      }
      case "tell":
        xdash.tell(step.text, () => {
          const t = step.then;
          if (t.kind === "confirm") showConfirm(t.selected);
          else if (t.kind === "keyboard") { const k = () => runCreate(createKeyboard(t.field, createValues)); if (inConfirm) backToList(k); else k(); }
          else backToList();
        });
        return;
      case "confirm": createValues = step.values; showConfirm(step.selected); return;
      case "back": createValues = step.values; backToList(() => runCreate(afterBack(createValues))); return;
      case "submit": void submitCreate(step.gamertag, step.invite);
    }
  }
  /** Input on CREATE ACCOUNT?: left and right between YES and NO, A answers, B is NO. */
  function confirmAct(a: Action): boolean {
    const input = a === "left" || a === "right" || a === "select" || a === "back" ? a : null;
    if (!input || !xdash) return false;
    const out = xdash.code(input);
    if (out.kind === "answer") runCreate(confirmAnswer(out.button === 0 ? 0 : 1, createValues));
    else if (out.kind === "back") runCreate(confirmAnswer(1, createValues));
    return out.kind !== "none";
  }
  /** YES: Wait, the site's sign-up, the account kept and signed in, then
   * SIGN-IN CODE on the same level, its first look (the code showing, the
   * authenticator QR on the orb). A server without sign-in codes flies home. */
  async function submitCreate(gamertag: string, invite: string | undefined) {
    xdash?.wait(true);
    try {
      const wk = live.wellKnown() ?? (await fetchWellKnown(live.server().base));
      const { account, recovery } = await signUp(live.server().api, live.server().base, wk.id, gamertag, invite);
      if (recovery) keepFreshRecovery(account.xuid, recovery);
      await identity.add(account);
      adminState.reset();
      xdash?.wait(false);
      inConfirm = false;
      createValues = EMPTY_CREATE;
      if (recovery) openCodePanel(() => navigate("/"));
      else navigate("/");
    } catch (x) {
      xdash?.wait(false);
      runCreate(createFailed(x));
    }
  }
  // SIGN-IN CODE (accountFlow.ts, the code steps): the code level's `code`
  // state over whatever screen opened it. The code's state (the fresh setup
  // on first look, else read from the server; rolling, revealed for 30 s)
  // is Recovery.tsx's. Any route change closes it.
  const [codeOpen, setCodeOpen] = createSignal<{ leave: () => void } | null>(null);
  const codeRec = createRecovery(() => codeOpen() !== null);
  const [copied, setCopied] = createSignal(false);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(copiedTimer));
  createEffect(on(screen, () => setCodeOpen(null), { defer: true }));
  /** Open SIGN-IN CODE on the code level for the signed-in account (flown
   * to from wherever the camera is); `leave` runs when it is left (B, or YES
   * on first look's question). Right after a sign-up, with its setup kept
   * by `keepFreshRecovery`, it is the first look: the code shows, COPY CODE
   * is lit, the QR is on the orb, and B asks whether the code is saved. The
   * ACCOUNT page under SETTINGS opens it with its own `leave`. */
  function openCodePanel(leave: () => void) {
    setCopied(false);
    setCodeOpen({ leave });
    xdash?.codePanel(codeShown(), arriveButton(codeRec.isNew()));
  }
  const codeShown = () => {
    const r = codeRec.rec(), phase = codeRec.phase();
    return {
      code: r?.code ?? null,
      revealed: codeRec.revealed(),
      left: r && codeRec.revealed() ? codeRec.left() : null,
      // The authenticator setup on first look (design.md section 7), and while APP shows it.
      qr: r && codeRec.showSetup() ? r.otpauth || null : null,
      secret: r && codeRec.showSetup() ? r.secret : null,
      copied: copied(),
      note: phase === "loading" ? "" : phase === "none" ? "NOT SET UP" : phase === "error" ? "UNAVAILABLE" : "",
    };
  };
  // The panel follows the code: the seconds, the roll, the reveal running out.
  createEffect(() => { if (codeOpen()) xdash?.codePanel(codeShown()); });
  function runCode(step: CodeStep) {
    switch (step.kind) {
      case "reveal": if (!codeRec.revealed()) codeRec.toggleReveal(); return;
      case "copy":
        void codeRec.copyCode().then((ok) => {
          if (!ok) { xdash?.tell("Couldn't copy the code. Show it and write it down.", () => {}); return; }
          setCopied(true);
          clearTimeout(copiedTimer);
          copiedTimer = setTimeout(() => setCopied(false), COPIED_MS);
        });
        return;
      case "app": if (codeRec.rec()) codeRec.toggleSetup(); return;
      case "new": {
        const make = async () => { if (!(await codeRec.renew())) xdash?.tell("Couldn't make a new sign-in code. Try again.", () => {}); };
        if (step.ask) xdash?.ask(NEW_CODE_QUESTION, "no", (a) => { if (a === "yes") void make(); });
        else void make();
        return;
      }
      case "ask": xdash?.ask(step.text, step.defaultButton, (a) => runCode(savedAnswer(a))); return;
      case "leave": { const o = codeOpen(); setCodeOpen(null); o?.leave(); return; }
      case "stay": return;
    }
  }
  /** Input on SIGN-IN CODE: left and right along SHOW, COPY, APP and NEW, A presses, B leaves (or asks). */
  function codeAct(a: Action): boolean {
    const input = a === "left" || a === "right" || a === "select" || a === "back" ? a : null;
    if (!input || !xdash) return false;
    const out = xdash.code(input);
    if (out.kind === "answer") runCode(codeButton(out.button, codeRec.phase() !== "none"));
    else if (out.kind === "back") runCode(codeBack(codeRec.isNew()));
    return out.kind !== "none";
  }
  /** A password manager filled one of the code form's fields. */
  function onKeyboardFill(name: string, value: string) {
    if (!inFields || !xdash) return;
    const f = filled(name, value, codeValues, xdash.fieldRow());
    if (f) { codeValues = f.values; showValues(f.row); }
  }
  /** A field typed in place (or filled there): its value as typed, the highlight where it is. */
  function onFieldTyped(row: number, value: string) {
    if (!inFields || !xdash) return;
    const f = fieldTyped(row, value, codeValues);
    if (f) { codeValues = f; xdash.setFields(shownValues(codeValues), xdash.fieldRow()); }
  }
  /** Enter in a field typed in place: its check, then the next row. */
  function onFieldEnter(row: number) {
    const f = FIELDS[row];
    if (inFields && f) runStep(fieldEnter(f, codeValues));
  }
  /** The List's rows: the kept accounts with their emblems (Emblem.tsx's
   *  picture, the art pack's to fall back on), then the ways in. */
  const accountsList = createMemo(() => signInModel(identity.accounts(), identity.me()?.xuid ?? null, (xuid) => ({
    picture: live.server().base + emblemPath(xuid, appearanceOf(xuid)),
    fallback: emblemArt(packEmblem(xuid), 256).src,
  })));

  // ---- ACCOUNT, FRIENDS and MESSAGES: states of the Live Today level (liveFlow.ts) ----
  // The friends document, the open sessions and the mailbox, read only while
  // the level shows; the clock by the minute, for the ages.
  const onLive = () => screen() === "live";
  // The server's message-of-the-day header: under the orb's count, as the
  // game shows it on its Live main menu (hidden when there is none), and in
  // ACCOUNT's message area.
  const motd = useMotd();
  // Where the account is signed in (SIGNED IN's bars), read on arriving at
  // ACCOUNT and again after a sign-out; null while read, "error" unreadable.
  const [signIns, setSignIns] = createSignal<SignIn[] | null | "error">(null);
  async function loadSignIns() {
    const me = identity.me(), wk = live.wellKnown();
    if (!me || !wk) return;
    try {
      const l = await fetchSignIns(live.server().api, wk.id, me);
      if (identity.me()?.xuid === me.xuid) setSignIns(l);
    } catch {
      if (identity.me()?.xuid === me.xuid) setSignIns("error");
    }
  }
  createEffect(on(() => [onLive() && section() === "account", identity.me()?.xuid, live.wellKnown()?.id] as const, ([active]) => {
    if (!active) return;
    setSignIns(null);
    void loadSignIns();
  }));
  // The open sessions, polled only while the level shows (`<LiveSessions>`).
  const [liveSessionItems, setLiveSessionItems] = createSignal<Session[]>([]);
  const liveSessions = { items: liveSessionItems };
  const minute = createMemo(() => Math.floor(now() / 60000));
  /** The replica shows (the main menu and the levels behind it): the
   * notifications' sounds play only then (`notifyCues`). */
  const onReplica = () => screen() === "menu" || screen() === "games" || screen() === "accounts" || onLive();
  const liveData = createMemo((): LiveData | null => {
    const me = identity.me();
    if (!me || !onReplica()) return null;
    const doc = social.mine() ?? emptyFriends();
    const t = minute() * 60000 + 30000;
    const presence = (xuid: string): PresenceInfo => {
      const p = friendPresence({ xuid, presence: doc.friends.find((f) => f.xuid === xuid)?.presence ?? null });
      return { kind: p.kind, game_id: p.game_id, last_seen: p.account?.last_seen ?? null };
    };
    const sessions = liveSessions.items();
    return {
      rows: friendsRows(doc, presence, t, sessions),
      ctx: { sessions, viewer: me.xuid, viewerOnline: !!live.state.accounts[me.xuid]?.online },
      mail: mailbox.items(),
      now: t,
      motd: motdHeader(motd()),
      signins: signIns(),
    };
  });
  const [liveState, setLiveState] = createSignal<LiveState>({ kind: "friends" });
  // The route says the state (`/dash/account/signins`, `/dash/friends/<gamertag>`,
  // `/dash/messages/<id>`); a state's own change pushes its route (`toLive`),
  // and the HALO 2 state keeps its friend's. The data may land after the
  // route: the state follows. The path is the router's, which moves with
  // `params`: the page's address is written only once a navigation settles,
  // so the menu's pick saw the old one, and the effect, reading the state it
  // set, looped until the stack ran out (`liveFollow` settles; the state is
  // read untracked).
  let livePending: string | null = null;
  createEffect(() => {
    const s = section(), d = liveData();
    if (!d || (s !== "account" && s !== "friends" && s !== "messages")) return;
    const path = routed.pathname.replace(/\/+$/, "");
    if (livePending && livePending !== path) return;
    livePending = null;
    const next = liveFollow(untrack(liveState), { section: s, tag: params.tag ? safeDecode(params.tag) : undefined, path }, d);
    if (next) setLiveState(next);
  });
  const liveShown = createMemo(() => { const d = liveData(); return d && onLive() ? liveView(liveState(), d) : null; });
  // The notifications (owner's decision M3): a sound when an invitation or a
  // friend request comes in or a friend comes online or goes offline, while
  // the replica shows; the counts on the level follow by themselves. Quiet
  // until the friends document and the mailbox have both been read.
  let lastSnap: { viewer: string; snap: NotifySnapshot } | null = null;
  createEffect(() => {
    const d = liveData();
    if (!d || !social.mine() || !mailbox.loaded()) return;
    const snap = notifySnapshot(d);
    const prev = lastSnap?.viewer === d.ctx.viewer ? lastSnap.snap : null;
    for (const c of notifyCues(prev, snap)) xdash?.notify(c);
    lastSnap = { viewer: d.ctx.viewer, snap };
  });
  /** To a state of the level: its words crossfade (XdashMenu) and its route is pushed. */
  function toLive(to: LiveState) {
    const d = liveData();
    if (!d) return;
    const next = liveResolve(to, d);
    setLiveState(next);
    const path = livePath(next, d);
    if (path !== routed.pathname) { livePending = path; navigate(path); }
  }
  const liveHeader = createMemo(() => {
    const d = new Date(minute() * 60000);
    return { gamertag: identity.me()?.gamertag ?? "", date: `${d.getMonth() + 1}/${d.getDate()}/${d.getFullYear()}` };
  });
  /** Input on the Live level: the replica moves the highlight; A runs the bar, B backs out. */
  function liveAct(a: Action): boolean {
    const input: LiveInput | null = a === "up" || a === "down" || a === "select" || a === "back" || a === "pageUp" || a === "pageDown" ? a : a === "left" ? "back" : a === "right" ? "select" : null;
    const d = liveData();
    if (!input || !xdash || !d) return false;
    const out = xdash.live(input);
    if (out.kind === "back") {
      const to = liveBack(liveState(), d);
      if (to === "menu") navigate("/"); else toLive(to);
    } else if (out.kind === "pick") void runLive(livePick(liveState(), livePickIndex(liveShown(), out.key, out.index), d), d);
    return out.kind !== "none";
  }
  /** Sign out of this browser and fly home, the highlight landing on SIGN IN. */
  function signOutHome() {
    navigate("/");
    identity.signOut();
    menuTouched = true;
    setMenuId("signin");
  }
  // Right after a sign-up made on the 2D form (SignUpPlate), its code's
  // first look: SIGN-IN CODE over ACCOUNT, home once it is saved.
  const [xdashBound, setXdashBound] = createSignal(false);
  createEffect(() => {
    const me = identity.me();
    if (xdashBound() && onLive() && section() === "account" && me && hasFreshRecovery(me.xuid) && !codeOpen()) openCodePanel(() => navigate("/"));
  });
  /** A write's refusal told over the level. */
  const refused = (r: { ok: boolean; error?: string }) => { if (!r.ok && xdash) xdash.tell(r.error ?? "That didn't work. Try again.", () => {}); return r.ok; };
  /** SEND MESSAGE and REPLY: the keyboard on the recipient's own draft. */
  const drafts = messageDrafts();
  const writeTo = (x: XdashMenuApi, to: string, tag: string) =>
    x.keyboard({ title: KEYBOARD_TITLE.message(tag), text: drafts.open(to) }, async (r) => {
      if (r.kind !== "done" || !r.text.trim()) return;
      drafts.done(to, r.text, refused(await mailbox.sendText(to, r.text)));
    });
  /** Halo 2 opened at a session (the h2recomp:// link, as JoinLink does); a hint if nothing takes it. */
  function openHalo(sessionId: string) {
    const href = joinHref(live.server().base, sessionId);
    if (!href) { xdash?.tell("This game can't be joined from here.", () => {}); return; }
    const stop = watchLaunch(document, () => { stop(); xdash?.tell("Halo 2 didn't open. Install h2 to join games from here.", () => {}); });
    location.href = href;
  }
  async function runLive(p: LivePick, d: LiveData) {
    const me = identity.me();
    if (!me || !xdash) return;
    const x = xdash;
    switch (p.kind) {
      case "none": return;
      case "state": toLive(p.to); return;
      case "account":
        switch (p.id) {
          // SIGN-IN CODE: the code level's panel, flown to; B flies back here.
          case "code": openCodePanel(() => x.toLive()); return;
          // SWITCH ACCOUNT: the account List (account design Q6).
          case "switch": navigate("/dash/signin"); return;
          // SIGN OUT: at once, flying home to land on SIGN IN (decision 3).
          case "signout": signOutHome(); return;
          case "signins": return;
        }
        return;
      case "signout":
        x.ask(p.ask, "no", async (a) => {
          if (a !== "yes") return;
          if (p.here) { signOutHome(); return; }
          const wk = live.wellKnown();
          if (!wk) return;
          try {
            const api = live.server().api;
            const gone = p.key === OTHERS_KEY ? await signOutOthers(api, wk.id, me) : await signOutOne(api, wk.id, me, p.key);
            x.tell(gone.length === 1 ? "Signed out 1 sign-in." : `Signed out ${gone.length} sign-ins.`, () => {}, true);
          } catch (e) {
            x.tell(`Couldn't sign out: ${(e as Error).message}.`, () => {});
          }
          await loadSignIns();
        });
        return;
      case "add":
        x.keyboard({ title: KEYBOARD_TITLE.add, field: KEYBOARD_FIELDS.username }, async (r) => {
          const tag = r.kind === "done" ? r.text.trim() : "";
          if (!tag) return;
          const bad = gamertagError(tag);
          if (bad) { x.tell(`${tag}: ${bad}.`, () => {}); return; }
          const who = await social.lookup(tag).catch(() => null);
          if (!who) { x.tell(`No one has the gamertag ${tag}.`, () => {}); return; }
          if (who.xuid === me.xuid) { x.tell("That's your own gamertag.", () => {}); return; }
          if (refused(await social.write(friendWrites.request(me.xuid, who.xuid)))) toLive({ kind: "friends", lit: "out:" + who.xuid });
        });
        return;
      case "friend": {
        const row = p.row, xuid = row.xuid!;
        switch (p.id) {
          case "join": { const s = friendSession([...d.ctx.sessions], xuid, me.xuid); if (s) openHalo(s.session_id); return; }
          case "invite": {
            const s = canInvite(row, d.ctx) ? hostedSession(d.ctx) : null;
            if (!s) return;
            const r = await mailbox.sendInvite(xuid, s.session_id);
            if (refused(r)) x.tell(`Invitation sent to ${row.word}.`, () => {}, true);
            return;
          }
          case "message":
            writeTo(x, xuid, row.word);
            return;
          case "remove":
            x.ask(ASK.remove(row.word), "no", async (a) => { if (a === "yes" && refused(await social.write(friendWrites.remove(me.xuid, xuid)))) toLive({ kind: "friends" }); });
            return;
          case "accept":
            if (refused(await social.write(friendWrites.accept(me.xuid, xuid)))) toLive({ kind: "friends", lit: "f:" + xuid });
            return;
          case "decline":
            x.ask(ASK.decline(row.word), "no", async (a) => { if (a === "yes" && refused(await social.write(friendWrites.decline(me.xuid, xuid)))) toLive({ kind: "friends" }); });
            return;
          case "cancel":
            x.ask(ASK.cancel(row.word), "no", async (a) => { if (a === "yes" && refused(await social.write(friendWrites.remove(me.xuid, xuid)))) toLive({ kind: "friends" }); });
            return;
          case "watch": if (row.gameId) go(`${STATS_ROOT}/games/${row.gameId}`, "deeper"); return;
          case "record": go(playerHref(row.word), "deeper"); return;
          case "game": return;
        }
        return;
      }
      case "mail": {
        const item = p.item;
        switch (p.id) {
          case "reply":
            writeTo(x, item.from, item.gamertag);
            return;
          case "delete":
            x.ask(ASK.delete(item.gamertag), "no", async (a) => { if (a === "yes" && refused(await mailbox.deleteText(item.id))) toLive({ kind: "messages" }); });
            return;
          case "record": go(playerHref(item.gamertag), "deeper"); return;
          case "join":
            if (item.kind === "invite" && refused(await mailbox.answerInvite(item.id, "accept"))) openHalo(item.sessionId);
            return;
          case "decline":
            if (refused(await mailbox.answerInvite(item.id, "decline"))) toLive({ kind: "messages" });
            return;
          case "block":
            x.ask(ASK.block(item.gamertag), "no", async (a) => { if (a === "yes" && refused(await mailbox.answerInvite(item.id, "block"))) toLive({ kind: "messages" }); });
            return;
        }
      }
    }
  }

  function openEditor() {
    location.assign(STUDIO_PAGE);
  }

  /** Open an ISO with the browser's picker from this key or click, remember
   * it and go into the game through the TV; where the page can't remember
   * one (no file system access) or the picker can't open here (a pad's
   * button is no gesture), to the room, whose console opens it. */
  async function openIso() {
    if (!canRemember()) { throughTheTv(navigate, ROOMS[0]); return; }
    try {
      const found = await browserDiscs.pick("iso-file");
      if (!found?.files?.length) return;
    } catch (x) {
      if ((x as DOMException).name !== "AbortError") throughTheTv(navigate, ROOMS[0]);
      return;
    }
    const r = await browserDiscs.resolve();
    setDisc(r);
    if (r) throughTheTv(navigate, roomPath(ROOMS[0], "play"));
  }

  function back() {
    (document.activeElement as HTMLElement | null)?.blur();
    if (codeOpen()) { codeAct("back"); return; }
    const s = section();
    // Back on the main menu: out of the TV, the camera pulling back to the
    // TV in the room, as the menu's escape item does.
    if (screen() === "menu") { throughTheTv(navigate, ROOMS[0], true); return; }
    if (screen() === "games") { gamesAct("back"); return; }
    if (screen() === "accounts") { accountsAct("back"); return; }
    if (screen() === "live") { liveAct("back"); return; }
    if (screen() === "recover") go(s === "signup" ? "/dash/signup" : "/", "back");
    else if (screen() === "player" && s !== "signup") go(`/dash/${s}`, "back");
    else if (s === "server" && params.tag === "import" && !identity.me()) go("/dash/signin", "back");
    else if (s === "server" && params.tag === "my-invites") go("/dash/signup", "back");
    else if (s === "server" && params.tag) go("/dash/server", "back");
    else if (s === "settings" && params.tag === "notifications") go("/dash/settings", "back");
    else if (s === "session") go("/dash/live", "back");
    else if (s === "signup" || s === "server") go("/dash/settings", "back");
    else if (s === "teams") go(`/dash/${menuHome("teams")}`, "back");
    else go("/", "back");
  }

  function select() {
    if (codeOpen()) { codeAct("select"); return; }
    switch (screen()) {
      case "social": screenAct?.("select"); break;
      case "games": gamesAct("select"); break;
      case "accounts": accountsAct("select"); break;
      case "live": liveAct("select"); break;
      case "menu":
        xdash?.press();
        openItem(items()[menu()]!);
        break;
      case "list": openRow(sel()); break;
      case "signup": (document.getElementById("dash-signup") as HTMLFormElement | null)?.requestSubmit(); break;
      case "recover": (document.getElementById("dash-recover") as HTMLFormElement | null)?.requestSubmit(); break;
      default: {
        const s = sats()[sat()];
        if (s?.act) s.act();
        else if (screen() === "server" && serverSub() === "connect") (document.getElementById("dash-server-form") as HTMLFormElement | null)?.requestSubmit();
      }
    }
  }

  /** A main menu item opened, as A on it does. */
  function openItem(id: MenuId) {
    // Escape: out of the TV, the camera pulling back to the TV in the room.
    if (id === "escape") throughTheTv(navigate, ROOMS[0], true);
    // Games, the sign-in List and (signed in) FRIENDS and MESSAGES are the
    // replica's own levels behind the menu: the canvas stays and the camera
    // flies there (XdashMenu), so no page transition (menu.ts `replicaRoute`).
    else if (replicaRoute(id, !!identity.me())) navigate(replicaRoute(id, !!identity.me())!);
    else if (id === "signup" && !identity.me()) createFromHome();
    else go(`/dash/${id}`, "deeper");
  }

  /** One step of input, from the keyboard or a gamepad. Says whether it meant anything here. */
  function act(a: Action): boolean {
    if (leaving()) return false;
    if (codeOpen()) return codeAct(a);
    if (screen() === "games") return gamesAct(a);
    if (screen() === "accounts") return accountsAct(a);
    if (screen() === "live") return liveAct(a);
    if (ownInput()) return screenAct?.(a) ?? false;
    const n = items().length;
    switch (screen()) {
      case "menu":
        // The retail menu stops at its ends.
        if (a === "down") setMenu(Math.min(n - 1, menu() + 1));
        else if (a === "up") setMenu(Math.max(0, menu() - 1));
        else if (a === "select" || a === "right") select();
        // B: out of the TV, back to the room (`back`).
        else if (a === "back") back();
        else return false;
        return true;
      case "list":
        if (a === "down") setSel(Math.min(rows().length - 1, sel() + 1));
        else if (a === "up") setSel(Math.max(0, sel() - 1));
        else if (a === "pageDown") setSel(Math.min(rows().length - 1, sel() + 6));
        else if (a === "pageUp") setSel(Math.max(0, sel() - 6));
        else if (a === "select" || a === "right") select();
        else if (a === "back" || a === "left") back();
        else return false;
        return true;
      default: {
        // A server plate's blades (invites, accounts, import) take the input first.
        if (screen() === "server" && blades()?.act(a)) return true;
        // Pods sit 0 top left, 1 bottom left, 2 bottom right, 3 top right.
        const i = sat();
        if (a === "back") back();
        else if (a === "select") select();
        else if (a === "left" || a === "right") setSat(3 - i);
        else if (a === "up" || a === "down") setSat(i ^ 1);
        else return false;
        return true;
      }
    }
  }

  function onKey(e: KeyboardEvent) {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    // Let a tab-focused link or prompt perform its own activation.
    if (e.key === "Enter" && (e.target as HTMLElement).closest?.("a[href], .dx-prompt, .dx-notice-dismiss, [data-dash-native]")) return;
    const typing = (e.target as HTMLElement).closest?.("input, textarea, select");
    // A field in a column of rows (data-nav) still lets up and down move on.
    const rowField = typing && (e.target as HTMLElement).dataset?.nav && (e.key === "ArrowUp" || e.key === "ArrowDown");
    if (typing && e.key !== "Escape" && !rowField) return;
    const a = keyAction(e.key);
    if (a && act(a)) e.preventDefault();
  }
  // A gamepad steers the same way; in a form its stick leaves the text caret alone.
  function onPad(a: Action) {
    // The on-screen keyboard takes a pad's buttons itself (keyboardInput.ts).
    if (document.querySelector("[data-xdash-keyboard][data-open]")) return;
    const typing = document.activeElement?.closest?.("input, textarea, select");
    const rowField = typing && (document.activeElement as HTMLElement).dataset?.nav && (a === "up" || a === "down");
    if (typing && a !== "select" && a !== "back" && !rowField) return;
    act(a);
  }
  onMount(() => {
    const stopInput = watchInput(), stopPads = watchGamepads(onPad);
    onCleanup(() => { stopInput(); stopPads(); });
  });
  onMount(() => document.addEventListener("keydown", onKey));
  // A disc remembered from the room: the Games screen's disc tile plays it, through the TV.
  const browserDiscs = browserDisc();
  const [disc, setDisc] = createSignal<DiscChoice | null>(null);
  const refreshDisc = () => { void browserDiscs.resolve().then(setDisc); };
  refreshDisc();
  browserDiscs.onChange(refreshDisc);
  onCleanup(() => browserDiscs.close());
  async function playDisc() {
    const r = disc();
    if (!r || leaving()) return;
    // A click lets the browser ask now, so the room reads the disc without
    // asking; from a pad (no gesture) the room's TV asks with AskQuestion.
    if (r.source === "handle" && !r.files) await placePermission(r.record.handle, true).catch(() => {});
    throughTheTv(navigate, roomPath(ROOMS[0], "play"));
  }
  // The Games screen's model (gamesModel.ts): the disc remembered here, the
  // player's hours, recent matches and cloud saves.
  const [boxArt, setBoxArt] = createSignal<string | null>(null);
  void siteUrl("room/cover.webp").then(setBoxArt, () => {});
  const gamesModel = createGamesModel(() => disc()?.record ?? null, boxArt);
  const server = () => live.wellKnown()?.id ?? new URL(live.server().base).host;
  onCleanup(() => document.removeEventListener("keydown", onKey));

  const aim = createMemo((): TunnelAim => {
    switch (screen()) {
      case "menu": return { x: 0.36, y: 0.44, dim: 0 };
      case "games": case "accounts": case "live": case "list": return { x: 0.66, y: 0.38, dim: 1 };
      default: return { x: 0.5, y: 0.36, dim: 1 };
    }
  });

  const title = () => { const s = section(); return s ? LABELS[s]() : MENU_WORDS[menuId()].toLowerCase(); };

  const going = () => leaving() || (crossing()?.to === "stats" && crossing()?.phase === "in");
  let pick: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(pick));
  // The replica menu (XdashMenu): the A press lights its select pod. It
  // flies in the first time the dashboard opens.
  let xdash: XdashMenuApi | null = null;
  onCleanup(() => { xdash = null; });
  /** A click: the ring turns to the item, then it opens. */
  function pickItem(i: number) {
    if (leaving()) return;
    clearTimeout(pick);
    if (menu() === i || reducedMotion()) { setMenu(i); select(); return; }
    setMenu(i);
    pick = setTimeout(select, 230);
  }
  /** The wheel turns the ring a notch at a time. */
  let wheelSum = 0, wheelAt = 0;
  function onWheel(e: WheelEvent) {
    if (screen() !== "menu" || leaving()) return;
    e.preventDefault();
    const t = performance.now();
    if (t - wheelAt > 400) wheelSum = 0;
    wheelSum += e.deltaY + e.deltaX;
    if (Math.abs(wheelSum) < 40 || t - wheelAt < 160) return;
    const to = menu() + Math.sign(wheelSum);
    wheelSum = 0;
    wheelAt = t;
    if (to >= 0 && to < items().length) setMenu(to);
  }
  const selGame = () => { const r = rows()[sel()]; return r ? live.state.games[r.key] : undefined; };
  const selAccount = () => { const r = rows()[sel()]; return r ? live.state.accounts[r.key] : undefined; };

  return (
    <div
      class="dash dx"
      classList={{ "dx--leaving": going(), "dx--boot": boot, "dx--back": dir() === "back" || (cameFrom !== null && cameFrom !== "menu" && screen() === "menu" && !leaving()) }}
      data-screen={screen()}
      data-input={inputMode()}
    >
      <Tunnel aim={aim()} />
      <Tubes />
      <Show when={onLive()}><LiveSessions onItems={setLiveSessionItems} /></Show>


      <main class="dx-stage">
        <Switch>
          <Match when={screen() === "menu" || screen() === "games" || screen() === "accounts" || screen() === "live"}>
            <div class="dx-screen dx-menu" onWheel={onWheel}>
              <XdashMenu
                screen={screen() === "games" || screen() === "accounts" ? screen() as "games" | "accounts" : screen() === "live" ? "account" : "menu"}
                live={liveShown()}
                liveHeader={liveHeader()}
                onLivePick={() => liveAct("select")}
                games={gamesModel()}
                accounts={accountsList()}
                accountsRow={listRow()}
                onAccountPick={() => accountsAct("select")}
                onKeyboardFill={onKeyboardFill}
                fieldInputs={FIELD_INPUTS}
                onFieldTyped={onFieldTyped}
                onFieldEnter={onFieldEnter}
                words={items().map((id) => MENU_WORDS[id])}
                labels={items().map((id) => MENU_WORDS[id].toLowerCase())}
                selected={menu()}
                attract={boot}
                fromTv={fromTv}
                onFocus={setMenu}
                onPick={pickItem}
                onPod={(k) => (k === "A" ? select() : back())}
                bind={(api) => { xdash = api; setXdashBound(true); }}
              >
                <div class="dx-orb-count" title={server()}>
                  <span class="dx-orb-server">{server()}</span> <i /> <b>{liveGames(live.state).length}</b> live <i /> <b>{online().length}</b> online
                </div>
                <Show when={motdHeader(motd())}>{(h) => <p class="dx-motd">{h()}</p>}</Show>
              </XdashMenu>
            </div>
          </Match>

          <Match when={notificationScreen()}>
            <div class="dx-screen dx-list dx-pages dx-settings">
              <ListPanel title="notifications" rows={rows()} sel={sel()} onSel={setSel} onAct={openRow} empty="" />
              <div class="dx-preview"><BigPod wire><Glyph name="gear" /></BigPod></div>
              <NotificationSettingsPlate />
              <Prompts onA={select} onB={back} />
            </div>
          </Match>

          <Match when={section() === "session"}>
            <div class="dx-screen dx-list dx-pages">
              <Show when={identity.me()} keyed fallback={<Plate small="live now" title="game session" main><p>Sign in to see this game session.</p></Plate>}>
                <NotificationSession id={params.tag} />
              </Show>
              <Prompts onB={back} />
            </div>
          </Match>

          <Match when={section() === "settings"}>
            <div class="dx-screen dx-list dx-pages dx-settings">
              <ListPanel title="settings" rows={rows()} sel={sel()} onSel={setSel} onAct={openRow} empty="" />
              <div class="dx-preview"><BigPod wire><Glyph name={settings()[sel()]?.glyph ?? "gear"} /></BigPod></div>
              <Plate small="h2 live" title="system status">
                <dl>
                  <dt>server</dt><dd>{live.wellKnown()?.id ?? new URL(live.server().base).host}</dd>
                  <dt>link</dt><dd>{live.status() === "live" ? "connected" : live.status()}</dd>
                  <dt>account</dt><dd>{identity.me()?.gamertag ?? "not signed in"}</dd>
                  <dt>online</dt><dd>{online().length} <span>players</span> {liveGames(live.state).length} <span>games</span></dd>
                </dl>
              </Plate>
              <Prompts onA={select} onB={back} />
            </div>
          </Match>

          <Match when={screen() === "list"}>
            <div class="dx-screen dx-list dx-pages">
              <ListPanel title={title()} rows={rows()} sel={sel()} onSel={setSel} onAct={openRow} empty={emptyText(section())} />
              <Show when={section() === "signin" || section() === "account"} fallback={<>
              <div class="dx-preview">
                <BigPod>
                  <Show when={section() === "live"} fallback={
                    <Show when={selAccount()} fallback={<Glyph name="empty" />}>{(a) => <Emblem seed={a().xuid} size={220} class="dx-emblem" />}</Show>
                  }>
                    <Show when={selGame()} keyed fallback={<Glyph name="empty" />}>{(g) => <GameMap game={g} />}</Show>
                  </Show>
                </BigPod>
              </div>
              <Show when={section() === "live"} fallback={
                <Show when={selAccount()?.xuid} keyed>{(xuid) => <PlayerPlate account={live.state.accounts[xuid]!} manageInvites={section() === "players"} />}</Show>
              }>
                <Show when={selGame()}>{(g) => <GamePlate game={g()} />}</Show>
              </Show>
              </>}>
                <div class="dx-preview">
                  <BigPod>
                    <Show when={rows()[sel()]?.key.startsWith("#") === false ? rows()[sel()]!.key : null} keyed fallback={<Glyph name="key" />}>
                      {(xuid) => <Emblem seed={xuid} size={220} class="dx-emblem" />}
                    </Show>
                  </BigPod>
                </div>
                <SignInPlate />
              </Show>
              <Prompts onA={select} onB={back} />
            </div>
          </Match>

          <Match when={screen() === "player" && viewed()} keyed>
            {(a) => (
              <div class="dx-screen dx-pods dx-pages">
                <div class="dx-centre"><BigPod wire><Emblem seed={a.xuid} size={220} class="dx-emblem" /></BigPod></div>
                <Sats sats={sats()} sel={sat()} onSel={setSat} />
                <PlayerPlate account={a} main mine={identity.me()?.xuid === a.xuid} manageInvites
                  invite={() => go(MY_INVITES, "deeper")} />
                <Prompts onA={select} onB={back} />
              </div>
            )}
          </Match>

          <Match when={screen() === "signup"}>
            <div class="dx-screen dx-pods dx-pods--form dx-pages">
              <div class="dx-centre"><BigPod wire><Glyph name="key" /></BigPod></div>
              <Sats sats={sats()} sel={-1} onSel={() => {}} />
              <SignUpPlate onRecovery={() => navigate("/dash/account")} />
              <Prompts onA={select} onB={back} aLabel="create" />
            </div>
          </Match>

          <Match when={screen() === "recover"}>
            <div class="dx-screen dx-pods dx-pods--form dx-pages dx-recover">
              <div class="dx-centre"><BigPod wire><Glyph name="key" /></BigPod></div>
              <Sats sats={sats()} sel={sat()} onSel={setSat} />
              <RecoverPlate onDone={() => go("/dash/signup", "deeper", true)} />
              <Prompts onA={select} onB={back} aLabel="sign in" />
            </div>
          </Match>

          <Match when={screen() === "social"}>
            <SocialScreen section={section() as "friends" | "teams"} tag={params.tag ? safeDecode(params.tag) : undefined} go={go} back={back} bind={(f) => { screenAct = f; }} />
          </Match>

          <Match when={screen() === "server" && serverSub() === "connect"}>
            <div class="dx-screen dx-pods dx-pods--form dx-pages">
              <div class="dx-centre"><BigPod wire><Glyph name="server" /></BigPod></div>
              <Sats sats={sats()} sel={sat()} onSel={setSat} />
              <ConnectPlate onUse={useServer} busy={serverBusy()} err={serverErr()} />
              <Prompts onA={select} onB={back} aLabel="connect" />
            </div>
          </Match>

          <Match when={screen() === "server" && (serverSub() === "invites" || serverSub() === "my-invites")}>
            <div class="dx-screen dx-pods dx-pods--form dx-pages dx-server dx-invites-screen">
              <div class="dx-centre"><BigPod wire><Glyph name="key" /></BigPod></div>
              <Sats sats={sats()} sel={sat()} onSel={setSat} />
              <Show when={serverSub()} keyed>
                {(sub) => <InvitesPlate info={serverInfo} own={sub === "my-invites"} bind={bindPlate(sub)} />}
              </Show>
              <Prompts onA={() => act("select")} onB={back} onX={blades()?.alt() ? () => act("alt") : undefined} xLabel={blades()?.alt() ?? undefined} />
            </div>
          </Match>

          <Match when={screen() === "server" && serverSub() === "accounts"}>
            <div class="dx-screen dx-pods dx-pods--form dx-pages dx-server dx-invites-screen">
              <div class="dx-centre"><BigPod wire><Glyph name="career" /></BigPod></div>
              <Sats sats={sats()} sel={sat()} onSel={setSat} />
              <AccountsPlate info={serverInfo} go={(href) => go(href, "deeper")} bind={bindPlate("accounts")} />
              <Prompts onA={() => act("select")} onB={back} />
            </div>
          </Match>

          <Match when={screen() === "server" && serverSub() === "reports"}>
            <div class="dx-screen dx-pods dx-pods--form dx-pages dx-server dx-reports-screen">
              <Sats sats={sats()} sel={sat()} onSel={setSat} />
              <Plate small="your server" title="player reports" main>
                <ReportsQueue />
              </Plate>
              <Prompts onA={select} onB={back} />
            </div>
          </Match>

          <Match when={screen() === "server" && serverSub() === "bans"}>
            <div class="dx-screen dx-pods dx-pods--form dx-pages dx-server dx-reports-screen">
              <Sats sats={sats()} sel={sat()} onSel={setSat} />
              <Plate small="your server" title="bans" main>
                <BansList />
              </Plate>
              <Prompts onA={select} onB={back} />
            </div>
          </Match>

          <Match when={screen() === "server" && serverSub() === "import"}>
            <div class="dx-screen dx-pods dx-pods--form dx-pages dx-server dx-invites-screen dx-import-screen">
              <div class="dx-centre"><BigPod wire><Glyph name="download" /></BigPod></div>
              <Sats sats={sats()} sel={sat()} onSel={setSat} />
              <ImportPlate onDone={() => go("/dash/account", "deeper")} bind={bindPlate("import")} />
              <Prompts onA={() => act("select")} onB={back} />
            </div>
          </Match>

          <Match when={screen() === "server"}>
            <div class="dx-screen dx-pods dx-pods--form dx-pages dx-server">
              <div class="dx-centre"><BigPod wire><Glyph name="globe" /></BigPod></div>
              <Sats sats={sats()} sel={sat()} onSel={setSat} />
              <ServerPlate info={serverInfo} />
              <Prompts onA={select} onB={back} />
            </div>
          </Match>
        </Switch>
      </main>
    </div>
  );
}

function emptyText(s: SectionId | null): string {
  switch (s) {
    case "live": return "no games right now";
    case "friends": return identity.me() ? "play a game to meet people" : "nobody online";
    case "players": return "nobody here yet";
    default: return "nothing here yet";
  }
}

export function ListPanel(props: { title: string; rows: Row[]; sel: number; onSel: (i: number) => void; onAct: (i: number) => void; empty: string; hint?: string }) {
  let box!: HTMLDivElement;
  const [first, setFirst] = createSignal(0);
  const [pitch, setPitch] = createSignal(0);
  const [shown, setShown] = createSignal(7);
  const measure = () => {
    const row = box.querySelector<HTMLElement>(".dx-row");
    if (!row) return;
    const p = row.offsetHeight + parseFloat(getComputedStyle(row).marginBottom || "0");
    setPitch(p);
    setShown(Math.max(1, Math.round(box.clientHeight / Math.max(1, p))));
    setFirst(Math.round(box.scrollTop / Math.max(1, p)));
  };
  // Keep the selected row in view, a row's margin from either edge.
  createEffect(() => {
    const i = props.sel;
    const p = pitch();
    if (!p || !box) return;
    const top = box.scrollTop, n = shown();
    let to = top;
    if (i * p < top) to = i * p;
    else if ((i + 1) * p > top + n * p) to = (i + 1 - n) * p;
    if (to !== top) box.scrollTo({ top: to, behavior: reducedMotion() ? "auto" : "smooth" });
  });
  onMount(() => {
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(box);
    onCleanup(() => ro.disconnect());
  });
  createEffect(() => { props.rows.length; queueMicrotask(measure); });
  return (
    <section class="dx-panel" aria-label={props.title}>
      <i class="dx-panel-side" aria-hidden="true" />
      <i class="dx-panel-frame" aria-hidden="true" />
      <header class="dx-panel-head">
        <small>{props.rows.length} {props.rows.length === 1 ? "item" : "items"}</small>
        <h1>{props.title}</h1>
      </header>
      <i class="dx-arrow dx-arrow--up" classList={{ on: first() > 0 }} aria-hidden="true" />
      <div class="dx-rows" ref={box} role="listbox" tabindex="0" aria-label={props.title} aria-activedescendant={props.rows.length ? `dash-item-${props.sel}` : undefined} onScroll={measure}>
        <For each={props.rows} fallback={<div class="dx-row dx-row--empty">{props.empty}</div>}>
          {(r, i) => (
            <div
              id={`dash-item-${i()}`}
              class="dx-row"
              role="option"
              aria-selected={props.sel === i()}
              classList={{ on: props.sel === i() }}
              onMouseEnter={() => props.onSel(i())}
              onClick={() => props.onAct(i())}
            >
              <Show when={r.icon}><span class="dx-row-icon">{r.icon}</span></Show>
              <span class="dx-row-label">{r.label}</span>
              <Show when={r.meta}><span class="dx-row-meta">{r.meta}</span></Show>
            </div>
          )}
        </For>
      </div>
      <i class="dx-arrow dx-arrow--down" classList={{ on: first() + shown() < props.rows.length }} aria-hidden="true" />
      <div class="dx-list-foot"><span>h2 live</span><span>{props.hint ?? "↑ ↓ browse"}</span></div>
    </section>
  );
}

const NO_FRAME: MapFrame = { players: [], markers: [], seen: null };

/** The orb's picture of a game: the map's picture (preview, else its top
 *  view) under the orb's glass, with a live game's blips over it; without
 *  one, the drawn outline as before. */
function GameMap(props: { game: GameState }) {
  const roster = createMemo(() => rosterFor(props.game));
  const outline = outlineFor(() => props.game.map);
  const picture = mapPicture(() => props.game.map, () => props.game.map_id);
  const frame = props.game.status === "live" ? liveFrameSource(props.game.game_id, roster) : () => NO_FRAME;
  return (
    <div class="dx-map" classList={{ "dx-map--pic": !!picture() }}>
      <Show when={picture()}>{(u) => <img class="dx-map-pic" src={u()} alt={`${gameMapTitle(props.game)}`} decoding="async" draggable={false} />}</Show>
      <Show when={!picture() || props.game.status === "live"}>
        <MapCanvas mini frame={frame} roster={roster} outline={() => (picture() ? null : outline())} label={`map of ${gameMapTitle(props.game)}`} />
      </Show>
    </div>
  );
}

function GamePlate(props: { game: GameState }) {
  const g = () => props.game;
  return (
    <Plate small={g().status === "live" ? "live" : "final"} title={gameMapTitle(g())}>
      <dl>
        <dt>game</dt><dd>{gameTypeLine(g())}</dd>
        <Show
          when={isCampaign(g())}
          fallback={<>
            <dt>players</dt><dd>{Object.keys(g().players).length}</dd>
            <dt>{g().status === "live" ? "leading" : "final"}</dt><dd>{gameLine(g())}</dd>
          </>}
        >
          <dt>players</dt><dd>{Object.values(g().players).map((p) => p.name).join(", ")}</dd>
          <dt>result</dt><dd>{OUTCOME_WORDS[campaignOutcome(g())]}</dd>
        </Show>
        <dt>{g().status === "live" ? "clock" : "ended"}</dt><dd>{g().status === "live" ? clock(elapsedSeconds(g(), now())) : ago(g().ended_at, now())}</dd>
      </dl>
    </Plate>
  );
}

const PRESENCE_WORD = { playing: "in a game", online: "online", away: "away", offline: "offline" } as const;

function PlayerPlate(props: { account: AccountState; main?: boolean; mine?: boolean; manageInvites?: boolean; invite?: () => void }) {
  // Games, wins and K/D are multiplayer's; campaign is a line of its own.
  const rec = createMemo(() => serviceRecord(live.state, props.account.xuid));
  const camp = createMemo(() => campaignRecord(live.state, props.account.xuid, now()));
  return (
    <Plate small={props.mine ? "signed in" : PRESENCE_WORD[presenceKind(props.account)]} title={props.account.gamertag} main={props.main}>
      <dl>
        <dt>status</dt><dd>{presenceText(props.account)}</dd>
        <dt>games</dt><dd>{rec().games} <span>played</span> {rec().wins} <span>won</span></dd>
        <dt>kills / deaths</dt><dd>{rec().kills} / {rec().deaths}</dd>
        <Show when={camp().games}><dt>campaign</dt><dd>{camp().games} <span>played</span> {camp().completed} <span>complete</span></dd></Show>
        <dt>rank</dt><dd>{rec().rank}</dd>
        <Show when={props.mine}><dt>key</dt><dd>kept in this browser</dd></Show>
      </dl>
      <Show when={props.mine && props.main}>
        <InviteSomeone grant={adminState.myInviteGrant()} go={() => props.invite?.()} />
        <BanNotice /><MutedList />
      </Show>
      <Show when={props.manageInvites && !props.account.bot}>
        <InviteGrantControl admin={adminState.isMeAdmin() === true} grant={props.account.invite_grant ?? null} write={async (grant) => {
          const me = identity.me(), wk = live.wellKnown();
          if (!me || !wk) throw new Error("connect to this server first");
          await writeInviteGrant(live.server().api, wk.id, me, props.account.gamertag, grant);
        }} />
      </Show>
      <Show when={!props.mine && props.main && identity.me()}>
        <MuteButton target={{ xuid: props.account.xuid, gamertag: props.account.gamertag }} />
      </Show>
      <Show when={!props.mine && props.main && adminState.isMeAdmin() === true}>
        <BanControl target={{ xuid: props.account.xuid, gamertag: props.account.gamertag }} />
      </Show>
    </Plate>
  );
}

function Sats(props: { sats: Sat[]; sel: number; onSel: (i: number) => void }) {
  return (
    <For each={props.sats}>
      {(s, i) => (
        <button
          class={`dx-sat dx-sat--${i()}`}
          classList={{ on: props.sel === i() && !!s.act, "dx-sat--idle": !s.act }}
          disabled={!s.act}
          onMouseEnter={() => { if (s.act) props.onSel(i()); }}
          onFocus={() => { if (s.act) props.onSel(i()); }}
          onClick={() => s.act?.()}
        >
          <span class="dx-sat-wire" aria-hidden="true" />
          <span class="dx-sat-pod" aria-hidden="true"><Glyph name={s.glyph} /></span>
          <span class="dx-sat-label">{s.label}</span>
        </button>
      )}
    </For>
  );
}

/** The sign-in list's plate: what signing in here means. */
function SignInPlate() {
  return (
    <Plate small="h2 live" title="sign in">
      <dl>
        <dt>server</dt><dd>{live.wellKnown()?.id ?? new URL(live.server().base).host}</dd>
        <dt>kept here</dt><dd>{identity.accounts().length} <span>{identity.accounts().length === 1 ? "account" : "accounts"}</span></dd>
      </dl>
      <p class="dx-note">New device? Recover your account with its gamertag and a code. Coming from the game? Open the sign-in link it shows.</p>
    </Plate>
  );
}

function SignUpPlate(props: { onRecovery: () => void }) {
  const [tag, setTag] = createSignal("");
  const [invite, setInvite] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  // The invite field only where the server asks for one (GET /v1/server);
  // an older server without it gets the field, to be safe.
  const [inviteOnly, setInviteOnly] = createSignal<boolean | null>(null);
  createEffect(on(() => live.server().api, (api) => {
    setInviteOnly(null);
    fetchServerFacts(api).then((f) => setInviteOnly(f ? f.invite_only : true), () => setInviteOnly(true));
  }));
  const [err, setErr] = createSignal<string | null>(null);
  async function submit(e: Event) {
    e.preventDefault();
    setErr(null);
    const bad = gamertagError(tag().trim());
    if (bad) { setErr(`gamertag: ${bad}`); return; }
    setBusy(true);
    try {
      const wk = live.wellKnown() ?? (await fetchWellKnown(live.server().base));
      const { account, recovery } = await signUp(live.server().api, live.server().base, wk.id, tag().trim(), (inviteOnly() !== false && invite().trim()) || undefined);
      // The recovery setup shows once, on the next screen (an older server sends none).
      if (recovery) { keepFreshRecovery(account.xuid, recovery); props.onRecovery(); }
      await identity.add(account);
    } catch (x) {
      setErr(x instanceof SignUpError ? x.message : `couldn't sign up: ${(x as Error).message}`);
    } finally {
      setBusy(false);
    }
  }
  onMount(() => { if (matchMedia("(pointer: fine)").matches) document.getElementById("dash-gamertag")?.focus({ preventScroll: true }); });
  return (
    <Plate small="new account" title="create account" main>
      <p class="dx-signup-intro">Choose your name. Join the game.</p>
      <form id="dash-signup" class="dx-form" onSubmit={submit}>
        <label for="dash-gamertag">gamertag</label>
        <input id="dash-gamertag" value={tag()} maxLength={15} onInput={(e) => setTag(e.currentTarget.value)} autocomplete="off" spellcheck={false} placeholder="your name, up to 15 characters" aria-describedby="dash-signup-note" />
        <Show when={inviteOnly() === true}>
          <label for="dash-invite">invite code</label>
          <input id="dash-invite" value={invite()} onInput={(e) => setInvite(e.currentTarget.value)} autocomplete="off" spellcheck={false} placeholder="from a friend on this server" />
        </Show>
        <button type="submit" class="dx-go" disabled={busy()}>{busy() ? "signing up" : "create account"}</button>
        <Show when={err()}><p class="dx-error" role="alert">{err()}</p></Show>
        <p id="dash-signup-note" class="dx-note">
          Your account key is saved in this browser for {live.wellKnown()?.id ?? "this server"}. Anyone with access to this browser profile can use it.
          After signing up, choose “download for h2” to take your account into the game.
        </p>
      </form>
    </Plate>
  );
}
