// The launcher level (docs/live/web/xdash/cd-player.md, "The launch"):
// retail's theLauncherLevel, which a game launches from. Nothing is drawn
// there, so once the level change ends the picture is the clear colour.

import { expect, test } from "bun:test";
import { createXdashScene } from "../src/xdash/scene";

// The replica's words are painted on canvases: a stand-in, as only the levels matter here.
const ctx = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => {}), set: () => true });
(globalThis as { document?: unknown }).document ??= { createElement: () => ({ width: 1, height: 1, getContext: () => ctx, style: {} }) };

test("the CD player goes to the launcher, where nothing is drawn and nothing is pressable", () => {
  const x = createXdashScene();
  x.update(0);
  x.goTo("cd");
  x.update(3);
  expect(x.screen).toBe("cd");
  x.goTo("launch");
  expect(x.screen).toBe("launch");
  x.update(6);
  expect(x.moving).toBe(false);
  const shown = x.scene.children.filter((o) => o.visible && o.type === "Group").map((o) => o.name);
  expect(shown).toEqual(["launcherLevel"]);
  expect(x.scene.getObjectByName("launcherLevel")!.children).toHaveLength(0);
  expect(x.pods()).toEqual([]);
  // And back to the main menu, as when the visitor goes Back.
  x.goTo("menu");
  x.update(9);
  expect(x.screen).toBe("menu");
});
