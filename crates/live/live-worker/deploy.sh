#!/bin/sh
# Builds and deploys the Live Worker (docs/live/live-worker/live-worker.md, "Deploy").
#
#   crates/live/live-worker/deploy.sh staging
#   crates/live/live-worker/deploy.sh cutover --yes-production
#   crates/live/live-worker/deploy.sh production --yes-production
#
# staging     h2-live-staging on workers.dev: its own id, key, bucket and log.
# cutover     h2-live with live.forbes.red's id and key, on workers.dev only
#             (no route): the Worker the log is copied into before the switch.
# production  h2-live with the live.forbes.red route: the switch.
#
# In order: the toolchain (a rustup of its own, so the machine's is left
# alone), the web build, with h2r in the browser's heavy files split out
# of web/dist/halo2 for R2, the wasm build, the Cloudflare
# sign-in, the R2 bucket, the heavy files' upload into it (site/<sha256>,
# only those it lacks), the server key (asked for only when the Worker has
# none), the deploy, a health check that rolls the Worker back when it
# fails. Each step says what it does first. The key is never printed,
# logged or put on a command line.
#
# Options:
#   --yes-production   required for cutover and production
#   --skip-build       deploy what build/ and web/dist already hold
#   --dry-run          build and bundle, deploy nothing (no sign-in needed)
#   --no-prune         keep every old site blob and host image tag (see Pruning)
#   --prune-only       only prune, after a deploy of this commit made with
#                      --no-prune; refuses unless /healthz answers this build
#   --no-hosts         deploy without the dedicated host containers: a copy of
#                      config with no container applications and LIVE_MAX_HOSTS
#                      "0" (Live refuses host launches)
#
# Build id: the commit being deployed (git rev-parse HEAD, with -dirty when the
# tree has changes) is set on the Worker as H2_LIVE_BUILD, and /healthz sends
# it as x-h2-build. After the deploy the script waits up to 60 s for /healthz to
# answer 200 with that build; if it does not, it runs `wrangler rollback` to the
# exact version that was live before the deploy and exits non-zero. The
# Worker's code and vars go back; secrets, R2, Durable Object migrations and
# the container apps' image do not.
#
# Containers: a deploy whose host image tag matches what the container apps
# already run passes --containers-rollout none (a rollout re-provisions both
# apps, and Cloudflare refuses new instances meanwhile). A changed tag prints
# "HOST IMAGE CHANGED: old -> new (host-data bundle rebuild needed)".
# H2_LIVE_FORCE_CONTAINERS=1 rolls them out regardless (new cap or class).
#
# Host image: the containers run registry.cloudflare.com/<account>/h2-live-host
# tagged with a hash of what the Dockerfile copies (the Dockerfile, the
# entrypoint and the Linux h2 that ship/deploy/host/build.sh --h2 stages in
# ship/deploy/host/stage/h2; CI stages it on every run). A tag the registry
# already holds is deployed as it is, without Docker; a new one is built and
# pushed first, which needs Docker running (colima start locally); a build is
# also tagged with the git sha, and both tags are printed. The image
# holds public code only: the game module comes with the private host-data
# bundle. Without a staged h2 the deploy stops (or use --no-hosts).
#
# Pruning: after the health check passes, the R2 blobs and host image tags
# that only deploys older than the newest 5 used are deleted
# (docs/live/live-worker/live-worker-deploy.md, "Pruning"; the choices are
# made by crates/live/live-prune). A failed prune warns and does not fail the
# deploy.
#
# Environment:
#   H2_LIVE_PRUNE_KEEP    deploys whose blobs and host image tags are kept
#                         (default 5, at least 1)
#   H2_LIVE_KEY_FILE      cutover/production: read the key from this file
#                         (the machine server's server.key) instead of asking
#   H2_LIVE_PUBLIC_URL    staging: the workers.dev address, for discovery
#   H2_LIVE_STAGING_DIR   staging: where its identity is kept, server.key and
#                         server.json, for `h2 live store copy --operator`
#                         (default ~/.config/h2-live-worker/staging)
#   H2_WORKER_HOME        the toolchain's home, and site-blobs/ for the heavy
#                         files between the build and the upload
#                         (default ~/.cache/h2-live-worker)
#   WRANGLER              how to run wrangler (default: bunx wrangler@4)
#   CLOUDFLARE_ACCOUNT_ID the account whose registry holds the host image
#                         (default: the one account wrangler whoami lists)
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)

usage() {
    sed -n '2,75p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

env_name=""
yes_production=0
skip_build=0
dry_run=0
no_hosts=0
no_prune=0
prune_only=0
for arg in "$@"; do
    case "$arg" in
        staging | cutover | production) env_name=$arg ;;
        --yes-production) yes_production=1 ;;
        --skip-build) skip_build=1 ;;
        --dry-run) dry_run=1 ;;
        --no-hosts) no_hosts=1 ;;
        --no-prune) no_prune=1 ;;
        --prune-only) prune_only=1 skip_build=1 ;;
        -h | --help) usage ;;
        *) echo "deploy.sh: unknown argument $arg" >&2; usage ;;
    esac
done
[ -n "$env_name" ] || usage

step() { printf '\n==> %s\n' "$*"; }
die() { printf 'deploy.sh: %s\n' "$*" >&2; exit 1; }

case "$env_name" in
    staging) ;;
    *)
        [ "$yes_production" = 1 ] || [ "$dry_run" = 1 ] ||
            die "$env_name is live.forbes.red's server; run again with --yes-production"
        ;;
esac

# The environment's bucket and id, from wrangler.toml.
toml_value() { # SECTION KEY: the first KEY = "..." after the [SECTION] header
    awk -v sec="$1" -v key="$2" '
        /^\[/ { inside = ($0 == sec) }
        inside && $1 == key { sub(/^[^"]*"/, ""); sub(/".*$/, ""); print; exit }
    ' "$here/wrangler.toml"
}
bucket=$(toml_value "[[env.$env_name.r2_buckets]]" bucket_name)
server_id=$(toml_value "[env.$env_name.vars]" H2_LIVE_ID)
[ -n "$bucket" ] && [ -n "$server_id" ] || die "wrangler.toml has no bucket or id for env.$env_name"
echo "deploy.sh: $env_name: server id $server_id, bucket $bucket"

# Generate a per-deployment sibling of wrangler.toml so image and asset paths
# resolve as usual. Both homes use LIVE_MAX_HOSTS for lease admission.
if [ "$no_hosts" = 1 ]; then
    config=$(go -C "$here/host-capacity" run . --config "$here/wrangler.toml" --deploy-file --no-hosts)
    echo "deploy.sh: --no-hosts: no host containers, LIVE_MAX_HOSTS 0"
else
    config=$(go -C "$here/host-capacity" run . --config "$here/wrangler.toml" --deploy-file)
fi
trap 'rm -f "$config"; stty echo 2>/dev/null || true' EXIT
trap 'exit 1' HUP INT TERM
hosts_on=0
if [ "$no_hosts" = 0 ] && [ "$(toml_value "[env.$env_name.vars]" LIVE_MAX_HOSTS)" != 0 ]; then
    hosts_on=1
fi

wrangler() {
    # shellcheck disable=SC2086
    ${WRANGLER:-bunx wrangler@4} "$@" --config "$config"
}

# ---- build ----
home=${H2_WORKER_HOME:-${XDG_CACHE_HOME:-$HOME/.cache}/h2-live-worker}
# h2r in the browser's heavy files, from the build's split to the upload
# (web/scripts/halo2/site-blobs.ts: one file per sha256, and index.tsv).
site_blobs="$home/site-blobs"
channel=$(awk -F'"' '/^channel/ { print $2 }' "$repo/rust-toolchain.toml")

if [ "$skip_build" = 0 ]; then
    step "toolchain: Rust $channel with wasm32 and worker-build in $home"
    export RUSTUP_HOME="$home/rustup"
    if [ ! -x "$home/cargo/bin/rustup" ]; then
        mkdir -p "$home"
        echo "installing rustup into $home (once; ~/.rustup and ~/.cargo are not touched)"
        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o "$home/rustup-init.sh"
        CARGO_HOME="$home/cargo" sh "$home/rustup-init.sh" -y --no-modify-path \
            --profile minimal --default-toolchain none
    fi
    PATH="$home/cargo/bin:$PATH"
    export PATH
    CARGO_HOME="$home/cargo" rustup toolchain install "$channel" --profile minimal \
        --target wasm32-unknown-unknown
    if [ ! -x "$home/cargo/bin/worker-build" ]; then
        CARGO_HOME="$home/cargo" cargo install worker-build --version 0.9.0 --locked
    fi

    # The web app (web/) into web/dist: the Live app, with h2r in the
    # browser as its /halo2/ route (web/src/halo2/, docs/apps/h2-web/web-play.md,
    # "On live.forbes.red"), and the page's public files from
    # web/public/halo2/ in web/dist/halo2/, the modules among them (bun run
    # wasm, game-web.sh, studio-web.sh; the deploy workflow
    # builds them).
    step "web: bun install, then the app into web/dist (h2r in the browser's files in web/dist/halo2)"
    for module in h2-web.wasm game/web_runtime.js studio/studio-web.js; do
        [ -f "$repo/web/public/halo2/$module" ] ||
            echo "deploy.sh: warning: no web/public/halo2/$module; /halo2/ says that part isn't in this build"
    done
    (cd "$repo/web" && bun install --frozen-lockfile && bun run build)
    # The heavy files (every .wasm, .glb and picture the page fetches, and
    # anything else but code over 1 MiB: isSiteBlob in web/src/halo2/siteBlobs.ts)
    # leave the static assets for R2 (docs/apps/h2-web/web-play.md, "Heavy
    # files"): hashed, moved into $site_blobs and listed in
    # web/dist/halo2/blobs.json. They are uploaded after the sign-in.
    step "site blobs: /halo2/'s heavy files out of the assets into $site_blobs"
    (cd "$repo/web" && bun run scripts/halo2/site-blobs.ts "$repo/web/dist/halo2" "$site_blobs")
    # Workers static assets refuse a file over 25 MiB, which would fail the
    # whole deploy. What is left over that is a file whose loader can't take
    # a blob's address: it is left out, and the page says it isn't in this
    # build.
    find "$repo/web/dist/halo2" -type f -size +26214400c | while read -r big; do
        echo "deploy.sh: warning: ${big#"$repo/web/dist/"} is over 25 MiB, the static asset limit; left out"
        rm -f "$big"
    done

    step "wasm: worker-build --release into crates/live/live-worker/build"
    (cd "$here" && RUSTC_WRAPPER='' CARGO_TARGET_DIR="$home/target" worker-build --release)
fi
[ -f "$here/build/index.js" ] || die "no build/index.js: run without --skip-build"
[ -f "$repo/web/dist/index.html" ] || die "no web/dist: run without --skip-build"
if [ -f "$repo/web/dist/halo2/blobs.json" ] && [ ! -f "$site_blobs/index.tsv" ]; then
    die "web/dist/halo2/blobs.json names blobs $site_blobs lacks: run without --skip-build"
fi

build_id=$(git -C "$repo" rev-parse HEAD 2>/dev/null) || build_id=unknown
if [ -n "$(git -C "$repo" status --porcelain --untracked-files=no 2>/dev/null)" ]; then
    build_id="$build_id-dirty"
fi
git_sha=$(git -C "$repo" rev-parse --short=12 HEAD 2>/dev/null || echo unknown)
vars="--var H2_LIVE_BUILD:$build_id"
if [ "$env_name" = staging ] && [ -n "${H2_LIVE_PUBLIC_URL:-}" ]; then
    vars="$vars --var H2_LIVE_PUBLIC_URL:$H2_LIVE_PUBLIC_URL"
fi

if [ "$dry_run" = 1 ]; then
    if [ -f "$site_blobs/index.tsv" ]; then
        echo "dry run: $(grep -c . "$site_blobs/index.tsv") site blobs in $site_blobs would go to $bucket under site/ (those it lacks)"
    fi
    step "dry run: wrangler deploy --env $env_name --dry-run (nothing is uploaded)"
    # shellcheck disable=SC2086
    wrangler deploy --env "$env_name" --dry-run --outdir "$here/build/dry-run" $vars
    exit 0
fi

# ---- prune ----
# After a healthy deploy: record this deploy in the bucket, then delete what
# only older deploys used. site/deploys/index.tsv lists the deploys (time,
# sha, host image tag) and site/deploys/<sha>.tsv each one's blobs; the
# newest H2_LIVE_PRUNE_KEEP stay (the rollback window). Nothing here fails
# the deploy: it has already gone out.
prune() {
    [ "$no_prune" = 0 ] || { echo "prune: --no-prune; nothing deleted"; return 0; }
    keep=${H2_LIVE_PRUNE_KEEP:-5}
    case "$keep" in '' | *[!0-9]* | 0) echo "prune: H2_LIVE_PRUNE_KEEP=$keep is not a positive number; nothing deleted"; return 0 ;; esac
    case "$build_id" in *-dirty | unknown) echo "prune: build $build_id is not a commit; nothing deleted"; return 0 ;; esac
    step "prune: blobs and host images of deploys older than the newest $keep"
    helper=$(PATH="$home/cargo/bin:$PATH" RUSTUP_HOME="$home/rustup" CARGO_HOME="$home/cargo" \
        RUSTC_WRAPPER='' CARGO_TARGET_DIR="$home/target" sh -c '
        cd "$1" && cargo build -q --release -p live-prune &&
        echo "$CARGO_TARGET_DIR/release/live-prune"' sh "$repo") || {
        echo "prune: could not build crates/live/live-prune; nothing deleted"
        return 0
    }
    work=$(mktemp -d "${TMPDIR:-/tmp}/h2-live-prune.XXXXXX") || return 0
    tab=$(printf '\t')
    sha=$build_id
    r2() { wrangler r2 object "$@" --remote </dev/null; }
    # The deploys' index, this deploy's blob list, and the new index.
    r2 get "$bucket/site/deploys/index.tsv" --file "$work/index.tsv" >/dev/null 2>&1 || : > "$work/index.tsv"
    if [ -f "$site_blobs/index.tsv" ]; then cut -f1 "$site_blobs/index.tsv" > "$work/cur.tsv"; else : > "$work/cur.tsv"; fi
    "$helper" index --keep "$keep" --index "$work/index.tsv" --sha "$sha" --time "$(date +%s)" \
        --host-tag "${host_tag:-}" --out "$work/new-index.tsv" > "$work/drops" ||
        { rm -rf "$work"; echo "prune: the index is unusable; nothing deleted"; return 0; }
    r2 put "$bucket/site/deploys/$sha.tsv" --file "$work/cur.tsv" --content-type text/tab-separated-values >/dev/null ||
        { rm -rf "$work"; echo "prune: could not record this deploy's blob list; nothing deleted"; return 0; }
    r2 put "$bucket/site/deploys/index.tsv" --file "$work/new-index.tsv" --content-type text/tab-separated-values >/dev/null ||
        { rm -rf "$work"; echo "prune: could not write the index; nothing deleted"; return 0; }
    # Blob lists: the window's, and the ones that left it.
    kept_args=""
    drop_args=""
    while IFS=$tab read -r _ s _; do
        [ -n "$s" ] || continue
        if r2 get "$bucket/site/deploys/$s.tsv" --file "$work/kept-$s.tsv" >/dev/null 2>&1; then
            kept_args="$kept_args --kept $work/kept-$s.tsv"
        else
            # A kept deploy whose list is gone: its blobs are unknown, so delete none.
            echo "prune: no blob list for kept deploy $s; no blob is deleted"
            rm -rf "$work"
            return 0
        fi
    done < "$work/new-index.tsv"
    while read -r _ s; do
        [ -n "$s" ] || continue
        if r2 get "$bucket/site/deploys/$s.tsv" --file "$work/drop-$s.tsv" >/dev/null 2>&1; then
            drop_args="$drop_args --dropped $work/drop-$s.tsv"
        fi
    done < "$work/drops"
    deleted=0
    if [ -n "$drop_args" ]; then
        # shellcheck disable=SC2086
        "$helper" blobs $kept_args $drop_args > "$work/doomed" || : > "$work/doomed"
        # Eight deletes at a time: each is a wrangler start of a few
        # seconds, and the first prune after a long gap has hundreds.
        : > "$work/deleted"
        running=0
        while read -r hash; do
            [ -n "$hash" ] || continue
            (r2 delete "$bucket/site/$hash" >/dev/null 2>&1 && echo "$hash" >> "$work/deleted" ||
                echo "prune: warning: could not delete site/$hash") &
            running=$((running + 1))
            [ "$running" -lt 8 ] || { wait; running=0; }
        done < "$work/doomed"
        wait
        deleted=$(grep -c . "$work/deleted" || true)
    fi
    while read -r _ s; do
        [ -n "$s" ] || continue
        r2 delete "$bucket/site/deploys/$s.tsv" >/dev/null 2>&1 ||
            echo "prune: warning: could not delete site/deploys/$s.tsv"
    done < "$work/drops"
    echo "prune: $deleted site blobs deleted; $(grep -c . "$work/drops" || true) old deploy lists dropped"
    # Host images: the window's tags, the one just deployed and any a
    # container application runs stay.
    if [ "$hosts_on" = 1 ] && [ -n "${host_tag:-}" ]; then
        keep_tags="--keep $host_tag"
        while IFS=$tab read -r _ _ t; do
            [ -z "$t" ] || keep_tags="$keep_tags --keep $t"
        done < "$work/new-index.tsv"
        if wrangler containers images list --json > "$work/images.json" 2>/dev/null &&
            wrangler containers list --json > "$work/apps.json" 2>/dev/null; then
            # shellcheck disable=SC2086
            if "$helper" tags --images "$work/images.json" --apps "$work/apps.json" $keep_tags > "$work/old-tags"; then
                : > "$work/deleted-tags"
                running=0
                while read -r t; do
                    [ -n "$t" ] || continue
                    (wrangler containers images delete "h2-live-host:$t" </dev/null >/dev/null 2>&1 &&
                        echo "$t" >> "$work/deleted-tags" ||
                        echo "prune: warning: could not delete h2-live-host:$t") &
                    running=$((running + 1))
                    [ "$running" -lt 8 ] || { wait; running=0; }
                done < "$work/old-tags"
                wait
                n=$(grep -c . "$work/deleted-tags" || true)
                echo "prune: $n old host image tags deleted"
            else
                echo "prune: could not read the registry's tags; none deleted"
            fi
        else
            echo "prune: could not list the registry or the container apps; no image tags deleted"
        fi
    fi
    rm -rf "$work"
}

# ---- Cloudflare ----
step "sign-in: wrangler whoami"
who=$(wrangler whoami 2>&1) || true
case "$who" in
    *"not authenticated"* | *"Not logged in"* | *"wrangler login"*)
        die "wrangler is not signed in: run \`bunx wrangler@4 login\` and try again" ;;
esac
printf '%s\n' "$who" | grep -E "logged in|Account Name|Account ID|email" || true

# The host image, by content. The staged Linux h2 (ship/deploy/host/build.sh --h2)
# and the files beside it are hashed into the tag: the registry's copy is
# deployed when it has the tag, otherwise it is built and pushed (the one
# step that needs Docker).
if [ "$hosts_on" = 1 ]; then
    host_dir="$repo/ship/deploy/host"
    account=${CLOUDFLARE_ACCOUNT_ID:-}
    if [ -z "$account" ]; then
        ids=$(printf '%s\n' "$who" | grep -owE '[0-9a-f]{32}' | sort -u)
        [ "$(printf '%s\n' "$ids" | grep -c .)" = 1 ] ||
            die "wrangler whoami lists no single account; set CLOUDFLARE_ACCOUNT_ID"
        account=$ids
    fi
    in_registry() { # TAG: does the registry's h2-live-host have it?
        wrangler containers images list --json 2>/dev/null | python3 -c '
import json, sys
tag = sys.argv[1]
images = json.load(sys.stdin)
sys.exit(0 if any(i.get("name") == "h2-live-host" and tag in i.get("tags", []) for i in images) else 1)
' "$1"
    }
    [ -x "$host_dir/stage/h2" ] ||
        die "no staged Linux h2 (ship/deploy/host/stage/h2): run ship/deploy/host/build.sh --h2, or deploy with --no-hosts"
    host_tag=$(cd "$host_dir" && shasum -a 256 Dockerfile entrypoint.sh stage/h2 |
        shasum -a 256 | cut -c1-16)
    step "host image: h2-live-host:$host_tag (content tag), from the staged h2 of commit $git_sha"
    if in_registry "$host_tag"; then
        echo "in the registry; deploying it without a build"
    else
        docker info >/dev/null 2>&1 ||
            die "h2-live-host:$host_tag is not in the registry and Docker is not running: start it (colima start) and run again"
        echo "not in the registry: building and pushing it"
        # One tag: `wrangler containers build` takes a single --tag.
        wrangler containers build --push --tag "h2-live-host:$host_tag" "$host_dir"
    fi
    image="registry.cloudflare.com/$account/h2-live-host:$host_tag"
    rm -f "$config"
    config=$(go -C "$here/host-capacity" run . --config "$here/wrangler.toml" --deploy-file --host-image "$image")
    echo "containers run $image (commit $git_sha)"
fi

if [ "$prune_only" = 1 ]; then
    base=${H2_LIVE_PUBLIC_URL:-}
    [ "$env_name" = production ] && base="https://$server_id"
    [ -n "$base" ] || die "--prune-only: no address to check $env_name at; set H2_LIVE_PUBLIC_URL"
    seen=$(curl -fsS --max-time 10 -D - -o /dev/null "$base/healthz" 2>/dev/null | tr -d '\r' |
        awk -F': *' 'tolower($1) == "x-h2-build" { print $2; exit }')
    [ "$seen" = "$build_id" ] || die "--prune-only: $base runs build ${seen:-none}, not $build_id; nothing deleted"
    prune || echo "prune: failed; the deploy stands"
    exit 0
fi

step "R2: bucket $bucket"
if wrangler r2 bucket list 2>/dev/null | grep -qE "name:[[:space:]]+$bucket\$"; then
    echo "$bucket exists"
elif ! made=$(wrangler r2 bucket create "$bucket" 2>&1); then
    case "$made" in
        *"already exists"* | *"already own"*) echo "$bucket exists" ;;
        *) printf '%s\n' "$made" >&2; die "could not create the bucket $bucket" ;;
    esac
else
    printf '%s\n' "$made"
fi

# h2r in the browser's heavy files (docs/apps/h2-web/web-play.md, "Heavy
# files"), before the deploy whose page names them: each blob the build
# split out goes to the bucket at site/<sha256> (src/siteblob.rs), unless the
# Worker live now already serves it (a HEAD of /halo2/blob/<sha256> that
# answers its ETag; cutover and production share the bucket, so both ask
# live.forbes.red; staging asks $H2_LIVE_PUBLIC_URL, or uploads every blob).
# Content-addressed: a put never changes what a key holds, and nothing is
# deleted.
step "site blobs: into $bucket under site/"
if [ -f "$site_blobs/index.tsv" ]; then
    case "$env_name" in
        staging) blob_check=${H2_LIVE_PUBLIC_URL:-} ;;
        *) blob_check="https://$server_id" ;;
    esac
    tab=$(printf '\t')
    have=0
    put=0
    while IFS=$tab read -r hash size type; do
        [ -n "$hash" ] || continue
        if [ -n "$blob_check" ] &&
            curl -fsSI --max-time 10 "$blob_check/halo2/blob/$hash" 2>/dev/null |
            tr -d '\r' | grep -qix "etag: \"$hash\""; then
            have=$((have + 1))
            continue
        fi
        echo "put site/$hash ($size bytes, $type)"
        wrangler r2 object put "$bucket/site/$hash" --remote --file "$site_blobs/$hash" \
            --content-type "$type" --cache-control "public, max-age=31536000, immutable" \
            </dev/null || die "could not put site/$hash into $bucket; nothing was deployed"
        put=$((put + 1))
    done < "$site_blobs/index.tsv"
    echo "$put put, $have already there"
else
    echo "none: this build split no heavy files out"
fi

# The key: the Worker's secret. Read now, put after the deploy (a Worker
# has to exist to hold a secret).
step "server key: is H2_LIVE_SERVER_KEY set on the Worker?"
key=""
staging_dir=${H2_LIVE_STAGING_DIR:-${XDG_CONFIG_HOME:-$HOME/.config}/h2-live-worker/staging}
# A failed listing is not "unset": say why and stop, rather than ask for a
# key (CI can't answer, and putting one would replace the live key).
secrets=$(wrangler secret list --env "$env_name" 2>&1) || die "could not list the Worker's secrets: $secrets"
if printf '%s' "$secrets" | grep -q '"H2_LIVE_SERVER_KEY"'; then
    echo "set; leaving it as it is"
    if [ "$env_name" = staging ] && [ ! -f "$staging_dir/server.key" ]; then
        echo "warning: $staging_dir has no server.key, so nothing here can sign as staging's"
        echo "operator (h2 live store copy --operator). To give staging a key kept here:"
        echo "  bunx wrangler@4 secret delete H2_LIVE_SERVER_KEY --env staging, then deploy again"
    fi
else
    if [ "$env_name" = staging ]; then
        echo "not set: making a fresh key for staging (it is no other server's),"
        echo "kept as $staging_dir/server.key (mode 0600) for the operator's copy"
        if [ -f "$staging_dir/server.key" ]; then
            key=$(tr -d ' \r\n' < "$staging_dir/server.key")
        else
            key=$(openssl rand 32 | base64 | tr '+/' '-_' | tr -d '=\n')
            (umask 077 && mkdir -p "$staging_dir" && printf '%s\n' "$key" > "$staging_dir/server.key")
        fi
        printf '{"id":"%s"}\n' "$server_id" > "$staging_dir/server.json"
    elif [ -n "${H2_LIVE_KEY_FILE:-}" ]; then
        echo "not set: reading it from \$H2_LIVE_KEY_FILE"
        key=$(tr -d ' \r\n' < "$H2_LIVE_KEY_FILE")
    elif [ ! -t 0 ]; then
        die "H2_LIVE_SERVER_KEY is not set on the Worker, and there is no terminal to paste it into (set \$H2_LIVE_KEY_FILE)"
    else
        echo "not set: paste the contents of the machine server's server.key"
        echo "(~/Library/Application Support/h2recomp/live/server/server.key); it is not echoed"
        stty -echo 2>/dev/null || true
        IFS= read -r key || true
        stty echo 2>/dev/null || true
        echo
        key=$(printf '%s' "$key" | tr -d ' \r\n')
    fi
    [ ${#key} = 43 ] || die "that is not a server key (43 characters of base64url)"
    if [ "$env_name" != staging ]; then
        # The key must be the one live.forbes.red signs with: compare its
        # public half with the discovery document's.
        step "server key: checking it is $server_id's"
        mine=$(printf '%s' "$key" | tr -- '-_' '+/' | sed 's/$/=/' | base64 -d 2>/dev/null |
            { printf '\060\056\002\001\000\060\005\006\003\053\145\160\004\042\004\040'; cat; } |
            openssl pkey -inform DER -pubout -outform DER 2>/dev/null | tail -c 32 |
            base64 | tr '+/' '-_' | tr -d '=\n')
        theirs=$(curl -fsS "https://$server_id/.well-known/h2live.json" 2>/dev/null |
            sed -n 's/.*"x":"\([^"]*\)".*/\1/p' | head -1)
        if [ -z "$theirs" ]; then
            echo "warning: could not fetch https://$server_id/.well-known/h2live.json to compare"
        elif [ "$mine" != "$theirs" ]; then
            die "that key is not $server_id's (its public key differs from discovery's)"
        else
            echo "it is: the public key matches discovery's"
        fi
    fi
fi

# ---- deploy ----
# The container apps. A wrangler deploy re-rolls both applications even when
# their image is the same, and while they show "provisioning" Cloudflare
# refuses new instances (503 max_instances). So when the registry's apps
# already run this tag, the deploy passes --containers-rollout none (the Worker
# alone is uploaded). A changed tag is a rollout, and it means the private
# host-data bundle is due a rebuild: that line is printed loud. A new
# instance cap or class needs a rollout too: H2_LIVE_FORCE_CONTAINERS=1.
rollout=""
if [ "$hosts_on" = 1 ]; then
    old_tags=$(wrangler containers list --json 2>/dev/null | python3 -c '
import json, sys
try:
    apps = json.load(sys.stdin)
    tags = sorted({a["image"].rsplit(":", 1)[-1] for a in apps if "h2-live-host" in (a.get("image") or "")})
    print(" ".join(tags))
except Exception:
    pass
' || true)
    if [ -z "$old_tags" ]; then
        echo "deploy.sh: could not read the container apps' image tags; rolling the containers out"
    elif [ "$old_tags" = "$host_tag" ] && [ "${H2_LIVE_FORCE_CONTAINERS:-0}" != 1 ]; then
        echo "HOST IMAGE UNCHANGED: $host_tag; the container apps are not rolled out"
        rollout="--containers-rollout none"
    elif [ "$old_tags" = "$host_tag" ]; then
        echo "HOST IMAGE UNCHANGED: $host_tag; rolling the containers out anyway (H2_LIVE_FORCE_CONTAINERS=1)"
    fi
    if [ "$old_tags" != "$host_tag" ]; then
        printf '\n!!!! HOST IMAGE CHANGED: %s -> %s (host-data bundle rebuild needed)\n\n' \
            "${old_tags:-none}" "$host_tag"
    fi
fi
# The version live now, for the rollback: its exact id, never "the previous
# one" (renew.sh's secret puts make Worker versions of their own, and an older
# version would carry an old host-data bundle sha). Empty on a first deploy
# (nothing to go back to).
prev_version=$(wrangler versions deployments list --env "$env_name" --json 2>/dev/null | python3 -c '
import json, sys
try:
    deployments = json.load(sys.stdin)
    latest = max(deployments, key=lambda d: d.get("created_on", ""))
    versions = latest.get("versions") or []
    print(max(versions, key=lambda v: v.get("percentage", 0)).get("version_id", ""))
except Exception:
    pass
' || true)
if [ -n "$prev_version" ]; then
    echo "deploy.sh: live now: Worker version $prev_version (the rollback target)"
else
    echo "deploy.sh: warning: no current Worker version found; a failed health check cannot roll back"
fi
step "deploy: wrangler deploy --env $env_name"
log=$(mktemp "${TMPDIR:-/tmp}/h2-live-deploy.XXXXXX")
# shellcheck disable=SC2086
{ wrangler deploy --env "$env_name" $vars $rollout 2>&1; echo "$?" > "$log.status"; } | tee "$log"
status=$(cat "$log.status")
url=$(grep -oE 'https://[a-z0-9.-]+\.workers\.dev' "$log" | head -1 || true)
rm -f "$log" "$log.status"
[ "$status" = 0 ] || die "wrangler deploy failed (exit $status); nothing after it ran"

if [ -n "$key" ]; then
    step "server key: wrangler secret put H2_LIVE_SERVER_KEY --env $env_name"
    printf '%s' "$key" | wrangler secret put H2_LIVE_SERVER_KEY --env "$env_name"
    key=""
fi

step "health: /healthz must answer with build $build_id"
base=$url
[ "$env_name" = production ] && base="https://$server_id"

# rollback WHY: put the previous Worker version back and fail the deploy.
rollback() {
    printf 'deploy.sh: %s\n' "$1" >&2
    if [ -n "$prev_version" ]; then
        step "rollback: wrangler rollback $prev_version --env $env_name"
        if wrangler rollback "$prev_version" --env "$env_name" --yes \
            --message "deploy.sh: $build_id failed its health check"; then
            # wrangler rollback makes a Worker deployment of that version and
            # touches nothing else: the container apps keep the new image.
            [ "$hosts_on" = 1 ] && echo "Worker rolled back; container image left at ${host_tag:-unknown}"
            die "rolled back to $prev_version; the deploy of $build_id failed"
        fi
        die "the rollback to $prev_version failed too: fix $env_name by hand (wrangler rollback)"
    fi
    die "no earlier version to roll back to; fix $env_name by hand"
}

if [ -z "$base" ]; then
    [ "$env_name" = production ] || {
        echo "no workers.dev address in wrangler's output; check the dashboard"
        echo "deployed $env_name"
        exit 0
    }
    rollback "no address to check"
fi
healthy=0
seen=""
tries=0
while [ "$tries" -lt 20 ]; do
    tries=$((tries + 1))
    headers=$(curl -fsS --max-time 10 -D - -o /dev/null "$base/healthz" 2>/dev/null) || headers=""
    seen=$(printf '%s\n' "$headers" | tr -d '\r' | awk -F': *' 'tolower($1) == "x-h2-build" { print $2; exit }')
    if [ -n "$headers" ] && [ "$seen" = "$build_id" ]; then
        healthy=1
        break
    fi
    sleep 3
done
[ "$healthy" = 1 ] || rollback "$base/healthz did not answer 200 with build $build_id within 60s (last build seen: ${seen:-none})"
echo "$base/healthz: ok, build $seen"
echo "$base/.well-known/h2live.json id: $(curl -fsS "$base/.well-known/h2live.json" 2>/dev/null |
    sed -n 's/.*"id":"\([^"]*\)".*/\1/p')"
if [ "$env_name" = staging ] && [ -z "${H2_LIVE_PUBLIC_URL:-}" ]; then
    echo "discovery names https://$server_id; to name $base, deploy again with H2_LIVE_PUBLIC_URL=$base"
fi
prune || echo "prune: failed; the deploy stands"
echo "deployed $env_name"
