import { createEffect, createSignal, onCleanup, Show } from "solid-js";
import scoreUrl from "./assets/menu-score.mp3?url";

// The retail intro precedes the four loop permutations in this asset.
const INTRO_SECONDS = 29.721542;

export function MenuMusic(props: { started: boolean; control?: (api: { toggle(): void }) => void }) {
  let audio!: HTMLAudioElement;
  let requested = false;
  let enabled = true;
  const [playing, setPlaying] = createSignal(false);
  const [failed, setFailed] = createSignal(false);
  try { enabled = localStorage.getItem("h2r-menu-music") !== "off"; } catch { /* Storage unavailable. */ }

  function play() {
    if (!requested || !enabled || document.hidden) return;
    if (audio.error) audio.load();
    setFailed(false);
    void audio.play().catch((error: DOMException) => {
      if (error.name !== "AbortError" && error.name !== "NotAllowedError") setFailed(true);
    });
  }
  function toggle() {
    requested = true;
    enabled = audio.paused;
    try { localStorage.setItem("h2r-menu-music", enabled ? "on" : "off"); } catch { /* Storage unavailable. */ }
    if (enabled) play(); else audio.pause();
  }
  function repeat() {
    audio.currentTime = INTRO_SECONDS;
    play();
  }
  createEffect(() => { if (props.started) { requested = true; play(); } });
  props.control?.({ toggle });
  const visibility = () => { if (document.hidden) audio.pause(); else play(); };
  document.addEventListener("visibilitychange", visibility);
  onCleanup(() => { document.removeEventListener("visibilitychange", visibility); audio.pause(); });

  return <>
    <audio ref={el => { audio = el; el.volume = 10 ** (-6 / 20); }} src={scoreUrl} preload="none"
      onEnded={repeat} onPlaying={() => setPlaying(true)} onPause={() => setPlaying(false)} />
    <button type="button" class="land-music" aria-label="Menu music" aria-pressed={playing()}
      title={failed() ? "Retry music" : playing() ? "Pause menu music" : "Play menu music"}
      onKeyDown={e => { if (e.key === "Enter" || e.key === " ") e.stopPropagation(); }}
      onClick={toggle}>
      <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
        <path d="M4 9h4l5-4v14l-5-4H4z" />
        <Show when={playing()} fallback={<path d="M17 12h4" />}>
          <path d="M16 9a5 5 0 0 1 0 6m3-9a9 9 0 0 1 0 12" />
        </Show>
      </svg>
      <span>{failed() ? "Retry music" : "Music"}</span>
    </button>
  </>;
}
