// Whether the remembered disc last booted (docs/apps/h2-web/web-play.md,
// "A disc that broke"). A disc whose boot broke is not started by itself
// again: the game's address lands in the room, whose menu says the last
// boot failed and offers to try it anyway. Pure, so it is tested without
// IndexedDB (web/test/halo2/bootMark.test.ts). remember.ts stores the mark
// with the disc identity for the game to use on the next visit.

/** Which disc a mark is for: its kind and name, and for a disc image its
 * size and time, where the page has read the file. */
export interface DiscId { kind: "iso" | "folder"; name: string; size?: number; modified?: number }

/** A boot that broke: when, and the error's words. */
export interface Broke { at: number; message: string }

/** The last boot of the remembered disc: under way (and, from "Try anyway",
 * the break it had before), or broken. */
export type Boot = { state: "booting"; at: number; was?: Broke } | ({ state: "broke" } & Broke);

/** A remembered disc's record, with its last boot. */
export interface Marked extends DiscId { boot?: Boot }

/** Seconds the game runs past its first picture before its boot counts as
 * fine: past the intro and into the main menu, where a disc that breaks at
 * the start has broken already [by-eye]. Quitting to the dashboard counts too. */
export const FINE_SECONDS = 20;

/** The words for a boot that never reached a verdict: the page closed or
 * reloaded during it, or the tab died. */
export const UNFINISHED = "It didn't finish starting";

/** Characters at most of an error's words in the menu. */
export const REASON_MAX = 120;

/** The same disc: kind and name, and size and time where both records have them. */
export function sameDisc(a: DiscId, b: DiscId): boolean {
  if (a.kind !== b.kind || a.name !== b.name) return false;
  if (a.size !== undefined && b.size !== undefined && a.size !== b.size) return false;
  if (a.modified !== undefined && b.modified !== undefined && a.modified !== b.modified) return false;
  return true;
}

/** The record without its boot. */
function cleared<T extends Marked>(rec: T): T {
  const { boot: _, ...rest } = rec;
  return rest as T;
}

/** A boot of `id` starts: unfinished until it breaks or comes up fine. */
export function started<T extends Marked>(rec: T, id: DiscId, now: number): T {
  if (!sameDisc(rec, id)) return rec;
  const was = rec.boot?.state === "broke" ? { at: rec.boot.at, message: rec.boot.message } : rec.boot?.state === "booting" ? rec.boot.was : undefined;
  return { ...rec, boot: was ? { state: "booting", at: now, was } : { state: "booting", at: now } };
}

/** The boot of `id` broke with `message`. */
export function broke<T extends Marked>(rec: T, id: DiscId, message: string, now: number): T {
  if (!sameDisc(rec, id)) return rec;
  return { ...rec, boot: { state: "broke", at: now, message: message.trim() || "The game stopped" } };
}

/** The boot of `id` came up fine: any mark goes. */
export function fine<T extends Marked>(rec: T, id: DiscId): T {
  return sameDisc(rec, id) && rec.boot ? cleared(rec) : rec;
}

/** The visitor went Back before a verdict: no verdict, so a break from
 * before ("Try anyway") stands and an unfinished boot is forgotten. */
export function abandoned<T extends Marked>(rec: T, id: DiscId): T {
  if (!sameDisc(rec, id) || rec.boot?.state !== "booting") return rec;
  const was = rec.boot.was;
  return was ? { ...rec, boot: { state: "broke", ...was } } : cleared(rec);
}

/** How the remembered disc's last boot failed, or null when it didn't. */
export function lastFailure(rec: Marked | null | undefined): Broke | null {
  const b = rec?.boot;
  if (!b) return null;
  return b.state === "broke" ? { at: b.at, message: b.message } : { at: b.at, message: UNFINISHED };
}

/** Whether opening the game's address may start the remembered disc by itself. */
export function mayStartByItself(rec: Marked | null | undefined): boolean {
  return !!rec && !lastFailure(rec);
}

/** The room's line for a remembered disc whose last boot failed (Home.tsx). */
export function brokeText(name: string, message: string): string {
  return `The last boot of ${name} failed: ${shortReason(message)}. It won't start by itself until you try it again.`;
}

/** An error's words, short: the first line, trimmed, cut at REASON_MAX. */
export function shortReason(message: string, max = REASON_MAX): string {
  const line = message.trim().split("\n")[0]!.trim().replace(/[.\s]+$/, "");
  return line.length <= max ? line : `${line.slice(0, max - 1).trimEnd()}…`;
}
