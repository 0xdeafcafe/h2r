#!/usr/bin/env bash
# Exercise routing and production selection offline. No API credentials needed.
set -euo pipefail
cd "$(dirname "$0")/../.."

expect() {
    if [[ $1 != "$2" ]]; then
        printf 'Expected [%s], got [%s]\n' "$1" "$2" >&2
        exit 1
    fi
}

paths() {
    local expected
    expected=$(printf 'pages=%s\nstudio=%s' "$1" "$2")
    shift 2
    expect "$expected" "$(printf '%s\0' "$@" | scripts/ci/paths.sh)"
}
paths false false docs/README.md $'x\nweb/src/halo2/test'
paths false true crates/runtime/background/src/lib.rs
paths false true crates/apps/studio-director/src/director/live/place.rs
paths false true content/new-map/incursion.yaml
paths false true content/incursion/local-cover.json
paths false true crates/tools/starter-templates/src/lib.rs
paths true false web/src/halo2/room.ts
paths true true crates/apps/studio/src/lib.rs
paths true true crates/apps/studio-proto/src/lib.rs scripts/game-web.sh
paths true true Cargo.lock
paths true true .github/actions/setup/action.yml
paths false true .github/workflows/tests.yml
paths false true scripts/ci/studio-gpu.filter
paths false true crates/tools/level-picture/src/lib.rs
# Live reads the exact caller / callee names, even on a docs-only failure.
grep -A1 '^  linux:$' .github/workflows/ci.yml | grep -Fxq '    name: Linux'
grep -A1 '^  linux:$' .github/workflows/linux.yml | grep -Fxq '    name: ubuntu-latest'
grep -A1 '^  pages:$' .github/workflows/ci.yml | grep -Fxq '    name: Pages'
grep -A1 '^  build:$' .github/workflows/pages.yml | grep -Fq 'runs-on: ubuntu-latest'

# Check the actual edges in the workflow files. A type matrix or another
# platform's archive must not become a prerequisite for an independent job.
job_field() {
    awk -v job="$2:" -v field="$3:" '
        /^jobs:$/ { jobs = 1 }
        jobs && /^  [a-zA-Z0-9_-]+:/ { active = ($1 == job) }
        active && $1 == field { sub(/^[[:space:]]*[^:]*:[[:space:]]*/, ""); print; exit }
    ' ".github/workflows/$1.yml"
}

# Nothing waits for the docs: every job starts once the paths are read.
for job in repo types linux-check buck ios xbox studio tests windows pages-check linux pages; do
    expect changes "$(job_field ci "$job" needs)"
done
for pair in windows/build buck/buck ios/ios xbox/uwp; do
    expect repo "$(job_field "${pair%/*}" "${pair#*/}" needs)"
    expect true "$(job_field "${pair%/*}" "${pair#*/}" fail-fast)"
done
expect '[desktop, package]' "$(job_field windows build target)"
for pair in windows/studio studio/check studio/tests; do
    expect repo "$(job_field "${pair%/*}" "${pair#*/}" needs)"
done
expect plan "$(job_field tests build needs)"
expect '[plan, build]' "$(job_field tests test needs)"
# A branch check starts everything at once, and each check says all it has.
for job in repo tests studio types; do
    expect selection "$(job_field check "$job" needs)"
done
for pair in ci/tests ci/types check/types studio/tests tests/test; do
    expect false "$(job_field "${pair%/*}" "${pair#*/}" fail-fast)"
done

# Only the older push passed Linux. An unrelated CI failure is immaterial.
export GITHUB_REPOSITORY=owner/project
older=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
newer=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
manual=cccccccccccccccccccccccccccccccccccccccc
gh() {
    case $2 in
        */commits/ccccccc) echo "$manual" ;;
        */workflows/ci.yml/runs\?branch=master\&event=push\&*)
            cat <<JSON
{"workflow_runs":[
 {"id":5,"event":"pull_request","head_branch":"master","head_repository":{"full_name":"owner/project"},"head_sha":"$newer"},
 {"id":4,"event":"push","head_branch":"master","head_repository":{"full_name":"fork/project"},"head_sha":"$newer"},
 {"id":3,"event":"push","head_branch":"other","head_repository":{"full_name":"owner/project"},"head_sha":"$newer"},
 {"id":2,"event":"push","head_branch":"master","head_repository":{"full_name":"owner/project"},"head_sha":"$newer"},
 {"id":1,"event":"push","head_branch":"master","head_repository":{"full_name":"owner/project"},"head_sha":"$older"}]}
JSON
            ;;
        */runs/2/jobs\?*)
            cat <<JSON
{"jobs":[
 {"name":"Linux / ubuntu-latest","head_sha":"$newer","conclusion":null},
 {"name":"Linux / ubuntu-latest","head_sha":"$older","conclusion":"success"},
 {"name":"Pages / build","head_sha":"$newer","conclusion":"success"}]}
JSON
            ;;
        */runs/1/jobs\?*)
            [[ $3 == --paginate ]] || return 1
            echo '{"jobs":[{"name":"tests / Linux / ubuntu-latest","conclusion":"success"}]}'
            cat <<JSON
{"jobs":[
 {"name":"Linux / ubuntu-latest","head_sha":"$older","conclusion":"$linux"},
 {"name":"Pages / build","head_sha":"$older","conclusion":"$pages"},
 {"name":"tests / tests (1 of 10)","head_sha":"$older","conclusion":"failure"}]}
JSON
            ;;
        *) echo "Unexpected request $2" >&2; return 1 ;;
    esac
}
pick() ( source scripts/ci/live-commit.sh "$@" )
linux=success
pages=success
expect "sha=$older"$'\nweb_run=1' "$(pick)"
pages=skipped
expect "sha=$older" "$(pick)"
linux=failure
if pick; then echo 'Accepted failed Linux job' >&2; exit 1; fi
expect "sha=$manual" "$(pick ccccccc)"

dir=$(mktemp -d "${TMPDIR:-${RUNNER_TEMP:?}}/ci.XXXXXXXX")
trap 'rm -rf "$dir"' EXIT
# Mock only the anonymous GET used by the schedule guard.
scheduled() (
    export GITHUB_API_URL=https://example.invalid GITHUB_EVENT_NAME=${1:-schedule}
    export GITHUB_OUTPUT="$dir/output" GITHUB_RUN_ID=11 GITHUB_SHA=$newer GITHUB_REF=refs/heads/master
    export FULL=${2:-false}
    : > "$GITHUB_OUTPUT"
    curl() {
        [[ ${!#} == *"actions/workflows/ci.yml/runs?branch=master&head_sha=$newer&status=success"* ]] || return 2
        [[ $event != unavailable ]] || return 1
        cat <<JSON
{"workflow_runs":[{"id":10,"event":"$event","conclusion":"$conclusion","head_branch":"master","head_repository":{"full_name":"$source_repo"},"head_sha":"$head"}]}
JSON
    }
    source scripts/ci/scheduled.sh ci.yml >&2
    cat "$GITHUB_OUTPUT"
)
source_repo=owner/project
head=$newer
conclusion=success
event=schedule
expect run=false "$(scheduled)"
expect run=true "$(scheduled schedule true)"
expect run=true "$(scheduled workflow_dispatch)"
event=workflow_dispatch
expect run=false "$(scheduled)"
event=push
expect run=true "$(scheduled)"
event=schedule
expect run=true "$(head=$older scheduled)"
expect run=true "$(source_repo=fork/project scheduled)"
expect run=true "$(conclusion=failure scheduled)"
expect run=true "$(event=unavailable scheduled)"

mkdir "$dir/game" "$dir/studio"
for file in h2-web.wasm game/{web_runtime.js,web_runtime_bg.wasm,lift_web.wasm} \
    studio/{studio-web.js,studio-web_bg.wasm,imgui-sys-v1.js,imgui-sys-v1.wasm,imgui-sys-v1-wrapper.js}; do
    echo test > "$dir/$file"
done
scripts/ci/check-web-modules.sh "$dir"
: > "$dir/studio/imgui-sys-v1.wasm"
if scripts/ci/check-web-modules.sh "$dir"; then echo 'Accepted empty provider' >&2; exit 1; fi
echo 'CI routing, deploy selection and module checks passed'
