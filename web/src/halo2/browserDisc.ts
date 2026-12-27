// The disc shared by the browser game and Studio. A tab lends only the
// image it has opened. BroadcastChannel keeps that File in this origin
// and storage partition, and structured cloning keeps it as a File.

import type { Marked } from "./bootMark";
import { imageBoot, last, reopen, type Remembered } from "./remember";
import { canKeepCopy, keptImage, keepImage, removeImage, type KeptImage } from "./discCopy";
import { size } from "./files";

export type DiscChoice =
  | { record: Remembered; source: "handle"; files: File[] | null }
  | { record: Marked; source: "tab" | "copy"; files: File[] };

export const imageId = (file: File) => ({
  kind: "iso" as const, name: file.name, size: file.size, modified: file.lastModified,
});

/** An allowed place on disk, a browser copy, a live tab, then a click. */
export async function resolveDisc(
  readKept: () => Promise<DiscChoice | null>,
  readHandle: () => Promise<Remembered | null>,
  readAllowed: (handle: Remembered) => Promise<File[] | null>,
  askTab: () => Promise<File | null>,
): Promise<DiscChoice | null> {
  const record = await readHandle();
  if (record) {
    const files = await readAllowed(record);
    if (files?.length) return { source: "handle", record, files };
  }
  const copy = await readKept();
  if (copy) return copy;
  const file = await askTab();
  if (file) return { source: "tab", record: imageId(file), files: [file] };
  return record && { source: "handle", record, files: null };
}

export function readChoice(choice: DiscChoice): Promise<File[] | null> {
  if (choice.source !== "handle" || choice.files) return Promise.resolve(choice.files);
  return reopen(choice.record, true);
}

type TabMessage =
  | { kind: "disc-request"; id: string }
  | { kind: "disc-file"; id: string; file: File }
  | { kind: "disc-change" };

const TAB_WAIT_MS = 250;

export function discTabs(channel: BroadcastChannel | null, wait = TAB_WAIT_MS) {
  let image: File | null = null;
  let closed = false;
  const listeners = new Set<() => void>();
  const pending = new Map<string, (file: File | null) => void>();

  channel?.addEventListener("message", (event: MessageEvent<TabMessage>) => {
    const message = event.data;
    if (!message) return;
    if (message.kind === "disc-change") {
      for (const listen of listeners) listen();
      return;
    }
    if (typeof message.id !== "string") return;
    if (message.kind === "disc-request" && image) {
      try {
        channel.postMessage({ kind: "disc-file", id: message.id, file: image } satisfies TabMessage);
      } catch {
        // A File no longer readable cannot be lent.
      }
    } else if (message.kind === "disc-file" && message.file instanceof File) {
      pending.get(message.id)?.(message.file);
    }
  });

  return {
    offer(file: File | null) { image = file; },
    changed() {
      if (closed) return;
      for (const listen of listeners) listen();
      channel?.postMessage({ kind: "disc-change" } satisfies TabMessage);
    },
    onChange(listen: () => void) {
      listeners.add(listen);
      return () => { listeners.delete(listen); };
    },
    request(): Promise<File | null> {
      if (!channel || closed) return Promise.resolve(null);
      const id = crypto.randomUUID();
      return new Promise((resolve) => {
        const finish = (file: File | null) => {
          clearTimeout(timer);
          pending.delete(id);
          resolve(file);
        };
        const timer = setTimeout(() => finish(null), wait);
        pending.set(id, finish);
        try {
          channel.postMessage({ kind: "disc-request", id } satisfies TabMessage);
        } catch {
          finish(null);
        }
      });
    },
    close() {
      closed = true;
      channel?.close();
      listeners.clear();
      for (const finish of pending.values()) finish(null);
      image = null;
    },
  };
}

export function browserDisc() {
  let channel = null;
  try {
    channel = new BroadcastChannel("h2r-halo2-disc");
  } catch {
    // The local picker still works without a channel.
  }
  const tabs = discTabs(channel);
  return {
    ...tabs,
    storage: discStorage(tabs),
    async resolve() {
      const found = await resolveDisc(
        async () => {
          const copy = await keptImage();
          return copy && { source: "copy", record: copy.record, files: [copy.file] };
        },
        last,
        (record) => reopen(record, false).catch(() => null),
        tabs.request,
      );
      return found?.source === "tab" ? { ...found, record: await imageBoot(found.record) } : found;
    },
  };
}

export interface DiscStorageView {
  keep: string;
  remove: string;
  progress: number | null;
  message: string;
}

/** The copy controls used by either page. The source remains in use while
 * the worker writes the copy, and a cancelled write is never published. */
function discStorage(tabs: ReturnType<typeof discTabs>) {
  let image: File | null = null;
  let saved: KeptImage | null = null;
  let abort: AbortController | null = null;
  let progress: number | null = null;
  let message = "";
  let removing = false;

  function view(): DiscStorageView {
    return {
      keep: !abort && !saved && image && canKeepCopy() ? `Keep a copy in this browser (${size(image.size)})` : "",
      remove: saved && !removing ? `Remove it from this browser (free ${size(saved.size)})` : "",
      progress,
      message,
    };
  }

  return {
    view,
    async refresh() { saved = (await keptImage())?.record ?? null; },
    offer(file: File | null) { image = file; tabs.offer(file); },
    cancel() { abort?.abort(); },
    async keep(report: () => void) {
      if (!image || abort || saved) return;
      const source = image;
      const turn = (abort = new AbortController());
      progress = 0;
      message = "";
      report();
      try {
        await keepImage(source, turn.signal, (bytes) => {
          const next = Math.floor(bytes / source.size * 100);
          if (next !== progress) { progress = next; report(); }
        });
        message = "Disc copy kept in this browser.";
      } catch (error) {
        message = (error as Error).name === "AbortError" ? "Disc copy cancelled." : (error as Error).message;
      } finally {
        abort = null;
        progress = null;
        tabs.changed();
      }
    },
    async remove(report: () => void) {
      if (removing || abort || !saved) return;
      removing = true;
      report();
      try {
        await removeImage();
        message = "Disc copy removed from this browser.";
      } catch (error) {
        message = (error as Error).message;
      } finally {
        removing = false;
        tabs.changed();
      }
    },
  };
}
