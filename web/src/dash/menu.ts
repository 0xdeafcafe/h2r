// The main menu's items, on the replica of the original dashboard's main
// menu (src/xdash/, docs/live/web/xdash.md): four signed out, five signed
// in, the retail menu's two layouts. Escape leaves the dashboard for the
// room, the camera pulling out of the TV to the couch. Profile, the account
// and the server live under settings.

import { LIVE_ADMIN, statsPath } from "../routes";
import type { GlyphName } from "./parts";

export type SectionId = "live" | "games" | "friends" | "teams" | "players" | "settings" | "session" | "signup" | "server" | "signin" | "recover" | "account" | "messages";

/** A main menu item: a section, or escape to the room. */
export type MenuId = "signin" | "signup" | "games" | "friends" | "messages" | "settings" | "escape";

export function menuFor(signedIn: boolean): MenuId[] {
  return signedIn
    ? ["games", "friends", "messages", "settings", "escape"]
    : ["signin", "signup", "games", "escape"];
}

/** The item the selection is on once the menu's items are `items`: the same
 * item while it is still there, else `fallback` when that is (the one a
 * flow lands on), else the first. Picked by identity, never by the old
 * index: signing in swaps the four items for the five. */
export function keptItem(items: readonly MenuId[], id: MenuId, fallback?: MenuId | null): MenuId {
  if (items.includes(id)) return id;
  if (fallback && items.includes(fallback)) return fallback;
  return items[0]!;
}

/** Where an item opens when its screen is a level of the replica behind the
 * main menu (the site's A, and an item picked on the room's TV, `takeOpening`):
 * the route, which the page navigates to with no page transition while the
 * camera flies there. GAMES to the Games screen, SIGN IN to the account
 * List, FRIENDS and MESSAGES (signed in) to the Live Today level
 * (docs/live/web/xdash/friends.md). Null: the item has a page of its own. */
export function replicaRoute(id: MenuId, signedIn: boolean): string | null {
  if (id === "games") return "/dash/games";
  if (id === "signin") return "/dash/signin";
  if ((id === "friends" || id === "messages") && signedIn) return `/dash/${id}`;
  return null;
}

/** The words on each item's bar. */
export const MENU_WORDS: Record<MenuId, string> = {
  signin: "SIGN IN",
  signup: "CREATE ACCOUNT",
  games: "GAMES",
  friends: "FRIENDS",
  messages: "MESSAGES",
  settings: "SETTINGS",
  escape: "LIFE'S SHORT",
};

/** Escape's words on the room's TV, seen from the couch: the slogan's
 * second half, whose first ("LIFE'S SHORT") it reads on the site. */
export const ROOM_ESCAPE = "PLAY MORE";

/** The bars' words, top to bottom: on the site, or (`room`) on the room's TV. */
export const menuWords = (signedIn: boolean, room = false): string[] =>
  menuFor(signedIn).map((id) => (room && id === "escape" ? ROOM_ESCAPE : MENU_WORDS[id]));

/** Where the main menu was left this tab's session (sessionStorage), or
 * null before the dashboard has first shown: once it has, it doesn't boot
 * again, and the room's TV is already on and on that item. */
const KEEP = "dash.menu";
export function keptMenu(): MenuId | null {
  try { return (JSON.parse(sessionStorage.getItem(KEEP) ?? "null") as { id: MenuId } | null)?.id ?? null; } catch { return null; }
}
export function keepMenu(id: MenuId): void {
  try { sessionStorage.setItem(KEEP, JSON.stringify({ id })); } catch { /* storage off */ }
}

export function settingsRows(signedIn: boolean, admin: boolean | null): { key: string; label: string; glyph: GlyphName }[] {
  return [
    { key: "/dash/signup", label: signedIn ? "profile" : "sign up", glyph: "key" },
    ...(signedIn ? [{ key: "/dash/settings/notifications", label: "notifications", glyph: "gear" as const }] : []),
    { key: "/dash/games", label: "games", glyph: "disc" },
    { key: admin === true ? `${LIVE_ADMIN}/events` : statsPath("/events"), label: "event log", glyph: "history" },
    { key: "/dash/server", label: "server", glyph: "server" },
    ...(admin === true ? [{ key: LIVE_ADMIN, label: "live admin", glyph: "gear" as const }] : []),
  ];
}
