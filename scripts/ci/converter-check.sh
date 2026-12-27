#!/usr/bin/env bash
# Keep the export, locations, symbols and diagnostic text on the runner.
set -euo pipefail
export LC_ALL=C
private="$RUNNER_TEMP/converter-inputs"
out="$RUNNER_TEMP/export"
summary="$RUNNER_TEMP/converter-counts.tsv"
case "$1" in
validate)
    [[ $REV =~ ^[0-9a-f]{40}$ ]]
    [[ $PROFILE =~ ^[a-zA-Z0-9_-]+[.]toml$ && -f scripts/port-plan/$PROFILE ]]
    [[ -z $CUT || $CUT =~ ^[a-z0-9][a-z0-9_-]{0,62}$ ]]
    case "$TYPING" in
        unsigned) ;;
        signatures|owners) test -n "$CUT" ;;
        *) exit 1 ;;
    esac
    ;;
prepare)
    git -C .converter merge-base --is-ancestor "$REV" HEAD
    git -C .converter checkout --detach "$REV"
    git -C .converter lfs pull
    scripts/ci/install-rust.sh
    mv .converter "$RUNNER_TEMP/source"
    cargo build --release --locked --manifest-path "$RUNNER_TEMP/source/Cargo.toml" --target-dir "$RUNNER_TEMP/tools"
    ;;
fetch)
    mkdir -m 700 "$private"
    scripts/ci/fetch-xbe.sh "$private/default.xbe"
    if [[ -n $CUT ]]; then
        files=(target.txt)
        if [[ $TYPING != unsigned ]]; then files+=(signatures.tsv); fi
        if [[ $TYPING == owners ]]; then
            files+=(owners.tsv fields.tsv globals.tsv modules.tsv variants.tsv)
        fi
        for file in "${files[@]}"; do
            aws s3 cp "s3://h2-host-data/ci/oxidise/$CUT/$file" "$private/$file" \
                --endpoint-url "https://$ACCOUNT.r2.cloudflarestorage.com" --region auto --only-show-errors
            test -s "$private/$file"
        done
    fi
    ;;
check)
    bin="$RUNNER_TEMP/tools/release/oxidise"
    args=(binary "$private/default.xbe" --profile "scripts/port-plan/$PROFILE" --hooks --learned-reconstruction --out "$out")
    if [[ -n $CUT ]]; then args+=(--entries "$private/target.txt"); fi
    if [[ $TYPING != unsigned ]]; then args+=(--signatures "$private/signatures.tsv"); fi
    if [[ $TYPING == owners ]]; then args+=(--owners "$private"); fi
    printf 'metric\tcount\n' > "$summary"
    trap 'cat "$summary"; sed "s/^/    /" "$summary" >> "$GITHUB_STEP_SUMMARY"' EXIT
    "$bin" "${args[@]}" >"$RUNNER_TEMP/export.log" 2>&1 || { echo "Export failed"; exit 1; }
    awk -F '\t' 'NR>1 {n[$2]++} END {for(i in n) if(i~/^(emitted|bridged|skipped)$/)print i "\t" n[i]}' "$out/entries.tsv" | sort >> "$summary"
    if [[ -n $CUT ]]; then
        awk -F '\t' 'NR==FNR{want["x"$1]=1;next} ("x"$1 in want)&&($2=="emitted"||$2=="bridged"){n++}
            END{print "targets\t" length(want) "\nconverted_targets\t" n+0}' "$private/target.txt" "$out/entries.tsv" >> "$summary"
    fi
    "$bin" check "$out" >"$RUNNER_TEMP/wiring.log" 2>&1 || { echo "Wiring check failed"; exit 1; }
    cd "$out"
    status=0
    CARGO_PROFILE_DEV_DEBUG=0 cargo check --workspace --offline -j 1 --keep-going --message-format=json \
        >"$RUNNER_TEMP/diagnostics.jsonl" 2>"$RUNNER_TEMP/cargo.log" || status=$?
    jq -r 'select(.reason=="compiler-message" and .message.level=="error") |
        (.message.code.code // "") | if test("^E[0-9]{4}$") then . else "unclassified" end' \
        "$RUNNER_TEMP/diagnostics.jsonl" | sort | uniq -c | awk '{print $2 "\t" $1}' >> "$summary"
    printf 'cargo_exit\t%d\n' "$status" >> "$summary"
    exit "$status"
    ;;
*) exit 1 ;;
esac
