// What was found on the disc or in the folder: the executable, each map,
// and a tag browser for the map picked. Read by crates/apps/h2-web.

import { For, Show, createMemo, createSignal } from "solid-js";
import type { Opened } from "./disc";
import { size } from "./files";
import { HALO2_TITLE_ID, check, hex, type MapReport, type TagRow } from "./report";

export function Report(props: { opened: Opened; onBack: () => void }) {
  const r = () => props.opened.report;
  const [map, setMap] = createSignal<MapReport | null>(null);
  const [tags, setTags] = createSignal<TagRow[] | null>(null);
  const [tagErr, setTagErr] = createSignal<string | null>(null);
  const [filter, setFilter] = createSignal("");

  async function browse(m: MapReport) {
    setMap(m); setTags(null); setTagErr(null); setFilter("");
    try { setTags(await props.opened.tags(m)); } catch (e) { setTagErr((e as Error).message); }
  }

  const shown = createMemo(() => {
    const all = tags() ?? [];
    const q = filter().trim().toLowerCase();
    const hit = q ? all.filter((t) => t.name.toLowerCase().includes(q) || t.group.toLowerCase() === q) : all;
    return { rows: hit.slice(0, 500), total: hit.length };
  });

  const known = () => r().xbe?.title_id === HALO2_TITLE_ID;

  return (
    <main class="report">
      <header class="report-top">
        <button class="dash-button" onClick={props.onBack}>Back</button>
        <h1>{r().xbe?.title_name || "Game files"}</h1>
        <span class="report-src">{r().source === "iso" ? "disc image" : "game folder"} · {r().files} files</span>
      </header>

      <ul class="disc-checks">
        <For each={check(r())}>{c => <li>{c.text}</li>}</For>
      </ul>
      <Show when={r().xbe} fallback={<p class="report-warn">No default.xbe found, so there is nothing to run. Maps are still listed below.</p>}>
        {(x) => (
          <section class="card">
            <h2>Executable</h2>
            <Show when={!known()}>
              <p class="report-warn">Title ID {x().title_id} isn't Halo 2's ({HALO2_TITLE_ID}). It still reads; h2r only runs Halo 2.</p>
            </Show>
            <dl class="kv">
              <dt>Title ID</dt><dd>{x().title_id}</dd>
              <dt>Version</dt><dd>{x().version}</dd>
              <dt>Build</dt><dd>{x().kind}</dd>
              <dt>Base</dt><dd>{hex(x().base)}</dd>
              <dt>Entry</dt><dd>{hex(x().entry)}</dd>
              <dt>Image</dt><dd>{size(x().size_of_image)}</dd>
            </dl>
            <details>
              <summary>{x().sections.length} sections, {x().libraries.length} XDK libraries</summary>
              <table>
                <thead><tr><th>Section</th><th>Flags</th><th>Address</th><th>Size</th></tr></thead>
                <tbody>
                  <For each={x().sections}>{(s) => <tr><td>{s.name}</td><td><code>{s.flags}</code></td><td>{hex(s.va)}</td><td>{size(s.vsize)}</td></tr>}</For>
                </tbody>
              </table>
              <p class="libs"><For each={x().libraries}>{(l) => <span>{l.name} {l.version}</span>}</For></p>
            </details>
          </section>
        )}
      </Show>

      <section class="card">
        <h2>Maps <small>{r().maps.length}</small></h2>
        <table class="maps">
          <thead><tr><th>Map</th><th>Kind</th><th>Tags</th><th>Size</th><th /></tr></thead>
          <tbody>
            <For each={r().maps}>
              {(m) => (
                <tr classList={{ on: map()?.path === m.path }}>
                  <td title={m.scenario}>{m.name}</td>
                  <td>{m.kind}</td>
                  <td>{m.tags}</td>
                  <td>{size(m.bytes)}</td>
                  <td><button class="link" onClick={() => void browse(m)}>Browse tags</button></td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </section>

      <Show when={r().problems.length}>
        <section class="card">
          <h2>Couldn't read</h2>
          <ul class="problems"><For each={r().problems}>{(p) => <li><code>{p.path}</code>: {p.error}</li>}</For></ul>
        </section>
      </Show>

      <Show when={map()}>
        {(m) => (
          <section class="card">
            <h2>{m().name} <small>{m().scenario}</small></h2>
            <p class="groups"><For each={m().groups.slice(0, 24)}>{([g, n]) => <button class="chip" onClick={() => setFilter(g)}>{g} <b>{n}</b></button>}</For></p>
            <input class="filter" placeholder="Filter by path, or a group like bitm" value={filter()} onInput={(e) => setFilter(e.currentTarget.value)} />
            <Show when={tagErr()}><p class="report-warn">{tagErr()}</p></Show>
            <Show when={tags()} fallback={<Show when={!tagErr()}><p>Reading the tag index…</p></Show>}>
              <p class="count">{shown().total} tags{shown().total > 500 ? ", first 500 shown" : ""}</p>
              <ul class="tags"><For each={shown().rows}>{(t) => <li><code>{t.group}</code> {t.name || <i>unnamed</i>}</li>}</For></ul>
            </Show>
          </section>
        )}
      </Show>
    </main>
  );
}
