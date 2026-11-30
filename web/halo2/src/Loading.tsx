// The boot load on screen (docs/apps/h2-web/web-play.md, "The boot load"): each
// stage with a mark, the one running with its count and what it read last,
// then what the load read. Self-contained: it runs the load when it mounts
// and stops it when it goes; its styles are its own (./loading.css).

import { For, Show, createSignal, onCleanup, onMount } from "solid-js";
import type { Opened } from "./disc";
import { STAGES, boot, percent, problemLines, stageState, summaryRows, type BootProgress, type BootSummary, type Stage } from "./boot";
import "./loading.css";

export function Loading(props: { opened: Opened; onBack: () => void; onDone?: (s: BootSummary) => void }) {
  const [prog, setProg] = createSignal<BootProgress | null>(null);
  const [last, setLast] = createSignal<Partial<Record<Stage, string>>>({});
  const [summary, setSummary] = createSignal<BootSummary | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  const stop = new AbortController();

  const key = (e: KeyboardEvent) => {
    if (e.key === "Escape" || e.key === "Backspace") {
      e.preventDefault();
      props.onBack();
    }
  };

  onMount(() => {
    addEventListener("keydown", key);
    boot(
      props.opened,
      (p) => {
        setProg(p);
        if (p.detail) setLast((d) => ({ ...d, [p.stage]: p.detail }));
      },
      stop.signal,
    )
      .then((s) => {
        setSummary(s);
        props.onDone?.(s);
      })
      .catch((e: Error) => {
        if (e.name !== "AbortError") setErr(e.message);
      });
  });
  onCleanup(() => {
    stop.abort();
    removeEventListener("keydown", key);
  });

  const count = (i: number) => {
    const p = prog();
    return p && p.index === i && p.total > 0 ? `${p.done} of ${p.total}` : "";
  };

  return (
    <section class="boot" aria-label="Loading the game">
      <header class="boot-head">
        <h2>{summary() ? "Loaded" : err() ? "Didn't load" : "Loading"}</h2>
        <span class="boot-pct">{percent(prog())}%</span>
      </header>
      <div class="boot-bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent(prog())}>
        <i style={{ width: `${percent(prog())}%` }} />
      </div>
      <ol class="boot-stages">
        <For each={STAGES}>
          {(s, i) => (
            <li class={`boot-stage ${stageState(prog(), i())}`}>
              <span class="boot-mark" aria-hidden="true" />
              <span class="boot-name">{s.label}</span>
              <span class="boot-count">{count(i())}</span>
              <span class="boot-detail">{last()[s.id] ?? ""}</span>
            </li>
          )}
        </For>
      </ol>
      <Show when={err()}>
        <p class="boot-err" role="alert">{err()}</p>
      </Show>
      <Show when={summary()}>
        {(s) => (
          <>
            <dl class="boot-summary">
              <For each={summaryRows(s())}>
                {([label, value]) => (
                  <>
                    <dt>{label}</dt>
                    <dd>{value}</dd>
                  </>
                )}
              </For>
            </dl>
            <Show when={problemLines(s()).length > 0}>
              <details class="boot-problems">
                <summary>{s().problems.length + s().more_problems} things didn't load</summary>
                <ul>
                  <For each={problemLines(s())}>{(line) => <li>{line}</li>}</For>
                </ul>
              </details>
            </Show>
          </>
        )}
      </Show>
      <footer class="boot-foot">
        <button type="button" class="boot-back" onClick={() => props.onBack()}>
          Back
        </button>
        <span class="boot-note">Read from your files on this machine; nothing is uploaded</span>
      </footer>
    </section>
  );
}
