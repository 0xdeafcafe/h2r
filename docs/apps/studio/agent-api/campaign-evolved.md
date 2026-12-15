# Campaign Evolved container inventory

`campaign-evolved.open` opens one Campaign Evolved container as a read-only source.
`path` is a `.utoc` file, a legacy `.pak`, or a containing folder. `map` is the
container stem, such as `pakchunk510-Windows`; `discard` optionally confirms
replacing the current view.

The result includes the selected map, source path, open log and `inventory`.
The inventory contains the mount point, package directory index grouped by
folder, UE file counts, tag framing rows and decoded scenario facts.

When `CAMPAIGN_EVOLVED_DEFINITIONS` names the owner's local tag definitions directory,
the scenario facts include ordered BSP references and lighting references,
player start positions, trigger volume count, and each BSP's clusters,
materials and instances. Without definitions, the package and framing
inventory remains available.

```json
{"method":"campaign-evolved.open","params":{"path":"/path/Paks/pakchunk510-Windows.utoc","map":"pakchunk510-Windows"}}
```

The container is read only. The UE package files are inventoried and are not
loaded or executed. The source data shape is described in
[`view.md`](../../../games/campaign-evolved/view.md).
