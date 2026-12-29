# Continuous integration

Status: Built. Reusing test passes depends on the [ledger checks](build-speed.md#4-the-test-ledger).
Code: [.github/workflows/ci.yml](../../.github/workflows/ci.yml). Tests: `scripts/tests/ci.sh`.
Switch: none.

[Preflight](../../.github/workflows/preflight.yml) checks patch
whitespace, routing, the lock file, crate layers, the crate table and
documentation. In CI it runs beside everything else: a broken link fails
the run and stops nothing. The branch check does the same. The other
standalone workflows run it once, first.

## What runs together

Every row starts at once, as soon as the paths are read. A compiler failure
stops its dependent work. GitHub cancels the other members of the
same fail-fast matrix. Jobs outside that matrix can finish.

| Work | What runs in parallel | What waits |
|---|---|---|
| Types | Feature comparison, wasm32, CLI, Studio launcher and web, Studio Clippy | The host CLI check follows the desktop check on the same runner |
| [Package tests](build-speed.md#5-the-gate) | Workspace, Studio, Mac and Windows Studio | Each suite uses its own plan and build. Only its parts wait for that build |
| [Windows](../apps/app/windows.md#windows-ci) | Desktop checks and release packaging | Desktop tests follow the Windows workspace check. Studio runs separately |
| [iOS](../apps/h2host/ios.md#ci) | Swift checks and the Rust library | The Swift tests follow type checking |
| [Xbox](../apps/uwp-host/xbox.md#building) | Host tests and the release build | The import check reads the linked application |
| [Buck](buck.md#ci) | Generated rules and the release build | The build uses its own checkout of the committed rules |

A failed test part writes names and messages to its job summary.
The other parts and suites finish. The ledger reads the reports after
the last part of that suite. An empty plan succeeds without a builder.
The [branch check](../apps/cli/building.md#check-a-branch) runs optional
type checks alongside the requested tests, and each check lists all its
errors whatever the others find.

With more than one part, Studio's tests
build on a machine of their own and the parts share them; the other
packages run where they are built.

## Which revision runs

The [CLI guide](../apps/cli/building.md#ci) describes push selection,
the six-hour schedule, the daily full run and manual dispatch.
The [XBE check](xbe-ci.md) has its own schedule and preflight.

On a master push the two [Live inputs](../live/live-worker/live-worker-deploy.md#deploy-from-ci)
start after path selection. They remain eligible when docs fail.
Only `Linux / ubuntu-latest` qualifies the push. Only `Pages / build`
on that push can supply the browser bundle. Pull requests use separate
jobs.

## Offline checks

Run `scripts/tests/ci.sh` for the job dependencies, cancellation policy,
path selection, schedule guard and Live selection. Run `actionlint` for
the workflow syntax and reusable workflow interfaces.
