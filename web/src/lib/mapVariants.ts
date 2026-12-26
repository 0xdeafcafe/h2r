// Forge map variants on Live (docs/live/live-server/api/live-api-rules.md,
// "Map variants"; docs/extensions/forge/forge-map-variants-files.md, "Live"):
// the answers read defensively, what a variant changes in words, the links,
// and the calls with their token scope. Download is not a file: it puts the
// variant in the signed-in account's list, which the game fetches at its
// next sign-in.

import { requireOk } from "../api/http";
import type { LocalAccount } from "../state/account";
import { issueToken } from "../admin/token";
import { statsPath } from "../routes";
import type { PackageLookup } from "./maps";
import { CONTENT_WRITE } from "./rules";

/** One published variant (`live_proto::map_variants::MapVariant`). */
export interface MapVariant {
  /** 64 hex: the document's own SHA-256. */
  id: string;
  /** 64 hex: the map it builds, as a session and a playlist entry name it. */
  map_id: string;
  name: string;
  description: string;
  author: { xuid: string; gamertag: string };
  /** The base map's file stem (`lockout`). */
  base_map: string;
  /** The SHA-256 of the base map it was made on. */
  base: string;
  /** What it adds by kind, and its edits: `{"weapons": 3}`. */
  counts: Record<string, number>;
  created: string;
  /** A path on the server, or null without a preview picture. */
  preview_url: string | null;
  /** Kept for a lobby's members, and in no list but its author's own. */
  unlisted: boolean;
}

const obj = (v: unknown): Record<string, unknown> => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {});
const str = (v: unknown): string => (typeof v === "string" ? v : "");
const HASH = /^[0-9a-f]{64}$/;

// ---------- reading answers ----------

export function parseMapVariant(body: unknown): MapVariant | null {
  const v = obj(body), author = obj(v.author);
  if (!HASH.test(str(v.id)) || !HASH.test(str(v.map_id)) || !str(v.base_map)) return null;
  const counts: Record<string, number> = {};
  for (const [kind, n] of Object.entries(obj(v.counts))) if (typeof n === "number" && Number.isInteger(n) && n > 0) counts[kind] = n;
  return {
    id: str(v.id), map_id: str(v.map_id), name: str(v.name) || "Untitled", description: str(v.description),
    author: { xuid: str(author.xuid), gamertag: str(author.gamertag) },
    base_map: str(v.base_map), base: str(v.base), counts, created: str(v.created),
    preview_url: str(v.preview_url) || null, unlisted: v.unlisted === true,
  };
}

/** A list's variants, in the order the server sends them. */
export function parseMapVariants(body: unknown): MapVariant[] {
  const items = obj(body).items;
  return (Array.isArray(items) ? items : []).map(parseMapVariant).filter((v): v is MapVariant => v !== null);
}

/** What `GET /v1/map-variants/by-map/{map_id}` answered, as the lookup of
 *  that map_id: 404 when no variant builds it, 410 when it was deleted. */
export function variantLookup(status: number, body: unknown): PackageLookup {
  if (status === 404) return { state: "unknown" };
  if (status === 410) return { state: "gone" };
  const variant = status >= 200 && status < 300 ? parseMapVariant(body) : null;
  return variant ? { state: "variant", variant } : { state: "error" };
}

// ---------- words and links ----------

/** Every map's variants. */
export const mapVariantsHref = (): string => statsPath("/map-variants");
/** A map's page: its variants. */
export const mapHref = (map: string): string => statsPath(`/maps/${encodeURIComponent(map.toLowerCase())}`);
/** A variant's page. */
export const mapVariantHref = (id: string): string => statsPath(`/map-variants/${encodeURIComponent(id)}`);

/** The kinds the document counts that aren't objects it adds. */
const EDITS: Readonly<Record<string, string>> = { "entry edits": "Edits to the map's objects", "forge edits": "Forge settings" };
const sentence = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);

/** What a variant changes, one row a kind: the objects it adds by name,
 *  then its edits. */
export function changeRows(counts: Readonly<Record<string, number>>): Array<{ label: string; count: number }> {
  const row = ([kind, count]: [string, number]) => ({ label: EDITS[kind] ?? sentence(kind), count });
  const all = Object.entries(counts).sort(([a], [b]) => a.localeCompare(b));
  return [...all.filter(([k]) => !(k in EDITS)).map(row), ...all.filter(([k]) => k in EDITS).map(row)];
}

/** The same on one line: "3 objects added, 2 edits". */
export function changesText(counts: Readonly<Record<string, number>>): string {
  let added = 0, edits = 0;
  for (const [kind, n] of Object.entries(counts)) if (kind in EDITS) edits += n; else added += n;
  const parts = [
    added ? `${added} ${added === 1 ? "object" : "objects"} added` : "",
    edits ? `${edits} ${edits === 1 ? "edit" : "edits"}` : "",
  ].filter(Boolean);
  return parts.length ? parts.join(", ") : "No changes to the map";
}

// ---------- the API ----------

const getJson = async (fetchFn: typeof fetch, url: string): Promise<unknown> =>
  (await requireOk(await fetchFn(url, { headers: { accept: "application/json" } }))).json();

/** `GET /v1/map-variants`: the listed variants, newest first, of one map
 *  by its file stem or of every map. */
export async function fetchMapVariants(api: string, map: string | null, fetchFn: typeof fetch = fetch): Promise<MapVariant[]> {
  return parseMapVariants(await getJson(fetchFn, `${api}/map-variants${map ? `?map=${encodeURIComponent(map)}` : ""}`));
}

/** `GET /v1/map-variants/{id}`; an ApiError 404 when unknown or deleted. */
export async function fetchMapVariant(api: string, id: string, fetchFn: typeof fetch = fetch): Promise<MapVariant> {
  const v = parseMapVariant(await getJson(fetchFn, `${api}/map-variants/${encodeURIComponent(id)}`));
  if (!v) throw new Error("the server sent an unreadable map variant");
  return v;
}

/** `GET /v1/accounts/{who}/map-variants`: an account's list, what the game
 *  fetches at sign-in: its own variants and the ones it downloaded. Its
 *  unlisted ones too when `bearer` is its own `read` token. */
export async function fetchMapVariantList(api: string, who: string, bearer: string | null, fetchFn: typeof fetch = fetch): Promise<MapVariant[]> {
  const headers: Record<string, string> = { accept: "application/json", ...(bearer ? { authorization: `Bearer ${bearer}` } : {}) };
  return parseMapVariants(await (await requireOk(await fetchFn(`${api}/accounts/${encodeURIComponent(who)}/map-variants`, { headers }))).json());
}

const write = async (fetchFn: typeof fetch, method: "PUT" | "DELETE", url: string, aud: string, me: LocalAccount): Promise<void> => {
  const authorization = `Bearer ${await issueToken(me, aud, CONTENT_WRITE)}`;
  await requireOk(await fetchFn(url, { method, headers: { accept: "application/json", authorization } }));
};

/** Download, or take it out again: `PUT` or `DELETE
 *  /v1/map-variants/{id}/saved`, the signed-in account's own list. */
export const keepMapVariant = (api: string, aud: string, me: LocalAccount, id: string, keep: boolean, fetchFn: typeof fetch = fetch): Promise<void> =>
  write(fetchFn, keep ? "PUT" : "DELETE", `${api}/map-variants/${encodeURIComponent(id)}/saved`, aud, me);

/** `DELETE /v1/map-variants/{id}`, by its author (or an admin). */
export const deleteMapVariant = (api: string, aud: string, me: LocalAccount, id: string, fetchFn: typeof fetch = fetch): Promise<void> =>
  write(fetchFn, "DELETE", `${api}/map-variants/${encodeURIComponent(id)}`, aud, me);
