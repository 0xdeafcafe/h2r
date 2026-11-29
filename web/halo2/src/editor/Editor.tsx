// The lite editor at /editor/lite/ (docs/editor/web-editor.md, "The lite
// editor"): open your own disc image or game folder, pick a map, browse its tags as a tree, edit a tag's
// fields, and save a patched copy. Every read and write is Studio's agent
// API on the Rust document in the worker (crates/apps/h2-web/src/api.rs).

import { For, Match, Show, Switch, createMemo, createResource, createSignal } from "solid-js";
import { open, type Opened } from "../disc";
import { size } from "../files";
import type { MapReport } from "../report";
import * as doc from "./doc";
import { accessNote, crumbs, filter, leaf, parse, savedName, shown, tagText, toggle, tree, type Folder, type Row, type Status, type TagEntry } from "./model";

export function Editor() {
  const [opened, setOpened] = createSignal<Opened | null>(null);
  const [map, setMap] = createSignal<MapReport | null>(null);
  const [busy, setBusy] = createSignal<string | null>(null);
  const [err, setErr] = createSignal<string | null>(null);

  async function run<T>(what: string, job: () => Promise<T>): Promise<T | undefined> {
    setErr(null);
    setBusy(what);
    try {
      return await job();
    } catch (e) {
      setErr((e as Error).message);
      return undefined;
    } finally {
      setBusy(null);
    }
  }

  async function take(files: File[]) {
    if (!files.length) return;
    const o = await run("Reading your files", () => open(files));
    if (o) { setMap(null); setOpened(o); }
  }

  async function edit(m: MapReport) {
    const o = opened();
    if (!o) return;
    const s = await run(`Opening ${m.name}`, () => doc.openMap(o, m));
    if (s) setMap(m);
  }

  return (
    <main class="editor" onDragOver={(e) => e.preventDefault()} onDrop={(e) => { e.preventDefault(); void take([...(e.dataTransfer?.files ?? [])]); }}>
      <Show when={err()}><p class="ed-err" role="alert">{err()}</p></Show>
      <Show when={busy()}><p class="ed-busy">{busy()}…</p></Show>
      <Switch>
        <Match when={!opened()}>
          <OpenScreen onFiles={(f) => void take(f)} />
        </Match>
        <Match when={map() ? null : opened()}>
          {(o) => <MapList opened={o()} onEdit={(m) => void edit(m)} onOther={() => setOpened(null)} />}
        </Match>
        <Match when={map()}>
          {(m) => <Workbench map={m()} onMaps={() => setMap(null)} run={run} />}
        </Match>
      </Switch>
    </main>
  );
}

function OpenScreen(props: { onFiles: (f: File[]) => void }) {
  let isoInput!: HTMLInputElement;
  let dirInput!: HTMLInputElement;
  return (
    <section class="ed-open">
      <h1><span class="ed-mark">h2r</span> editor</h1>
      <p>Edit the tags of a map from your own Halo 2 disc image or game folder, then save a patched copy of the map.</p>
      <div class="ed-actions">
        <button class="dash-button" onClick={() => isoInput.click()}>Open disc image</button>
        <button class="dash-button" onClick={() => dirInput.click()}>Open game folder</button>
        <a class="link" href={import.meta.env.BASE_URL}>Back to h2r</a>
      </div>
      <p class="ed-note">Your files are read on this machine and never uploaded. You can also drop a disc image or a map here.</p>
      <input ref={isoInput} type="file" accept=".iso,.xiso,.map" hidden onChange={(e) => props.onFiles([...(e.currentTarget.files ?? [])])} />
      <input
        ref={(el) => { dirInput = el; el.setAttribute("webkitdirectory", ""); }}
        type="file"
        multiple
        hidden
        onChange={(e) => props.onFiles([...(e.currentTarget.files ?? [])])}
      />
    </section>
  );
}

function MapList(props: { opened: Opened; onEdit: (m: MapReport) => void; onOther: () => void }) {
  const r = () => props.opened.report;
  return (
    <section class="card ed-maps">
      <header class="ed-bar">
        <h2>Pick a map to edit <small>{r().maps.length}</small></h2>
        <button class="dash-button" onClick={props.onOther}>Open other files</button>
      </header>
      <table class="maps">
        <thead><tr><th>Map</th><th>Kind</th><th>Tags</th><th>Size</th><th /></tr></thead>
        <tbody>
          <For each={r().maps}>
            {(m) => (
              <tr>
                <td title={m.scenario}>{m.name}</td>
                <td>{m.kind}</td>
                <td>{m.tags}</td>
                <td>{size(m.bytes)}</td>
                <td><button class="link" onClick={() => props.onEdit(m)}>Edit</button></td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
      <Show when={r().problems.length}>
        <ul class="problems"><For each={r().problems}>{(p) => <li><code>{p.path}</code>: {p.error}</li>}</For></ul>
      </Show>
    </section>
  );
}

type Run = <T>(what: string, job: () => Promise<T>) => Promise<T | undefined>;

function Workbench(props: { map: MapReport; onMaps: () => void; run: Run }) {
  // Bumped after every write, undo and redo: the panes read again.
  const [rev, setRev] = createSignal(0);
  const [status] = createResource(rev, () => doc.status());
  const [tags] = createResource(() => status()?.edited ?? -1, () => doc.tagList());
  const [tag, setTag] = createSignal<TagEntry | null>(null);
  const [path, setPath] = createSignal("");
  const [query, setQuery] = createSignal("");

  const pick = (t: TagEntry) => { setTag(t); setPath(""); };
  const changed = () => setRev((n) => n + 1);

  async function step(job: () => Promise<unknown>) {
    await props.run("Working", job);
    changed();
  }

  async function download() {
    const saved = await props.run("Writing the patched copy", () => doc.save());
    if (!saved) return;
    const url = URL.createObjectURL(saved.blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = savedName(saved.name);
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 60_000);
  }

  return (
    <section class="ed-bench">
      <header class="ed-bar">
        <h2>{props.map.name} <small>{props.map.scenario}</small></h2>
        <StatusLine status={status()} />
        <div class="ed-actions">
          <button class="dash-button" disabled={!status()?.can_undo} onClick={() => void step(doc.undo)}>Undo</button>
          <button class="dash-button" disabled={!status()?.can_redo} onClick={() => void step(doc.redo)}>Redo</button>
          <button class="dash-button" disabled={!status()?.patches} onClick={() => void download()}>Save a patched copy</button>
          <button class="dash-button" onClick={props.onMaps}>Other map</button>
        </div>
      </header>
      <div class="ed-panes">
        <nav class="ed-tree">
          <input class="filter" placeholder="Filter: words of the path, or a group like weap" value={query()} onInput={(e) => setQuery(e.currentTarget.value)} />
          <Show when={tags()} fallback={<p>Reading the tags…</p>}>
            {(all) => (
              <Show when={query().trim()} fallback={<FolderView folder={tree(all())} on={tag()} pick={pick} root />}>
                <Hits tags={all()} query={query()} on={tag()} pick={pick} />
              </Show>
            )}
          </Show>
        </nav>
        <Show when={tag()} fallback={<p class="ed-empty">Pick a tag on the left to see its fields.</p>}>
          {(t) => <Fields tag={t()} path={path()} setPath={setPath} rev={rev()} onChanged={changed} run={props.run} />}
        </Show>
      </div>
    </section>
  );
}

function StatusLine(props: { status: Status | undefined }) {
  const s = () => props.status;
  return (
    <span class="ed-status">
      {s()?.edited ? `${s()!.edited} tags edited, ${size(s()!.bytes)} changed` : "No edits"}
    </span>
  );
}

function TagButton(props: { t: TagEntry; on: TagEntry | null; pick: (t: TagEntry) => void; full?: boolean }) {
  return (
    <li>
      <button
        class="ed-tag"
        classList={{ on: props.on?.id === props.t.id, edited: props.t.edited, off: props.t.access !== "edit" }}
        title={accessNote(props.t.access) ?? tagText(props.t)}
        onClick={() => props.pick(props.t)}
      >
        <code>{props.t.group}</code> {props.full ? props.t.name : leaf(props.t)}
      </button>
    </li>
  );
}

function FolderView(props: { folder: Folder; on: TagEntry | null; pick: (t: TagEntry) => void; root?: boolean }) {
  const [openNow, setOpen] = createSignal(!!props.root);
  return (
    <ul class="ed-folder">
      <Show when={!props.root}>
        <li>
          <button class="ed-dir" aria-expanded={openNow()} onClick={() => setOpen(!openNow())}>
            {openNow() ? "▾" : "▸"} {props.folder.name}
          </button>
        </li>
      </Show>
      <Show when={openNow()}>
        <li class="ed-inside">
          <For each={props.folder.folders}>{(f) => <FolderView folder={f} on={props.on} pick={props.pick} />}</For>
          <ul class="ed-leaves"><For each={props.folder.tags}>{(t) => <TagButton t={t} on={props.on} pick={props.pick} />}</For></ul>
        </li>
      </Show>
    </ul>
  );
}

function Hits(props: { tags: TagEntry[]; query: string; on: TagEntry | null; pick: (t: TagEntry) => void }) {
  const hits = createMemo(() => filter(props.tags, props.query));
  return (
    <>
      <p class="count">{hits().length} tags{hits().length > 500 ? ", first 500 shown" : ""}</p>
      <ul class="ed-leaves"><For each={hits().slice(0, 500)}>{(t) => <TagButton t={t} on={props.on} pick={props.pick} full />}</For></ul>
    </>
  );
}

function Fields(props: { tag: TagEntry; path: string; setPath: (p: string) => void; rev: number; onChanged: () => void; run: Run }) {
  const id = () => tagText(props.tag);
  const [rows] = createResource(
    () => ({ tag: id(), path: props.path, rev: props.rev }),
    (k) => props.run("Reading the fields", () => doc.fields(k.tag, k.path)),
  );
  const note = () => accessNote(props.tag.access);

  async function apply(row: Row, value: unknown) {
    await props.run(`Setting ${row.label}`, () => doc.set(id(), row.path, value));
    props.onChanged();
  }

  return (
    <section class="ed-fields">
      <header>
        <h3><code>{props.tag.group}</code> {props.tag.name}</h3>
        <p class="ed-crumbs">
          <button class="link" onClick={() => props.setPath("")}>root</button>
          <For each={crumbs(props.path)}>{(c) => <> / <button class="link" onClick={() => props.setPath(c.path)}>{c.label}</button></>}</For>
        </p>
        <Show when={note()}><p class="report-warn">{note()}</p></Show>
      </header>
      <Show when={rows()}>
        {(list) => (
          <table class="ed-rows">
            <thead><tr><th>Field</th><th>Type</th><th>Value</th></tr></thead>
            <tbody>
              <For each={list()}>
                {(row) => (
                  <tr classList={{ edited: row.edited, unnamed: !row.named }} title={row.description ?? undefined}>
                    <td>{row.label}<Show when={row.unit}><small> {row.unit}</small></Show></td>
                    <td><code>{row.type}</code></td>
                    <td><Value row={row} tag={id()} apply={(v) => void apply(row, v)} open={props.setPath} run={props.run} /></td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        )}
      </Show>
    </section>
  );
}

function Value(props: { row: Row; tag: string; apply: (v: unknown) => void; open: (path: string) => void; run: Run }) {
  const [bad, setBad] = createSignal<string | null>(null);
  const [list, setList] = createSignal<{ index: number; path: string }[] | null>(null);
  const r = () => props.row;
  const isList = () => r().type.startsWith("block");

  async function showList() {
    const els = await props.run("Reading the list", () => doc.elements(props.tag, r().path));
    if (els) setList(els);
  }

  return (
    <Switch fallback={<span class="ed-ro" title={r().read_only ?? undefined}>{shown(r().value)}</span>}>
      <Match when={isList()}>
        <span>
          {r().count ?? 0} elements{" "}
          <Show when={(r().count ?? 0) > 0}>
            <Show when={list()} fallback={<button class="link" onClick={() => void showList()}>show</button>}>
              {(els) => <For each={els()}>{(e) => <button class="chip" onClick={() => props.open(e.path)}>{e.index}</button>}</For>}
            </Show>
          </Show>
        </span>
      </Match>
      <Match when={r().editable && r().choices}>
        {(choices) => (
          <select value={String(r().value)} onChange={(e) => props.apply(e.currentTarget.value)}>
            <Show when={typeof r().value === "number"}><option value={String(r().value)}>{String(r().value)}</option></Show>
            <For each={choices()}>{(c) => <option value={c.name}>{c.name}</option>}</For>
          </select>
        )}
      </Match>
      <Match when={r().editable && r().bits}>
        {(bits) => (
          <span class="ed-bits">
            <For each={bits()}>
              {(b) => (
                <label>
                  <input
                    type="checkbox"
                    checked={Array.isArray(r().value) && (r().value as unknown[]).includes(b.name)}
                    onChange={() => props.apply(toggle(r().value, b.name))}
                  />
                  {b.name}
                </label>
              )}
            </For>
          </span>
        )}
      </Match>
      <Match when={r().editable}>
        <span>
          <input
            class="ed-input"
            value={shown(r().value)}
            placeholder={r().groups ? "group:path, empty for none" : ""}
            onChange={(e) => {
              const p = parse(r(), e.currentTarget.value);
              if ("error" in p) { setBad(p.error); return; }
              setBad(null);
              props.apply(p.ok);
            }}
          />
          <Show when={r().edited}><small class="ed-was"> file: {shown(r().file_value)}</small></Show>
          <Show when={bad()}><small class="ed-bad"> {bad()}</small></Show>
        </span>
      </Match>
    </Switch>
  );
}
