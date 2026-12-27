import { describe, expect, test } from "bun:test";
import { discTabs, inspectPlace, isoInDirectory, placeAction, resolveDisc } from "../../src/halo2/browserDisc";
import { canRemember, placePermission, type Remembered } from "../../src/halo2/remember";

const image = new File(["disc"], "Halo 2.iso");
const record: Remembered = {
  kind: "iso",
  name: image.name,
  handle: {} as FileSystemFileHandle,
};
const absent = async () => null;
const pending = { source: "handle" as const, record, files: null, permission: "prompt" as const };

describe("shared disc", () => {
  test("opens an allowed handle before asking another tab", async () => {
    const result = await resolveDisc(absent, async () => ({ source: "handle", record, files: [image] }), async () => {
      throw new Error("The handle already opened");
    });
    expect(result).toEqual({ source: "handle", record, files: [image] });
  });

  test("asks another tab before offering the permission button", async () => {
    expect((await resolveDisc(absent, async () => pending, async () => image))?.source).toBe("tab");
    expect(await resolveDisc(absent, async () => pending, absent)).toEqual(pending);
    expect(await resolveDisc(absent, absent, absent)).toBeNull();
  });

  test("lends the current image either way and stops when it is ejected", async () => {
    const endpoints: { receive?: (event: MessageEvent) => void }[] = [];
    function fakeChannel() {
      const self: typeof endpoints[number] = {};
      endpoints.push(self);
      return {
        addEventListener(_type: string, receive: (event: MessageEvent) => void) { self.receive = receive; },
        postMessage(data: unknown) {
          for (const other of endpoints) if (other !== self) other.receive?.({ data } as MessageEvent);
        },
        close() { delete self.receive; },
      } as unknown as BroadcastChannel;
    }
    const studio = discTabs(fakeChannel(), 5);
    const game = discTabs(fakeChannel(), 5);
    const other = new File(["other"], "Other.xiso");
    game.offer(image);
    studio.offer(other);
    expect(await studio.request()).toBe(image);
    expect(await game.request()).toBe(other);
    game.offer(null);
    expect(await studio.request()).toBeNull();
    studio.close();
    game.close();
  });
});

test("uses a kept copy before asking a tab if the place needs permission", async () => {
  const copy = { source: "copy" as const, record, files: [image] };
  expect(await resolveDisc(async () => copy, async () => pending, async () => {
    throw new Error("The copy is already available");
  })).toBe(copy);
});

test("queries read permission without asking on startup, and asks from Load", async () => {
  const requested: string[] = [];
  const handle = {
    queryPermission: async (o: { mode: string }) => { requested.push(`query ${o.mode}`); return "prompt"; },
    requestPermission: async (o: { mode: string }) => { requested.push(`request ${o.mode}`); return "granted"; },
  } as unknown as FileSystemFileHandle;
  expect(await placePermission(handle, false)).toBe("prompt");
  expect(requested).toEqual(["query read"]);
  expect(await placePermission(handle, true)).toBe("granted");
  expect(requested).toEqual(["query read", "query read", "request read"]);
});

test("granted, prompt, denied and missing places have distinct outcomes", async () => {
  const read = async () => [image];
  const open = await inspectPlace(record, false, async () => "granted", read);
  expect(open.files).toEqual([image]);
  expect(placeAction(open).load).toBe("");
  for (const permission of ["prompt", "denied"] as const) {
    const blocked = await inspectPlace(record, false, async () => permission, async () => {
      throw new Error("Reading a blocked handle");
    });
    expect(blocked.files).toBeNull();
    expect(blocked.permission).toBe(permission);
    expect(placeAction(blocked).load).toBe(permission === "prompt" ? "Load Halo 2.iso" : "Try again");
  }
  const gone = await inspectPlace(record, false, async () => "granted", async () => {
    throw new DOMException("Gone", "NotFoundError");
  });
  expect(gone.record).toBe(record);
  expect(placeAction(gone)).toMatchObject({ load: "Try again", note: expect.stringContaining("disconnected") });
});

test("without lasting handle support the browser has no saved place", () => {
  expect(canRemember()).toBe(false);
});

test("detects several Halo 2 ISOs and follows a chosen relative path on a fresh listing", async () => {
  function iso(path: string, title: string) {
    const file = new File([title], path.split("/").at(-1)!);
    Object.defineProperty(file, "webkitRelativePath", { value: path });
    return file;
  }
  const identify = async (file: File) => ({
    layout: "xbox" as const, title_id: await file.text(), title_name: file.name,
  });
  const a = iso("Discs/one/Halo 2.iso", "4d530064");
  const b = iso("Discs/two/Halo 2.iso", "4D530064");
  const other = iso("Discs/Other.iso", "4D530004");
  expect((await isoInDirectory([a, b, other], undefined, identify)).map((item) => item.path))
    .toEqual(["one/Halo 2.iso", "two/Halo 2.iso"]);
  const updated = iso("Discs/TWO/Halo 2.iso", "4D530064");
  expect((await isoInDirectory([a, updated], "two/Halo 2.iso", identify))[0]?.file).toBe(updated);
  expect(await isoInDirectory([a, other], "two/Halo 2.iso", identify)).toEqual([]);
});
