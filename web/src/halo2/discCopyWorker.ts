import { COPY_FILE, copyBytes } from "./discCopyBytes";

const scope = self as unknown as DedicatedWorkerGlobalScope;
const abort = new AbortController();

async function copy(image: File) {
  const dir = await scope.navigator.storage.getDirectory();
  const handle = await dir.getFileHandle(COPY_FILE, { create: true });
  const access = await handle.createSyncAccessHandle();
  try {
    access.truncate(0);
    await copyBytes(image, access, abort.signal, (bytes) => scope.postMessage({ kind: "progress", bytes }));
  } finally {
    access.close();
  }
}

scope.onmessage = ({ data }) => {
  if (data.kind === "cancel") abort.abort();
  else if (data.kind === "copy") {
    void copy(data.image).then(
      () => scope.postMessage({ kind: "done" }),
      (error: Error) => scope.postMessage({ kind: "failed", name: error.name, message: error.message }),
    );
  }
};
