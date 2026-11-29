// What the page was handed, sorted into what it can read: one disc image,
// or a game folder's executable, maps and fonts. Pure, so
// test/files.test.ts covers it without a browser.

export interface Named {
  name: string;
  /** The folder picker's path from the chosen folder, "" for a lone file. */
  webkitRelativePath?: string;
  /** Bytes; a File has it. */
  size?: number;
}

export type Picked<F extends Named> =
  | { kind: "iso"; image: F }
  | { kind: "folder"; xbe: F | null; maps: F[]; fonts: F[] }
  | { kind: "none"; why: string };

const lower = (f: Named) => f.name.toLowerCase();
export const pathOf = (f: Named) => f.webkitRelativePath || f.name;
const depth = (f: Named) => pathOf(f).split("/").length;
const byPath = (a: Named, b: Named) => pathOf(a).localeCompare(pathOf(b));
const shallowest = <F extends Named>(fs: F[]) => [...fs].sort((a, b) => depth(a) - depth(b))[0] ?? null;

/** A font file: Halo 2 keeps them in `maps/fonts/`, without an extension
 * (`CONDUIT-13`, `font_table.txt`), so anything in a folder named fonts. */
export const isFont = (f: Named) => pathOf(f).toLowerCase().split("/").slice(0, -1).includes("fonts");

export function pick<F extends Named>(files: readonly F[]): Picked<F> {
  const images = files.filter((f) => /\.(iso|xiso)$/.test(lower(f)));
  if (images.length > 1) return { kind: "none", why: "Pick one disc image at a time." };
  if (images[0]) return { kind: "iso", image: images[0] };
  // The shallowest default.xbe (a folder may hold a copy in a backup
  // subfolder); a folder without one, its shallowest .xbe of any name.
  const xbes = files.filter((f) => lower(f).endsWith(".xbe"));
  const xbe = shallowest(xbes.filter((f) => lower(f) === "default.xbe")) ?? shallowest(xbes);
  const maps = files.filter((f) => lower(f).endsWith(".map")).sort(byPath);
  const fonts = files.filter((f) => isFont(f) && !lower(f).endsWith(".map")).sort(byPath);
  if (!xbe && maps.length === 0 && fonts.length === 0) {
    return { kind: "none", why: "That has no disc image, no .xbe, no .map files and no fonts folder." };
  }
  return { kind: "folder", xbe, maps, fonts };
}

/** Bytes as people read them: 1.2 GB, 830 MB, 12 KB. */
export function size(n: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1000 && i < units.length - 1) { n /= 1000; i++; }
  return `${i === 0 ? n : n.toFixed(n < 10 ? 1 : 0)} ${units[i]}`;
}
