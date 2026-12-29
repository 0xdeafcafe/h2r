// What /ick says when Studio's module ends without a word of its own. A Rust panic tells the page itself
// (crates/apps/studio/src/web/run.rs, `start`); a module that runs out of memory only traps.

export interface Stopped {
  message: string;
  detail: string;
}

/** The words for `error`, or null where it is not the module's end. */
export function stopped(error: unknown): Stopped | null {
  if (!(error instanceof WebAssembly.RuntimeError)) return null;
  const detail = error.stack ?? error.message;
  return /rust_oom|handle_alloc_error|alloc_error_handler/.test(detail)
    ? { message: "The editor ran out of memory. What you saved is kept.", detail }
    : { message: "The editor stopped. What you saved is kept.", detail };
}
