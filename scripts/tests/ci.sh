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
            cat <<JSON
{"jobs":[
 {"name":"Linux / ubuntu-latest","head_sha":"$older","conclusion":"$linux"},
 {"name":"Pages / build","head_sha":"$older","conclusion":"$pages"},
 {"name":"Studio / Studio (api)","head_sha":"$older","conclusion":"failure"}]}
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
mkdir "$dir/game" "$dir/studio"
for file in h2-web.wasm game/{web_runtime.js,web_runtime_bg.wasm,lift_web.wasm} \
    studio/{studio-web.js,studio-web_bg.wasm,imgui-sys-v1.js,imgui-sys-v1.wasm,imgui-sys-v1-wrapper.js}; do
    echo test > "$dir/$file"
done
scripts/ci/check-web-modules.sh "$dir"
: > "$dir/studio/imgui-sys-v1.wasm"
if scripts/ci/check-web-modules.sh "$dir"; then echo 'Accepted empty provider' >&2; exit 1; fi
echo 'CI routing, deploy selection and module checks passed'
