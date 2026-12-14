// The game worker's side of the agent API on the dev server
// (docs/extensions/agent/agent-api.md, "The browser game"). On localhost
// only, the worker opens the dev server's relay (web/mock/agentRelay.ts)
// before it boots; when it answers, the game boots with the agent
// (option `agent=1`) and every connection the relay carries goes to the
// runtime (`h2rt_agent_*`, crates/apps/web-runtime/src/services.rs),
// its answers back. Anywhere else, or with no relay, there is no agent.

/** The relay's path on the dev server (web/mock/agentRelay.ts, AGENT_PATH). */
export const AGENT_PATH = "/__h2/agent";

/** How long the relay has to answer before the game boots without it (ms). */
export const AGENT_WAIT_MS = 1500;

/** Hosts a page with the agent may be on: the dev server's. */
const LOOPBACK = ["localhost", "127.0.0.1", "[::1]"];

/** The relay's WebSocket URL for a page at `at`, or null: the agent is the
 * dev server's, so a page anywhere but on this machine never asks for it. */
export function agentUrl(at: { protocol: string; hostname: string; host: string }): string | null {
  if (!LOOPBACK.includes(at.hostname)) return null;
  return `${at.protocol === "https:" ? "wss:" : "ws:"}//${at.host}${AGENT_PATH}`;
}

/** The local relay may request one installed level. The page cannot add
 * arbitrary runtime options through the query string. */
export function bootOptions(options: string, connected: boolean, level?: string): string {
  if (!connected) return options;
  if (level !== undefined && !/^halo[123]\/[a-z0-9_-]+$/i.test(level)) {
    throw new Error("Expected a qualified level such as halo1/a10");
  }
  return [options, "agent=1", level && `level=${level}`].filter(Boolean).join(" ");
}

/** The runtime's agent exports, through the worker's copies in and out. */
export interface AgentRuntime {
  open(id: number): void;
  line(id: number, line: string): void;
  close(id: number): void;
  /** Answers what is due; the records waiting (`web_runtime::agent::encode`). */
  serve(): string;
}

/** What the worker needs of a WebSocket. */
export interface AgentSocket {
  readyState: number;
  send(text: string): void;
  close(): void;
  onopen: ((ev: unknown) => void) | null;
  onerror: ((ev: unknown) => void) | null;
  onclose: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
}

/** One record the runtime wrote: a line for connection `id`, or `line`
 * null for a connection the agent dropped. */
export interface AgentRecord {
  id: number;
  line: string | null;
}

/** `web_runtime::agent::encode`'s records: `<id> <line>` or `<id>`, one a line. */
export function decodeRecords(text: string): AgentRecord[] {
  const out: AgentRecord[] = [];
  for (const row of text.split("\n")) {
    if (!row) continue;
    const space = row.indexOf(" ");
    const id = Number(space < 0 ? row : row.slice(0, space));
    if (!Number.isInteger(id)) continue;
    out.push({ id, line: space < 0 ? null : row.slice(space + 1) });
  }
  return out;
}

/** The relay, open, with what it sent before the runtime could take it;
 * null when it isn't there (or this page is not on localhost). */
export interface AgentLink {
  socket: AgentSocket;
  /** Messages that came before `bind`. */
  early: unknown[];
}

/** Opens the relay at `url` (null: none) and waits up to `ms` for it. */
export function connectAgent(
  url: string | null,
  make: (url: string) => AgentSocket = (u) => new WebSocket(u) as unknown as AgentSocket,
  ms = AGENT_WAIT_MS,
): Promise<AgentLink | null> {
  if (!url) return Promise.resolve(null);
  let socket: AgentSocket;
  try {
    socket = make(url);
  } catch {
    return Promise.resolve(null);
  }
  const link: AgentLink = { socket, early: [] };
  socket.onmessage = (ev) => link.early.push(ev.data);
  return new Promise((resolve) => {
    const done = (ok: boolean) => {
      clearTimeout(timer);
      socket.onopen = socket.onerror = socket.onclose = null;
      if (!ok) {
        socket.onmessage = null;
        try {
          socket.close();
        } catch {
          // Never opened.
        }
      }
      resolve(ok ? link : null);
    };
    const timer = setTimeout(() => done(false), ms);
    socket.onopen = () => done(true);
    socket.onerror = () => done(false);
    socket.onclose = () => done(false);
  });
}

/** The relay bound to the booted runtime: it tells the relay it is ready
 * (the relay then makes its socket), hands each message to the runtime
 * and serves after each; `serve` after each step carries the answers back.
 * A runtime call that throws ends the link. */
export function bindAgent(link: AgentLink, rt: AgentRuntime, log: (text: string) => void): { serve(): void; close(): void } {
  const { socket } = link;
  let live = true;
  const end = (why: string) => {
    if (!live) return;
    live = false;
    socket.onmessage = socket.onclose = socket.onerror = null;
    log(`agent: ${why}`);
    try {
      socket.close();
    } catch {
      // Already closed.
    }
  };
  const serve = () => {
    if (!live) return;
    let text: string;
    try {
      text = rt.serve();
    } catch (e) {
      end(`the runtime's serve failed (${e instanceof Error ? e.message : String(e)})`);
      return;
    }
    for (const r of decodeRecords(text)) {
      socket.send(JSON.stringify(r.line === null ? { t: "close", id: r.id } : { t: "line", id: r.id, line: r.line }));
    }
  };
  const take = (data: unknown) => {
    if (typeof data !== "string") return;
    let m: { t?: string; id?: number; line?: string; socket?: string };
    try {
      m = JSON.parse(data);
    } catch {
      return;
    }
    try {
      if (m.t === "listening") log(`agent: h2 agent finds this game at ${m.socket}`);
      else if (m.t === "open" && typeof m.id === "number") rt.open(m.id);
      else if (m.t === "line" && typeof m.id === "number" && typeof m.line === "string") rt.line(m.id, m.line);
      else if (m.t === "close" && typeof m.id === "number") rt.close(m.id);
      else return;
    } catch (e) {
      end(`the runtime refused a message (${e instanceof Error ? e.message : String(e)})`);
      return;
    }
    serve();
  };
  socket.onmessage = (ev) => take(ev.data);
  socket.onclose = () => end("the dev server's relay closed");
  socket.onerror = () => end("the dev server's relay failed");
  for (const data of link.early.splice(0)) take(data);
  socket.send(JSON.stringify({ t: "ready" }));
  return { serve, close: () => end("closed") };
}
