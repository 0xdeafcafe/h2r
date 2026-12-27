// Lay out an XDVDFS image for crates/formats/xiso without reading the data
// files. Only the volume descriptor, directory tables and padding are
// constructed here. The File itself is composed from the original Blobs.

const SECTOR = 2048;
const VOLUME = 32 * SECTOR;
const MAGIC = new TextEncoder().encode("MICROSOFT*XBOX*MEDIA");
const MAX_FILE = 0xffff_f800;
const MAX_OFFSET = 0xfffe * 4;
const pad = new Uint8Array(SECTOR);
const encoder = new TextEncoder();
const align = (bytes: number, boundary: number) => Math.ceil(bytes / boundary) * boundary;
export const discNameKey = (name: string) => name.replace(/[a-z]/g, (c) => c.toUpperCase());

export interface FolderFile { path: string; file: File }

interface Entry {
  name: Uint8Array<ArrayBuffer>;
  sector: number;
  size: number;
  contents: Directory | File;
}

type Directory = Map<string, Entry>;
type Node = { entry: Entry; offset: number; left: number; right: number };

function entries(files: readonly FolderFile[]): Directory {
  const root: Directory = new Map();
  for (const { path, file } of files) {
    if (file.size > MAX_FILE) throw new Error(`${path} is too large for an Xbox disc image (the file limit is just under 4 GiB).`);
    const parts = path.split("/");
    let dir = root;
    for (const [i, component] of parts.entries()) {
      const name = encoder.encode(component);
      if (!name.length || name.length > 255 || component.startsWith(".") || /[\\\u0000]/.test(component)) {
        throw new Error(`${path} has a name that an Xbox disc image cannot hold.`);
      }
      const key = discNameKey(component);
      const leaf = i === parts.length - 1;
      const before = dir.get(key);
      if (before) {
        const original = new TextDecoder().decode(before.name);
        if (leaf || !(before.contents instanceof Map) || original !== component) {
          throw new Error(`The game folder has conflicting names at ${path}. Xbox disc names ignore case.`);
        }
        dir = before.contents;
      } else {
        const contents = leaf ? file : new Map<string, Entry>();
        dir.set(key, { name, contents, sector: 0, size: 0 });
        if (contents instanceof Map) dir = contents;
      }
    }
  }
  return root;
}

/** Lay out balanced, case-insensitively sorted nodes in pre-order, so the
 * walk starts at offset zero. No directory record crosses a sector. */
function directoryTable(dir: Directory) {
  const sorted = [...dir.keys()].sort().map((key) => dir.get(key)!);
  const nodes: Node[] = [];
  let end = 0;
  function branch(first: number, last: number): number {
    if (first === last) return 0;
    const middle = Math.floor((first + last) / 2);
    const entry = sorted[middle]!;
    const size = align(14 + entry.name.length, 4);
    if (end % SECTOR + size > SECTOR) end = align(end, SECTOR);
    if (end > MAX_OFFSET) throw new Error("One game directory has too many names for an Xbox disc image.");
    const node: Node = { entry, offset: end, left: 0, right: 0 };
    nodes.push(node);
    end += size;
    node.left = branch(first, middle);
    node.right = branch(middle + 1, last);
    return node.offset / 4;
  }
  branch(0, sorted.length);
  const table = new Uint8Array(align(end, SECTOR)).fill(0xff);
  return { table, nodes };
}

export function folderImage(name: string, files: readonly FolderFile[]): File {
  const root = entries(files);
  const header = new Uint8Array(VOLUME + SECTOR);
  const descriptor = new DataView(header.buffer, VOLUME, SECTOR);
  header.set(MAGIC, VOLUME);
  header.set(MAGIC, VOLUME + SECTOR - MAGIC.length);
  const parts: BlobPart[] = [header];
  let next = header.length / SECTOR;

  function layout(dir: Directory): { sector: number; size: number } {
    const { table, nodes } = directoryTable(dir);
    const sector = next;
    next += table.length / SECTOR;
    parts.push(table);
    const view = new DataView(table.buffer);
    for (const { entry, offset, left, right } of nodes) {
      const { contents } = entry;
      const file = contents instanceof Map ? null : contents;
      if (contents instanceof Map) {
        const child = layout(contents);
        entry.sector = child.sector;
        entry.size = child.size;
      } else {
        entry.sector = next;
        entry.size = contents.size;
        const aligned = align(contents.size, SECTOR);
        if (contents.size) parts.push(contents);
        if (aligned > contents.size) parts.push(pad.subarray(0, aligned - contents.size));
        next += aligned / SECTOR;
      }
      if (next > 0xffff_ffff) throw new Error("The game folder is too large for an Xbox disc image.");
      view.setUint16(offset, left, true);
      view.setUint16(offset + 2, right, true);
      view.setUint32(offset + 4, entry.sector, true);
      view.setUint32(offset + 8, entry.size, true);
      view.setUint8(offset + 12, file ? 0x20 : 0x10);
      view.setUint8(offset + 13, entry.name.length);
      table.set(entry.name, offset + 14);
    }
    return { sector, size: table.length };
  }

  const rootTable = layout(root);
  descriptor.setUint32(20, rootTable.sector, true);
  descriptor.setUint32(24, rootTable.size, true);
  // A fresh listing of the same files gives the same identity and layout.
  const modified = files.reduce((latest, { file }) => Math.max(latest, file.lastModified), 0);
  return new File(parts, `${name}.iso`, { lastModified: modified });
}
