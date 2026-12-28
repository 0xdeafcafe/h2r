import { expect, test } from "bun:test";
import { saveImage, savedImage, type KeptImage } from "../../src/halo2/discCopy";
import { copyBytes } from "../../src/halo2/discCopyBytes";

const image = new File(["Halo 2"], "Halo 2.xiso", { lastModified: 101 });
const record: KeptImage = { kind: "iso", name: image.name, size: image.size, modified: image.lastModified };

function fake() {
  let meta: KeptImage | null = null;
  let file: File | null = null;
  const calls: string[] = [];
  return {
    calls,
    async record() { return meta; },
    async publish(value: KeptImage) { calls.push("publish"); meta = value; },
    async clear() { calls.push("clear"); meta = null; },
    async file() { return file; },
    async remove() { calls.push("remove"); file = null; },
    async estimate() { calls.push("estimate"); return { quota: 100, usage: 20 }; },
    async persist() { calls.push("persist"); return false; },
    async write(source: File) { calls.push("write"); file = source; },
  };
}

test("a full length file from a crashed write is ignored without publication", async () => {
  const store = fake();
  await store.write(image);
  expect(await savedImage(store)).toBeNull();
  expect(await store.file()).toBeNull();
});

test("a published copy whose bytes disappeared cannot open", async () => {
  const store = fake();
  await store.publish(record);
  await store.write(new File(["short"], "disc"));
  expect(await savedImage(store)).toBeNull();
  expect(await store.record()).toBeNull();
  expect(await store.file()).toBeNull();
});

test("checks room and requests persistence before writing and publishing", async () => {
  const store = fake();
  await saveImage(store, image, new AbortController().signal, () => {});
  expect(store.calls).toEqual(["estimate", "persist", "write", "publish"]);
  const copy = await savedImage(store);
  expect(copy?.record).toEqual(record);
  expect(await copy?.file.text()).toBe("Halo 2");
});

test("no room never starts a write", async () => {
  const store = { ...fake(), estimate: async () => ({ quota: 10, usage: 9 }) };
  await expect(saveImage(store, image, new AbortController().signal, () => {}))
    .rejects.toThrow("only 1 B is available");
  expect(store.calls).toEqual([]);
});

test("cancel discards a partially written image", async () => {
  const store = fake();
  const controller = new AbortController();
  await expect(saveImage({
    ...store,
    async write(source) {
      await store.write(new File([source.slice(0, 1)], source.name));
      controller.abort();
    },
  }, image, controller.signal, () => {})).rejects.toHaveProperty("name", "AbortError");
  expect(await store.file()).toBeNull();
  expect(await store.record()).toBeNull();
});

test("the worker copies bounded chunks and stops before flushing on cancel", async () => {
  const blob = new Blob([new Uint8Array(4 * 1024 * 1024 + 30)]);
  const controller = new AbortController();
  const writes: number[] = [];
  await expect(copyBytes(blob, {
    write(data, options) {
      writes.push(options?.at ?? -1);
      return data.byteLength;
    },
    flush() { throw new Error("cancel must stop before flush"); },
  }, controller.signal, () => controller.abort())).rejects.toHaveProperty("name", "AbortError");
  expect(writes).toEqual([0]);
});

test("readers ignore incomplete copies without mutating storage under a shared lock", async () => {
  const store = fake();
  await store.write(image);
  expect(await savedImage(store, false)).toBeNull();
  expect(await store.file()).toBe(image);
  expect(store.calls).toEqual(["write"]);
});
