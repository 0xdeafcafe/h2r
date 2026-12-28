"use strict";

const root = document.getElementById("rules");
const maxTextBytes = 256 * 1024;
let epoch = 0;
let failed = false;

function post(type, fields = {}) {
  window.ipc.postMessage(JSON.stringify({ type, epoch, ...fields }));
}

function fail(reason) {
  if (failed) return;
  failed = true;
  post("failure", { reason: String(reason).slice(0, 256) });
}

require(["vs/editor-CG9c2pE-", "vs/toggleHighContrast-CmI6H2gJ"], (monaco) => {
  let editor;
  let model;
  let layoutRequest;
  let fontsReady = false;
  let composing = false;
  let pendingSaves = 0;
  let lastVersion = 0;
  let lastViewport;
  let viewportTimer = 0;
  const encoder = new TextEncoder();

  function mirror() {
    const version = model.getVersionId();
    if (version === lastVersion) return;
    if (model.getValueLength() > maxTextBytes) return fail("Spike model exceeds 256 KiB");
    const text = model.getValue();
    if (encoder.encode(text).length > maxTextBytes) return fail("Spike model exceeds 256 KiB");
    post("changed", { version, text });
    lastVersion = version;
  }

  function viewport() {
    viewportTimer = 0;
    if (!editor || failed) return;
    const ranges = editor.getVisibleRanges();
    if (!ranges.length) return;
    const lineHeight = editor.getOption(monaco.editor.EditorOption.lineHeight);
    const top = editor.getScrollTop();
    let first = ranges[0].startLineNumber;
    // getVisibleRanges starts at the first *fully* visible row.
    if (first > 1 && editor.getTopForLineNumber(first) > top) first--;
    const last = model.getLineCount();
    const geometry = {
      first_line: first,
      first_line_top: editor.getTopForLineNumber(first) - top,
      scroll_left: editor.getScrollLeft(),
      line_height: lineHeight,
      content_left: editor.getLayoutInfo().contentLeft,
      folded: editor.getTopForLineNumber(last) - editor.getTopForLineNumber(1) < (last - 1) * lineHeight,
    };
    const key = JSON.stringify(geometry);
    if (key !== lastViewport) {
      lastViewport = key;
      post("viewport", geometry);
    }
  }

  function scheduleViewport() {
    if (!viewportTimer) viewportTimer = setTimeout(viewport, 0);
  }

  function layout() {
    if (!layoutRequest || !fontsReady || failed) return;
    const { width, height, generation } = layoutRequest;
    // A native resize and WebKit's viewport resize can arrive on different turns.
    // Wait for the DOM to measure the requested size before releasing the painter.
    if (root.clientWidth !== width || root.clientHeight !== height) return;
    editor.layout({ width, height });
    editor.render(true);
    const actual = editor.getLayoutInfo();
    if (actual.width !== width || actual.height !== height) return;
    layoutRequest = undefined;
    viewport();
    post("ready", { generation, width: actual.width, height: actual.height });
  }

  function flushSaves() {
    if (composing || !pendingSaves || failed) return;
    mirror();
    while (pendingSaves && !failed) {
      pendingSaves--;
      post("saved", { version: lastVersion });
    }
  }

  function appearance(light) {
    document.documentElement.dataset.theme = light ? "light" : "dark";
    return light ? "studio-rules-light" : "studio-rules";
  }

  function attach(text, light) {
    monaco.editor.defineTheme("studio-rules-light", {
      base: "vs", inherit: true, rules: [],
      colors: { "editor.background": "#ffffff", "editor.foreground": "#0b0c0e",
        "editor.selectionBackground": "#bddffc", "editorLineNumber.foreground": "#41444a" },
    });
    monaco.editor.defineTheme("studio-rules", {
      base: "vs-dark", inherit: true, rules: [],
      colors: { "editor.background": "#34312e", "editor.foreground": "#f0ebe3" },
    });
    model = monaco.editor.createModel(text, "plaintext", monaco.Uri.parse("inmemory://spike/sample.rules"));
    editor = monaco.editor.create(root, {
      model, theme: appearance(light), ariaLabel: "Disposable Rules script",
      fontFamily: "Menlo, monospace", fontSize: 12, lineHeight: 16,
      minimap: { enabled: true }, folding: true, foldingStrategy: "indentation",
      wordWrap: "off", multiCursorModifier: "alt", multiCursorPaste: "spread",
      automaticLayout: false, scrollBeyondLastLine: false, stickyScroll: { enabled: false },
      links: false, wordBasedSuggestions: "off", quickSuggestions: false,
      suggestOnTriggerCharacters: false, occurrencesHighlight: "off",
      colorDecorators: false, codeLens: false, lightbulb: { enabled: "off" },
      unicodeHighlight: { nonBasicASCII: false, ambiguousCharacters: false, invisibleCharacters: false },
      pasteAs: { enabled: false }, dropIntoEditor: { enabled: false }, dragAndDrop: false,
    });
    model.onDidChangeContent(mirror);
    editor.onDidScrollChange(scheduleViewport);
    editor.onDidChangeHiddenAreas(scheduleViewport);
    editor.onDidFocusEditorWidget(() => post("focus", { focused: true }));
    editor.onDidBlurEditorWidget(() => post("focus", { focused: false }));
    editor.onDidCompositionStart(() => {
      composing = true;
      post("composition", { active: true });
    });
    editor.onDidCompositionEnd(() => {
      composing = false;
      post("composition", { active: false });
      // Allow WebKit's final input event to update the model first.
      setTimeout(flushSaves, 0);
    });
    new ResizeObserver(layout).observe(root);
    window.addEventListener("resize", layout);
    mirror();
    document.fonts.load('12px codicon').then(() => document.fonts.ready).then(() => {
      fontsReady = true;
      layout();
    }).catch(fail);
  }

  window.rulesSpike = (message) => {
    if (failed) return;
    try {
      if (message.type === "attach" && !model) {
        epoch = message.epoch;
        attach(message.text, message.light);
        return;
      }
      if (!editor || message.epoch !== epoch) return;
      if (message.type === "theme") {
        monaco.editor.setTheme(appearance(message.light));
      } else if (message.type === "layout") {
        layoutRequest = message;
        layout();
      } else if (message.type === "command") {
        switch (message.action) {
          case "save": pendingSaves++; flushSaves(); break;
          case "undo": case "redo": editor.trigger("studio", message.action, null); break;
          case "find": editor.trigger("studio", "actions.find", null); break;
          case "focus": editor.focus(); break;
        }
      }
    } catch (error) {
      fail(error);
    }
  };
  window.ipc.postMessage(JSON.stringify({ type: "boot" }));
}, fail);
