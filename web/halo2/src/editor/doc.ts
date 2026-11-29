// The web editor's side of the worker: open one map of an opened disc as a
// document and drive it with Studio's agent API methods
// (crates/apps/h2-web/src/api.rs, docs/editor/web-editor.md).

import { ask, type Opened } from "../disc";
import type { MapReport } from "../report";
import type { Row, Status, TagEntry } from "./model";

/** One agent API method on the open map. */
export const call = <T>(method: string, params: Record<string, unknown> = {}) => ask<T>({ op: "doc.call", method, params });

/** Open `map` of `opened` for editing; drops the map open before, and its edits. */
export const openMap = (opened: Opened, map: MapReport) => ask<Status>({ op: "doc.open", ...opened.where(map) });

export const status = () => call<Status>("session.status");

export async function tagList(): Promise<TagEntry[]> {
  return (await call<{ total: number; tags: TagEntry[] }>("tag.list", { limit: 1_000_000 })).tags;
}

export async function fields(tag: string, path: string): Promise<Row[]> {
  return (await call<{ fields: Row[] }>("tag.fields", { tag, path })).fields;
}

export async function elements(tag: string, path: string): Promise<{ index: number; path: string }[]> {
  return (await call<{ count: number; elements: { index: number; path: string }[] }>("tag.elements", { tag, path, limit: 500 })).elements;
}

export const set = (tag: string, path: string, value: unknown) => call<{ path: string; value: unknown }>("tag.set", { tag, path, value });
export const undo = () => call<{ done: boolean }>("doc.undo");
export const redo = () => call<{ done: boolean }>("doc.redo");

/** The open map with its edits, made in the worker. */
export const save = () => ask<{ bytes: number; name: string; blob: Blob }>({ op: "doc.save" });
