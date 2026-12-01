// The dashboard's sounds on the site (docs/live/web/xdash.md, "Sound"): a
// tick for a move, a chime for A, a fall for B, a beep as a message closes,
// the on-screen keyboard's two keystrokes and its refusal, and a rush of air
// while the camera flies between screens. All made here with Web Audio; no retail
// sound ships. The room's mute (src/halo2/crtAudio.ts, `SOUND.key`) mutes
// these too. A browser plays nothing before the visitor's first key, click
// or touch, so the context starts on the first one.

import { SOUND } from "../halo2/crtAudio";

export type DashCue = "move" | "select" | "back" | "fly" | "complete" | "stroke1" | "stroke2" | "error" | NotifyCue;

/** Retail's Live notifications: OnGameInvite, OnFriendRequest,
 * OnFriendOnline and OnFriendOffline play a sound and nothing else
 * (x_default.xip's default.xap:166-169, 1091-1109); their files are in the
 * online dashboard, not in our set, so ours are by ear. */
export type NotifyCue = "invite" | "request" | "online" | "offline";

/** The cues' levels and shapes. */
export const DASH_SOUND = {
  /** Overall level, 0 to 1. */
  level: 0.35,
  /** A move: a short falling blip, hertz from and to, level, seconds. */
  move: { from: 1480, to: 1110, peak: 0.05, length: 0.07 },
  /** A: two notes a fifth apart, then a little air. */
  select: { notes: [784, 1175], gap: 0.06, peak: 0.05, length: 0.18 },
  /** B: a falling note. */
  back: { from: 740, to: 392, peak: 0.05, length: 0.16 },
  /** A message closing (retail's Global Completion Beep, played by
   * CloseMessage): one short high note, by ear. */
  complete: { hz: 1568, peak: 0.05, length: 0.12 },
  /** The keyboard's highlight moving (retail's Global Keyboard Stroke 1,
   * at 0.88 against the scroll beep's 0.85): a light tick, a little noise
   * through a high band with a short high note, by ear. */
  stroke1: { band: 5200, q: 3, noise: 0.05, hz: 2350, peak: 0.025, length: 0.035 },
  /** A key pressed (Global Keyboard Stroke 2, 0.88): a firmer, lower click,
   * by ear. */
  stroke2: { band: 2600, q: 2, noise: 0.07, hz: 1180, peak: 0.035, length: 0.06 },
  /** A key refused (Global Error Message B, 0.85): two short low notes, the
   * second lower, by ear. */
  error: { notes: [330, 262], gap: 0.09, peak: 0.05, length: 0.11 },
  /** The flight: noise through a band that sweeps up and back, and a low
   * swell, over the level change's second. */
  fly: { seconds: 1, from: 260, to: 2600, q: 1.4, peak: 0.12, low: [70, 110], lowPeak: 0.05 },
  /** A game invitation ("Game Invite.wav"): three notes rising, a major
   * triad, the brightest of the four, by ear. */
  invite: { notes: [880, 1109, 1319], gap: 0.09, peak: 0.05, length: 0.2 },
  /** A friend request ("Friend Request.wav"): two notes rising a fourth, by ear. */
  request: { notes: [988, 1319], gap: 0.11, peak: 0.05, length: 0.18 },
  /** A friend coming online: a soft rise, by ear. */
  online: { from: 660, to: 990, peak: 0.035, length: 0.24 },
  /** A friend going offline: the same fall, by ear. */
  offline: { from: 990, to: 660, peak: 0.03, length: 0.24 },
} as const;

export interface DashSound {
  cue(kind: DashCue): void;
  dispose(): void;
}

const mutedByRoom = () => { try { return localStorage.getItem(SOUND.key) === "off"; } catch { return false; } };

export function createDashSound(): DashSound {
  let ctx: AudioContext | undefined;
  let out: GainNode | undefined;
  let noise: AudioBuffer | undefined;
  const wake = () => {
    if (!ctx) {
      const Ctor = window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
      if (!Ctor) return;
      ctx = new Ctor();
      out = ctx.createGain();
      out.gain.value = DASH_SOUND.level;
      out.connect(ctx.destination);
      noise = ctx.createBuffer(1, ctx.sampleRate, ctx.sampleRate);
      const d = noise.getChannelData(0);
      for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;
    }
    if (ctx.state === "suspended") void ctx.resume().catch(() => {});
  };
  const events = ["keydown", "pointerdown", "touchstart"] as const;
  for (const e of events) addEventListener(e, wake, { capture: true, passive: true });

  const tone = (at: number, from: number, to: number, peak: number, length: number) => {
    const osc = ctx!.createOscillator(), gain = ctx!.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(from, at);
    osc.frequency.exponentialRampToValueAtTime(to, at + length);
    gain.gain.setValueAtTime(0, at);
    gain.gain.linearRampToValueAtTime(peak, at + 0.008);
    gain.gain.exponentialRampToValueAtTime(0.0001, at + length);
    osc.connect(gain).connect(out!);
    osc.start(at);
    osc.stop(at + length + 0.05);
  };

  /** A keystroke: a burst of noise through a band, and a short note. */
  const stroke = (at: number, k: { band: number; q: number; noise: number; hz: number; peak: number; length: number }) => {
    const src = ctx!.createBufferSource(), band = ctx!.createBiquadFilter(), gain = ctx!.createGain();
    src.buffer = noise!;
    band.type = "bandpass";
    band.frequency.value = k.band;
    band.Q.value = k.q;
    gain.gain.setValueAtTime(k.noise, at);
    gain.gain.exponentialRampToValueAtTime(0.0001, at + k.length);
    src.connect(band).connect(gain).connect(out!);
    src.start(at, Math.random() * 0.5);
    src.stop(at + k.length + 0.02);
    tone(at, k.hz, k.hz * 0.9, k.peak, k.length);
  };

  const fly = (at: number) => {
    const F = DASH_SOUND.fly;
    const src = ctx!.createBufferSource(), band = ctx!.createBiquadFilter(), gain = ctx!.createGain();
    src.buffer = noise!;
    src.loop = true;
    band.type = "bandpass";
    band.Q.value = F.q;
    band.frequency.setValueAtTime(F.from, at);
    band.frequency.exponentialRampToValueAtTime(F.to, at + F.seconds * 0.55);
    band.frequency.exponentialRampToValueAtTime(F.from * 1.5, at + F.seconds);
    gain.gain.setValueAtTime(0, at);
    gain.gain.linearRampToValueAtTime(F.peak, at + F.seconds * 0.4);
    gain.gain.exponentialRampToValueAtTime(0.0001, at + F.seconds * 1.1);
    src.connect(band).connect(gain).connect(out!);
    src.start(at);
    src.stop(at + F.seconds * 1.2);
    const low = ctx!.createOscillator(), lowGain = ctx!.createGain();
    low.frequency.setValueAtTime(F.low[0], at);
    low.frequency.exponentialRampToValueAtTime(F.low[1], at + F.seconds);
    lowGain.gain.setValueAtTime(0, at);
    lowGain.gain.linearRampToValueAtTime(F.lowPeak, at + F.seconds * 0.5);
    lowGain.gain.exponentialRampToValueAtTime(0.0001, at + F.seconds * 1.1);
    low.connect(lowGain).connect(out!);
    low.start(at);
    low.stop(at + F.seconds * 1.2);
  };

  return {
    cue(kind) {
      if (!ctx || ctx.state !== "running" || mutedByRoom()) return;
      const t = ctx.currentTime;
      switch (kind) {
        case "move": { const m = DASH_SOUND.move; tone(t, m.from, m.to, m.peak, m.length); break; }
        case "select": {
          const s = DASH_SOUND.select;
          s.notes.forEach((hz, i) => tone(t + i * s.gap, hz, hz * 1.01, s.peak, s.length));
          break;
        }
        case "back": { const b = DASH_SOUND.back; tone(t, b.from, b.to, b.peak, b.length); break; }
        case "complete": { const c = DASH_SOUND.complete; tone(t, c.hz, c.hz, c.peak, c.length); break; }
        case "fly": fly(t); break;
        case "stroke1": stroke(t, DASH_SOUND.stroke1); break;
        case "stroke2": stroke(t, DASH_SOUND.stroke2); break;
        case "error": case "invite": case "request": {
          const e = DASH_SOUND[kind];
          e.notes.forEach((hz, i) => tone(t + i * e.gap, hz, hz, e.peak, e.length));
          break;
        }
        case "online": case "offline": { const o = DASH_SOUND[kind]; tone(t, o.from, o.to, o.peak, o.length); break; }
      }
    },
    dispose() {
      for (const e of events) removeEventListener(e, wake, { capture: true });
      void ctx?.close().catch(() => {});
    },
  };
}
