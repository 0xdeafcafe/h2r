// The page's side of the worker: open what the user picked, get a report.

import type { Reply, Request } from "./protocol";
import type { DiscReport, MapReport, Problem, TagRow, XbeReport } from "./report";
import { pathOf, pick } from "./files";

const WASM = `${import.meta.env.BASE_URL}h2-web.wasm`;

let worker: Worker | null = null;
let seq = 0;
const waiting = new Map<number, { ok: (v: unknown) => void; err: (e: Error) => void }>();

export type Ask = Request extends infer R ? (R extends unknown ? Omit<R, "id" | "wasm"> : never) : never;

/** One request to the worker; its `ok` answer, or its error thrown. */
export function ask<T>(q: Ask): Promise<T> {
  if (!worker) {
    worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
    worker.onmessage = (ev: MessageEvent<Reply>) => {
      const w = waiting.get(ev.data.id);
      if (!w) return;
      waiting.delete(ev.data.id);
      if ("error" in ev.data) w.err(new Error(ev.data.error));
      else w.ok(ev.data.ok);
    };
  }
  const id = ++seq;
  return new Promise<T>((ok, err) => {
    waiting.set(id, { ok: ok as (v: unknown) => void, err });
    worker!.postMessage({ ...q, id, wasm: WASM } as Request);
  });
}

/** Where the worker holds a map: a loose map's handle, or a disc image's and the map's path in it. */
export interface Where {
  handle: number;
  inside?: string;
}

/** An opened disc: its report, how to list one map's tags, and where each map is held. */
export interface Opened {
  report: DiscReport;
  tags(map: MapReport): Promise<TagRow[]>;
  where(map: MapReport): Where;
}

type Held<R> = { handle: number; report: R };

export async function open(files: readonly File[]): Promise<Opened> {
  await ask({ op: "forget" });
  const p = pick(files);
  if (p.kind === "none") throw new Error(p.why);
  if (p.kind === "iso") {
    const { handle, report } = await ask<Held<Omit<DiscReport, "source">>>({ op: "iso", file: p.image });
    return {
      report: { ...report, source: "iso" },
      tags: (m) => ask<TagRow[]>({ op: "tags", handle, inside: m.path }),
      where: (m) => ({ handle, inside: m.path }),
    };
  }
  const problems: Problem[] = [];
  let xbe: XbeReport | null = null;
  if (p.xbe) {
    try {
      xbe = (await ask<Held<XbeReport>>({ op: "xbe", file: p.xbe, path: pathOf(p.xbe) })).report;
    } catch (e) {
      problems.push({ path: pathOf(p.xbe), error: (e as Error).message });
    }
  }
  const maps: MapReport[] = [];
  const handles = new Map<string, number>();
  for (const f of p.maps) {
    try {
      const { handle, report } = await ask<Held<MapReport>>({ op: "map", file: f, path: pathOf(f) });
      maps.push(report);
      handles.set(report.path, handle);
    } catch (e) {
      problems.push({ path: pathOf(f), error: (e as Error).message });
    }
  }
  return {
    report: { source: "folder", partition_offset: 0, files: files.length, xbe, maps, problems },
    tags: (m) => ask<TagRow[]>({ op: "tags", handle: handles.get(m.path)! }),
    where: (m) => ({ handle: handles.get(m.path)! }),
  };
}
