import { describe, expect, test } from "bun:test";
import { mapFilesFor, mapGameOf, parseMapFiles, stemCandidates } from "../src/map/views";
import { gameArt, parseManifest } from "../src/lib/gameart";
import { mapGame, mapGameLabel, mapTitle, setGameArtForTest, setMapTitles } from "../src/state/gameart";

// Invented store levels keyed by their map names (docs/games/h1/asset-store.md,
// "Map names") beside a Halo 2 map that shares a Halo 3 stem.
const MANIFEST = {
  version: 1,
  images: {},
  maps: {
    halo3_tower: { geometry: "map/halo3_tower/map.glb", views: "map/halo3_tower/views.json", kind: "multiplayer", game: "halo3", name: "The Tower" },
    halo3_plaza: { geometry: "map/halo3_plaza/map.glb", kind: "multiplayer", game: "halo3", name: "Plaza Three" },
    plaza: { geometry: "map/plaza/map.glb", kind: "multiplayer" },
    h1_gulch: { geometry: "map/h1_gulch/map.glb", kind: "multiplayer", game: "halo1", name: "Gulch" },
    halo1_canyon: { geometry: "map/halo1_canyon/map.glb", kind: "multiplayer", game: "halo1", name: "Canyon" },
  },
};

describe("Halo 1 and Halo 3 maps", () => {
  test("a map's candidate stems put its own name first", () => {
    expect(stemCandidates("plaza")).toEqual(["plaza", "halo1_plaza", "h1_plaza", "halo3_plaza"]);
    expect(stemCandidates("maps\\HALO3_Tower.map")).toEqual(["halo3_tower"]);
    expect(stemCandidates("halo1_gulch")).toEqual(["halo1_gulch", "h1_gulch"]);
    expect(stemCandidates("h1_gulch")).toEqual(["h1_gulch", "halo1_gulch"]);
  });

  test("the viewer finds a store level by its map name or a bare stem, and Halo 2's keeps its own", () => {
    const m = parseMapFiles(MANIFEST);
    expect(mapFilesFor(m, "halo3_tower")?.stem).toBe("halo3_tower");
    expect(mapFilesFor(m, "tower")?.stem).toBe("halo3_tower");
    expect(mapFilesFor(m, "halo3_plaza")?.stem).toBe("halo3_plaza");
    expect(mapFilesFor(m, "plaza")?.stem).toBe("plaza");
    expect(mapFilesFor(m, "halo1_gulch")?.stem).toBe("h1_gulch");
    expect(mapFilesFor(m, "canyon")?.stem).toBe("halo1_canyon");
    expect(mapFilesFor(m, "nowhere")).toBeNull();
  });

  test("the game comes from the manifest or the prefix", () => {
    const m = parseMapFiles(MANIFEST);
    expect(mapGameOf("halo3_tower", m.halo3_tower)).toBe("halo3");
    expect(mapGameOf("halo3_x")).toBe("halo3");
    expect(mapGameOf("halo1_x")).toBe("halo1");
    expect(mapGameOf("plaza", m.plaza)).toBeNull();
  });

  test("the site names and labels them", () => {
    setMapTitles({});
    setGameArtForTest(null);
    expect(mapTitle("halo3_tower")).toBe("Tower");
    expect(mapGameLabel("halo3_tower")).toBe("Halo 3");
    setGameArtForTest(gameArt("http://h/art/game/", parseManifest(MANIFEST)!));
    expect(mapTitle("tower")).toBe("The Tower");
    expect(mapGame("tower")).toBe("halo3");
    expect(mapGameLabel("canyon")).toBe("Halo 1");
    expect(mapGameLabel("plaza")).toBeNull();
    setGameArtForTest(null);
  });
});
