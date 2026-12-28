#!/usr/bin/env bash
# The public runs endpoint needs no token. A rate limit or unavailable
# history costs a run, never a check. A push only runs part of CI.
set -euo pipefail
workflow=$1
run=true
if [[ $GITHUB_EVENT_NAME == schedule && $GITHUB_REF == refs/heads/master && ${FULL:-false} != true ]]; then
    url="$GITHUB_API_URL/repos/$GITHUB_REPOSITORY/actions/workflows/$workflow/runs"
    if result=$(curl --fail --silent --show-error --max-time 12 \
            "$url?branch=master&head_sha=$GITHUB_SHA&status=success&per_page=100"); then
        if jq -e --arg sha "$GITHUB_SHA" --arg repo "$GITHUB_REPOSITORY" --arg id "$GITHUB_RUN_ID" '
            any(.workflow_runs[]; .head_sha == $sha and .head_branch == "master"
                and .head_repository.full_name == $repo and .conclusion == "success"
                and (.id | tostring) != $id
                and (.event == "schedule" or .event == "workflow_dispatch"))
        ' <<< "$result" >/dev/null; then
            echo "::notice::$workflow has already passed on master at $GITHUB_SHA"
            run=false
        fi
    else
        echo '::warning::Cannot verify a previous pass. Running checks.'
    fi
fi
echo "run=$run" >> "$GITHUB_OUTPUT"
