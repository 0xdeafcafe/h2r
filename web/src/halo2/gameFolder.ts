import { pathOf } from "./files";
import { discNameKey, folderImage } from "./folderImage";

export type DiscHandle = FileSystemFileHandle | FileSystemDirectoryHandle;
const MAX_ENTRIES = 10_000;
const MAX_DEPTH = 32;

const ignored = (name: string) => name.startsWith(".");
const tooMany = () => new Error("That folder has more than 10,000 files and folders. Choose the Halo 2 folder itself.");
const tooDeep = () => new Error("That folder has more than 32 levels of folders. Choose the Halo 2 folder itself.");

function withPath(file: File, path: string) {
  Object.defineProperty(file, "webkitRelativePath", { value: path });
  return file;
}

type DirectoryReader<T> = {
  name(entry: T): string;
  children(entry: T): AsyncIterable<T> | null;
  file(entry: T): Promise<File>;
};

async function readTree<T>(root: T, reader: DirectoryReader<T>): Promise<File[]> {
  const files: File[] = [];
  let count = 0;
  async function visit(entry: T, path: string, depth: number) {
    if (++count > MAX_ENTRIES) throw tooMany();
    if (depth > MAX_DEPTH) throw tooDeep();
    if (ignored(reader.name(entry))) return;
    const children = reader.children(entry);
    if (!children) files.push(withPath(await reader.file(entry), path));
    else {
      for await (const child of children) await visit(child, `${path}/${reader.name(child)}`, depth + 1);
    }
  }
  await visit(root, reader.name(root), 0);
  return files;
}

/** Enumerate the live directory on each open, preserving every file's path. */
export function folderFiles(root: FileSystemDirectoryHandle) {
  return readTree<DiscHandle>(root, {
    name: (entry) => entry.name,
    children: (entry) => entry.kind === "directory"
      ? (entry as FileSystemDirectoryHandle & { values(): AsyncIterable<DiscHandle> }).values()
      : null,
    file: (entry) => (entry as FileSystemFileHandle).getFile(),
  });
}

async function* webkitChildren(entry: FileSystemDirectoryEntry) {
  const reader = entry.createReader();
  while (true) {
    const batch = await new Promise<FileSystemEntry[]>((resolve, reject) => reader.readEntries(resolve, reject));
    if (!batch.length) return;
    yield* batch;
  }
}

function webkitFolder(root: FileSystemDirectoryEntry) {
  return readTree<FileSystemEntry>(root, {
    name: (entry) => entry.name,
    children: (entry) => entry.isDirectory ? webkitChildren(entry as FileSystemDirectoryEntry) : null,
    file: (entry) => new Promise((resolve, reject) => (entry as FileSystemFileEntry).file(resolve, reject)),
  });
}

/** Capture the drop's handles and entries in its event while they are
 * available. A Chrome/Edge handle can be remembered by either page. */
export async function droppedFiles(data: DataTransfer | null): Promise<{ files: File[]; handle: DiscHandle | null }> {
  if (!data) return { files: [], handle: null };
  const plain = [...data.files];
  const entries = [...data.items].filter((item) => item.kind === "file").map((item) => {
    const native = item as DataTransferItem & { getAsFileSystemHandle?(): Promise<DiscHandle | null> };
    return {
      handle: native.getAsFileSystemHandle?.().catch(() => null),
      entry: item.webkitGetAsEntry?.(),
      file: item.getAsFile(),
    };
  });
  const result = await Promise.all(entries.map(async ({ handle, entry, file }) => {
    const saved = await handle;
    if (saved?.kind === "directory") return { files: await folderFiles(saved), handle: saved };
    if (entry?.isDirectory) return { files: await webkitFolder(entry as FileSystemDirectoryEntry), handle: null };
    return { files: file ? [file] : [], handle: saved ?? null };
  }));
  const files = result.flatMap((item) => item.files);
  return { files: files.length ? files : plain, handle: result.length === 1 ? result[0]!.handle : null };
}

export interface GameFolder {
  image: File | null;
  files: File[];
  missing: string[];
  note: string;
}

export const hasFolderPaths = (files: readonly File[]) => files.some((file) => !!file.webkitRelativePath);

/** Find the shallowest root with default.xbe and maps beside it. Keep the
 * folder's original bytes and paths, including media and movies. */
export function gameFolder(input: readonly File[]): GameFolder {
  if (input.length > MAX_ENTRIES) throw tooMany();
  const files = input.filter((file) => !pathOf(file).split("/").some(ignored));
  const paths = files.map((file) => ({
    file, path: pathOf(file), key: discNameKey(pathOf(file)),
  }));
  const sorted = paths.map(({ key }) => key).sort();
  const mapsIn = new Set<string>();
  for (const key of sorted) {
    const parts = key.split("/");
    if (parts.length > MAX_DEPTH + 1) throw tooDeep();
    for (let i = 0; i < parts.length - 1; i++) {
      if (parts[i] === "MAPS") mapsIn.add(i === 0 ? "" : `${parts.slice(0, i).join("/")}/`);
    }
  }
  const roots = paths
    .filter(({ key }) => key.endsWith("/DEFAULT.XBE") || key === "DEFAULT.XBE")
    .map(({ path, key }) => ({ path: path.slice(0, -11), key: key.slice(0, -11) }))
    .filter(({ key }) => mapsIn.has(key))
    .sort((a, b) => a.key.split("/").length - b.key.split("/").length || a.key.localeCompare(b.key));
  const root = roots[0];
  const mapRoot = root?.key ?? [...mapsIn].sort((a, b) => a.split("/").length - b.split("/").length || a.localeCompare(b))[0] ?? "";
  const underRoot = paths.filter(({ key }) => key.startsWith(mapRoot));
  const relative = new Set(underRoot.map(({ key }) => key.slice(mapRoot.length)));
  const missing = [
    ...(relative.has("DEFAULT.XBE") ? [] : ["default.xbe"]),
    ...(relative.has("MAPS/MAINMENU.MAP") ? [] : ["mainmenu.map"]),
    ...(relative.has("MAPS/SHARED.MAP") ? [] : ["shared.map"]),
    ...([...relative].some((key) => key.startsWith("MAPS/FONTS/")) ? [] : ["fonts in maps/fonts"]),
  ];
  const note = relative.has("BINK/INTRO_60.BIK") ? ""
    : [...relative].some((key) => key.startsWith("BINK/"))
      ? "No intro movie was found at bink/intro_60.bik." : "No movies were found in bink/.";
  const name = root?.path.split("/").filter(Boolean).at(-1) ?? "Halo 2";
  const image = root
    ? folderImage(name, underRoot.map(({ path, file }) => ({ path: path.slice(mapRoot.length), file })))
    : null;
  return { image, files, missing, note };
}

export const missingFromFolder = (missing: readonly string[]) => missing.length
  ? `The game folder is missing ${missing.join(", ")}.`
  : "";

/** Why a folder that is no whole game cannot be played: a folder of maps has
 * no game in it. */
export const cannotPlayFolder = (missing: readonly string[]) => missing.length
  ? `This folder has no ${missing.join(", ")}. Open the whole game's folder, or a disc image, to play`
  : "Open the whole game's folder, or a disc image, to play";
