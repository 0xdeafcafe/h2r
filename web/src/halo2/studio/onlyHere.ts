// Keeps the code of somebody else inside this site. The library that finds a
// person in a picture sends counts of its use to Google
// (https://www.npmjs.com/package/@mediapipe/tasks-vision, "Privacy Notice").
// A picture of a person is in the same worker, so nothing in it may speak to
// any other address (docs/apps/studio-web/web-editor.md, "A person in front of
// the camera").

/** What of a worker sends: enough of its scope to keep it here. */
type Speaks = { fetch(input: URL | RequestInfo, init?: RequestInit): Promise<Response>; navigator: object };

/** Whether `url`, as code of `base` names it, is a file of `base`'s own site,
 * or bytes that are in this tab already. */
export function isHere(url: string, base: string): boolean {
  try {
    const at = new URL(url, base);
    return at.protocol === "data:" || at.protocol === "blob:" || at.origin === new URL(base).origin;
  } catch {
    return false;
  }
}

/** From here on `scope` reads from the site at `base` and sends to nobody.
 * Call it before the library is read. */
export function onlyHere(scope: Speaks, base: string) {
  const own = scope.fetch.bind(scope);
  const refuse = (what: string) => new TypeError(`${what} leaves this site, which nothing here may do`);
  const none = function refused() {
    throw refuse("A connection");
  };
  const set = (on: object, name: string, value: unknown) => Object.defineProperty(on, name, { value, configurable: false, writable: false });
  set(scope, "fetch", async (from: RequestInfo | URL, how?: RequestInit) => {
    const url = from instanceof Request ? from.url : String(from);
    const method = (how?.method ?? (from instanceof Request ? from.method : "GET")).toUpperCase();
    if (!isHere(url, base) || method !== "GET") throw refuse(url);
    return own(from, how);
  });
  for (const name of ["XMLHttpRequest", "WebSocket", "EventSource", "WebTransport"]) set(scope, name, none);
  set(scope.navigator, "sendBeacon", () => false);
}
