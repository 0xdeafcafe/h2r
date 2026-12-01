// FRIENDS and MESSAGES from the room's TV (docs/apps/h2-web/web-room-tv.md,
// "Into the glass"): the TV shows the main menu with the site's items, and
// an item picked there is opened by the site as its own A does, which for
// these flies the replica to the Live Today level (menu.ts replicaRoute).
import { describe, expect, test } from "bun:test";
import { menuFor, menuWords, replicaRoute } from "../src/dash/menu";
import { tvScreen } from "../src/halo2/dashboard";
import type { RoomState } from "../src/halo2/roomState";

describe("the Live level and the room's TV", () => {
  test("the TV's menu signed in carries FRIENDS and MESSAGES, as the site's", () => {
    expect(menuWords(true, true)).toEqual(["GAMES", "FRIENDS", "MESSAGES", "SETTINGS", "PLAY MORE"]);
    expect(menuWords(true, false).slice(0, 4)).toEqual(menuWords(true, true).slice(0, 4));
  });

  test("an item picked on the TV opens the replica's level, as the site's A", () => {
    expect(replicaRoute("friends", true)).toBe("/dash/friends");
    expect(replicaRoute("messages", true)).toBe("/dash/messages");
    expect(replicaRoute("games", true)).toBe("/dash/games");
    // Signed out, the four items: SIGN IN is the List; the rest have pages of their own.
    expect(menuFor(false).map((id) => replicaRoute(id, false))).toEqual(["/dash/signin", null, "/dash/games", null]);
    expect(replicaRoute("settings", true)).toBeNull();
  });

  test("the TV itself never flies to the Live level: menu, CD player or launcher", () => {
    const base = { launching: false, cd: null } as unknown as RoomState;
    expect(tvScreen(base)).toBe("menu");
    expect(tvScreen({ ...base, launching: true } as RoomState)).toBe("launch");
  });
});
