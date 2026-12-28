// The maps and prefabs saved in Forge, on the page
// (docs/apps/web-runtime/web-forge.md, "To and from the desktop"): each one is
// a download, and a file of the desktop's game or of ick's comes in here. The
// game lists them the next time it starts.

import { For, Show, createSignal, onMount } from "solid-js";
import { forgeRows, loadForge, saveForge, withImport, type ForgeFiles, type ForgeRow } from "./forgeKeep";
import { opfsStore } from "./liftCache";

const says = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function ForgeShelf() {
  const [files, setFiles] = createSignal<ForgeFiles>({});
  const [note, setNote] = createSignal("");
  let input!: HTMLInputElement;
  onMount(() => void opfsStore().then(loadForge).then(setFiles).catch((e) => setNote(says(e))));

  const download = (row: ForgeRow) => {
    const url = URL.createObjectURL(new Blob([files()[row.path]!], { type: "application/json" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = row.file;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 60_000);
  };
  const add = async (picked: File[]) => {
    try {
      const store = await opfsStore();
      if (!store) throw new Error("This browser keeps no files for the page, so the map cannot be added");
      const said: string[] = [];
      for (const file of picked) {
        const before = await loadForge(store);
        const got = withImport(before, file.name, await file.text());
        if ("why" in got) { said.push(got.why); continue; }
        setFiles(await saveForge(store, before, got.files));
        said.push(`${got.row.title} is in Forge when the game starts next`);
      }
      setNote(said.join(". "));
    } catch (e) {
      setNote(says(e));
    }
  };

  return (
    <section class="forge-shelf" aria-label="Forge maps">
      <Show when={forgeRows(files()).length}>
        <ul>
          <For each={forgeRows(files())}>{(row) => (
            <li>
              <button type="button" class="land-music" title={`Download ${row.file}`} onClick={() => download(row)}>
                {row.kind === "variant" ? `${row.title} on ${row.map ?? "an unknown map"}` : `${row.title} (prefab)`}
              </button>
            </li>
          )}</For>
        </ul>
      </Show>
      <button type="button" class="land-music" title="A .h2mapvariant or .h2prefab file from the desktop game or from ick" onClick={() => input.click()}>Add a Forge map</button>
      <input ref={input} type="file" multiple hidden accept=".h2mapvariant,.h2prefab"
        onChange={() => { void add([...(input.files ?? [])]); input.value = ""; }} />
      <Show when={note()}><p role="status">{note()}</p></Show>
    </section>
  );
}
