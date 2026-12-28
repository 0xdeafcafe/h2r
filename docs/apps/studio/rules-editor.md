# Rules editor: Monaco in Studio

Status: Slice 1 is an opt-in macOS window spike awaiting the four owner checks below. Studio ships the native single-script editor by default. The multi-document editor and scoped agent edits are proposed.
Code: `crates/apps/studio/src/ui/screens/game_type/` (the [Game types](design/game-types.md) screen; `web.rs` is the trial), `app/rules_edit.rs` (buffer), `api/game_script.rs` (ordinary socket), `main.rs` (window), `crates/apps/h2-tools/src/rules_lsp.rs` (server). Implementation proofs are in [Slices](#slices).
Switch: Studio Cargo feature `rules-web` (native macOS, off by default).

```text
 Slayer+ *   hill.rules                           native document tabs
+----------------------------------------------+-------------------------+
| New… Save  Auto|In place  Reload in game  (o)| Agent                   |
+----------------------------------------------+                         |
|  1  rules "Slayer+" 1                        | Changes                 |
|  2  type slayer                              | Slayer+   +4 -1  [Undo] |
|  3  on kill(victim, killer) {                |                         |
|  4      ...                                  | Needs you               |
|  5  }                Monaco · one WKWebView  | Restart the round?      |
+----------------------------------------------+ [Allow once] [Deny]     |
| Problems · Check · Settings and Quick Options|                         |
+----------------------------------------------+-------------------------+
| In game: reloaded in place at tick 5321                                |
+------------------------------------------------------------------------+
```

One embedded WKWebView edits `.rules`. Rust owns files, checks, game actions and the agent socket. Dear ImGui draws the rest of Studio. This is Studio's one web-view exception.

## How it works

| Part | Existing entry point | Design |
|---|---|---|
| Document | `App.rules: RulesEditor`, `app/shell.rs::Doc::Rules` | `RulesDocs` holds one id per open script, saved baseline, version, path, conflicts and reload result. Native tabs select the document. |
| Text | `ui/screens/game_type/text.rs::editor` overlays coloured spans on a multiline input. `ui/screens/script/text.rs` edits scenario HaloScript. | One Monaco editor switches models, saving selections, folds and scroll per tab. The Rules toolbar keeps New, Open, exports, outside editors, Format and In game. HaloScript keeps its own tab. |
| Problems and Check | `RulesEditor::refresh` calls `ide::semantic_tokens`, `ide::diagnostics` and `workbench::check` on changed text. | Native Problems, fixes, Check, settings and Quick Options work offline. Group analysis by document version, coalesce typing off the UI thread and discard obsolete results. A problem click reveals its range in Monaco. |
| Language | VS Code and Zed launch the same stdio server from `crates/tools/rules-editors/vscode/src/extension.ts` and `crates/tools/rules-editors/zed/src/lib.rs`. | Monarch supplies immediate lexical colour. Map the VS Code grammar fixture to token classes and the painter's theme to Monaco colours. Enable semantic highlighting and map the server's full-token legend over the lexical colours. |
| Actions | `api/game_script.rs`, `app/doc_save.rs`, the play link | Owner and agent use the same versioned edits, checks and reload results. Rust attaches the actor and checks its authority before each effect. |

### The web view in the window

```text
Win::draw      acquire → ImGui frame (reserve rect, draw painter, collect overlaps)
                        → final placement/visibility → submit and present Metal
AppKit          winit NSView ── WKWebView child, own paint and hit testing
Runner          IPC / child I/O → bounded queues → event-loop wake → drain between frames
```

`main.rs::Win::new` creates an `Arc<winit::window::Window>`, a wgpu surface with FIFO presentation and a Dear ImGui winit platform using `HiDpiMode::Default`. The crate uses winit 0.30, wgpu 30 and Dear ImGui 0.23. Docking is configured in `lib.rs::context`; window events and the API pump are in `main.rs::Runner`.

| Operation | Contract on macOS |
|---|---|
| Attach | Create once, lazily on the main thread after the window and surface exist. With wry 0.58.2 use `WebViewBuilder::new()…build_as_child(win.window.as_ref())`. It accepts `&W` implementing raw-window-handle 0.6's `HasWindowHandle`; wry obtains the AppKit view and calls `addSubview`. Keep the parent alive until the child drops. [Builder](https://docs.rs/wry/0.58.2/wry/struct.WebViewBuilder.html#method.build_as_child) · [WK implementation](https://docs.rs/crate/wry/0.58.2/source/src/wkwebview/mod.rs) |
| Place | Reserve a fixed, non-scrolling item. Subtract the main ImGui viewport origin from its edges to get window-content coordinates. Pass a top-left logical `wry::Rect`; round edges inward to whole points and derive the size from those edges. Wry converts to the parent's flipped or unflipped coordinates. Keep framebuffer scale out of the logical rectangle. Invalidate placement on scale changes. One `set_bounds` per changed rectangle. |
| Reveal | Start with `with_visible(false)` and `with_focused(false)`. Match the page CSS and native background. Reveal only when the current model, font and layout are ready at the target bounds. Monaco lays out on a size change. Keep the model alive while hidden. A failed page shows the painter, Retry and the outside-editor actions. |
| Overlap | Draw the native painter underneath the slot in the host draw list. Record the host window id and slot for this frame. Intersect with the host clip, then collect higher windows from final display order and explicit screen rects for foreground draws (including the drop overlay in `ui/interact.rs`). A draw-command clip rect alone cannot identify covered pixels. Exclude the host and its ancestors. Hide the whole child for partial clipping, an intersecting popup, tooltip or floating window, any modal, a dock/split drag or unknown stacking. Let the native overlay receive input that frame. |
| Painter | Reuse `ui/kit/code.rs::paint` with the last acknowledged text and the page's first visible line and horizontal scroll. Honour the clip and theme. With folds or wrapped lines, use reported visible rows or a neutral background until layout settles. The painter has no caret or edit target. |
| Resize and hide | Hide before invalidating geometry on a live resize, scale change, hidden tab, minimisation or lost surface. Show after a completed, unobstructed frame at the new size. Cache visibility, avoid repeated focus/visibility calls and never recreate the child for a drag. AppKit and FIFO presentation have independent timing. |
| Redraw | Post a wake via the event-loop proxy used by `api::server::set_waker`. Drain IPC beside `Api::pump` in `about_to_wait`; request a redraw for changed native state. Do not block a frame waiting for JS, analysis or the child process. |

### Focus, keys and IME

| Input | Single recipient |
|---|---|
| Click or reveal | A click inside makes the editor the input target. Programmatic reveal uses `WebView::focus()` and Monaco's `editor.focus()`. A click in native UI, a modal or a hidden focused view returns first responder with `focus_parent()`. Showing a tab alone never takes focus. |
| Ownership | Check the key window and whether its first responder belongs to the child, including WebKit descendants. Page focus/composition events annotate that state. Gate input before `WinitPlatform::handle_window_event`, Studio shortcuts and play controls. Keep resize, activation and redraw flowing. Release held keys/buttons, modifiers, ImGui active input and stale hover on handover or app deactivation. |
| Text, dead keys, marked text | WebKit and the active input method own composition, selection and candidate UI. No forwarding of characters from winit. Defer external edits, saves and voluntary model switches until composition commits or cancels, then recheck the version. On forced blur, drain the final model event before another target can act. |
| Cmd+C/X/V/A | In `ui/native_menu/appkit.rs` Studio currently installs `pick:` menu items. While the editor owns focus, direct Edit equivalents to nil-target AppKit `copy:`, `cut:`, `paste:`, `selectAll:`. Restore Studio's targets for native controls. Test keyboard and menu clicks against the system pasteboard. |
| Cmd+Z / Shift+Cmd+Z | One native menu action chooses Monaco Undo/Redo when the child owns focus and Studio history otherwise. Run Monaco's editor action on its active model, once. Restore dirty state from the resulting edit. |
| Cmd+S and other shortcuts | File > Save and Cmd+S use one Studio action bound to the front Rules id and flushed version. Give Command-based Monaco actions such as Find a native equivalent routed to the editor when needed. F2/F12 and completion keys stay local when delivered. Keep system Quit/Hide and IME-reserved keys with macOS. Test each advertised shortcut in slice 1 or before enabling its contribution. |

Wry's macOS child overrides `performKeyEquivalent:` to return false so menu shortcuts propagate. JavaScript delivery of a Command chord is an unsafe assumption. Register each chord in one place and verify its destination across Monaco, the Inspector and a modal. [Wry child key handler](https://docs.rs/crate/wry/0.58.2/source/src/wkwebview/class/wry_web_view.rs)

### One sequencer

```text
no model       RulesDocs sequences edit → commit text and advance revision
attach         freeze external edits → send snapshot → ready(id, epoch, revision)
model live     owner types ───────────────────┐
               agent / fix / disk → apply ────┴→ Monaco → changed → Rust mirror
page lost      retire epoch → reconcile outstanding edits → rehydrate confirmed text
```

| Case | Contract |
|---|---|
| Identity | A document id survives Save As and tab switches. A fresh page/model attachment gets a new epoch. Each text transaction advances a Studio revision once, including undo/redo. Monaco's internal model version, the saved baseline and the LSP version have separate lifetimes. |
| Owner types | The page emits ordered `changed(doc, epoch, base, next, changes)`. Rust checks the contiguous revision, applies atomically and acknowledges. Snapshots carry a digest of the same UTF-8 bytes with the same line endings. A length alone cannot detect an equal-length substitution. |
| Agent edits | `rules.edit {doc, version, edits, request_id, label?}` names one base snapshot. Validate every zero-based UTF-16 range and reject overlapping ranges, split surrogate pairs and out-of-bounds endpoints before applying any edit. Apply disjoint edits from the end. Use one `executeEdits` between undo stops. |
| Owner wins a race | Allow one external apply in flight per doc. The model compares the base immediately before applying. If the owner has typed, return `STALE` after the mirror catches up, with the current version for a fresh read. During composition queue or refuse the offer. Never replay a stale patch against new text. |
| Completion | The matching `changed` commits an apply and settles its parked caller. A no-op acknowledges the existing version. Deduplicate by actor, doc and request id, reject id reuse with a different payload. Rust supplies source and turn from the pending operation. An edit echoed by JS never starts a second edit. |
| Barriers | Save, reload, format, close, tab changes and reads requiring current text flush through the live model. Capture doc, epoch, revision and text as one snapshot. A slow save marks only the written snapshot saved. Typing after it stays dirty. Hiding a model leaves its sequencer in place. |
| Recovery | On a gap or digest mismatch freeze external mutations and ask the live model for text, revision and last applied request id. Its ordered snapshot repairs the mirror, then later changes drain. On timeout return an indeterminate result with the request id. Reconcile or look up that id before retrying. Never switch to a second writer merely because a reply is late. |
| Page loss | A clean detach drains and acknowledges the last edit before handing authority back. Handle WebKit termination with `WebViewBuilderExtDarwin::with_on_web_content_process_terminate_handler`. Invalidate callbacks and pending commands, preserve Rust's last confirmed text and identify uncertain edits. Reopening starts from that snapshot with a visible recovery notice. Unreported keystrokes may be lost. |

For Monaco events whose ranges refer to the same pre-edit text, normalise to descending offsets before constructing sequential LSP changes, or send one whole-text change. Preserve CRLF, emoji and multi-cursor edits in fixtures. Use a digest on resync and save barriers to catch mirror drift.

### Files on disk

| Event | Sequenced result |
|---|---|
| Watch | Extend `RulesEditor::poll_disk` and `Watch` to each file-backed doc. The existing external-editor path polls on a one-second interval. Compare contents against the last saved/seen snapshot, including atomic file replacement. Coalesce Studio's own writes by content. |
| Outside save, clean buffer | Offer the observed text against the observed revision as one labelled disk edit. On acceptance update the baseline and optionally check/reload once. Undo restores the older text as an unsaved edit. On `STALE` re-evaluate the conflict. |
| Outside save, dirty buffer | Identical text acknowledges the saved baseline. Divergent text opens **Keep mine** / **Take the file's** in native UI. Keep pauses write-back until an explicit save. Take uses a versioned undoable edit. Bind the answer to both the buffer revision and disk digest. |
| Delete or read failure | Keep the buffer. A confirmed deletion marks it unsaved and requires an explicit save to recreate. A read/permission error shows the reason and retries without writing. |
| Write-back | **Write edits to the file** retains the external-editor workflow of `sync_out`: after a typing pause it writes the watched working file without game reload. Suppress it during conflict, deletion or a pending apply. Re-read before replacement, report write failures and keep the baseline until success. A separate editor can still write between comparison and replacement. |

### Save, check, reload

```text
Cmd+S / rules.save → flush revision → save to package edit target → check same snapshot
                                                       │
           Reload on save + build + fits + authorisation → queue {ir_b64, mode}
                                                       → game reply → native status
```

| Operation | Meaning |
|---|---|
| Save | `App::save_rules_item` records source in the edit-target package and marks its path saved. Saving source with errors is allowed. With no target the save goes to Unsorted (`scratch`) and nothing asks. Explicit `rules.save {path}` exports a copy and returns `reload: null`; it does not rebind the document. File or package failure prevents reload. |
| Check | Existing `reload_params` calls `rules::build`, which compiles and verifies. For reload use `rules::ship` or `ship_files`, which apply `rules::fits` to enforce the worst-tick budget and encoded IR size. See `ship_refuses_a_script_over_the_budget` in `crates/formats/rules/src/lib.rs`. On refusal show the Check report. **In game** checks the unsaved snapshot. |
| Modules | For a file-backed root, diagnostics and the new Check/reload path use the same permitted sibling files on disk (`ide::diagnostics_with_files`, `rules::build_files`). Freeze dependency bytes for one check/build. Unsaved siblings require a save. On package relocation re-resolve against the new location and report a missing dependency. Pathless drafts have no module directory. |
| Game | Studio sends the encoded verified IR and mode. Serialise sends to the paired game and correlate each reply with the submitted doc, revision, blob hash and pair identity. `rules.reload` answers when queued. Only the game confirms in-place/restarted or refuses with its reason. Late replies cannot mark a newer save live. [Game reload](../../formats/rules/rules-engine-host.md#reloading-a-running-script) |

## The language server link

```text
Monaco provider → typed request(doc, rev, args) → Rust validates + maps URI and id
                ← typed result for same revision ← h2 rules lsp on stdio
RulesDocs       → didOpen / didChange / didClose → publishDiagnostics(doc, version)
```

| Wire contract | Implementation |
|---|---|
| Start | Spawn an argv vector for `h2 rules lsp`. `play::launch::find_h2` checks a supplied path, the configured binary, sibling executable, Cargo bin, PATH and lab cache in that order. Display the resolved executable and negotiated capabilities; a sibling build is not guaranteed. |
| Lifecycle | Rust owns `initialize`, `initialized`, open/change/close, shutdown and exit. Validate UTF-16, incremental sync and each advertised provider before exposing it. The current server neither advertises save sync nor handles `didSave`. Flush changes before queries. On path change close the old URI and open the new one. |
| Documents | The page uses opaque ids/URIs. Rust maps approved file-backed documents to canonical, escaped `file:` URIs for the child. `Server::publish` resolves sibling modules only for file URIs through `studio_link::path_of` and `rules_cmd::module_reader`. Use a synthetic URI for a pathless draft. Apply the same root restriction in the child's module reader, including symlinks. When a saved dependency changes, refresh the root diagnostics even if its own text is unchanged. Translate returned locations, diagnostics and edits back to document ids. |
| Read requests | Allow only these `textDocument/` methods: `completion`, `hover`, `signatureHelp`, `definition`, `references`, `documentHighlight`, `documentSymbol`, `foldingRange`, `semanticTokens/full`. Use advertised completion/signature triggers and token legend. An API hover includes entry status; a capability hover gives its description and grantability (`ide/info.rs`). |
| Edit-producing requests | Allow `prepareRename`, `rename`, `codeAction`, `formatting`, `rangeFormatting`. Accept text edits only for the requested open doc at its captured revision. Filter out command-bearing actions, resource operations and foreign URIs in Rust. Never forward `workspace/executeCommand`, `workspace/applyEdit` or arbitrary JSON-RPC. |
| Conversion | Monaco lines/columns start at 1, LSP lines/characters at 0. Both count UTF-16 code units within the line. Explicitly map enums, snippet insertion, marker severity, related ranges, signature parameter offsets and full semantic-token deltas. Set a distinct marker owner for the server. Keep hover markdown untrusted, HTML disabled and links inert. |
| Replies | Associate request ids with page epoch, child generation, doc and revision. Translate cancellation only for an outstanding request owned by that page; the current server need not act on it. Drop cancelled and stale responses. Accept only expected responses and version-matched `textDocument/publishDiagnostics` for mapped docs. Remove closed-document markers locally. |
| Failure | Bound framed stdio messages, outstanding calls, timeouts and stderr retention. Reader/writer tasks handle partial `Content-Length` frames off the UI thread. On incompatible handshake, ten-second startup timeout, malformed frame or child exit, reject pending requests, clear stale markers/providers and show the reason with **Restart language server**. Native Check, lexical colour and editing continue. |
| Restart | Retire the generation, send `shutdown` then `exit` on an orderly stop, and reap the old child (kill after a bounded grace period), start and initialise one replacement, then replay current full snapshots with `didOpen`. Queue later revisions behind their opens. Reap on window close. No automatic crash loop. |

Test the bridge with captured wire fixtures and an actual `h2 rules lsp` subprocess. The CLI already tests `Server::handle` directly and its server depends on `studio_link::Studio`. A separate server library is optional. [Server features and outside editors](../../formats/rules/rules-editors.md#what-the-editors-do)

## Agent support

| Surface | Contract |
|---|---|
| Ordinary API | Preserve the inputs/results of `rules.open/get/set/save/format/reload/external/run` in `api/game_script.rs`, including `run` source/path precedence, `reload {path}` from outside editors and the explicit-path export. Pin the resolved front doc when accepting an unqualified call. Add an explicit doc id for multi-tab operations. Opening a second tab keeps unsaved work. |
| Proposed API | `rules.list` returns ids, titles, versions, dirty state, Problems count and front tab. `rules.get {doc, text:true}` gives a revision and text for range edits. `rules.close` flushes and returns `UNSAVED` unless saved or explicitly discarded. `rules.set` and format use a versioned diff, preserving undo stops and mapping selections where possible. Scoped replacements require the caller's base version. |
| Changes | One accepted agent edit is one undo step. Keep its inverse, affected ranges, revision and Rust-assigned session/turn. Mark changed lines until save and list added/removed lines in the assistant. Its Undo applies the inverse as a new attributed edit at the recorded post-edit revision; after another edit, refuse with the reason. Cmd+Z follows the model's undo stack. |
| Scope | The ordinary socket implements the Rules methods. The scoped listener's existing `scope::ADMITTED` excludes them. Admit individually by mode and resolved project/doc, filter list/get, and recheck the grant at dispatch. Resolve paths including aliases, exports, scenario files and module reads. Keep external program launch and captures off the agent allow-list. [Studio agent](studio-agent.md#the-scoped-read) |
| Agent reload | Ask mode refuses game changes. Edit and Auto allow in-place on the authorised paired target. Both hold a restart. For agent `auto`, send only `in_place` initially. Offer a held restart only for a restart-required incompatibility; if the refusal cannot be classified, show it and require an explicit restart request. Hold explicit restart **before** dispatch. Apply the same gate to save-triggered and watched-file reloads, retaining the initiating actor or requiring an owner action when provenance is unknown. |
| Owner verdict | **Allow once** binds doc revision, checked blob, target game/session and grant. Recheck all at execution; deny, revocation, target change or stale text spends no game action. Ordinary owner-initiated Auto keeps the game's normal choice. A queued send and the final outcome appear separately in the status and `rules.get`. |
| Proof API | `rules.view {}` reports visibility/reason, slot and measured child bounds in logical window points, scale, focus owner, composition, page epoch, model/mirror versions, Save receipts and a bounded transition history. Proposed `rules.capture` uses the WK snapshot on the main thread, writes to Studio's capture destination under the existing output policy, and returns `NO_WINDOW` without a child. It proves page pixels only. |

Run script scenarios via `rules.run` on the fake game. The paired-game check verifies reload and its reported outcome. [Rules authoring](../../../.claude/skills/h2-rules/SKILL.md)

## Interfaces

### The page link

| Direction | Allowed messages |
|---|---|
| Page → Rust | Bundle `ready`; model attached/flushed; `changed`, stale/no-op apply reply, requested text snapshot; focus/composition and visible rows/cursor; typed provider request/cancel; bounded diagnostic log. Page command names are limited to save, format, reveal and tab navigation for the focused doc. Game actions originate in native controls. |
| Rust → page | Attach/front/close model, apply checked edits, acknowledge revision, request snapshot/flush, mark a saved revision, reveal range, undo/redo/find, options; typed provider results, markers and server state. |
| Envelope | `with_ipc_handler` receives `http::Request<String>` from `window.ipc.postMessage(string)`. Check the frame request URI, current page epoch, channel, direction and schema. Validate doc/operation ownership and revision before allocating work. Reject oversized messages (4 MiB envelope), excessive batches and unknown fields. Bound queues and coalesce cursor/log traffic. |
| Output | Use `WebView::evaluate_script` with a constant receiver and a serialised JSON argument. Never interpolate source, names or markdown as code, selectors or HTML. Enqueue effects on the app loop. Script evaluation returning success does not acknowledge an edit. |

### Packaging

```text
editors/monaco/                  pinned npm lock, build recipe, bridge, grammar and theme
        │ explicit asset build / editors CI
        ▼
crates/apps/studio/web/rules/    HTML, JS, CSS, font, notices and manifest
        │ include_bytes! table
        ▼
native macOS Studio              serves immutable bytes from its own executable
```

| Concern | Contract |
|---|---|
| Inputs | Review baseline `monaco-editor@0.58.0`. Pin Node, the package and bundler, commit the lock. Import the ESM editor API and the explicit contributions for find/replace, multi-cursor, folding and selected providers. Exclude built-in language packs, source maps and worker entries. Instantiate only the standalone text editor. Test the chosen contribution list at each bump. |
| Build | `npm ci && npm run build` in `editors/monaco` emits to a clean directory. Produce a sorted manifest of names, MIME types, byte lengths and SHA-256 digests. Embed a fixed table with `include_bytes!`. Cargo and Buck only read committed output. No npm, asset download or Node build script on that path. |
| Check | Extend `.github/workflows/editors.yml` to trigger on inputs **and** committed output, including theme/grammar sources. Rebuild to an empty directory and compare the complete file set and bytes, including unexpected, missing and untracked files. Pin esbuild options, strip absolute build paths and timestamps, and fail on an unlisted asset. Check grammar token classes against the VS Code sample, theme drift, CSP, notices and the per-file manifest. Regenerate Buck metadata for the dependency change and verify its target selection. [Buck](../../dev/buck.md) |
| Size | Proposed ceiling **6 MiB** total raw embedded assets, including notices. CI reports per-file and total raw bytes plus compressed distribution size separately. Record the first measured bundle and native binary delta on identical build settings before enabling by default. npm package size and compressed JS are poor estimates of binary growth. |
| Licence | The npm package declares MIT and contains `LICENSE`, `ThirdPartyNotices.txt` and `esm/vs/base/browser/ui/codicons/codicon/codicon.ttf`. Retain the package notices. Credit Microsoft and contributors for the Codicons artwork/font under CC BY 4.0, link its source and licence and identify modifications. Codicons code is MIT. Include attribution in the shipped notices and list it in `THIRD_PARTIES.md`. [Pinned npm package](https://www.npmjs.com/package/monaco-editor/v/0.58.0) · [Codicons licensing](https://github.com/microsoft/vscode-codicons#license) |
| Worker policy | Use `worker-src 'none'`. Supply language intelligence from the child. Disable worker-backed defaults such as word-based suggestions and link detection, and omit unused services/contributions. An editor-core import alone gives no worker-free guarantee. Exercise typing, idle callbacks, completion, folding, paste and find under CSP, recording worker attempts, fallback warnings, CSP violations and long tasks. A failing contribution must be removed or replaced before release. |

### Security

| Boundary | Enforced in Rust unless stated |
|---|---|
| Assets | `with_custom_protocol("h2studio".into(), handler)` takes a view id and `Request<Vec<u8>>`, returning `Response<Cow<'static, [u8]>>`. Accept only GET to the exact `h2studio://rules/<manifest-name>` URLs. Reject credentials, ports, queries, encoded aliases and unknown paths. Use fixed MIME, CSP, nosniff and no-store headers. Never resolve a URL against the filesystem. [wry protocol and IPC](https://docs.rs/wry/0.58.2/wry/struct.WebViewBuilder.html#method.with_custom_protocol) |
| Navigation | `with_navigation_handler` admits only the initial entry URL for a host-authorised load. Deny further navigation, return `NewWindowResponse::Deny` for new windows, return false from the download-start handler and true from the drag/drop handler to suppress OS drops. Deny media capture permission. Disable link previews where supported. Diagnostic help is a native action mapping a known code to its fixed documentation URL. No URL opener in the page bridge. |
| CSP | `default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src 'self' data:; connect-src 'none'; worker-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'`. Monaco needs dynamic styles. Bundle external scripts with no eval, inline script, blob worker or CDN. Verify header enforcement and self-origin loading on the custom scheme in WKWebView. |
| Process | Use a non-persistent WebKit data store via `with_incognito(true)`, release devtools off. The app supplies all assets. The page gets text and opaque doc ids. No socket, shell, file picker, filesystem path, generic agent method or server command channel. Only the native app launches the child with fixed arguments. Do not pass scoped Studio credentials to it. |

### Headless

| Target | Build and behaviour |
|---|---|
| Native macOS window | Optional macOS-target dependency on wry 0.58.2, default features off. This release has no Cargo feature named `protocol`; `os-webview` selects Unix web-engine dependencies. Gate all WebKit code and asset inclusion on native + macOS + `rules-web`. [wry features](https://docs.rs/crate/wry/0.58.2/features) |
| `h2studio --serve` or offscreen capture | Same native executable may link WebKit on macOS. These entry points construct no WebView, initialise no page and start no LSP. `RulesDocs` sequences the API directly. `shell.capture` renders the native painter offscreen when a GPU is available. |
| Linux or native without the feature | Native tabs, painter, conflict/status rows, outside editor and ordinary Rules API. Keep the existing input widget through transition. Removing in-window typing on Linux requires the fallback proof in slice 9. The Linux target builds without wry or any GTK/WebKitGTK dependency introduced by this panel. |
| Browser Studio | The `web` feature has its own shell. Its feature closure excludes native Rules, wry, the bundle and subprocess support. No Rules painter or socket support is promised for wasm. |

## Slices

| # | Deliverable | Acceptance |
|---|---|---|
| **1** | **Go/no-go on the real Studio window.** Disposable child in the actual Rules slot, minimal bundled Monaco model, local scheme, native painter, focus/menu routing and `rules.view`. No project writes, LSP or game. | All four spike checks below pass before production slices start. On failure retain the native editor, record the failing setup and repeat the spike after fixing that mechanism. The owner decision on Monaco stands. |
| 2 | Offline page and reproducible assets | Clean rebuild matches manifest and bytes. Fonts, theme, notices and syntax load with network off. Drive the worker and CSP checks on macOS as well as browser CI. Test blocked navigation, iframe, download and non-manifest URLs, wrong-origin IPC, oversized payloads and unknown commands. |
| 3 | One Rules document with versioned local editing | Typing, no-op, undo/redo, close and composition agree with the mirror. Drop/reorder a message, recreate the page and compare confirmed bytes. Native controls still work. |
| 4 | Save, Check and manual game reload | Check bad source, over-budget IR, missing module, no target and export. A paired game's queued and final replies identify the exact doc/blob. Check save while typing. |
| 5 | Multiple tabs and filesystem conflicts | Open two scripts, edit the background tab by id, test Save As and undo an external replacement. Race an outside save with typing, delete/recreate a file, and verify self-write suppression and `UNSAVED`. Repeat via `--serve`. |
| 6a | Stdio lifecycle and read-only providers | Real child: negotiate, open, type, receive versioned markers, complete/hover, kill and restart with unsaved tabs. Inject truncated frames and delayed results. Test opaque/file URI mapping with a sibling module. |
| 6b | Remaining providers and text edits | Fixture per allow-listed method, including UTF-16, snippets, signature offsets, token legend and ranges. Compare Problems and markers. Rename, format or fix produces one undo step. Reject stale, command-bearing and cross-doc results. |
| 7 | Scoped agent edits and Changes | Verify mode, scope and revocation. Race owner/agent/disk edits, retry a timed-out request and confirm one change. Check attribution and both undo paths. |
| 8 | Scoped reload and held restart | Test in-place, auto incompatibility, explicit restart, denial, revoked/stale approval and deferred save-triggered reload. Only the approved checked blob reaches the intended game. |
| 9 | Default and retirement | Check native macOS, feature-off native, Linux and browser feature graphs and node-free builds. Prove outside editing, offscreen captures and recovery after page failure. Retire the old input widget after the owner editing paths pass. |

### Slice 1 on macOS

Run a windowed macOS `h2studio` built with Studio’s `rules-web` feature. Open the Rules document, or call `h2studio call rules.open '{}'` in a fresh session. The temporary script pane keeps its Gun Game sample and edits in memory across tab switches.

The window’s **Save**, File > Save and Cmd+S record the target `rules-spike`, page epoch and model version in `rules.view`. The kit toolbar above the temporary script shows its state. **Retry editor** reopens WebKit with its last confirmed text. Its tooltip includes the load error.

| Implementation | Location |
|---|---|
| Child layout, focus, visibility and host input | `crates/apps/studio/src/rules_web.rs`, `rules_window.rs` and `ui/rules_slot.rs`. The native Rules painter draws in the same slot and clips the visible lines to its bounds. A folded viewport uses the pane background. |
| Offline model | `crates/apps/studio/web/rules/` contains the pinned 0.58.0 prebuilt standalone modules, CSS, Codicons, notices and page glue. The 11 embedded files total **4,652,407 bytes (4.44 MiB)**. The page uses a fixed local asset table, plain text, minimap, find/replace, multi-cursor and indentation folding. The reproducible ESM build belongs to slice 2. |
| Observations | `h2studio call rules.view '{}'` returns the last 64 state changes, including Save count and measured bounds. The ordinary document APIs address the native script. `--serve` and offscreen rendering create no child. |

The owner runs all four checks in the composited Studio window before deciding whether slice 2 can proceed. Keep the two API outputs with the display setup and the failing interaction, if any.

| Slice 1 spike | Go condition |
|---|---|
| Layer and motion | With the Metal viewport busy, resize repeatedly, cross 1×/2× displays, move a splitter and minimise/restore. Compare requested and actual child bounds from `WebView::bounds()` within one logical point after settling. No white flash, detached text, stale clickable rectangle or continuous redraw once idle. |
| Occlusion and hit testing | Open native Go to, tooltip and modal over the editor and drag a dock tab across it. The painter remains behind the overlay, the overlay receives the first click and dismissing it restores the same model/scroll without stealing focus. |
| Responder | Owner checks keyboard **and** menu Cut/Copy/Paste, Undo/Redo, Select All and Save. Each fires once on the intended target. Try a dead key and a marked-text composition, commit/cancel and switch to Inspector mid-edit. No duplicate character, stuck modifier or viewport movement. The spike's Save records its target/version without writing. |
| Evidence | Record the macOS version, display scales, wry 0.58.2 and Monaco 0.58.0. Collect `rules.view {}` transitions and `studio.perf {}` at idle and under resize. Owner observes the composited window and IME. A WK snapshot from `rules.capture` proves only editor contents; neither it nor the headless shell capture proves on-screen stacking or flicker. |

## Decisions

| # | Owner choice | Implementation consequence |
|---|---|---|
| 1 | Hand-written Monaco/LSP bridge | Typed subset with a fixture per supported method. Size is measured on the resulting bundle. |
| 2 | `h2 rules lsp` child | Keep the external protocol boundary. Test the real stdio path; extract shared code only where it removes duplication. |
| 3 | Commit the built page | Rebuild and compare in editors CI. Native builds embed those exact bytes. |
| 4 | Retire the ImGui input widget, keep the painter | Defer removal until slice 9 proves the macOS and Linux editing paths and recovery. |
| 5 | Native Problems, Check and status | Keep them available when the page or LSP fails. |
| 6 | Agent in-place reload runs, restart needs the owner | Enforce at the game-send boundary, including implicit reloads. |
| 7 | HaloScript later in the same view | Keep its separate compiler, server and apply-to-test semantics. No second view. |
| 8 | Minimap, find/replace, multi-cursor and folding on, no Vim mode | Ship and test these exact contributions under the worker policy. |

## Not verified

| **S** | Proof |
|---|---|
| Child view over Metal, overlap and AppKit responders on the supported Macs | Slice 1 on a physical window. |
| Worker-free Monaco, custom-scheme CSP, font loading, actual embedded size and typing latency on large scripts | Slice 2 and a near-source-limit fixture with `studio.perf`, page timings and byte counts. |
| Loss at the page-crash boundary, external writers racing replacement, parity of module-aware Problems/Check and LSP | Slices 3–6 with interrupted IPC, concurrent disk writes, module relocation and child restarts. |
| Agent grants cover deferred game effects and the fallback remains usable without WebKit | Slices 7–9 on their respective targets. |

## Related

- [Rules engine](../../formats/rules/rules-engine.md) and [outside editors](../../formats/rules/rules-editors.md)
- [The Game types screen](design/game-types.md) and [agent API](agent-api/agent-api.md)
- [Studio agent](studio-agent.md), [document frame](frame.md) and [HaloScript editor](rich-editors.md#scripts)
