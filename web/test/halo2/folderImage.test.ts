import { expect, test } from "bun:test";
import { folderImage, type FolderFile } from "../../src/halo2/folderImage";
import { pick } from "../../src/halo2/files";
import { cannotPlayFolder, droppedFiles, folderFiles, gameFolder } from "../../src/halo2/gameFolder";

const sector = 2048;
function part(path: string, text = path): FolderFile {
  return { path, file: new File([text], path.split("/").at(-1)!, { lastModified: 125 }) };
}

/** Read the descriptor and tree with the entry format consumed by Rust's
 * xiso::Xiso. Follow offsets and check their bounds and on-sector records. */
async function list(image: File) {
  const descriptor = await image.slice(32 * sector, 33 * sector).arrayBuffer();
  expect(new TextDecoder().decode(descriptor.slice(0, 20))).toBe("MICROSOFT*XBOX*MEDIA");
  const header = new DataView(descriptor);
  const files = new Map<string, Blob>();
  async function directory(start: number, size: number, prefix: string) {
    const table = new DataView(await image.slice(start * sector, start * sector + size).arrayBuffer());
    const seen = new Set<number>();
    async function walk(at: number) {
      expect(seen.has(at)).toBe(false);
      seen.add(at);
      const left = table.getUint16(at, true);
      const right = table.getUint16(at + 2, true);
      const start = table.getUint32(at + 4, true) * sector;
      const size = table.getUint32(at + 8, true);
      const nameSize = table.getUint8(at + 13);
      expect(at % sector + 14 + nameSize).toBeLessThanOrEqual(sector);
      const name = new TextDecoder().decode(table.buffer.slice(at + 14, at + 14 + nameSize));
      if (left) await walk(left * 4);
      if (table.getUint8(at + 12) & 0x10) await directory(start / sector, size, `${prefix}${name}/`);
      else files.set(prefix + name, image.slice(start, start + size));
      if (right) await walk(right * 4);
    }
    await walk(0);
  }
  await directory(header.getUint32(20, true), header.getUint32(24, true), "");
  return files;
}

test("composes nested and empty files, and directory trees crossing several sectors", async () => {
  const paths = [
    part("default.xbe", "xbe"),
    part("Maps/MainMenu.map", "menu"),
    part("Maps/fonts/empty", ""),
    part("bink/intro_60.bik", "movie"),
    ...Array.from({ length: 170 }, (_, i) => part(`media/long-file-name-${String(i).padStart(3, "0")}.bin`)),
  ];
  const image = folderImage("Halo 2", paths);
  const reread = await list(image);
  expect([...reread.keys()].map((path) => path.toUpperCase())).toEqual([...paths.map(({ path }) => path.toUpperCase())].sort());
  for (const { path, file } of paths) expect(await reread.get(path)?.text()).toBe(await file.text());
  expect(folderImage("Halo 2", [...paths].reverse()).lastModified).toBe(image.lastModified);
});

test("rejects names differing only in ASCII case and files near 4 GiB", () => {
  expect(() => folderImage("Halo 2", [part("maps/a.map"), part("maps/A.map")])).toThrow("conflicting names");
  expect(() => folderImage("Halo 2", [part("maps/a.map"), part("MAPS/b.map")])).toThrow("conflicting names");
  const huge = part("bink/huge.bik");
  Object.defineProperty(huge.file, "size", { value: 0xffff_ffff });
  expect(() => folderImage("Halo 2", [huge])).toThrow("too large");
});

function at(path: string) {
  const { file } = part(path);
  Object.defineProperty(file, "webkitRelativePath", { value: path });
  return file;
}

test("finds the shallowest game root, ignores dot paths and reports missing assets", async () => {
  const selection = [
    at("disc/DEFAULT.XBE"), at("disc/MaPs/MAINMENU.MAP"), at("disc/bink/intro_60.bik"),
    at("disc/copy/default.xbe"), at("disc/copy/maps/shared.map"), at("disc/.private/secret"),
    at("disc/media/a.bin"), at("disc/other/.ignore"), at("elsewhere/shared.map"),
  ];
  const game = gameFolder(selection);
  expect(game.missing).toEqual(["shared.map", "fonts in maps/fonts"]);
  expect(game.note).toBe("");
  expect(game.image?.name).toBe("disc.iso");
  const paths = await list(game.image!);
  expect(paths.has("media/a.bin")).toBe(true);
  expect([...paths.keys()].some((path) => path.includes(".private") || path.startsWith("other/"))).toBe(false);
  const mapsOnly = gameFolder([at("game/maps/mainmenu.map")]);
  expect(mapsOnly.image).toBeNull();
  expect(mapsOnly.files).toHaveLength(1);
  expect(mapsOnly.missing).toContain("default.xbe");
  expect(mapsOnly.note).toContain("No movies");
});

test("reading a handle walks live files again and skips hidden entries", async () => {
  let names = ["old.map", ".hidden"];
  const root = {
    kind: "directory",
    name: "game",
    async *values() {
      for (const name of names) yield { kind: "file", name, getFile: async () => part(name).file };
    },
  } as unknown as FileSystemDirectoryHandle;
  expect((await folderFiles(root)).map((file) => file.webkitRelativePath)).toEqual(["game/old.map"]);
  names = ["new.map"];
  expect((await folderFiles(root)).map((file) => file.webkitRelativePath)).toEqual(["game/new.map"]);
  names = Array.from({ length: 10_000 }, () => ".hidden");
  await expect(folderFiles(root)).rejects.toThrow("10,000");
});

test("a dropped native directory keeps its handle and the full paths", async () => {
  const native = {
    kind: "directory",
    name: "game",
    async *values() {
      yield { kind: "file", name: "default.xbe", getFile: async () => part("default.xbe").file };
    },
  };
  const entry = {
    kind: "file",
    getAsFile: () => null,
    getAsFileSystemHandle: async () => native,
  };
  const { files, handle } = await droppedFiles({ items: [entry], files: [] } as unknown as DataTransfer);
  expect(handle).toBe(native as unknown as FileSystemDirectoryHandle);
  expect(files.map((file) => file.webkitRelativePath)).toEqual(["game/default.xbe"]);
});

test("webkit drop reads all directory batches where lasting handles are unavailable", async () => {
  const file = (name: string) => ({
    name, isDirectory: false,
    file: (give: (file: File) => void) => give(part(name).file),
  });
  const batches = [[file("default.xbe")], [file("media.dat")], []];
  const entry = {
    kind: "file",
    getAsFile: () => null,
    webkitGetAsEntry: () => ({
      name: "game", isDirectory: true,
      createReader: () => ({ readEntries: (give: (entries: unknown[]) => void) => give(batches.shift()!) }),
    }),
  };
  const { files, handle } = await droppedFiles({ items: [entry], files: [] } as unknown as DataTransfer);
  expect(handle).toBeNull();
  expect(files.map((file) => file.webkitRelativePath)).toEqual(["game/default.xbe", "game/media.dat"]);
});

test("a whole game's folder is played, and one of maps says what it lacks", () => {
  const game = gameFolder(["default.xbe", "maps/mainmenu.map", "maps/shared.map", "maps/fonts/a"].map((path) => at(`disc/${path}`)));
  const source = pick([game.image!]);
  expect(source).toEqual({ kind: "iso", image: game.image! });
  expect(cannotPlayFolder(gameFolder([at("game/maps/mainmenu.map")]).missing)).toContain("no default.xbe");
});
