// One optional copy of the Halo 2 image in OPFS. The existing disc store
// publishes its original name and identity only after the worker flushes
// and closes the data. A file without that record is an interrupted write.

import type { Marked } from "./bootMark";
import { size } from "./files";
import { clearCopy, readCopy, publishCopy } from "./remember";

export interface KeptImage extends Marked {
  kind: "iso";
  size: number;
  modified: number;
}

import { COPY_FILE } from "./discCopyBytes";
const COPY_LOCK = "h2r-halo2-disc-copy";

interface CopyStore {
  record(): Promise<KeptImage | null>;
  publish(record: KeptImage): Promise<void>;
  clear(): Promise<void>;
  file(): Promise<File | null>;
  remove(): Promise<void>;
  estimate(): Promise<StorageEstimate>;
  persist(): Promise<boolean>;
  write(image: File, signal: AbortSignal, progress: (bytes: number) => void): Promise<void>;
}

export async function savedImage(store: CopyStore, removeIncomplete = true) {
  const record = await store.record();
  const file = await store.file();
  if (record && file?.size === record.size) {
    return { record, file: new File([file], record.name, { lastModified: record.modified }) };
  }
  if (removeIncomplete) {
    if (record) await store.clear();
    if (file) await store.remove();
  }
  return null;
}

function noRoom(bytes: number, left?: number) {
  return new Error(left === undefined
    ? `There is not enough room in this browser to keep the ${size(bytes)} disc.`
    : `There is not enough room in this browser. The disc needs ${size(bytes)} and only ${size(left)} is available.`);
}

export async function saveImage(store: CopyStore, image: File, signal: AbortSignal, progress: (bytes: number) => void) {
  if (await savedImage(store)) throw new Error("Remove the copy already in this browser before keeping another.");
  const { quota, usage } = await store.estimate();
  signal.throwIfAborted();
  if (quota !== undefined && usage !== undefined && image.size > quota - usage) {
    throw noRoom(image.size, Math.max(0, quota - usage));
  }
  void store.persist().catch(() => false);
  signal.throwIfAborted();
  try {
    await store.write(image, signal, progress);
    signal.throwIfAborted();
    await store.publish({ kind: "iso", name: image.name, size: image.size, modified: image.lastModified });
  } catch (error) {
    await store.remove().catch(() => {});
    if ((error as Error).name === "QuotaExceededError") throw noRoom(image.size);
    throw error;
  }
}

export const canKeepCopy = () => typeof globalThis.navigator?.storage?.getDirectory === "function"
  && !!globalThis.navigator?.locks && typeof Worker !== "undefined";

async function opfs() {
  return navigator.storage.getDirectory();
}

function writeImage(image: File, signal: AbortSignal, progress: (bytes: number) => void) {
  signal.throwIfAborted();
  return new Promise<void>((resolve, reject) => {
    const worker = new Worker(new URL("./discCopyWorker.ts", import.meta.url), { type: "module" });
    const cancel = () => worker.postMessage({ kind: "cancel" });
    function done(error?: unknown) {
      worker.terminate();
      signal.removeEventListener("abort", cancel);
      if (error) reject(error);
      else resolve();
    }
    signal.addEventListener("abort", cancel, { once: true });
    worker.onmessage = ({ data }) => {
      if (data.kind === "progress") progress(data.bytes);
      else if (data.kind === "done") done();
      else if (data.kind === "failed") done(new DOMException(data.message, data.name));
    };
    worker.onerror = (error) => done(new Error(error.message || "Could not write the disc copy."));
    worker.onmessageerror = () => done(new Error("Could not read the disc copy worker's reply."));
    try {
      worker.postMessage({ kind: "copy", image });
    } catch (error) {
      done(error);
    }
  });
}

function missing(error: unknown) {
  if ((error as Error).name !== "NotFoundError") throw error;
  return null;
}

const store: CopyStore = {
  record: readCopy,
  publish: publishCopy,
  clear: clearCopy,
  file: async () => (await opfs()).getFileHandle(COPY_FILE).then((h) => h.getFile()).catch(missing),
  remove: async () => { await (await opfs()).removeEntry(COPY_FILE).catch(missing); },
  estimate: async () => (await navigator.storage.estimate?.()) ?? {},
  persist: async () => (await navigator.storage.persist?.()) ?? false,
  write: writeImage,
};

export async function keptImage() {
  if (!canKeepCopy()) return null;
  try {
    // The Settings summary and startup resolver can both read the copy.
    // Only publication, removal and orphan cleanup need exclusive access.
    const copy = await navigator.locks.request(COPY_LOCK, { mode: "shared", ifAvailable: true },
      (lock) => lock ? savedImage(store, false) : undefined);
    if (copy === null) {
      void navigator.locks.request(COPY_LOCK, { ifAvailable: true },
        (lock) => lock && savedImage(store)).catch(() => {});
    }
    return copy ?? null;
  } catch {
    return null;
  }
}

async function changeCopy(change: () => Promise<void>) {
  if (!canKeepCopy()) throw new Error("This browser cannot keep a disc copy.");
  await navigator.locks.request(COPY_LOCK, { ifAvailable: true }, async (lock) => {
    if (!lock) throw new Error("The disc copy is being checked or changed. Try again in a moment.");
    await change();
  });
}

export const keepImage = (image: File, signal: AbortSignal, progress: (bytes: number) => void) =>
  changeCopy(() => saveImage(store, image, signal, progress));

export const removeImage = () => changeCopy(async () => {
  await store.remove();
  await store.clear();
});
