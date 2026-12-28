#!/usr/bin/env bash
# Live needs a successful Linux job, even while the rest of CI is running.
# Only a Pages job from that same master push can supply production files.
set -euo pipefail
repo="repos/$GITHUB_REPOSITORY"
asked=${1:-}
runs="$repo/actions/workflows/ci.yml/runs?branch=master&event=push&per_page=100"
if [[ -n $asked ]]; then
    # Keep manual deploys independent of CI, including short commit IDs.
    sha=$(gh api "$repo/commits/$(jq -rn --arg ref "$asked" '$ref|@uri')" --jq .sha)
    [[ $sha =~ ^[0-9a-f]{40}$ ]] || exit 1
    echo "sha=$sha"
    runs="$runs&head_sha=$sha"
fi

# Job names include the caller's name for a reusable workflow. Read every page of the
# latest attempt, including the test matrices. Never substitute a different commit on an API error.
for ((page=1; ; page++)); do
    result=$(gh api "$runs&page=$page")
    candidates=$(jq -r --arg repo "$GITHUB_REPOSITORY" '
        .workflow_runs[] | select(.event == "push" and .head_branch == "master"
            and .head_repository.full_name == $repo)
        | [.id, .head_sha] | @tsv' <<< "$result")
    while read -r run commit; do
        [[ -n $run ]] || continue
        if [[ -n $asked && $commit != "$sha" ]]; then continue; fi
        jobs=$(gh api "$repo/actions/runs/$run/jobs?per_page=100" --paginate |
            jq -r --arg sha "$commit" '.jobs[] | select(.head_sha == $sha and .conclusion == "success") | .name')
        if [[ -z $asked ]]; then
            grep -Fxq 'Linux / ubuntu-latest' <<< "$jobs" || continue
            echo "sha=$commit"
        fi
        if grep -Fxq 'Pages / build' <<< "$jobs"; then
            echo "web_run=$run"
        fi
        exit 0
    done <<< "$candidates"
    if [[ $(jq '.workflow_runs | length' <<< "$result") -lt 100 ]]; then break; fi
done
[[ -n $asked ]] || { echo "No master push has passed Linux in CI" >&2; exit 1; }
