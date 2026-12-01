// The agent API's relay for the browser game on the dev server
// (docs/extensions/agent/agent-api.md, "The browser game"). `h2 agent`
// finds games by their sockets in the agents directory
// (agent_proto::discover); a page's game has none of its own, so this gives
// each page that says it is ready a socket there, `browser-<pid>-<n>.sock`,
// and carries every connection's JSON-RPC lines over the page's WebSocket
// (web/src/halo2/agentLink.ts) to the game worker, which hands them to the
// runtime. Vite proxies AGENT_PATH here (vite.config.ts); it runs under Bun
// (`bun run dev`).
//
// The page's messages, JSON text frames:
//   relay -> page: {t:"open",id} {t:"line",id,line} {t:"close",id} {t:"listening",socket}
//   page -> relay: {t:"ready"} {t:"line",id,line} {t:"close",id}

import { chmodSync, lstatSync, mkdirSync, unlinkSync } from "node:fs";
import { createServer, type Server, type Socket } from "node:net";
import { isAbsolute, join } from "node:path";

/** The WebSocket's path on the dev server (and here). */
export const AGENT_PATH = "/__h2/agent";

/** Longest request line a client may send (the native server's, 1 MiB). */
const MAX_LINE = 1 << 20;

export type RelayToPage =
  | { t: "open"; id: number }
  | { t: "line"; id: number; line: string }
  | { t: "close"; id: number }
  | { t: "listening"; socket: string };
export type PageToRelay = { t: "ready" } | { t: "line"; id: number; line: string } | { t: "close"; id: number };

/** Where games publish their sockets: `agent_proto::discover::dir()`, under
 * `host_dirs::cache_dir` (Apple `~/Library/Caches/h2recomp`, XDG
 * `$XDG_CACHE_HOME/h2recomp` or `~/.cache/h2recomp`). Null where there is
 * no home to put it in, or on Windows (no Unix sockets from here). */
export function agentsDir(env: Record<string, string | undefined> = process.env, os: string = process.platform): string | null {
  const home = env.HOME && isAbsolute(env.HOME) ? env.HOME : null;
  if (os === "win32") return null;
  if (os === "darwin") return home && join(home, "Library/Caches/h2recomp/agents");
  const xdg = env.XDG_CACHE_HOME && isAbsolute(env.XDG_CACHE_HOME) ? env.XDG_CACHE_HOME : home && join(home, ".cache");
  return xdg && join(xdg, "h2recomp", "agents");
}

/** A page's origin the relay takes: none (a tool), or a loopback host. */
export function loopbackOrigin(origin: string | null): boolean {
  if (!origin) return true;
  try {
    return ["localhost", "127.0.0.1", "[::1]"].includes(new URL(origin).hostname);
  } catch {
    return false;
  }
}

export interface RelayOptions {
  /** The WebSocket's port on 127.0.0.1 (0: any). */
  port: number;
  /** The agents directory (default `agentsDir()`). */
  dir?: string;
  log?: (text: string) => void;
}

export interface AgentRelay {
  /** The port it listens on. */
  port: number;
  /** The sockets of the pages ready now. */
  sockets(): string[];
  stop(): void;
}

interface PageWs {
  send(text: string): unknown;
  close(): void;
}

/** One page: its socket, once ready, and its clients by id. */
class Page {
  server: Server | null = null;
  socket: string | null = null;
  readonly clients = new Map<number, Socket>();
  next = 0;
  constructor(readonly ws: PageWs, readonly n: number) {}

  send(m: RelayToPage) {
    this.ws.send(JSON.stringify(m));
  }

  /** The page's game booted with the agent: its socket in `dir`. */
  listen(dir: string, log: (text: string) => void) {
    if (this.server) return;
    mkdirSync(dir, { recursive: true, mode: 0o700 });
    chmodSync(dir, 0o700);
    const path = join(dir, `browser-${process.pid}-${this.n}.sock`);
    removeSocket(path);
    const server = createServer((sock) => this.accept(sock));
    server.on("error", (e) => log(`agent relay: ${path}: ${e.message}`));
    server.listen(path, () => {
      this.socket = path;
      this.send({ t: "listening", socket: path });
      log(`agent relay: the browser game ${this.n} at ${path} (h2 agent --socket ${path})`);
    });
    this.server = server;
  }

  accept(sock: Socket) {
    const id = ++this.next;
    this.clients.set(id, sock);
    this.send({ t: "open", id });
    let held = "";
    sock.setEncoding("utf8");
    sock.on("data", (chunk: string) => {
      held += chunk;
      let nl: number;
      while ((nl = held.indexOf("\n")) >= 0) {
        const line = held.slice(0, nl).replace(/\r$/, "");
        held = held.slice(nl + 1);
        if (line.trim()) this.send({ t: "line", id, line });
      }
      if (held.length > MAX_LINE) sock.destroy();
    });
    const gone = () => {
      if (this.clients.delete(id)) this.send({ t: "close", id });
    };
    sock.on("close", gone);
    sock.on("error", gone);
  }

  /** A message from the page. */
  take(m: PageToRelay, dir: string, log: (text: string) => void) {
    if (m.t === "ready") this.listen(dir, log);
    else if (m.t === "line") this.clients.get(m.id)?.write(`${m.line}\n`);
    else if (m.t === "close") {
      const sock = this.clients.get(m.id);
      this.clients.delete(m.id);
      sock?.end();
    }
  }

  /** The page went: its clients and its socket with it. */
  end() {
    for (const sock of this.clients.values()) sock.destroy();
    this.clients.clear();
    this.server?.close();
    if (this.socket) removeSocket(this.socket);
    this.server = null;
    this.socket = null;
  }
}

/** Removes a socket file at `path` (a page's, or one a killed relay left); never a plain file. */
function removeSocket(path: string) {
  try {
    if (lstatSync(path).isSocket()) unlinkSync(path);
  } catch {
    // Not there.
  }
}

/** Starts the relay: a WebSocket at AGENT_PATH on 127.0.0.1:`port`. */
export function startAgentRelay(o: RelayOptions): AgentRelay {
  const dir = o.dir ?? agentsDir();
  const log = o.log ?? ((text: string) => console.log(text));
  if (!dir) throw new Error("agent relay: no agents directory on this host");
  let pages = 0;
  const open = new Set<Page>();
  const server = Bun.serve<{ page?: Page }>({
    hostname: "127.0.0.1",
    port: o.port,
    fetch(req, srv) {
      const url = new URL(req.url);
      if (url.pathname !== AGENT_PATH) return new Response("not found", { status: 404 });
      if (!loopbackOrigin(req.headers.get("origin"))) return new Response("loopback pages only", { status: 403 });
      return srv.upgrade(req, { data: {} }) ? undefined : new Response("a WebSocket only", { status: 426 });
    },
    websocket: {
      open(ws) {
        const page = new Page(ws, ++pages);
        ws.data.page = page;
        open.add(page);
      },
      message(ws, raw) {
        const page = ws.data.page;
        if (!page || typeof raw !== "string") return;
        let m: PageToRelay;
        try {
          m = JSON.parse(raw) as PageToRelay;
        } catch {
          return;
        }
        page.take(m, dir, log);
      },
      close(ws) {
        const page = ws.data.page;
        if (!page) return;
        page.end();
        open.delete(page);
      },
    },
  });
  return {
    port: server.port ?? o.port,
    sockets: () => [...open].map((p) => p.socket).filter((s): s is string => s !== null),
    stop() {
      for (const page of open) page.end();
      open.clear();
      server.stop(true);
    },
  };
}
