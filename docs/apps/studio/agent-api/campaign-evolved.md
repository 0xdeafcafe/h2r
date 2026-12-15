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

## Live folder scans

`campaign-evolved.scan.open {path, definitions?, discard?}` starts a read-only inventory of a Campaign Evolved container folder on a worker. `path` is the folder and `definitions` is the optional directory of owner-supplied tag definition JSON. If omitted, Studio uses `H2_CAMPAIGN_EVOLVED_DEFS` when set. It returns an initial scan state.

Invalid folders answer `INVALID_PARAMS`. As with `source.open`, unsaved edits answer `REFUSED` unless `discard` is true; opening another source cancels the scan. Opening a container folder with `source.open` starts the same scan.

Indexes are read before tag payloads. Level containers precede the shared pool, with scenario, BSP and lighting tags first. The worker eagerly decodes tag payloads up to 32 MiB when their definitions are present; larger payloads and tags without a definition are marked deferred to bound eager work. File paths and sizes remain available for those entries.

`campaign-evolved.scan.state {cursor?}` returns `id`, `cursor`, `done`, `has_more`, `containers_found`, `containers_indexed`, `assets_total`, `assets_processed`, `assets_decoded`, `opens_pending`, `current` and `events`. The cursor defaults to zero: pass the returned cursor on the next poll to receive the next page of events; keep polling while `has_more` is true even after `done`. Processed includes errors and deferred assets; decoded counts successful typed decodes.

Container events carry `path`, `format`, `status` and, when available, `entries`, `mount` or `error`; file events carry `path` and `files` with `name` and `size`; asset events carry `container`, `name`, `class`, `size`, and, when available, `group`, `version`, `facts`, `deferred` or `error`. A general error event has `kind`, `error` and sometimes `path`.

`current` is the path being read or null; an out-of-range cursor resets to zero. Status changes and errors are events, so clients retain and update earlier rows. `NO_DOCUMENT` means no scan is open.

`campaign-evolved.scan.asset.open {container, name}` schedules an indexed tag for on-demand decoding. Both strings come from an asset event: `container` is the container path and `name` the asset name. It returns `{id, container, name, status: "scheduled"}`; poll `campaign-evolved.scan.state` for an `asset` event with `status: "opening"` followed by `status: "opened"`, with `error` on failure.

`opens_pending` counts outstanding on-demand reads; `done` describes the initial scan and does not wait for these reads. Up to four reads can be in flight. A missing scan answers `NO_DOCUMENT`; an unknown or unavailable asset answers `REFUSED`. Opening another source cancels the read.

The focused `api::campaign_evolved_scan::tests` and `app::campaign_evolved_scan::tests` cover method validation, cursor paging, container errors, cancellation and on-demand reads.
