import { createEffect, createSignal, onCleanup, Show, untrack } from "solid-js";
import { decodeMenuAudio, type Opened } from "./disc";
import type { MenuScore } from "./remember";

export function MenuMusic(props: {
  disc: Opened | null;
  score: MenuScore | null;
  started: boolean;
  busy: boolean;
  remember: (score: MenuScore) => void;
  open: (files: File[]) => void;
}) {
  let audio!: HTMLAudioElement;
  let picker!: HTMLInputElement;
  let advance: (() => void) | undefined;
  const [playing, setPlaying] = createSignal(false);
  const [loading, setLoading] = createSignal(false);
  const [error, setError] = createSignal("");
  const [attempt, setAttempt] = createSignal(0);
  const hasMusic = () => props.disc?.report.maps.some(m => m.name.toLowerCase() === "mainmenu");
  let enabled = true, requested = false;
  try { enabled = localStorage.getItem("h2r-menu-music") !== "off"; } catch { /* Private storage. */ }

  function play() {
    if (!enabled || !requested || document.hidden || !audio.src) return;
    void audio.play().catch((err: DOMException) => {
      // The Play button supplies a gesture on browsers that require one.
      if (err.name !== "NotAllowedError" && err.name !== "AbortError") setError("Couldn’t play the menu music.");
    });
  }

  createEffect(() => {
    const disc = props.disc;
    attempt();
    setError("");
    const fromDisc = disc && hasMusic() ? disc : null;
    // Reading the cache only on this branch keeps a newly saved score from restarting playback.
    const saved = fromDisc ? null : props.score;
    if (!fromDisc && !saved) return;
    if (fromDisc || untrack(() => props.started)) requested = true;
    let active = true;
    let current = "", next = "";
    let permutation = 0;
    let source: MenuScore;

    function fail(err: Error) {
      if (active) { setError(err.message); setLoading(false); }
    }
    // Decode ahead one permutation. Release the previous WAV at each handoff.
    async function queueLoop() {
      const blob = await decodeMenuAudio(source.loops[permutation]!);
      if (!active) return;
      next = URL.createObjectURL(blob);
      permutation = (permutation + 1) % 4;
      if (audio.ended) advance?.();
    }
    advance = () => {
      if (!next) return;
      URL.revokeObjectURL(current);
      current = next;
      next = "";
      audio.src = current;
      play();
      void queueLoop().catch(fail);
    };

    setLoading(true);
    void (async () => {
      const intro = saved?.intro ?? await fromDisc!.menuAudioSource("intro");
      if (!active) return;
      const decoded = await decodeMenuAudio(intro);
      if (!active) return;
      current = URL.createObjectURL(decoded);
      audio.src = current;
      setLoading(false);
      play();

      if (saved) source = saved;
      else {
        const loops = [];
        for (let i = 0; i < 4; i++) {
          loops.push(await fromDisc!.menuAudioSource("loop", i));
          if (!active) return;
        }
        source = { intro, loops };
        props.remember(source);
      }
      await queueLoop();
    })().catch(fail);

    onCleanup(() => {
      active = false;
      advance = undefined;
      audio.pause();
      audio.removeAttribute("src");
      audio.load();
      if (current) URL.revokeObjectURL(current);
      if (next) URL.revokeObjectURL(next);
      setLoading(false);
    });
  });

  createEffect(() => { if (props.started) { requested = true; play(); } });

  function toggle() {
    requested = true;
    if (error()) { setAttempt(n => n + 1); return; }
    if (!audio.src) { picker.click(); return; }
    enabled = audio.paused;
    try { localStorage.setItem("h2r-menu-music", enabled ? "on" : "off"); } catch { /* Private storage. */ }
    if (enabled) play();
    else audio.pause();
  }
  const visibility = () => { if (document.hidden) audio.pause(); else play(); };
  document.addEventListener("visibilitychange", visibility);
  onCleanup(() => document.removeEventListener("visibilitychange", visibility));

  const label = () => {
    if (error()) return "Retry music";
    if (loading()) return "Reading music…";
    if (playing()) return "Music on";
    return hasMusic() || props.score ? "Play music" : "Load menu music";
  };

  return <>
    <audio ref={el => { audio = el; el.volume = 10 ** (-6 / 20); }} preload="auto" onEnded={() => advance?.()}
      onPlaying={() => setPlaying(true)} onPause={() => setPlaying(false)} />
    <input ref={picker} type="file" multiple accept=".map,.iso,.xiso" hidden
      onChange={e => {
        const files = Array.from(e.currentTarget.files ?? []);
        e.currentTarget.value = "";
        if (files.length) props.open(files);
      }} />
    <button type="button" class="land-music" aria-label="Menu music" aria-pressed={playing()}
      disabled={props.busy || loading()} title={label()}
      onKeyDown={e => { if (e.key === "Enter" || e.key === " ") e.stopPropagation(); }}
      onClick={toggle}>
      <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
        <path d="M4 9h4l5-4v14l-5-4H4z" />
        <Show when={playing()} fallback={<path d="M17 12h4" />}>
          <path d="M16 9a5 5 0 0 1 0 6m3-9a9 9 0 0 1 0 12" />
        </Show>
      </svg>
      <span>{error() ? "Retry" : loading() ? "Reading…" : "Music"}</span>
    </button>
    <Show when={error()}><span role="status">{error()}</span></Show>
  </>;
}
