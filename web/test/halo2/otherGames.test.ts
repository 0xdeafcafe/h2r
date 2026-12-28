import { describe, expect, test } from "bun:test";
import { convertedMap, convertedPath, donorsIn, isOther, otherGames, reportOf, type OthersState } from "../../src/halo2/studio/otherGames";
import { fileName, type HostEvent } from "../../src/halo2/studio/model";

describe("otherGames", () => {
  test("a converted level's path names it, and no disc's does", () => {
    const path = convertedPath({ game: "halo1", map: "halo1_a10" });
    expect(path).toBe("/converted/halo1/halo1_a10.map");
    expect(convertedMap(path)).toBe("halo1_a10");
    expect(fileName(path)).toBe("halo1_a10.map");
    for (const disc of ["/maps/zanzibar.map", "/converted/halo2/x.map", "converted/halo1/halo1_a10.map"]) expect(convertedMap(disc)).toBeNull();
    expect(reportOf(path, "halo1_a10", "campaign", 5)).toMatchObject({ path, name: "halo1_a10", kind: "campaign", bytes: 5 });
  });

  test("a package's donors are the converted levels its patches name", () => {
    const file = (path: string, text: string) => ({ path, bytes: new TextEncoder().encode(text) });
    const rows = [{ map: "halo1_a10" }, { map: "halo3_chill" }, { map: "halo3_chillout" }];
    expect(donorsIn([file("/p/patches.yaml", "from: Halo3_Chillout\n"), file("/p/a.bin", "halo1_a10")], rows)).toEqual(["halo3_chillout"]);
    expect(donorsIn([file("/p/patches.yaml", "from: halo1_a10")], [])).toEqual([]);
  });

  test("the Map Pack is Halo 2's own", () => {
    expect([isOther("halo1"), isOther("halo3"), isOther("mappack")]).toEqual([true, true, false]);
  });

  test("nothing converts without Halo 2's disc, and it says so", async () => {
    const events: HostEvent[] = [];
    const others = otherGames((e) => events.push(e), () => null);
    await expect(others.convert("halo1", ["a10"])).rejects.toThrow("Open your Halo 2 disc");
    expect(others.state.job).toBeNull();
  });

  test("with nothing kept there are no levels, and no job is started for it", async () => {
    const events: HostEvent[] = [];
    const others = otherGames((e) => events.push(e), () => null);
    await others.look();
    const last = events.at(-1);
    const state = JSON.parse(last?.kind === "others" ? last.data : "null") as OthersState;
    expect(state).toMatchObject({ rows: [], job: null, said: "", failed: false });
    expect(state.games.map((g) => g.game)).toEqual(["halo1", "halo3"]);
  });
});
