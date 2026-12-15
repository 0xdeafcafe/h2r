# Campaign Evolved container browser

Status: Built. One container and a folder use the same background browser.
Code: `crates/apps/studio/src/app/campaign_evolved_scan.rs`, `api/campaign_evolved_scan.rs`, `ui/campaign_evolved_scan.rs`.

## Open a source

`campaign-evolved.definitions {path?}` reads the effective schema folder, or
validates and saves a supplied folder in Studio's data root. Saving requires
valid JSON definitions for `scnr` and `sbsp`. A game-content directory such
as Paks is refused before replacing the setting.

The result is `{path, saved}`. A saved setting applies to the next source
or import opened. Explicit source parameters take precedence, followed by
the environment default and the saved setting. The folder contains the
external `haloce_evolved` registry's schema JSON files.

`campaign-evolved.open` and `campaign-evolved.scan.open` take `path`, optional
`definitions` and optional `discard`. The path is one `.utoc`, one legacy
`.pak`, or a folder of containers. They return immediately with a scan id,
cursor and initial counters. A missing path or unsupported file answers
`INVALID_PARAMS` before replacing the current source.

`campaign-evolved.open` also accepts `map`, a container stem, when `path`
is a folder. The worker opens that container. Clients poll
`campaign-evolved.scan.state` instead of expecting a synchronous inventory.

```json
{"method":"campaign-evolved.open","params":{"path":"/path/Paks/pakchunk510-Windows.utoc","definitions":"/path/definitions"}}
```

Opening another source cancels the previous worker and clears its selection.
Unsaved edits answer `REFUSED` unless `discard` is true. Source containers
remain read only. Unreal package files are indexed without being executed.

## Live folder scans

`campaign-evolved.scan.state {cursor?}` returns `id`, `source`, `cursor`,
`done`, `has_more`, `containers_found`, `containers_indexed`, `assets_total`,
`assets_processed`, `assets_decoded`, `assets_deferred`, `errors`,
`opens_pending`, `current` and `events`. Pass the returned cursor on the next
poll, including after `done` while `has_more` is true.

Indexes arrive before payloads. Asset rows first have status `indexed`,
then `ready`, `on_demand` or `error`. Level containers precede the shared
pool, with scenario, BSP and lighting tags first. Eager decoding is limited
to payloads of 32 MiB; larger tags and those without definitions remain
available on demand.

Container events contain `path`, `format`, `status`, and indexed metadata
`entries`, `mount` and `assets`. File events contain `path` and a `files`
array of names and sizes. Asset events contain `container`, `name`, `class`,
`size`, `status`, and available framing, facts, scenario counts or errors.

Clients merge rows by container path or by the asset's container and name.
Status-only container events retain earlier metadata. An out-of-range
cursor resets to zero. A missing scan answers `NO_DOCUMENT`.

Completion uses processed counts, with decoded, on-demand and error totals
shown separately. `errors` includes container and definition failures.
On-demand results update the asset totals; `done` describes the initial
scan and does not wait for explicit inspections.

## Select and inspect

`campaign-evolved.scan.view {container?, kind?, type?, state?}` reads or changes
the browser's filters. `kind` is `tags` or `files`; `state` is `all`,
`ready`, `on_demand` or `error`. Empty container and type strings clear
those filters. Search and errors-only filtering use `imports.view`.

The method returns the four current filter values. Invalid states, kinds
or unavailable containers answer `INVALID_PARAMS` before changing the view.
Legacy paks default to package files. The window and the API share these
filter values, including while new rows arrive.

`campaign-evolved.scan.asset.select {container, name}` selects an indexed
Halo tag without decoding. `campaign-evolved.scan.file.select` takes the
same parameters for an indexed package file. Both return `{asset}` and
open its cached metadata in a read-only source document while the browser
stays visible. An unknown row answers `REFUSED`.

`campaign-evolved.scan.asset.open {container, name}` selects a tag and
schedules a full decode on a worker. It returns `{id, container, name,
status: "scheduled"}`. Up to four reads can be in flight; replacing the
source cancels them.

`campaign-evolved.scan.asset.state {}` returns `{asset}` for the selection,
or null with no selected asset. An inspection moves through `opening` to
`opened`; its `error` or `deferred` field explains an unavailable result.
Successful results include up to 256 root fields with name, type and value.
Blocks and raw buffers show counts rather than dumping their contents.

Source documents have their own tabs and close buttons. Selecting another
asset keeps an open map in its own tab. Tabs from a replaced source explain
that the container must be reopened.

A selected scenario offers **Import level…**. E10 opens the existing map
import view with the source, destination and conversion limitations before
**Import** starts the job. Other scenarios remain available for inspection.
See [the import API](agent-api.md#campaign-evolved-imports).

The focused `api::campaign_evolved_scan::tests`,
`app::campaign_evolved_scan::tests` and `ui::campaign_evolved_scan::tests`
cover validation, selection, cursor paging, filtering, cancellation and
on-demand reads. The install-backed API test also checks E10 scenario counts
and inspection of its root fields.
