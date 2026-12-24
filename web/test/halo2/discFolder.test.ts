import { describe, expect, test } from "bun:test";
import { claimMap, offerText, sortFolder, type IsoLayout } from "../../src/halo2/discFolder";

type F = { name: string; webkitRelativePath: string; size: number; head?: Uint8Array; layout?: IsoLayout };
const at = (path: string, more: Partial<F> = {}): F => ({ name: path.split("/").pop()!, webkitRelativePath: path, size: 1, ...more });

function head(magic: string, version: number, big = false, build = ""): Uint8Array {
  const b = new Uint8Array(0x800);
  b.set([...magic].map((c) => c.charCodeAt(0)), 0);
  new DataView(b.buffer).setUint32(4, version, !big);
  b.set([...build].map((c) => c.charCodeAt(0)), 0x120);
  return b;
}
const ce = head("daeh", 0x261);
const pc = head("daeh", 7);
const h2x = head("daeh", 8, false, "02.09.27.09809");
const vista = head("daeh", 8, false, "11081.07.04.30.0934.main");
const h3 = head("head", 11, true);
const xbox = (title_id: string): IsoLayout => ({ layout: "xbox", title_id, title_name: "" });

const sort = (files: F[]) =>
  sortFolder(files, async (f) => f.layout ?? { layout: "unknown", why: "?" }, async (f) => f.head ?? new Uint8Array(0));

describe("a disc folder", () => {
  test("loose maps are told by their headers", () => {
    expect(claimMap("a", ce)).toBe("halo1");
    expect(claimMap("a", pc)).toBe("halo1");
    expect(claimMap("derelict", h2x)).toBe("h2x");
    expect(claimMap("needle", vista)).toBe("h2pc");
    expect(claimMap("guardian", h3)).toBe("halo3");
    expect(claimMap("bitmaps", new Uint8Array(16))).toBe("resource");
    expect(claimMap("junk", new Uint8Array(4))).toBe("unknown");
  });

  test("the owner's disc folder sorts as the native installer does", async () => {
    const s = await sort([
      at("disc/default.xbe"),
      at("disc/halo2.iso", { layout: xbox("4D530064") }),
      at("disc/halo1.iso", { layout: xbox("4D530004") }),
      at("disc/halo3.iso", { layout: { layout: "xbox360" } }),
      at("disc/mappack.iso", { layout: { layout: "mappack" } }),
      at("disc/h1pc/dangercanyon.map", { head: ce }),
      at("disc/h1pc/bitmaps.map"),
      at("disc/h1pc/sounds.map"),
      at("disc/h1pcce/Yoyorast Island V2.map", { head: ce }),
      at("disc/h2x/derelict.map", { head: h2x }),
      at("disc/h2pc/needle.map", { head: vista }),
      at("disc/h3x/guardian.map", { head: h3 }),
    ]);
    expect(s.halo2).toMatchObject({ kind: "iso", image: { name: "halo2.iso" } });
    const by = Object.fromEntries(s.found.map((f) => [f.path, f]));
    expect(by["disc/halo1.iso"]).toMatchObject({ kind: "halo1", why: null });
    expect(by["disc/halo3.iso"]).toMatchObject({ kind: "halo3", why: null });
    expect(by["disc/mappack.iso"]).toMatchObject({ kind: "mappack", why: null });
    expect(by["disc/h1pc"]).toMatchObject({ kind: "h1maps", levels: 1, why: null });
    expect(by["disc/h1pc"]!.files.map((f) => f.name).sort()).toEqual(["bitmaps.map", "dangercanyon.map", "sounds.map"]);
    expect(by["disc/h1pcce"]).toMatchObject({ kind: "h1maps", levels: 1 });
    expect(by["disc/h2x"]!.why).toBeTruthy();
    expect(by["disc/h2pc"]!.why).toBeTruthy();
    expect(by["disc/h3x"]!.why).toBeTruthy();
    const text = offerText(s.found);
    expect(text).toContain("Also in this folder:");
    expect(text).toContain("Not imported here:");
  });

  test("a second disc of one kind is named, not taken", async () => {
    const s = await sort([
      at("d/a.iso", { layout: xbox("4D530004") }),
      at("d/b.iso", { layout: xbox("4D530004") }),
    ]);
    expect(s.halo2).toBeNull();
    expect(s.found.map((f) => [f.label, f.why === null])).toEqual([["a.iso", true], ["b.iso", false]]);
  });

  test("a Halo 2 game folder boots from its own files, its maps not offered", async () => {
    const s = await sort([
      at("g/default.xbe"),
      at("g/maps/mainmenu.map", { head: h2x }),
      at("g/maps/shared.map", { head: h2x }),
      at("g/h1pcce/x.map", { head: ce }),
    ]);
    expect(s.halo2?.kind).toBe("folder");
    if (s.halo2?.kind === "folder") expect(s.halo2.maps.map((m) => m.name)).toEqual(["mainmenu.map", "shared.map"]);
    expect(s.found.map((f) => f.kind)).toEqual(["h1maps"]);
  });
});
