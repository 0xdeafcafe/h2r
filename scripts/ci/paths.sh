#!/usr/bin/env bash
# Read git diff --no-renames --name-only -z. A rename checks both paths.
set -euo pipefail
pages=false
studio=false
while IFS= read -r -d '' path; do
    case "$path" in
        .github/workflows/ci.yml|.github/actions/setup/*|.github/actions/lfs/*|scripts/ci/paths.sh|Cargo.lock|Cargo.toml|rust-toolchain.toml)
            pages=true
            studio=true ;;
        crates/tools/starter-templates/*|content/new-map/*|content/incursion/*|\
        .github/workflows/tests.yml|scripts/ci/test-packages.sh|scripts/ci/studio-gpu.filter|\
        scripts/ci/apple-types.sh|crates/tools/level-picture/*|.github/workflows/studio.yml|crates/apps/studio-director/*|crates/apps/incursion-live/*|crates/apps/studio-proto/*|crates/apps/level-view/*|crates/engine/native-render/*|\
        crates/tools/texture-upscale/*|crates/tools/texture-upscale-run/*|crates/tools/texture-upscale-wire/*|\
        crates/extensions/game-render/*|crates/formats/tags-material/*|crates/runtime/background/*|\
        crates/runtime/timeline/*|crates/tools/hud-kit/*|crates/engine/hud-kit-core/*|\
        crates/tools/scenario-core/*|crates/tools/scenario-edit/*|crates/tools/geometry-edit/*)
            studio=true ;;
        crates/apps/studio/*)
            studio=true
            pages=true ;;
        .github/workflows/pages.yml|.github/actions/web-tools/*|scripts/ci/check-web-modules.sh|\
        web/src/halo2/*|web/public/halo2/*|web/test/halo2/*|web/scripts/halo2/*|\
        web/src/shared/*|web/src/index.tsx|web/src/routes.ts|web/vite.config.ts|\
        web/package.json|web/bun.lock|web/tsconfig.json|scripts/studio-web.sh|scripts/game-web.sh|\
        crates/apps/h2-web/*|crates/apps/studio-web/*|crates/apps/web-runtime/*|crates/apps/lift-web/*|\
        crates/engine/sim-core/*|crates/engine/sim-world/*|crates/engine/frame-scene/*|\
        crates/platform/frame-types/*|crates/platform/assets/*|crates/platform/gfx/*|\
        crates/platform/vr-tuning/*|crates/platform/canvas-fit/*|crates/runtime/mem-watch/*|\
        crates/formats/xiso/*|crates/formats/xbe/*|crates/formats/map/*|crates/formats/shaders/*|\
        crates/formats/font/*|crates/formats/tags/*|crates/formats/content/*|crates/formats/host-dirs/*|\
        crates/recompiler/simd/*|crates/recompiler/x87/*|crates/recompiler/wasmgen/*|crates/recompiler/wasmgen-abi/*)
            pages=true ;;
    esac
done
printf 'pages=%s\nstudio=%s\n' "$pages" "$studio"
