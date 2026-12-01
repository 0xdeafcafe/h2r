// What the game worker does at each animation frame
// (docs/runtime/web-runtime/web-runtime.md, "Pacing"): the steps that are
// due, then, when none of them presented, a frame drawn between the last
// two ticks. Whether a step is due is the runtime's (`h2rt_due`: the
// native pacer, asked rather than slept on), so the game runs at its own
// speed whatever the display's rate; this caps how much one frame may
// catch up.

/** `frame::StepOutcome::code` of a step that presented. */
export const PRESENTED = 0;

/** At most this many steps an animation frame. */
export const MAX_STEPS = 8;

/** Logical time one animation frame may run, in kernel ticks (100 ns): two
 * 30 Hz ticks, as the runtime's pacer drops a lag past that
 * (`machine::MAX_CATCH_UP`). */
export const MAX_CATCH_UP_TICKS = (2 * 1e7) / 30;

/** The runtime as a frame uses it. */
export interface FrameRuntime {
  /** A step is due now (`h2rt_due`). */
  due(): boolean;
  /** The kernel's logical clock (`h2rt_ticks`). */
  ticks(): number;
  /** One step with its input and service; its code. */
  step(): number;
  /** A frame between ticks drawn and shown (`h2rt_draw`). */
  draw?(): boolean;
}

export interface FrameResult {
  steps: number;
  /** The last step's code, or null when none ran. */
  code: number | null;
  /** A step presented (and drew the game's frame). */
  presented: boolean;
  /** No step presented, and a frame between ticks was drawn. */
  drawn: boolean;
  /** A step was still due when the frame stopped stepping. */
  capped: boolean;
}

/** One animation frame: step while due (up to `MAX_STEPS` and
 * `MAX_CATCH_UP_TICKS`), stopping at a code `runnable` refuses; then draw
 * between ticks if no step presented. */
export function runFrame(rt: FrameRuntime, runnable: (code: number) => boolean): FrameResult {
  const start = rt.ticks();
  let steps = 0;
  let code: number | null = null;
  let presented = false;
  let capped = false;
  while (rt.due()) {
    if (steps >= MAX_STEPS || rt.ticks() - start >= MAX_CATCH_UP_TICKS) {
      capped = true;
      break;
    }
    code = rt.step();
    steps++;
    if (code === PRESENTED) presented = true;
    if (!runnable(code)) return { steps, code, presented, drawn: false, capped };
  }
  const drawn = !presented && rt.draw ? rt.draw() : false;
  return { steps, code, presented, drawn, capped };
}
