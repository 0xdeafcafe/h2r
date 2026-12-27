import { describe, expect, test } from "bun:test";
import { discTabs, resolveDisc } from "../../src/halo2/browserDisc";
import type { Remembered } from "../../src/halo2/remember";

const image = new File(["disc"], "Halo 2.iso");
const record: Remembered = {
  kind: "iso",
  name: image.name,
  handle: {} as FileSystemFileHandle,
};
const absent = async () => null;

describe("shared disc", () => {
  test("opens an allowed handle before asking another tab", async () => {
    const result = await resolveDisc(absent, async () => record, async () => [image], async () => {
      throw new Error("The handle already opened");
    });
    expect(result).toEqual({ source: "handle", record, files: [image] });
  });

  test("asks another tab before offering the permission button", async () => {
    expect((await resolveDisc(absent, async () => record, absent, async () => image))?.source).toBe("tab");
    expect(await resolveDisc(absent, async () => record, absent, absent))
      .toEqual({ source: "handle", record, files: null });
    expect(await resolveDisc(absent, absent, absent, absent)).toBeNull();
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
