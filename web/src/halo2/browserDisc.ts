// The disc shared by the browser game and Studio. A tab lends only the
// image it has opened. BroadcastChannel keeps that File in this origin
// and storage partition, and structured cloning keeps it as a File.

import type { Marked } from "./bootMark";
import { last, reopen, type Remembered } from "./remember";

export type DiscChoice =
  | { record: Remembered; source: "handle"; files: File[] | null }
  | { record: Marked; source: "tab"; files: File[] };

export const imageId = (file: File) => ({
  kind: "iso" as const, name: file.name, size: file.size, modified: file.lastModified,
});

/** A copy, an allowed handle, a live tab, then a handle that needs a click. */
export async function resolveDisc(
  readKept: () => Promise<DiscChoice | null>,
  readHandle: () => Promise<Remembered | null>,
  readAllowed: (handle: Remembered) => Promise<File[] | null>,
  askTab: () => Promise<File | null>,
): Promise<DiscChoice | null> {
  const copy = await readKept();
  if (copy) return copy;
  const record = await readHandle();
  if (record) {
    const files = await readAllowed(record);
    if (files?.length) return { source: "handle", record, files };
  }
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
  | { kind: "disc-file"; id: string; file: File };

const TAB_WAIT_MS = 250;

export function discTabs(channel: BroadcastChannel | null, wait = TAB_WAIT_MS) {
  let image: File | null = null;
  let closed = false;
  const pending = new Map<string, (file: File | null) => void>();

  channel?.addEventListener("message", (event: MessageEvent<TabMessage>) => {
    const message = event.data;
    if (!message || typeof message.id !== "string") return;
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
    resolve: () => resolveDisc(
      async () => null,
      last,
      (record) => reopen(record, false).catch(() => null),
      tabs.request,
    ),
  };
}
