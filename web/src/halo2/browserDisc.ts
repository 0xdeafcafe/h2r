// The disc shared by the browser game and Studio. A tab lends only the
// image it has opened. BroadcastChannel keeps that File in this origin
// and storage partition, and structured cloning keeps it as a File.

import { sameDisc, type Marked } from "./bootMark";
import { canRemember, forget, imageBoot, last, pickPlaceHandle, placePermission, readPlaceFiles, saveIsoPath, savePlace, type PlaceMode, type Remembered } from "./remember";
import { canKeepCopy, keptImage, keepImage, removeImage, type KeptImage } from "./discCopy";
import { identifyIso } from "./disc";
import { pathOf, size } from "./files";
import { gameFolder, hasFolderPaths, type DiscHandle, type GameFolder } from "./gameFolder";
import { discNameKey } from "./folderImage";
import { HALO2_TITLE_ID } from "./report";

export interface HandleChoice {
  record: Remembered;
  source: "handle";
  files: File[] | null;
  permission?: "prompt" | "denied";
  problem?: string;
  isos?: string[];
  folder?: GameFolder;
  identity?: Marked;
}

export type DiscChoice = HandleChoice
  | { record: Marked; source: "tab" | "copy"; files: File[] }
  | { record: Marked; source: "folder"; files: File[]; folder: GameFolder }
  | { record: Marked; source: "iso-list"; files: null; images: { path: string; file: File }[] };

export const imageId = (file: File) => ({
  kind: "iso" as const, name: file.name, size: file.size, modified: file.lastModified,
});

export const PLACE_OPTIONS = [
  ["iso-file", "Always load the ISO from this file"],
  ["iso-directory", "Always load the ISO from this directory"],
  ["game-directory", "Always load the files from this directory"],
] as const satisfies readonly [PlaceMode, string][];

/** An allowed place on disk, a browser copy, a live tab, then a click. */
export async function resolveDisc(
  readKept: () => Promise<DiscChoice | null>,
  readHandle: () => Promise<HandleChoice | null>,
  askTab: () => Promise<File | null>,
): Promise<DiscChoice | null> {
  const place = await readHandle();
  if (place?.files?.length || place?.isos?.length) return place;
  const copy = await readKept();
  if (copy) return copy;
  const file = await askTab();
  if (file) return { source: "tab", record: imageId(file), files: [file] };
  return place;
}

export async function inspectPlace(
  record: Remembered, ask: boolean,
  permission = placePermission, read = readPlaceFiles,
): Promise<HandleChoice> {
  try {
    const access = await permission(record.handle, ask);
    if (access !== "granted") {
      return { source: "handle", record, files: null, permission: access };
    }
    const files = await read(record.handle);
    if (!files.length) throw new Error("It has no readable files.");
    return { source: "handle", record, files };
  } catch (error) {
    const gone = ["NotFoundError", "NotReadableError"].includes((error as Error).name);
    const why = gone ? "It may have moved, been renamed, or its drive may be disconnected." : (error as Error).message;
    return { source: "handle", record, files: null, problem: `Could not read ${record.name}. ${why}` };
  }
}

/** The ISO choice is relative to the picked directory and is resolved
 * against a fresh listing. A changed or missing file is detected by content. */
export async function isoInDirectory(files: readonly File[], selected?: string, identify = identifyIso) {
  const images: { path: string; file: File }[] = [];
  for (const file of files) {
    if (!/\.(iso|xiso)$/i.test(file.name)) continue;
    const path = pathOf(file).split("/").slice(1).join("/") || file.name;
    if (selected !== undefined && discNameKey(path) !== discNameKey(selected)) continue;
    const layout = await identify(file);
    if (layout.layout === "xbox" && layout.title_id.toUpperCase() === HALO2_TITLE_ID) images.push({ path, file });
  }
  return images.sort((a, b) => a.path.localeCompare(b.path));
}

// A selected ISO is a file of its own. Its path in the directory is
// used solely to remember the selection.
const chosenImage = (file: File) => new File([file], file.name, { lastModified: file.lastModified });

/** A browser without a directory handle can still choose an ISO from its
 * folder input or drop, or read the extracted game for this visit. */
export async function plainFolder(files: File[]): Promise<DiscChoice> {
  const name = pathOf(files[0]!).split("/")[0]!;
  const record = { kind: "folder" as const, name };
  const folder = gameFolder(files);
  if (!folder.image) {
    const images = await isoInDirectory(folder.files);
    if (images.length > 1) return { source: "iso-list", record, files: null, images };
    if (images.length === 1) {
      const file = chosenImage(images[0]!.file);
      return { source: "tab", record: imageId(file), files: [file] };
    }
  }
  return { source: "folder", record, files: folder.files, folder };
}

async function preparePlace(choice: HandleChoice, selected?: string): Promise<HandleChoice> {
  const { record, files } = choice;
  if (!files?.length) return choice;
  if (record.place === "iso-directory") {
    const path = selected ?? record.isoPath;
    try {
      const images = await isoInDirectory(files, path);
      if (images.length > 1 && path === undefined) {
        return { ...choice, files: null, isos: images.map((image) => image.path) };
      }
      if (images.length !== 1) {
        const problem = path === undefined ? `No Halo 2 ISO was found in ${record.name}.`
          : `Could not find the Halo 2 ISO ${path} in ${record.name}. It may have moved or been renamed.`;
        return { ...choice, files: null, problem };
      }
      const image = images[0]!;
      // A lone ISO can open without committing to its path. If another is
      // added, offer the choice on the next visit.
      if (selected !== undefined && record.isoPath !== image.path) await saveIsoPath(record, image.path);
      const file = chosenImage(image.file);
      const identity = await imageBoot(imageId(file));
      return { ...choice, files: [file], identity, record: { ...record, isoPath: path ? image.path : undefined, boot: identity.boot } };
    } catch (error) {
      return { ...choice, files: null, problem: `Could not read ${record.name}. ${(error as Error).message}` };
    }
  }
  if (record.place === "game-directory" || (record.kind === "folder" && hasFolderPaths(files))) {
    try {
      const folder = gameFolder(files);
      // A folder selected as a place for files stays a folder. A legacy
      // directory of ISOs is still read by the disc collection flow.
      if (record.place === "game-directory" || folder.image) {
        const identity = folder.image ? await imageBoot(imageId(folder.image)) : record;
        return { ...choice, folder, identity, record: { ...record, boot: identity.boot ?? record.boot } };
      }
    } catch (error) {
      return { ...choice, files: null, problem: `Could not read ${record.name}. ${(error as Error).message}` };
    }
  }
  if (record.kind === "iso") {
    const id = imageId(files[0]!);
    const boot = sameDisc(record, id) ? record.boot : (await imageBoot(id)).boot;
    return { ...choice, record: { ...record, size: id.size, modified: id.modified, boot } };
  }
  return choice;
}

export function placeAction(choice: DiscChoice | null): { load: string; note: string; isos: string[] } {
  if (choice?.source === "iso-list") return {
    load: "", note: `Choose the Halo 2 ISO in ${choice.record.name}.`, isos: choice.images.map((image) => image.path),
  };
  if (choice?.source !== "handle" || choice.files) return { load: "", note: "", isos: [] };
  const { record, isos, problem, permission } = choice;
  if (isos?.length) return { load: "", note: `Choose the Halo 2 ISO in ${record.name}.`, isos };
  if (problem) return { load: "Try again", note: problem, isos: [] };
  if (permission === "denied") return {
    load: "Try again", note: `Access to ${record.name} was denied. Allow it in your browser’s site settings or choose another place.`, isos: [],
  };
  return {
    load: `Load ${record.name}`,
    note: "Choose “Allow on every visit” in the browser’s permission box to load it automatically next time.",
    isos: [],
  };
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
        async () => {
          const record = await last();
          return record && preparePlace(await inspectPlace(record, false));
        },
        tabs.request,
      );
      return found?.source === "tab" ? { ...found, record: await imageBoot(found.record) } : found;
    },
    async pick(mode: PlaceMode) {
      const handle = await pickPlaceHandle(mode);
      if (!handle) return null;
      const files = await readPlaceFiles(handle);
      const record = await savePlace(handle, mode, files);
      const choice = await preparePlace({ source: "handle", record, files });
      tabs.changed();
      return choice;
    },
    async drop(handle: DiscHandle | null, files: File[]) {
      if (!canRemember() || !handle || !files.length) return null;
      if (handle.kind === "file" && !/\.(iso|xiso)$/i.test(handle.name)) return null;
      const mode = handle.kind === "file" ? "iso-file"
        : files.some((file) => file.name.toLowerCase() === "default.xbe") || !files.some((file) => /\.(iso|xiso)$/i.test(file.name))
          ? "game-directory" : "iso-directory";
      const record = await savePlace(handle, mode, files);
      const choice = await preparePlace({ source: "handle", record, files });
      tabs.changed();
      return choice;
    },
    async load(choice: DiscChoice, path?: string) {
      if (choice.source === "iso-list") {
        const selected = choice.images.find((image) => image.path === path);
        if (!selected) return choice;
        const file = chosenImage(selected.file);
        return { source: "tab" as const, record: imageId(file), files: [file] };
      }
      if (choice.source === "copy") {
        const copy = await keptImage();
        return copy ? { source: "copy" as const, record: copy.record, files: [copy.file] } : null;
      }
      if (choice.source !== "handle") return choice;
      const record = await last();
      if (!record) return null;
      const picked = record.placeId === choice.record.placeId ? path : undefined;
      const opened = await preparePlace(await inspectPlace(record, true), picked);
      if (path !== undefined && opened.files) tabs.changed();
      return opened;
    },
    async forget() {
      await forget();
      tabs.changed();
    },
  };
}

export interface DiscStorageView {
  keep: string;
  remove: string;
  progress: number | null;
  message: string;
  place: string;
  handles: boolean;
  keep_note: string;
  copy_name: string;
}

/** The copy controls used by either page. The source remains in use while
 * the worker writes the copy, and a cancelled write is never published. */
function discStorage(tabs: ReturnType<typeof discTabs>) {
  let image: File | null = null;
  let fromCopy = false;
  let saved: KeptImage | null = null;
  let place: Remembered | null = null;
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
      copy_name: saved?.name ?? "",
      place: place ? `${place.name} (${place.kind === "iso" ? "file" : "folder"})` : "",
      handles: canRemember(),
      keep_note: image && !canRemember() && !saved && canKeepCopy()
        ? "This browser cannot remember a place on disk. A copy lets both pages open it on later visits." : "",
    };
  }

  return {
    view,
    async refresh() {
      const [copy, handle] = await Promise.all([keptImage(), last()]);
      saved = copy?.record ?? null;
      place = handle;
      if (fromCopy && !saved) { image = null; tabs.offer(null); }
    },
    offer(file: File | null, usesCopy = false) {
      image = file;
      fromCopy = usesCopy;
      tabs.offer(file);
    },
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
