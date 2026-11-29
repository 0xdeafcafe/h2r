// The web editor's page-side model (docs/editor/web-editor.md): the shapes
// of the answers crates/apps/h2-web/src/api.rs gives, the tag tree, and the
// text a field's input holds turned into the value `tag.set` takes. Pure,
// so test/editor.test.ts covers it without a browser.

export type Access = "edit" | { read_only: string } | { none: string };

/** A `tag.list` entry. */
export interface TagEntry {
  id: string;
  group: string;
  name: string;
  size: number;
  access: Access;
  edited: boolean;
}

/** A `tag.fields` row. */
export interface Row {
  name: string;
  label: string;
  offset: number;
  type: string;
  size: number;
  value: unknown;
  file_value: unknown;
  edited: boolean;
  named: boolean;
  section: string;
  description: string | null;
  unit: string | null;
  editable: boolean;
  read_only: string | null;
  path: string;
  choices?: { value: number; name: string }[];
  bits?: { bit: number; name: string }[];
  groups?: string[];
  count?: number;
}

/** `session.status`. */
export interface Status {
  map: string | null;
  scenario: string | null;
  tags: number;
  edited: number;
  patches: number;
  bytes: number;
  can_undo: boolean;
  can_redo: boolean;
}

/** A folder of the tag tree: its subfolders and tags, each sorted by name. */
export interface Folder {
  name: string;
  path: string;
  folders: Folder[];
  tags: TagEntry[];
}

/** The tags by the folders of their paths (`objects\weapons\rifle`). */
export function tree(tags: readonly TagEntry[]): Folder {
  const root: Folder = { name: "", path: "", folders: [], tags: [] };
  const index = new Map<string, Folder>([["", root]]);
  for (const t of tags) {
    const parts = t.name.split("\\");
    let at = root;
    for (const part of parts.slice(0, -1)) {
      const path = at.path ? `${at.path}\\${part}` : part;
      let next = index.get(path);
      if (!next) {
        next = { name: part, path, folders: [], tags: [] };
        index.set(path, next);
        at.folders.push(next);
      }
      at = next;
    }
    at.tags.push(t);
  }
  const sort = (f: Folder) => {
    f.folders.sort((a, b) => a.name.localeCompare(b.name));
    f.tags.sort((a, b) => leaf(a).localeCompare(leaf(b)) || a.group.localeCompare(b.group));
    f.folders.forEach(sort);
  };
  sort(root);
  return root;
}

/** The last part of a tag's path. */
export const leaf = (t: TagEntry) => t.name.split("\\").pop() ?? t.name;

/** The tags a filter names: words of the path, or a group alone (`bitm`). */
export function filter(tags: readonly TagEntry[], query: string): TagEntry[] {
  const q = query.trim().toLowerCase();
  if (!q) return [...tags];
  return tags.filter((t) => t.group.toLowerCase() === q || q.split(/\s+/).every((w) => `${t.group}:${t.name}`.toLowerCase().includes(w)));
}

/** A tag's text for `tag` params and references: `group:name`. */
export const tagText = (t: TagEntry) => `${t.group}:${t.name}`;

/** Why a tag has no fields, or is shown only; null when it is written. */
export function accessNote(a: Access): string | null {
  if (a === "edit") return null;
  return "read_only" in a ? a.read_only : a.none;
}

/** What a field's text input shows for its value. */
export function shown(value: unknown): string {
  if (value === null || value === undefined) return "";
  if (Array.isArray(value)) return value.map(shown).join(", ");
  return String(value);
}

export type Parsed = { ok: unknown } | { error: string };

function number(text: string): number | null {
  const t = text.trim();
  if (!t) return null;
  const n = Number(t);
  return Number.isFinite(n) ? n : null;
}

/**
 * The value `tag.set` takes for `text` typed into `row`'s input, in the
 * forms tag.fields shows: numbers or a comma-separated list of them, a
 * reference's `group:name` (empty clears it), a string ID's text, data as
 * hex. Enums and flags have their own controls.
 */
export function parse(row: Row, text: string): Parsed {
  if (row.groups) return { ok: text.trim() ? text.trim() : null };
  if (row.type === "string id") return { ok: text };
  if (row.type === "data") {
    const hex = text.replace(/\s+/g, "");
    return /^([0-9a-fA-F]{2})*$/.test(hex) ? { ok: hex.toLowerCase() } : { error: "hex bytes, two digits each" };
  }
  if (Array.isArray(row.value)) {
    const parts = text.split(/[,\s]+/).filter(Boolean);
    const nums = parts.map(number);
    if (nums.length !== row.value.length || nums.some((n) => n === null)) {
      return { error: `${row.value.length} numbers, separated by commas` };
    }
    return { ok: nums };
  }
  const n = number(text);
  return n === null ? { error: "a number" } : { ok: n };
}

/** A flag field's value with the flag `name` switched. */
export function toggle(value: unknown, name: string): string[] {
  const on = Array.isArray(value) ? value.map(String) : [];
  return on.includes(name) ? on.filter((n) => n !== name) : [...on, name];
}

/** The crumbs of an element path: `parts[1].bones[0]` gives each element on the way. */
export function crumbs(path: string): { label: string; path: string }[] {
  if (!path) return [];
  const steps = path.split(".");
  return steps.map((label, i) => ({ label, path: steps.slice(0, i + 1).join(".") }));
}

/** The file name a saved copy downloads as: the map's own, marked as edited. */
export function savedName(name: string): string {
  const base = name.replace(/\.map$/i, "").replace(/[^A-Za-z0-9._-]+/g, "_") || "map";
  return `${base}.edited.map`;
}
