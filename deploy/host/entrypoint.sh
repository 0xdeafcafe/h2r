#!/bin/sh
set -eu

export H2_HOST_CACHE="${H2_HOST_CACHE:-/var/cache/h2}"
# The game module comes with the verified host-data bundle: h2 host run
# runs <H2_HOST_CACHE>/<bundle sha>/image unless H2_IMAGE names another
# directory (docs/live/live-server/dedicated-host/dedicated-host.md#game-data-bundle).

# The bookworm image uses glibc. Bound its per-process arenas and return
# free space at the end of the heap after the level-load allocations.
export MALLOC_ARENA_MAX="${MALLOC_ARENA_MAX:-2}"
export MALLOC_TRIM_THRESHOLD_="${MALLOC_TRIM_THRESHOLD_:-131072}"

# A packed container starts empty. Live adds each lease's match over the
# private control port (docs/live/live-server/dedicated-host/dedicated-host.md#packed-hosts).
if [ "${H2_PACK:-}" = "1" ]; then
  exec /opt/h2/h2 host pack
fi

: "${H2_LEASE:?H2_LEASE (lease ID) is required}"
: "${H2_LIVE:?H2_LIVE (Live URL) is required}"
: "${H2_TOKEN:?H2_TOKEN (lease credential) is required}"
: "${H2_DATA_URL:?H2_DATA_URL (signed bundle URL) is required}"
: "${H2_DATA_SHA:?H2_DATA_SHA (bundle SHA-256) is required}"

set -- host run \
  --lease "$H2_LEASE" \
  --live "$H2_LIVE" \
  --data-sha "$H2_DATA_SHA"
if [ -n "${H2_REGION:-}" ]; then
  set -- "$@" --region "$H2_REGION"
fi

exec /opt/h2/h2 "$@"
