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
    case "$TYPING" in
        unsigned|signatures|owners|inputs) ;;
        *) exit 1 ;;
    esac
    ;;
symbols)
    umask 077
    mkdir -p "$private"
    endpoint="https://$ACCOUNT.r2.cloudflarestorage.com"
    # Keep object names and all symbol data off the Actions log.
    aws s3api list-objects-v2 --bucket h2-host-data --region auto --endpoint-url "$endpoint" \
        --output json --query 'Contents[?ends_with(Key, `signatures.tsv`) || ends_with(Key, `halo2ship.map`)].Key' \
        > "$private/keys.json" || { echo "Symbol inventory unavailable"; exit 1; }
    maps=$(jq '[.[]? | select(endswith("halo2ship.map"))] | length' "$private/keys.json")
    found=0
    while IFS= read -r -d '' key; do
        aws s3api get-object --bucket h2-host-data --key "$key" --region auto --endpoint-url "$endpoint" \
            "$private/candidate" > /dev/null 2>"$private/download.log" || continue
        if [[ $(sha256sum "$private/candidate" | cut -d' ' -f1) == 314cb180708b1062a46951b9d5c765cd2027a39e15f7763c032dbdd46d0ab277 ]]; then
            mv "$private/candidate" "$private/signatures.tsv"
            found=1
            break
        fi
    done < <(jq -j '.[]? | select(endswith("signatures.tsv")) | ., "\u0000"' "$private/keys.json")
    printf 'metric\tcount\nmatching_signatures\t%d\nmap_candidates\t%d\n' "$found" "$maps" | tee "$summary" >> "$GITHUB_STEP_SUMMARY"
    cat "$summary"
    [[ $TYPING == inputs || $found == 1 ]] || { echo "No verified signatures available for typed CI"; exit 1; }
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
    mkdir -p -m 700 "$private"
    scripts/ci/fetch-xbe.sh "$private/default.xbe"
    ;;
check)
    bin="$RUNNER_TEMP/tools/release/oxidise"
    args=(binary "$private/default.xbe" --profile "scripts/port-plan/$PROFILE" --hooks --learned-reconstruction)
    if [[ $TYPING != unsigned ]]; then args+=(--signatures "$private/signatures.tsv"); fi
    printf 'metric\tcount\n' > "$summary"
    trap 'cat "$summary"; sed "s/^/    /" "$summary" >> "$GITHUB_STEP_SUMMARY"' EXIT
    if [[ $TYPING == owners ]]; then
        seed="$RUNNER_TEMP/seed"
        "$bin" "${args[@]}" --out "$seed" >"$private/seed.log" 2>&1 || { echo "Signature export failed"; exit 1; }
        # Used only for table ranking. This is not the game's graph population.
        tail -n +2 "$seed/index.tsv" | cut -f1 | sort -u > "$private/target.txt"
        test -s "$private/target.txt"
        scripts/port-plan/tables/generate.sh "$seed" "$private/signatures.tsv" "$private/tables" \
            >"$private/generate.log" 2>&1 || { echo "Table generation failed"; exit 1; }
        for table in owners fields globals; do
            awk -v t="$table" 'END{print t "\t" NR-1}' "$private/tables/$table.tsv" >> "$summary"
        done
        args+=(--owners "$private/tables")
    fi
    "$bin" "${args[@]}" --out "$out" >"$RUNNER_TEMP/export.log" 2>&1 || { echo "Export failed"; exit 1; }
    awk -F '\t' 'NR>1 {n[$2]++} END {for(i in n) if(i~/^(emitted|bridged|skipped)$/)print i "\t" n[i]}' "$out/entries.tsv" | sort >> "$summary"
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
