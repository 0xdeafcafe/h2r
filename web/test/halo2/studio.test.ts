import { describe, expect, test } from "bun:test";
import { Batch } from "../../src/halo2/studio/kept";
import { pieces } from "../../src/halo2/pieces";
import { joined, layerPath, parted } from "../../src/halo2/studio/madeMaps";
import { builtLevel } from "../../src/halo2/studio/packageLevels";
import { NO_ROOM, why, xboxFile } from "../../src/halo2/studio/xbox";
import { stopped } from "../../src/halo2/studio/stopped";
import { tagLists } from "../../src/halo2/studio/tagLists";
import { askedFiles, discFiles, droppedOwn, hostEvents, levelFiles, routeDrop } from "../../src/halo2/studio/model";
import type { HostEvent } from "../../src/halo2/studio/model";
import type { DiscReport, MapReport } from "../../src/halo2/report";

const map = (path: string): MapReport => ({ path, bytes: 1000, name: "zanzibar", kind: "multiplayer", scenario: "scenarios\\multi\\zanzibar\\zanzibar", tags: 9, groups: [] });
const report = (maps: MapReport[], problems: DiscReport["problems"] = []): DiscReport =>
  ({ source: "iso", partition_offset: 0, files: 3, xbe: null, maps, problems }) as DiscReport;

describe("the module's end", () => {
  const trap = (stack: string) => Object.assign(new WebAssembly.RuntimeError("unreachable"), { stack });
  test("too little memory is said as that, and another trap as a stop", () => {
    expect(stopped(trap("unreachable at std::alloc::rust_oom at step"))?.message).toContain("ran out of memory");
    const other = stopped(trap("unreachable at studio::app"));
    expect(other?.message).toStartWith("The editor stopped");
    expect(other?.detail).toContain("studio::app");
  });
  test("what is not the module's end is left alone", () => {
    expect(stopped(new Error("Using exceptions for control flow"))).toBeNull();
    expect(stopped(undefined)).toBeNull();
  });
});

describe("hostEvents", () => {
  test("a disc's maps go to Studio as page.rs reads them", () => {
    const [disc, ...rest] = hostEvents("halo2.iso", report([map("/maps/zanzibar.map")]));
    expect(disc).toEqual({
      kind: "disc",
      name: "halo2.iso",
      maps: [{ path: "/maps/zanzibar.map", name: "zanzibar", kind: "multiplayer", scenario: "scenarios\\multi\\zanzibar\\zanzibar", bytes: 1000 }],
      executable: 0,
      fonts: [],
    });
    expect(rest).toEqual([]);
  });

  test("the disc's fonts go with it by the names its screens look for", () => {
    const fonts = [{ path: "/maps/fonts/Conduit-9", bytes: 60 }, { path: "/maps/fonts/font_table.txt", bytes: 9 }];
    const [disc] = hostEvents("halo2.iso", { ...report([map("/maps/zanzibar.map")]), fonts });
    expect(disc).toMatchObject({ fonts: [{ name: "fonts/conduit-9", bytes: 60 }, { name: "fonts/font_table.txt", bytes: 9 }] });
  });

  test("no maps and unread files are said", () => {
    const events = hostEvents("x", report([], [{ path: "/maps/a.map", error: "bad" }, { path: "/maps/b.map", error: "bad" }]));
    expect(events.map((e) => e.kind)).toEqual(["disc", "failed", "failed"]);
    expect(events[2]).toEqual({ kind: "failed", why: "/maps/a.map: bad (and 1 more)" });
  });
});

describe("a map made here", () => {
  test("its files go over as one buffer and come out of it as they were", () => {
    const files = ["manifest.toml", "empty", "sources/hill/terrain.json"].map((name, n) => ({ path: `/data/maps/hill/${name}`, bytes: new Uint8Array(n === 1 ? 0 : n + 2).fill(n) }));
    const { named, bytes } = joined(files);
    expect(named.map((f) => f.len)).toEqual([2, 0, 4]);
    expect(bytes.length).toBe(6);
    expect(parted(named, bytes)).toEqual(files);
  });

  test("its map is in its package's folder, as h2studio has it", () => {
    expect(layerPath("hill")).toBe("/data/maps/hill/hill.map");
  });
});

describe("a package built", () => {
  test("a built level is the disc's file with the build's bytes between", async () => {
    const disc = new Blob([new Uint8Array([9, 9, 1, 2, 3, 4])]);
    const runs = [{ len: 2 }, { at: 3, len: 2 }, { len: 1 }];
    const level = new Blob(pieces(runs, disc, new Uint8Array([7, 8, 5])));
    expect([...new Uint8Array(await level.arrayBuffer())]).toEqual([7, 8, 2, 3, 5]);
  });

  test("a level that is not built is not handed out", () => {
    expect(() => builtLevel("lockout")).toThrow("build the package again");
  });
});

describe("a level for the original Xbox", () => {
  test("a browser that gives no more memory is said in words, whatever it calls it", () => {
    for (const said of ["unreachable", "Unreachable code should not be executed (evaluating 'job')", "Out of memory", "the job ended early"]) {
      expect(why(new Error(said))).toBe(NO_ROOM);
    }
    expect(why(new RangeError("Array buffer allocation failed"))).toBe(NO_ROOM);
    expect(why(new Error("lockout: not a map"))).toBe("lockout: not a map");
  });

  test("a file that is not made is not handed out", () => {
    expect(() => xboxFile()).toThrow("export the level again");
  });
});

describe("levelFiles", () => {
  test("the level first, then the disc's shared caches by the names the document looks for", () => {
    const maps = [map("/maps/Shared.map"), map("/maps/lockout.map"), map("/maps/zanzibar.map"), map("/maps/mainmenu.map")];
    expect(levelFiles(maps, maps[2]!)).toEqual([
      { name: "zanzibar.map", map: maps[2]! },
      { name: "mainmenu.map", map: maps[3]! },
      { name: "shared.map", map: maps[0]! },
    ]);
  });

  test("a shared cache opened as the level is not its own sibling", () => {
    const maps = [map("halo2\\maps\\shared.map")];
    expect(levelFiles(maps, maps[0]!)).toEqual([{ name: "shared.map", map: maps[0]! }]);
  });
});

describe("discFiles", () => {
  test("the level under its own name, then every other map of the disc in small letters", () => {
    const maps = [map("/maps/Shared.map"), map("/maps/Lockout.map"), map("/maps/zanzibar.map")];
    expect(discFiles(maps, maps[1]!)).toEqual([
      { name: "Lockout.map", map: maps[1]! },
      { name: "shared.map", map: maps[0]! },
      { name: "zanzibar.map", map: maps[2]! },
    ]);
  });

  test("a map that is there twice is there once", () => {
    const maps = [map("/maps/zanzibar.map"), map("/old/Zanzibar.map")];
    expect(discFiles(maps, maps[0]!)).toEqual([{ name: "zanzibar.map", map: maps[0]! }]);
  });
});

describe("askedFiles", () => {
  const disc = [{ name: "zanzibar.map", handle: 3 }, { name: "shared.map", handle: 4 }];

  test("each file Studio names is where the worker holds it", () => {
    const files = [
      { name: "shared.map", runs: [[0, 65536]] as [number, number][] },
      { name: "zanzibar.map", runs: [[65536, 131072]] as [number, number][] },
    ];
    expect(askedFiles(disc, { id: 7, files })).toEqual([
      { name: "shared.map", handle: 4, runs: [[0, 65536]] },
      { name: "zanzibar.map", handle: 3, runs: [[65536, 131072]] },
    ]);
  });

  test("a file the disc has not is named", () => {
    const ask = { id: 7, files: [{ name: "mainmenu.map", runs: [] }] };
    expect(() => askedFiles(disc, ask)).toThrow("mainmenu.map is not on the open disc");
  });
});

describe("droppedOwn", () => {
  test("sounds, clips, models and packages are handed to Studio when nothing else was dropped", () => {
    const own = [{ name: "a.wav" }, { name: "B.FLAC" }, { name: "wave.glb" }, { name: "crate.obj" }, { name: "mine.h2pkg" }, { name: "waves.h2variant" }, { name: "Mine.TTF" }];
    expect(droppedOwn(own)).toEqual(own);
    expect(droppedOwn([...own, { name: "a.map" }])).toEqual([]);
    expect(droppedOwn([])).toEqual([]);
  });
});

describe("routeDrop", () => {
  test("a disc image is opened alone", () => {
    expect(routeDrop([{ name: "halo2.iso" }])).toEqual({ files: [{ name: "halo2.iso" }] });
  });

  test("map files are opened, other files left out", () => {
    expect(routeDrop([{ name: "b.map" }, { name: "a.map" }, { name: "notes.txt" }])).toEqual({ files: [{ name: "a.map" }, { name: "b.map" }] });
  });

  test("anything else points at the folder picker", () => {
    expect("why" in routeDrop([{ name: "notes.txt" }])).toBe(true);
    const r = routeDrop([{ name: "default.xbe" }]);
    expect("why" in r && r.why).toContain("Open game folder");
  });
});

describe("Batch", () => {
  test("a frame's changes are written together, the last of each path", () => {
    const b = new Batch<string>();
    expect(b.put("/data/a", "1")).toBe(true);
    expect(b.put("/data/b", "2")).toBe(false);
    expect(b.put("/data/a", null)).toBe(false);
    expect([...b.take()]).toEqual([["/data/a", null], ["/data/b", "2"]]);
    expect(b.put("/data/a", "3")).toBe(true);
  });
});

describe("tagLists", () => {
  const listed = (name: string, key: () => Promise<string>) => ({ file: { name, file: new File([], name) }, key });

  test("reads no map before it is told to, and says how many there are to read", async () => {
    const events: HostEvent[] = [];
    await tagLists([listed("lockout.map", async () => "1"), listed("zanzibar.map", async () => "2")], false, (e) => events.push(e));
    expect(events).toEqual([{ kind: "lists", missing: 2, of: 2, failed: [] }]);
  });

  test("a map whose header does not read is said once the rest are through", async () => {
    const events: HostEvent[] = [];
    await tagLists([listed("bad.map", () => Promise.reject(new Error("cut short")))], true, (e) => events.push(e));
    expect(events).toMatchObject([{ kind: "lists", missing: 0, of: 1, failed: ["bad.map: cut short"] }]);
  });
});
