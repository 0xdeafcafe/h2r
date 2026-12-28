// Take the drawing's measurements and its 2x picture in one Chrome page.
// The only protocol transport is Chrome's private, NUL-delimited CDP pipe.
import { spawn } from "node:child_process";
import { constants } from "node:fs";
import { access, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { pathToFileURL } from "node:url";

const chromeCandidates = [
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/Applications/Chromium.app/Contents/MacOS/Chromium",
  ...(process.env.PATH ?? "").split(delimiter)
    .filter(Boolean)
    .flatMap(dir => ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"].map(name => join(dir, name))),
];

async function browserExecutable() {
  for (const candidate of chromeCandidates) {
    try {
      await access(candidate, constants.X_OK);
      return candidate;
    } catch (error) {
      if (!["ENOENT", "EACCES", "ENOTDIR"].includes(error.code)) throw error;
    }
  }
  throw new Error("Install Google Chrome or put Chromium on PATH");
}

const deadline = 15_000;

class Browser {
  constructor(executable, profile) {
    this.pending = new Map();
    this.listeners = new Set();
    this.nextId = 0;
    this.child = spawn(executable, [
      "--headless=new",
      "--disable-gpu",
      "--disable-background-networking",
      "--hide-scrollbars",
      "--allow-file-access-from-files",
      "--no-first-run",
      "--no-default-browser-check",
      "--remote-debugging-pipe",
      `--user-data-dir=${profile}`,
      "about:blank",
    ], { stdio: ["ignore", "ignore", "inherit", "pipe", "pipe"] });
    this.closed = new Promise(resolve => this.child.once("close", resolve));
    this.child.on("error", error => this.fail(error));
    this.child.on("exit", (code, signal) => this.fail(new Error(`Chrome exited (${signal ?? code})`)));
    this.input = this.child.stdio[3];
    this.output = this.child.stdio[4];
    this.input.on("error", error => this.fail(error));
    this.output.on("error", error => this.fail(error));
    this.output.setEncoding("utf8");

    let buffer = "";
    this.output.on("data", chunk => {
      buffer += chunk;
      let start = 0;
      for (let end = buffer.indexOf("\0"); end !== -1; end = buffer.indexOf("\0", start)) {
        try {
          this.receive(JSON.parse(buffer.slice(start, end)));
        } catch (error) {
          this.fail(error);
        }
        start = end + 1;
      }
      buffer = buffer.slice(start);
    });
  }

  fail(error) {
    this.failure ??= error;
    for (const waiter of this.pending.values()) waiter.finish(error);
  }

  receive(message) {
    if (message.id !== undefined) {
      const error = message.error && new Error(message.error.message);
      this.pending.get(message.id)?.finish(error, message.result);
      return;
    }
    for (const listener of this.listeners) listener(message);
  }

  send(method, params = {}, sessionId) {
    if (this.failure) return Promise.reject(this.failure);
    const id = ++this.nextId;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => finish(new Error("timed out")), deadline);
      const finish = (error, value) => {
        clearTimeout(timer);
        this.pending.delete(id);
        if (error) reject(new Error(`${method}: ${error.message}`));
        else resolve(value);
      };
      this.pending.set(id, { finish });
      this.input.write(JSON.stringify({ id, method, params, sessionId }) + "\0");
    });
  }

  async stop() {
    // Let Chrome reap its renderers and flush its profile. EOF is also a
    // shutdown signal for the pipe if CDP is unable to answer Browser.close.
    this.send("Browser.close").catch(() => {});
    this.input.end();
    const force = setTimeout(() => this.child.kill("SIGKILL"), 2000);
    try {
      await this.closed;
    } finally {
      clearTimeout(force);
    }
  }
}

async function navigate(browser, session, url) {
  const send = (method, params) => browser.send(method, params, session);
  const loaded = new Set();
  let onLoad = () => {};
  const listener = event => {
    if (event.sessionId !== session || event.method !== "Page.lifecycleEvent") return;
    if (event.params.name !== "load") return;
    loaded.add(event.params.loaderId);
    onLoad(event.params.loaderId);
  };
  browser.listeners.add(listener);
  try {
    const { errorText, loaderId } = await send("Page.navigate", { url });
    if (errorText) throw new Error(errorText);
    if (!loaderId) throw new Error("Chrome did not begin a document load");
    if (loaded.has(loaderId)) return;
    await new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(new Error("drawing did not load")), deadline);
      onLoad = id => {
        if (id !== loaderId) return;
        clearTimeout(timeout);
        resolve();
      };
    });
  } finally {
    browser.listeners.delete(listener);
  }
}

// DOMSnapshot supplies Chromium's laid-out text fragments (including pseudo
// elements and wrapping), element boxes and the computed CSS at those boxes.
const styles = [
  "visibility", "opacity", "overflow-x", "overflow-y",
  "font-family", "font-size", "font-weight", "color", "fill", "stroke",
  "background-color", "background-image", "padding-right",
  ...["top", "right", "bottom", "left"].flatMap(side =>
    ["style", "width", "color"].map(property => `border-${side}-${property}`)),
  "outline-style", "outline-width", "outline-color", "box-shadow",
];

const classRoles = new Map([
  ["title", "title"], ["menu", "menu"], ["bar", "toolbar"], ["status", "status"],
  ["pn", "pane"], ["pb", "pane-body"], ["pl", "toolbar"],
  ["tabs", "tab-strip"], ["tab", "tab"], ["ft", "tab-strip"],
  ["pt", "band"], ["sec", "band"], ["hdr", "band"], ["nh", "band"], ["dtop", "band"],
  ["v", "field"], ["sr", "field"], ["ck", "checkbox"], ["b", "button"], ["t", "tool"],
  ["seg", "segmented"], ["rw", "list-row"], ["hz", "list-row"],
  ["f", "form-row"], ["fm", "form-row"], ["fs", "form-group"],
  ["form", "form-group"], ["lv", "form-group"], ["dlg", "dialog"],
  ["pop", "popup"], ["mi", "menu-item"], ["view", "picture"], ["th", "picture"],
  ["strip", "tool-strip"], ["auto", "tab-strip"],
  ["big", "heading"], ["st1", "heading"],
]);

function px(value) {
  return Number.parseFloat(value) || 0;
}

function rgba(value) {
  if (!value) return undefined;
  const rgb = /^rgba?\((.+)\)$/.exec(value);
  const srgb = /^color\(srgb (.+)\)$/.exec(value);
  const channel = (part, scale) => {
    const n = px(part);
    return Math.max(0, Math.min(255, Math.round(part.endsWith("%") ? n * 255 / 100 : n * scale)));
  };
  const parts = (rgb ?? srgb)?.[1].split(/[\s,/]+/);
  if (!parts || parts.length < 3) return undefined;
  const ink = parts.slice(0, 3).map(part => channel(part, srgb ? 255 : 1));
  ink.push(parts[3] !== undefined ? channel(parts[3], 255) : 255);
  return ink;
}

function rect([x, y, w, h]) {
  return [x, y, x + w, y + h];
}

function clip(rectangle, box, x = true, y = true) {
  const [l, t, r, b] = rectangle;
  const part = [
    x ? Math.max(l, box[0]) : l,
    y ? Math.max(t, box[1]) : t,
    x ? Math.min(r, box[2]) : r,
    y ? Math.min(b, box[3]) : b,
  ];
  return part[0] < part[2] && part[1] < part[3] ? part : undefined;
}

function union(a, b) {
  return [
    Math.min(a[0], b[0]), Math.min(a[1], b[1]),
    Math.max(a[2], b[2]), Math.max(a[3], b[3]),
  ];
}

const tidy = words => words.replace(/\s+/gu, " ").trim();

function measure(snapshot, viewport) {
  const { strings } = snapshot;
  const { nodes, layout, textBoxes } = snapshot.documents[0];
  const [left, top, right, bottom] = viewport;
  const size = [right - left, bottom - top];
  const string = index => strings[index] ?? "";
  const styleAt = (index, key) => string(layout.styles[index]?.[styles.indexOf(key)]);
  const names = nodes.nodeName.map(name => string(name).toLowerCase());
  const parents = nodes.parentIndex;
  const children = names.map(() => []);
  const classes = names.map((_, n) => {
    const attrs = nodes.attributes[n];
    if (!attrs) return [];
    for (let index = 0; index < attrs.length; index += 2) {
      if (string(attrs[index]) === "class") return tidy(string(attrs[index + 1])).split(" ");
    }
    return [];
  });
  for (const [node, parent] of parents.entries()) {
    if (parent >= 0) children[parent].push(node);
  }
  const has = (n, name) => classes[n]?.includes(name);
  const ancestors = function* (node) {
    while (node >= 0) {
      yield node;
      node = parents[node];
    }
  };
  const closest = (node, predicate) => {
    for (const n of ancestors(node)) if (predicate(n)) return n;
  };
  const boxesByNode = [];
  const firstLayout = [];
  const rawBox = layout.bounds.map(rect);
  for (const [index, node] of layout.nodeIndex.entries()) {
    firstLayout[node] ??= index;
    boxesByNode[node] = boxesByNode[node] ? union(boxesByNode[node], rawBox[index]) : rawBox[index];
  }
  const prop = (n, key) => styleAt(firstLayout[n], key);
  const roles = names.map((name, n) => {
    for (const cls of classes[n]) {
      const role = classRoles.get(cls);
      if (role) return cls === "rw" && has(n, "hd") ? "band" : role;
    }
    if (/^h[1-6]$/.test(name)) return "heading";
    if (name === "tr") return children[n].some(child => names[child] === "th") ? "band" : "list-row";
    if (["input", "select", "textarea"].includes(name)) return "field";
    if (name === "button") return "button";
    if (["img", "video", "canvas"].includes(name)) return "picture";
    if (name === "svg") return "icon";
    if (name === "rect" && closest(n, a => names[a] === "svg") !== undefined) return "icon";
    return "box";
  });

  function visible(rectangle, node, text = false) {
    const visibility = prop(node, "visibility") || prop(parents[node], "visibility");
    if (visibility === "hidden" || visibility === "collapse") return undefined;
    let result = clip(rectangle, viewport);
    for (const n of ancestors(text ? node : parents[node])) {
      if (!result || prop(n, "opacity") === "0") return undefined;
      const clipsX = ["clip", "hidden", "auto", "scroll"].includes(prop(n, "overflow-x"));
      const clipsY = ["clip", "hidden", "auto", "scroll"].includes(prop(n, "overflow-y"));
      if ((clipsX || clipsY) && boxesByNode[n]) result = clip(result, boxesByNode[n], clipsX, clipsY);
    }
    return result;
  }

  const elements = children.map(entries => entries.filter(n => nodes.nodeType[n] === 1));
  const descendants = function* (n) {
    for (const child of elements[n]) {
      yield child;
      yield* descendants(child);
    }
  };
  const wordsAt = (n, ignoreNotes = false) => {
    if (nodes.nodeType[n] === 3) return string(nodes.nodeValue[n]);
    if (["svg", "script", "style"].includes(names[n]) || (ignoreNotes && has(n, "n"))) return "";
    return children[n].map(child => wordsAt(child, ignoreNotes)).join("");
  };
  const textRole = node => {
    for (const n of ancestors(node)) {
      if (has(n, "l") && closest(n, a => roles[a] === "form-row") !== undefined) return "form-label";
      if (has(n, "n") && closest(n, a => roles[a] === "list-row") !== undefined) return "list-note";
      if (roles[n] === "field" && closest(n, a => roles[a] === "form-row") !== undefined) return "form-value";
      if (roles[n] === "list-row") return "list-name";
      if (roles[n] !== "box") return roles[n];
    }
    return "text";
  };

  function background(node) {
    for (const n of ancestors(node)) {
      const fill = rgba(prop(n, "background-color"));
      if (fill?.[3]) return fill;
      // A gradient or picture obscures its ancestors' solid backgrounds.
      if (prop(n, "background-image")?.includes("(")) return undefined;
    }
  }

  const text = [];
  const menuRuns = new Map();
  const firstRowText = new Map();
  for (const [i, index] of textBoxes.layoutIndex.entries()) {
    const node = layout.nodeIndex[index];
    const raw = string(layout.text[index]);
    const start = textBoxes.start[i];
    const words = tidy(raw.slice(start, start + textBoxes.length[i]));
    const bounds = visible(rect(textBoxes.bounds[i]), node, true);
    if (!words || !bounds) continue;
    const css = key => styleAt(index, key) || prop(parents[node], key);
    const ink = rgba(css(names[node] === "#text" && ["text", "tspan"].includes(names[parents[node]]) ? "fill" : "color"));
    const fontSize = px(css("font-size"));
    if (!ink || !fontSize) continue;
    const opacity = layout.textColorOpacities?.[index];
    if (Number.isFinite(opacity)) ink[3] = Math.round(255 * opacity);
    if (!ink[3]) continue;
    const role = textRole(node);
    if (role === "list-name") {
      const row = closest(node, n => roles[n] === "list-row");
      if (!firstRowText.has(row)) firstRowText.set(row, bounds[0]);
    }
    const fontWeight = css("font-weight");
    const run = {
      text: words, rect: bounds, family: css("font-family"), size: fontSize,
      weight: px(fontWeight) || (fontWeight === "bold" ? 700 : 400), ink, role,
      background: rgba(string(layout.blendedBackgroundColors?.[index])) ?? background(node),
    };
    // Menu mnemonics split the first letter into a separate inline element.
    // They are one caption for parity with Studio's single text run.
    if (role === "menu") {
      const entry = closest(node, n => roles[parents[n]] === "menu");
      if (entry !== undefined && names[entry] === "span") {
        const first = menuRuns.get(entry);
        if (first) {
          first.rect = union(first.rect, bounds);
          continue;
        }
        run.text = tidy(wordsAt(entry));
        menuRuns.set(entry, run);
      }
    }
    text.push(run);
  }

  const boxes = [];
  const structures = [];
  const prevRow = new Map();
  for (const [n, role] of roles.entries()) {
    if (nodes.nodeType[n] !== 1) continue;
    const raw = boxesByNode[n];
    const bounds = raw && visible(raw, n);
    if (!bounds || prop(n, "opacity") === "0") continue;
    const css = key => prop(n, key);
    const svgRect = names[n] === "rect" && role === "icon";
    let fill = rgba(css(svgRect ? "fill" : "background-color"));
    if (!fill?.[3]) fill = undefined;
    let fillEnd;
    const image = css("background-image");
    const gradient = image.includes("gradient(") ? image : undefined;
    // The usual kit wash is a CSS linear gradient downwards. Keep the
    // computed CSS for other gradients and report their kind in the data.
    if (gradient?.startsWith("linear-gradient(")) {
      const parts = gradient.match(/rgba?\([^)]+\)|color\(srgb [^)]+\)/g);
      if (parts?.length === 2 && /^linear-gradient\((?:to bottom, |180deg, )?(?:rgb|color)/.test(gradient)) {
        [fill, fillEnd] = parts.map(rgba);
      }
    }
    const borders = ["top", "right", "bottom", "left"].flatMap(side => {
      const kind = css(`border-${side}-style`);
      const width = px(css(`border-${side}-width`));
      const colour = rgba(css(`border-${side}-color`));
      return width && colour?.[3] && kind !== "none" && kind !== "hidden" ? [{ side, width, colour }] : [];
    });
    const outline = css("outline-style") !== "none" && px(css("outline-width")) > 0
      ? rgba(css("outline-color"))
      : undefined;
    const line = svgRect ? rgba(css("stroke")) : borders[0]?.colour ?? outline;
    const shadow = css("box-shadow");
    if (role !== "box" || fill || line || (image && image !== "none") || (shadow && shadow !== "none")) {
      boxes.push({ rect: bounds, role, fill, fill_end: fillEnd, line, gradient, borders });
    }
    if (!["list-row", "form-row", "form-group", "band", "field"].includes(role)) continue;

    const metrics = {};
    let label;
    const visibleChild = child => {
      const box = boxesByNode[child];
      return box && visible(box, child);
    };
    const [left, top, right, bottom] = raw;
    const neighbourBand = node => {
      const siblings = elements[parents[node]] ?? [];
      for (let i = siblings.indexOf(node) - 1; i >= 0; --i) {
        const sibling = siblings[i];
        if (roles[sibling] === "band") return tidy(wordsAt(sibling, true));
      }
    };
    const group = (() => {
      for (const parent of ancestors(n)) {
        const caption = neighbourBand(parent);
        if (caption) return caption;
        const pane = roles[parent] === "pane" && elements[parent].find(child => roles[child] === "band");
        if (pane) return tidy(wordsAt(pane, true));
      }
    })();
    switch (role) {
      case "list-row": {
        const cells = elements[n].filter(visibleChild);
        const name = [...descendants(n)].find(child => has(child, "el") && visibleChild(child))
          ?? cells.find(child => ["td", "th"].includes(names[child]));
        label = tidy(wordsAt(name ?? n, true));
        const first = cells[0];
        const second = cells[1];
        const hasArrow = has(first, "ar") || (names[first] === "svg" && names[second] === "svg");
        const icon = hasArrow ? second : ["svg", "img"].includes(names[first]) || has(n, "hz") ? first : undefined;
        if (hasArrow) metrics.arrow_inset = boxesByNode[first][0] - left;
        if (icon !== undefined) metrics.icon_inset = boxesByNode[icon][0] - left;
        const nameX = boxesByNode[name]?.[0] ?? firstRowText.get(n);
        if (nameX !== undefined) metrics.name_inset = nameX - left;
        // The layout reserves this inset even on a row with an empty
        // value column. Its name can end anywhere before that column.
        metrics.right_gap = px(css("padding-right"));
        if (names[n] === "tr" && cells.length) {
          metrics.right_gap = right - boxesByNode[cells.at(-1)][2] + px(prop(cells.at(-1), "padding-right"));
        }
        break;
      }
      case "form-row": {
        const name = elements[n].find(child => has(child, "l") && visibleChild(child));
        const field = [...descendants(n)].find(child =>
          ["field", "checkbox", "segmented", "button"].includes(roles[child]) && visibleChild(child));
        label = name === undefined ? undefined : tidy(wordsAt(name));
        const labelRect = boxesByNode[name];
        const fieldRect = boxesByNode[field];
        if (labelRect) metrics.label_width = labelRect[2] - labelRect[0];
        if (fieldRect) {
          metrics.field_height = fieldRect[3] - fieldRect[1];
          metrics.field_width = fieldRect[2] - fieldRect[0];
          metrics.right_gap = right - fieldRect[2];
          if (labelRect) metrics.field_gap = fieldRect[0] - labelRect[2];
        }
        break;
      }
      case "form-group": {
        const rows = [...descendants(n)]
          .filter(child => roles[child] === "form-row" && boxesByNode[child])
          .map(child => boxesByNode[child]);
        if (!rows.length) continue;
        metrics.before_gap = Math.min(...rows.map(row => row[1])) - top;
        metrics.after_gap = bottom - Math.max(...rows.map(row => row[3]));
        metrics.left_gap = Math.min(...rows.map(row => row[0])) - left;
        label = group;
        break;
      }
      case "band":
      case "field":
        label = tidy(wordsAt(n, role === "band"));
        break;
      default:
        continue;
    }
    if (role === "list-row" || role === "form-row") {
      const key = `${role}:${parents[n]}`;
      const previous = prevRow.get(key);
      if (previous !== undefined && top > previous) metrics.row_pitch = top - previous;
      prevRow.set(key, top);
    }
    structures.push({ role, rect: bounds, label, group, metrics });
  }
  // The drawing's selected CSS rows are a state contract, independent
  // of whether the recipe later manages to reproduce them in Studio.
  const shown = (n) => boxesByNode[n] && visible(boxesByNode[n], n);
  const tabs = [];
  const panes = [];
  const popups = [];
  const popupBounds = [];
  let menuBounds = null;
  let lights = false;
  let menu = null;
  let game = null;
  let options = null;
  let selection = null;
  let focused_pane = null;
  for (const [n, role] of roles.entries()) {
    if (!shown(n)) continue;
    if (has(n, "lights")) lights = true;
    if (role === "popup" || role === "dialog") {
      popups.push(tidy(wordsAt(n)).slice(0, 60));
      if (role === "popup") popupBounds.push(shown(n));
    }
    if (has(n, "tabs")) {
      for (const tab of elements[n].filter(child => roles[child] === "tab" && shown(child))) {
        const label = tidy(wordsAt(tab));
        tabs.push({ title: label.replace(/\s*\*$/, ""), front: has(tab, "o"), dirty: label.endsWith("*") });
      }
    }
    if (role === "pane") {
      const header = elements[n].find(child => has(child, "pt") && shown(child));
      if (header !== undefined) {
        const title = tidy(wordsAt(header, true));
        panes.push({ title, rect: shown(n) });
        if (has(header, "o")) focused_pane = title;
      }
    }
    if (role === "menu") {
      menuBounds = shown(n);
      options = has(n, "alt");
      const active = elements[n].find(child => has(child, "o") && shown(child));
      if (active !== undefined) menu = tidy(wordsAt(active));
    }
    if (role === "status") {
      const status = tidy(wordsAt(n));
      game = "none";
      if (has(n, "play")) game = "playing";
      else if (/Game running\b/i.test(status)) game = "running";
      if (/\b\d+ selected\b/i.test(status)) selection = { kind: "placement" };
    }
  }
  // Some drawings show the menu popup but leave the bar's button
  // unhighlighted. A popup anchored directly under that bar is still open.
  if (!menu && menuBounds) {
    const [barLeft, , barRight, barBottom] = menuBounds;
    if (popupBounds.some(([x, y]) => x >= barLeft && x < barRight && Math.abs(y - barBottom) <= 3)) {
      menu = "menu bar";
    }
  }
  if (selection || panes.some(pane => /^Properties$/i.test(pane.title))) {
    const properties = text.filter(run => ["form-label", "form-value"].includes(run.role));
    if (properties.some(run => /\bVehicle that comes back\b/i.test(run.text))) {
      selection = { kind: "placement", block: "netgame_equipment" };
    }
  }
  for (const item of [...text, ...boxes, ...structures, ...panes]) {
    item.rect = item.rect.map((value, i) => value - (i % 2 ? top : left));
  }
  return { size, text, boxes, structures, state: { tabs, panes, selection, menu, game, focused_pane, lights, popups, options } };
}

async function takeDrawing(browser, { drawing, png, measure: output, size, theme, crop, omissions = [] }) {
  const { targetId } = await browser.send("Target.createTarget", { url: "about:blank" });
  try {
    const { sessionId } = await browser.send("Target.attachToTarget", { targetId, flatten: true });
    const send = (method, params) => browser.send(method, params, sessionId);
    const points = Array.isArray(crop) ? crop : null;
    const [width, height] = points
      ? [Math.max(1440, size[0], points[0] + points[2]), Math.max(900, size[1], points[1] + points[3])]
      : crop?.viewport ?? size;
    await send("Page.enable");
    await send("Page.setLifecycleEventsEnabled", { enabled: true });
    await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
    await send("Emulation.setEmulatedMedia", {
      media: "screen",
      features: [{ name: "prefers-color-scheme", value: theme }],
    });
    await send("Network.enable");
    await send("Network.setBlockedURLs", { urls: ["http://*", "https://*", "ws://*", "wss://*"] });
    await navigate(browser, sessionId, pathToFileURL(drawing).href);
    const ready = await send("Runtime.evaluate", {
      expression: `(async () => {
        if (!document.body || location.protocol !== "file:") throw new Error("Expected a local HTML drawing");
        for (const omission of ${JSON.stringify(omissions)}) {
          if (!omission.selector) continue;
          const targets = document.querySelectorAll(omission.selector);
          if (targets.length !== 1) throw new Error("The omitted " + omission.kind + " must identify exactly one drawing element: " + omission.selector);
          const target = targets[0];
          if (omission.kind === "popup" && !target.matches(".pop, .dlg, [role=menu], [role=dialog]")) {
            throw new Error("The omitted popup selector must identify the popup itself");
          }
          if (omission.outline_only) {
            target.style.setProperty("outline", "none", "important");
          } else {
            target.setAttribute("data-tour-omitted", "");
          }
        }
        const hidden = document.createElement("style");
        hidden.textContent = "[data-tour-omitted], [data-tour-omitted] * { visibility: hidden !important }";
        document.head.append(hidden);
        document.body.getBoundingClientRect();
        await document.fonts.ready;
        await Promise.allSettled([...document.images].filter(img => img.loading !== "lazy").map(img => img.decode()));
        await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        return [innerWidth, innerHeight, devicePixelRatio];
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    if (ready.exceptionDetails) throw new Error(ready.result.description ?? "failed to lay out drawing");
    const [actualWidth, actualHeight, scale] = ready.result.value;
    if (actualWidth !== width || actualHeight !== height || scale !== 2) {
      throw new Error(`Chrome drew ${actualWidth}×${actualHeight} at ${scale}×, expected ${width}×${height} at 2×`);
    }
    const snapshot = await send("DOMSnapshot.captureSnapshot", {
      computedStyles: styles,
      includePaintOrder: true,
      includeBlendedBackgroundColors: true,
      includeTextColorOpacities: true,
    });
    let viewport = [0, 0, width, height];
    let clip;
    if (crop) {
      if (points) {
        const [x, y, w, h] = points;
        viewport = [x, y, x + w, y + h];
      } else {
        const bounds = await send("Runtime.evaluate", {
          expression: `(() => {
            const element = document.querySelectorAll(${JSON.stringify(crop.selector)})[${crop.index}];
            if (!element) throw new Error("Missing drawing crop element");
            const r = element.getBoundingClientRect();
            return [Math.floor(r.left), Math.floor(r.top), Math.ceil(r.right), Math.ceil(r.bottom)];
          })()`,
          returnByValue: true,
        });
        if (bounds.exceptionDetails) throw new Error(bounds.result.description ?? "Could not locate crop");
        viewport = bounds.result.value;
      }
      const [x, y, right, bottom] = viewport;
      if (x < 0 || y < 0 || right <= x || bottom <= y || right - x > 4096 || bottom - y > 4096) {
        throw new Error(`Invalid crop bounds ${viewport.join(", ")}`);
      }
      clip = { x, y, width: right - x, height: bottom - y, scale: 1 };
    }
    const geometry = measure(snapshot, viewport);
    const { data } = await send("Page.captureScreenshot", {
      format: "png",
      fromSurface: true,
      captureBeyondViewport: Boolean(clip),
      clip,
      optimizeForSpeed: true,
    });
    await writeFile(png, Buffer.from(data, "base64"));
    await writeFile(output, JSON.stringify(geometry));
  } finally {
    await browser.send("Target.closeTarget", { targetId }).catch(() => {});
  }
}

async function main() {
  const requests = JSON.parse(await readFile(process.argv[2], "utf8"));
  if (!requests.length) return;
  const executable = await browserExecutable();
  const profile = await mkdtemp(join(tmpdir(), "studio-match-chrome-"));
  const browser = new Browser(executable, profile);
  try {
    for (const request of requests) {
      try {
        await takeDrawing(browser, request);
      } catch (error) {
        await writeFile(request.measure, JSON.stringify({ error: error.message }));
      }
    }
  } finally {
    await browser.stop();
    await rm(profile, { recursive: true, force: true });
  }
}

main().catch(error => {
  console.error(`Studio drawing browser: ${error.message}`);
  process.exitCode = 1;
});
