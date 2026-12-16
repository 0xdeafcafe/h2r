// Game types on Live (docs/live/live-server/api/live-api-rules.md, "Game
// types"; docs/formats/rules/rules-presets.md): a game type is one `.rules`
// file whose named `preset` blocks are its variants. Here: the answers read
// defensively, the calls with their token scope, the rules a preset's name
// and about keep (for instant feedback; the server's check holds them
// again), the file name a preset's `.h2variant` downloads as, option values
// coerced to what the script declares, and the one edit the web makes to a
// source: writing, replacing or removing a preset block
// (`rules::preset::render` and `splice`, in TypeScript).

import { ApiError, requireOk } from "../api/http";
import type { LocalAccount } from "../state/account";
import { issueToken } from "../admin/token";
import { statsPath } from "../routes";
import { CONTENT_WRITE, type ScriptOption } from "./rules";

/** A preset's name and about, UTF-16 units (`rules::preset`). */
export const PRESET_NAME_MAX = 31;
export const PRESET_ABOUT_MAX = 150;
/** The most presets one game type holds. */
export const MAX_PRESETS = 32;
/** A preset file's extension. */
export const VARIANT_EXT = ".h2variant";

export type Visibility = "public" | "unlisted";

/** One game type in `GET /v1/game-types?author=`. */
export interface GameTypeSummary {
  /** 64 hex: the IR's SHA-256. Presets are not in the IR. */
  hash: string;
  name: string;
  version: number;
  /** The author's xuid, 16 hex. */
  author: string;
  gamertag: string;
  saved_at: string;
  position: number;
  /** Its presets' names, in the file's order. */
  presets: string[];
  visibility: Visibility;
}

export interface PresetSetting { label: string; value: string }
/** One preset as `GET /v1/game-types/{hash}` lists it: its variant. */
export interface PresetVariant {
  name: string;
  description: string;
  /** The record's settings in words. */
  settings: PresetSetting[];
  /** "/v1/game-types/{hash}/presets/{name}/h2variant". */
  bundle_url: string;
}

/** `GET /v1/game-types/{hash}`. */
export interface GameType extends GameTypeSummary {
  source: string;
  modules: Record<string, string>;
  /** Where its variants may play, by the script policy: "custom", "hopper", "ranked". */
  eligible: string[];
  variants: PresetVariant[];
}

/** The `.h2variant` file, format 2. */
export interface H2Variant {
  format: "h2recomp-game-variant";
  version: 2;
  name: string;
  description: string;
  author?: { xuid: string; gamertag: string };
  game_type: string;
  engine: number;
  record_hex: string;
  script?: { name: string; hash: string; ir_b64: string; source?: string };
}

/** `POST /v1/game-types/h2variant`'s answer. */
export interface PresetFile { id: string; file_name: string; bundle: H2Variant }

/** `POST /v1/game-types`'s answer: `created` for a new game type (201),
 *  `saved` false when nothing changed (the same file, or another
 *  author's hash). */
export interface Published { created: boolean; saved: boolean; script: GameTypeSummary | null }

export type OptionValue = number | boolean | string;
export type OptionValues = Record<string, OptionValue>;

const obj = (v: unknown): Record<string, unknown> => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const str = (v: unknown): string => (typeof v === "string" ? v : "");
const num = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) ? v : 0);
const strs = (v: unknown): string[] => arr(v).filter((x): x is string => typeof x === "string");
const HASH = /^[0-9a-f]{64}$/;

// ---------- links ----------

/** A game type's page. */
export const gameTypeHref = (hash: string): string => statsPath(`/game-types/${encodeURIComponent(hash)}`);
/** The workbench with a game type open read-only. */
export const scriptHref = (hash: string): string => `${statsPath("/rules")}?script=${encodeURIComponent(hash)}`;

/** `GET /v1/game-types/{hash}/presets/{name}/h2variant`: a preset's file,
 *  derived from its game type on each read. */
export function presetFileUrl(api: string, hash: string, preset: string): string {
  return `${api}/game-types/${encodeURIComponent(hash)}/presets/${encodeURIComponent(preset)}/h2variant`;
}

/** An absolute link to a preset's file: `bundle_url` is a path on the
 *  server (`base` has no trailing slash). */
export function bundleHref(base: string, bundleUrl: string): string {
  if (/^https?:\/\//.test(bundleUrl)) return bundleUrl;
  return `${base}${bundleUrl.startsWith("/") ? "" : "/"}${bundleUrl}`;
}

// ---------- names ----------

const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;
const SURROGATE = /[\ud800-\udfff]/;
const RESERVED_GLYPHS = /[\ue405-\ue407]/;

/** What is wrong with a preset's name, or null (`rules::preset::check_name`):
 *  1 to 31 characters (UTF-16 units), no space at either end, no control
 *  characters, no `|`, nothing above U+FFFF, none of the game's glyphs
 *  U+E405 to U+E407, and none of `taken` in any case. */
export function presetNameProblem(name: string, taken: readonly string[] = []): string | null {
  if (name.length === 0) return "give it a name";
  if (name.length > PRESET_NAME_MAX) return `a name is at most ${PRESET_NAME_MAX} characters`;
  if (name.trim() !== name) return "a name can't start or end with a space";
  if (CONTROL.test(name)) return "a name can't hold control characters";
  if (name.includes("|")) return "a name can't hold |";
  if (SURROGATE.test(name)) return "a name can't hold emoji or other characters above U+FFFF";
  if (RESERVED_GLYPHS.test(name)) return "a name can't hold the game's button glyphs";
  const lower = name.toLowerCase();
  const same = taken.find((t) => t.toLowerCase() === lower);
  if (same !== undefined) return `the script has a preset named "${same}" already`;
  return null;
}

/** What is wrong with a preset's about, or null: at most 150 characters
 *  (UTF-16 units), no control characters or line breaks, no `|`. */
export function aboutProblem(text: string): string | null {
  if (text.length > PRESET_ABOUT_MAX) return `an about is at most ${PRESET_ABOUT_MAX} characters`;
  if (CONTROL.test(text)) return "an about can't hold control characters or line breaks";
  if (text.includes("|")) return "an about can't hold |";
  if (RESERVED_GLYPHS.test(text)) return "an about can't hold the game's button glyphs";
  if (SURROGATE.test(text)) return "an about can't hold emoji or other characters above U+FFFF";
  return null;
}

/** The file a preset downloads as: its name with the characters file
 *  systems refuse replaced by `_`, and `.h2variant`. */
export function variantFileName(name: string): string {
  const safe = name
    .replace(/[\u0000-\u001f\u007f-\u009f<>:"/\\|?*]/g, "_")
    .trim()
    .replace(/[. ]+$/, "")
    .replace(/^\.+/, "");
  return `${safe || "game variant"}${VARIANT_EXT}`;
}

// ---------- options ----------

/** One option's value made what the script declares: an int whole and in
 *  its range, a bool a bool, an enum one of its value names. Anything it
 *  can't read is the option's default. */
export function coerceOption(o: ScriptOption, raw: unknown): OptionValue {
  switch (o.kind) {
    case "bool":
      if (typeof raw === "boolean") return raw;
      if (raw === "true" || raw === 1 || raw === "1") return true;
      if (raw === "false" || raw === 0 || raw === "0") return false;
      return o.default === true;
    case "enum": {
      if (typeof raw === "string" && o.values.includes(raw)) return raw;
      if (typeof raw === "number" && Number.isInteger(raw) && raw >= 0 && raw < o.values.length) return o.values[raw]!;
      return typeof o.default === "string" && o.values.includes(o.default) ? o.default : (o.values[0] ?? "");
    }
    case "int": {
      const n = typeof raw === "number" ? raw : typeof raw === "string" && raw.trim() !== "" ? Number(raw) : Number.NaN;
      const dflt = typeof o.default === "number" ? o.default : o.lo;
      if (!Number.isFinite(n)) return dflt;
      const lo = Math.min(o.lo, o.hi), hi = Math.max(o.lo, o.hi);
      return Math.min(hi, Math.max(lo, Math.round(n)));
    }
  }
}

/** Every declared option's value, from what was typed (missing ones get
 *  their default); names the script doesn't declare are dropped. */
export function coerceOptions(declared: ScriptOption[], raw: Record<string, unknown>): OptionValues {
  const out: OptionValues = {};
  for (const o of declared) out[o.name] = coerceOption(o, raw[o.name]);
  return out;
}

/** Each declared option at its default. */
export const defaultOptions = (declared: ScriptOption[]): OptionValues => coerceOptions(declared, {});

/** The compiler ends a time option's label so (`lang::check::SECONDS_SUFFIX`). */
const SECONDS_SUFFIX = " (seconds)";

/** An option's value as a script writes it (`rules::preset::option_source`):
 *  `true`, an enum's value name, a time's `10s`, else the number. */
export function optionSource(o: ScriptOption, v: OptionValue): string {
  const c = coerceOption(o, v);
  if (o.kind === "int" && o.label.endsWith(SECONDS_SUFFIX)) return `${c}s`;
  return String(c);
}

// ---------- preset blocks in a source ----------

/** One `preset "Name" { ... }` block: `start` is its `preset` word's
 *  offset, `end` just past its closing brace. */
export interface PresetBlock { name: string; start: number; end: number }

/** A preset as a block writes it: its about and its `name = value` lines. */
export interface PresetText { name: string; about?: string; lines: Array<[name: string, value: string]> }

const IDENT = /[A-Za-z0-9_]/;

/** The preset blocks of `src`, in order; null when the text can't be read
 *  (a string or a brace left open, a stray `}`), so an editor never
 *  rewrites what it can't read. A top-level `preset` word followed by a
 *  string and `{` opens one; comments and strings are skipped. */
export function presetBlocks(src: string): PresetBlock[] | null {
  const out: PresetBlock[] = [];
  let depth = 0;
  let open: { name: string; start: number } | null = null;
  let i = 0;
  /** The string literal at `at` (on its `"`): its text and the offset past it. */
  const readString = (at: number): { text: string; next: number } | null => {
    let s = "";
    let j = at + 1;
    for (;;) {
      const c = src[j];
      if (c === undefined || c === "\n") return null;
      if (c === '"') return { text: s, next: j + 1 };
      if (c === "\\") {
        const e = src[j + 1];
        if (e === '"' || e === "\\") s += e;
        else if (e === "n") s += "\n";
        else return null;
        j += 2;
        continue;
      }
      s += c;
      j++;
    }
  };
  /** Past spaces, line breaks and `//` comments. */
  const skipBlank = (at: number): number => {
    let j = at;
    for (;;) {
      if (j < src.length && /\s/.test(src[j]!)) j++;
      else if (src.startsWith("//", j)) { while (j < src.length && src[j] !== "\n") j++; }
      else return j;
    }
  };
  while (i < src.length) {
    const c = src[i]!;
    if (c === "/" && src[i + 1] === "/") {
      while (i < src.length && src[i] !== "\n") i++;
      continue;
    }
    if (c === '"') {
      const s = readString(i);
      if (!s) return null;
      i = s.next;
      continue;
    }
    if (c === "{") { depth++; i++; continue; }
    if (c === "}") {
      depth--;
      if (depth < 0) return null;
      i++;
      if (depth === 0 && open) { out.push({ name: open.name, start: open.start, end: i }); open = null; }
      continue;
    }
    if (depth === 0 && src.startsWith("preset", i) && (i === 0 || !IDENT.test(src[i - 1]!)) && !IDENT.test(src[i + 6] ?? "")) {
      const q = skipBlank(i + 6);
      if (src[q] === '"') {
        const s = readString(q);
        if (!s) return null;
        const b = skipBlank(s.next);
        if (src[b] === "{") {
          open = { name: s.text, start: i };
          depth = 1;
          i = b + 1;
          continue;
        }
      }
      i += 6;
      continue;
    }
    if (IDENT.test(c)) {
      while (i < src.length && IDENT.test(src[i]!)) i++;
      continue;
    }
    i++;
  }
  return depth === 0 ? out : null;
}

/** The names of the preset blocks of `src`; none when it can't be read. */
export const presetNames = (src: string): string[] => (presetBlocks(src) ?? []).map((b) => b.name);

/** A string literal of `s`: quotes and backslashes escaped. */
function quote(s: string): string {
  return `"${s.replace(/[\\"]/g, (c) => `\\${c}`)}"`;
}

/** The preset as source (`rules::preset::render`): `preset "Name" {`, its
 *  about, its lines, then `}`. */
export function renderPreset(p: PresetText): string {
  let out = `preset ${quote(p.name)} {\n`;
  if (p.about) out += `    about ${quote(p.about)}\n`;
  for (const [name, value] of p.lines) out += `    ${name} = ${value}\n`;
  return out + "}";
}

/** A preset of the script's options: each one set off its default, as the
 *  script writes it, in the order declared. */
export function optionPreset(name: string, about: string, declared: ScriptOption[], values: OptionValues): PresetText {
  const lines: Array<[string, string]> = [];
  for (const o of declared) {
    const v = coerceOption(o, values[o.name]);
    if (v !== coerceOption(o, o.default)) lines.push([o.name, optionSource(o, v)]);
  }
  return { name, ...(about ? { about } : {}), lines };
}

/** `src` with the preset named `name` replaced by `text`, or removed when
 *  `text` is null (with the blank line before it); a name with no block is
 *  added after the last preset, else at the end (`rules::preset::splice`).
 *  Null when the source can't be read. */
export function splicePreset(src: string, name: string, text: string | null): string | null {
  const blocks = presetBlocks(src);
  if (!blocks) return null;
  const found = blocks.find((b) => b.name === name);
  if (found) {
    if (text !== null) return src.slice(0, found.start) + text + src.slice(found.end);
    let head = src.slice(0, found.start).replace(/[ \t]+$/, "");
    if (head.endsWith("\n")) head = head.slice(0, -1);
    if (head.endsWith("\n")) head = head.slice(0, -1);
    const tail = src.slice(found.end);
    return head + (head ? tail : tail.replace(/^\n+/, ""));
  }
  if (text === null) return src;
  const last = blocks[blocks.length - 1];
  const at = last ? last.end : src.trimEnd().length;
  const tail = src.slice(at);
  return `${src.slice(0, at)}\n\n${text}${tail || "\n"}`;
}

// ---------- reading answers ----------

function summaryOf(s: Record<string, unknown>): GameTypeSummary {
  return {
    hash: str(s.hash), name: str(s.name) || "Untitled", version: num(s.version), author: str(s.author), gamertag: str(s.gamertag),
    saved_at: str(s.saved_at), position: num(s.position), presets: strs(s.presets), visibility: s.visibility === "unlisted" ? "unlisted" : "public",
  };
}

export function parseSummary(body: unknown): GameTypeSummary | null {
  const s = obj(body);
  return HASH.test(str(s.hash)) ? summaryOf(s) : null;
}

/** `GET /v1/game-types?author=`: newest first, as the server sends them. */
export function parseSummaries(body: unknown): GameTypeSummary[] {
  return arr(obj(body).items).map(parseSummary).filter((s): s is GameTypeSummary => s !== null);
}

const readSetting = (v: unknown): PresetSetting | null => {
  const s = obj(v);
  return typeof s.label === "string" ? { label: s.label, value: typeof s.value === "string" ? s.value : String(s.value ?? "") } : null;
};

export function parseGameType(body: unknown): GameType | null {
  const s = obj(body);
  if (!HASH.test(str(s.hash)) || typeof s.source !== "string") return null;
  const summary = summaryOf(s);
  const modules: Record<string, string> = {};
  for (const [k, v] of Object.entries(obj(s.modules))) if (typeof v === "string") modules[k] = v;
  const variants = arr(s.variants).map(obj).filter((v) => typeof v.name === "string" && v.name).map((v): PresetVariant => ({
    name: str(v.name),
    description: str(v.description),
    settings: arr(v.settings).map(readSetting).filter((x): x is PresetSetting => x !== null),
    bundle_url: str(v.bundle_url) || `/v1/game-types/${summary.hash}/presets/${encodeURIComponent(str(v.name))}/h2variant`,
  }));
  // A server that lists the names alone still gets a variant for each.
  for (const name of summary.presets) {
    if (!variants.some((v) => v.name === name)) variants.push({ name, description: "", settings: [], bundle_url: `/v1/game-types/${summary.hash}/presets/${encodeURIComponent(name)}/h2variant` });
  }
  return { ...summary, source: s.source, modules, eligible: strs(s.eligible), variants };
}

/** Whether a value looks like a format 2 `.h2variant`. */
export function isBundle(v: unknown): v is H2Variant {
  const b = obj(v);
  return b.format === "h2recomp-game-variant" && b.version === 2 && typeof b.name === "string" && typeof b.record_hex === "string" && typeof b.engine === "number";
}

export function parsePresetFile(body: unknown): PresetFile {
  const b = obj(body);
  const bundle = b.bundle;
  if (!isBundle(bundle)) throw new Error("the server sent an unreadable variant file");
  return { id: str(b.id), file_name: str(b.file_name) || variantFileName(bundle.name), bundle };
}

// ---------- the file ----------

/** A bundle as the file's text. */
export const bundleText = (bundle: H2Variant): string => JSON.stringify(bundle, null, 2) + "\n";

/** Saves a bundle as a file through a Blob link. */
export function downloadBundle(bundle: H2Variant, fileName: string, doc: Pick<Document, "createElement"> = document): void {
  const url = URL.createObjectURL(new Blob([bundleText(bundle)], { type: "application/json" }));
  const a = doc.createElement("a");
  a.href = url;
  a.download = fileName;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

// ---------- the API ----------

const readJson = async (r: Response): Promise<unknown> => (await requireOk(r)).json();
const getJson = (fetchFn: typeof fetch, url: string, bearer?: string | null) =>
  fetchFn(url, { headers: { accept: "application/json", ...(bearer ? { authorization: `Bearer ${bearer}` } : {}) } });
const postJson = (fetchFn: typeof fetch, url: string, body: unknown, headers: Record<string, string> = {}) =>
  fetchFn(url, { method: "POST", headers: { accept: "application/json", "content-type": "application/json", ...headers }, body: JSON.stringify(body) });
const writer = async (me: LocalAccount, aud: string) => ({ authorization: `Bearer ${await issueToken(me, aud, CONTENT_WRITE)}` });

/** `GET /v1/game-types?author=` (a gamertag or xuid): the public ones, and
 *  the unlisted ones too when `bearer` is the author's `read` token. */
export async function fetchGameTypes(api: string, author: string, bearer: string | null = null, fetchFn: typeof fetch = fetch): Promise<GameTypeSummary[]> {
  return parseSummaries(await readJson(await getJson(fetchFn, `${api}/game-types?author=${encodeURIComponent(author)}`, bearer)));
}

/** `GET /v1/game-types/{hash}`; an ApiError 404 when unknown or deleted. */
export async function fetchGameType(api: string, hash: string, fetchFn: typeof fetch = fetch): Promise<GameType> {
  const g = parseGameType(await readJson(await getJson(fetchFn, `${api}/game-types/${encodeURIComponent(hash)}`)));
  if (!g) throw new Error("the server sent an unreadable game type");
  return g;
}

export interface PublishRequest { source: string; modules?: Record<string, string>; visibility: Visibility }

/** `POST /v1/game-types`: publishes a game type that verifies, its presets
 *  with it. Its author publishing it again with other presets or another
 *  visibility saves that; anyone else's publish of the hash keeps the first. */
export async function publishGameType(api: string, aud: string, me: LocalAccount, req: PublishRequest, fetchFn: typeof fetch = fetch): Promise<Published> {
  const body = { source: req.source, ...(req.modules && Object.keys(req.modules).length ? { modules: req.modules } : {}), visibility: req.visibility };
  const r = await requireOk(await postJson(fetchFn, `${api}/game-types`, body, await writer(me, aud)));
  const b = obj(await r.json());
  return { created: r.status === 201, saved: b.saved === true, script: parseSummary(b.script) };
}

/** `DELETE /v1/game-types/{hash}`, by its author (or an admin). */
export async function deleteGameType(api: string, aud: string, me: LocalAccount, hash: string, fetchFn: typeof fetch = fetch): Promise<void> {
  const r = await fetchFn(`${api}/game-types/${encodeURIComponent(hash)}`, { method: "DELETE", headers: { accept: "application/json", ...(await writer(me, aud)) } });
  const b = obj(await readJson(r));
  if (b.ok !== true) throw new ApiError(r.status, "invalid", "the server didn't delete it");
}

export interface PresetFileRequest { source: string; modules?: Record<string, string>; preset?: string }

/** `POST /v1/game-types/h2variant`: a preset's `.h2variant` (or the
 *  script's own variant with no `preset`) of a source that isn't
 *  published. No token, so it works signed out; rate-limited (429). */
export async function makePresetFile(api: string, req: PresetFileRequest, fetchFn: typeof fetch = fetch): Promise<PresetFile> {
  const body = { source: req.source, ...(req.modules && Object.keys(req.modules).length ? { modules: req.modules } : {}), ...(req.preset !== undefined ? { preset: req.preset } : {}) };
  return parsePresetFile(await readJson(await postJson(fetchFn, `${api}/game-types/h2variant`, body)));
}

/** Whether an error is the server's 404. */
export const notFound = (e: unknown): boolean => e instanceof ApiError && e.status === 404;
