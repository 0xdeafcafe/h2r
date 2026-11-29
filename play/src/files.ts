// What the page was handed, sorted into what it can read: one disc image,
// or a game folder's default.xbe and maps. Pure, so test/files.test.ts
// covers it without a browser.

export interface Named {
  name: string;
  /** The folder picker's path from the chosen folder, "" for a lone file. */
  webkitRelativePath?: string;
}

export type Picked<F extends Named> =
  | { kind: "iso"; image: F }
  | { kind: "folder"; xbe: F | null; maps: F[] }
  | { kind: "none"; why: string };

const lower = (f: Named) => f.name.toLowerCase();
export const pathOf = (f: Named) => f.webkitRelativePath || f.name;
const depth = (f: Named) => pathOf(f).split("/").length;

export function pick<F extends Named>(files: readonly F[]): Picked<F> {
  const images = files.filter((f) => /\.(iso|xiso)$/.test(lower(f)));
  if (images.length > 1) return { kind: "none", why: "Pick one disc image at a time." };
  if (images[0]) return { kind: "iso", image: images[0] };
  // The shallowest default.xbe: a folder may hold a copy in a backup subfolder.
  const xbe = files.filter((f) => lower(f) === "default.xbe").sort((a, b) => depth(a) - depth(b))[0] ?? null;
  const maps = files.filter((f) => lower(f).endsWith(".map")).sort((a, b) => pathOf(a).localeCompare(pathOf(b)));
  if (!xbe && maps.length === 0) {
    return { kind: "none", why: "That has no disc image, no default.xbe and no .map files." };
  }
  return { kind: "folder", xbe, maps };
}

/** Bytes as people read them: 1.2 GB, 830 MB, 12 KB. */
export function size(n: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1000 && i < units.length - 1) { n /= 1000; i++; }
  return `${i === 0 ? n : n.toFixed(n < 10 ? 1 : 0)} ${units[i]}`;
}
