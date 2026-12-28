export const COPY_FILE = "h2r-halo2-disc.iso";
const CHUNK = 4 * 1024 * 1024;

/** The worker writes a few MiB at a time. A short write is an error. */
export async function copyBytes(
  from: Blob,
  to: Pick<FileSystemSyncAccessHandle, "write" | "flush">,
  signal: AbortSignal,
  progress: (bytes: number) => void,
) {
  for (let at = 0; at < from.size;) {
    signal.throwIfAborted();
    const data = await from.slice(at, at + CHUNK).arrayBuffer();
    signal.throwIfAborted();
    if (to.write(data, { at }) !== data.byteLength) {
      throw new DOMException("The browser could not write the whole disc.", "QuotaExceededError");
    }
    at += data.byteLength;
    progress(at);
  }
  signal.throwIfAborted();
  to.flush();
}
