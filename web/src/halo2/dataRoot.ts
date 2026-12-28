/// <reference lib="webworker" />
// The data root kept between visits (crates/apps/web-runtime/src/data_root.rs):
// a pack file and its index in the origin private file system, which the web
// runtime reads and writes as `which` 0 and 1. The game's worker and Studio's
// (otherGamesWorker.ts) both have it from here, so a level converted for one is
// there for the other. One worker holds the two files at a time: the browser
// gives them to no second one until it is closed.

const PACK = "h2-data.pack";
const INDEX = "h2-data.index";

/** Why another worker can't have the files now. */
export const HELD = "another tab of this page holds it";

/** Whether anything was ever kept. It takes no hold of the files. */
export async function hasDataRoot(): Promise<boolean> {
  try {
    const dir = await navigator.storage.getDirectory();
    return (await (await dir.getFileHandle(INDEX)).getFile()).size > 0;
  } catch {
    return false;
  }
}

/** The two files for a runtime whose memory is `bytes`. `open` answers null when
 * they are open, else why nothing is kept. */
export function dataRoot(bytes: (ptr: number, len: number) => Uint8Array, failure: (e: unknown) => string) {
  let files: [FileSystemSyncAccessHandle, FileSystemSyncAccessHandle] | null = null;
  return {
    async open(): Promise<string | null> {
      const storage = (self.navigator as Navigator | undefined)?.storage;
      if (!storage || typeof storage.getDirectory !== "function") return "this browser has no origin private file system";
      try {
        const dir = await storage.getDirectory();
        const pack = await (await dir.getFileHandle(PACK, { create: true })).createSyncAccessHandle();
        try {
          files = [pack, await (await dir.getFileHandle(INDEX, { create: true })).createSyncAccessHandle()];
        } catch (e) {
          pack.close();
          throw e;
        }
        return null;
      } catch (e) {
        return (e as { name?: string })?.name === "NoModificationAllowedError" ? HELD : failure(e);
      }
    },
    close() {
      files?.forEach((f) => f.close());
      files = null;
    },
    /** The runtime's `h2rt.pack_*`. */
    imports: {
      pack_read: (which: number, offset: number, ptr: number, len: number): number => files![which]!.read(bytes(ptr, len), { at: offset }),
      pack_write: (which: number, offset: number, ptr: number, len: number): number => files![which]!.write(bytes(ptr, len), { at: offset }),
      pack_size: (which: number): number => files?.[which]?.getSize() ?? 0,
      pack_truncate(which: number, size: number) {
        files![which]!.truncate(size);
      },
      pack_flush(which: number) {
        files![which]!.flush();
      },
    },
  };
}
