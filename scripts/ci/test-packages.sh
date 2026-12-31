#!/usr/bin/env bash
# Comma-separated package names are data, never extra Cargo switches.
set -euo pipefail

packages() {
    [[ $1 =~ ^[a-zA-Z0-9_][a-zA-Z0-9_-]*(,[a-zA-Z0-9_][a-zA-Z0-9_-]*)*$ ]] ||
        { echo 'Expected comma-separated package names' >&2; return 2; }
    IFS=, read -ra names <<< "$1"
    flags=()
    for name in "${names[@]}"; do flags+=(-p "$name"); done
}

case $1 in
    errors)
        packages "$ERRORS"
        cargo check --locked --keep-going --tests "${flags[@]}"
        ;;
    docs)
        packages "$DOCS"
        cargo test --locked --doc --no-fail-fast "${flags[@]}"
        ;;
    archive)
        packages "$PACKAGES"
        # Studio's program holds two tests, which Linux runs. Building it reads
        # Studio's whole crate a second time, most of an hour on the Mac runner.
        if [[ $SUITE == apple ]]; then flags+=(--lib --test '*'); fi
        cargo nextest archive --locked --profile xtask --timings "${flags[@]}" \
            --archive-file "$RUNNER_TEMP/tests.tar.zst"
        ;;
    run)
        opts=(--profile xtask --no-fail-fast --no-tests=warn)
        case $SUITE in
            apple|studio|windows)
                drawn=$(cat scripts/ci/studio-gpu.filter)
                # The macOS modules include tests compiled only on Apple.
                apple="($drawn) | test(/^(asset_maker::code|device_build|dock_start|rules_web(_assets)?|play::(picture|pane_size)|ui::(console::terminal|native_menu|rules_slot|screens::game_type::web))::/) | test(/::(asset_maker_tests|jobs_tests)::/)"
                case $SUITE in
                    # The tables of what each control does are kept as Linux writes them,
                    # with its keys and its words, and are read there.
                    apple) FILTER="($apple) & not test(/^headless::hits::/)" ;;
                    studio) FILTER="not (package(=studio) & ($apple))" ;;
                    windows)
                        export H2_STUDIO_NO_GPU=1
                        FILTER="not (test(/_disc(::|$)/) | test(/(^|::)disc_/) | $drawn)"
                        ;;
                esac
                ;;
        esac
        if [[ -n $FILTER ]]; then
            opts+=(-E "$FILTER" --status-level pass --final-status-level pass)
        fi
        if [[ $PARTS == 1 ]]; then
            packages "$PACKAGES"
            opts+=(--locked --timings "${flags[@]}")
        else
            opts+=(--archive-file "$RUNNER_TEMP/tests.tar.zst" --workspace-remap "$GITHUB_WORKSPACE"
                --extract-to "$GITHUB_WORKSPACE" --extract-overwrite --partition "hash:$PART/$PARTS")
        fi
        cargo nextest run "${opts[@]}"
        ;;
    *) exit 2 ;;
esac
