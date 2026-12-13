# Xbox Device Portal helpers for deploy.sh (docs/apps/uwp-host/xbox.md). Sourced;
# ship/platform/xbox/tests/portal_test.sh checks them with a stand-in curl.
#
# The portal is HTTPS on port 11443 with the console's self-signed
# certificate (so curl -k), Basic authentication, and a CSRF check on
# writes: the first response sets a `CSRF-Token` cookie, and every POST,
# PUT or DELETE must send its value back as the `X-CSRF-Token` header
# (with the cookie).

# The portal's base URL from H2_XBOX: a host, host:port or URL. A bare
# host gets https:// and :11443.
portal_base() {
  address=${1%/}
  address=${address#https://}
  case "$address" in
    *:*) host=${address%:*}; port=${address##*:} ;;
    *) host=$address; port=11443 ;;
  esac
  # Only a bare host and port may receive the saved portal credentials.
  case "$host" in ''|[!a-zA-Z0-9]*|*[!a-zA-Z0-9.-]*) host= ;; esac
  case "$port" in ''|*[!0-9]*|??????*) port=0 ;; esac
  if [ -z "$host" ] || [ "$port" -lt 1 ] || [ "$port" -gt 65535 ]; then
    echo "Expected an Xbox host or IPv4 address and optional HTTPS port" >&2
    return 2
  fi
  printf 'https://%s:%s\n' "$host" "$port"
}

# The host part of a base URL (for the netrc file's machine line).
portal_host() {
  h=${1#*://}
  h=${h%%/*}
  printf '%s\n' "${h%:*}"
}

# Base64 of a string, one line: how the task manager takes app ids.
portal_b64() {
  printf '%s' "$1" | base64 | tr -d '\n'
}

# The CSRF-Token cookie's value from a curl cookie jar, or nothing.
portal_csrf() {
  [ -f "$1" ] || return 0
  awk -F '\t' '$6 == "CSRF-Token" { v = $7 } END { if (v != "") print v }' "$1"
}

# Writes a netrc file (mode 600) for host $2, user $3, password on stdin, to $1.
# The password never appears on a command line.
portal_netrc() {
  (
    umask 077
    jq -Rser --arg host "$2" --arg user "$3" '
      rtrimstr("\n") | select(length > 0 and (contains("\n") | not)) |
      "machine \($host) login \($user|@json) password \(.|@json)"
    ' >"$1"
  )
}

# Both launchers use the same ephemeral credentials and cookie jar.
portal_open() {
  # Studio owns the parent on cancellation, including a hard kill.
  PORTAL_WORK=$(mktemp -d "${_STUDIO_PORTAL_TMPDIR:-${TMPDIR:-/tmp}}/h2xbox.XXXXXX")
  trap 'rm -rf "$PORTAL_WORK"' EXIT
  trap 'exit 1' INT TERM
  PORTAL_NETRC=$PORTAL_WORK/netrc
  PORTAL_JAR=$PORTAL_WORK/cookies
  PORTAL_BODY=$PORTAL_WORK/body
  PORTAL_STATUS_FILE=$PORTAL_WORK/status
  : >"$PORTAL_JAR"
  security find-generic-password -s h2-xbox-device-portal -a "${H2_XBOX_USER:-afr}" -w |
    portal_netrc "$PORTAL_NETRC" "$(portal_host "$PORTAL_BASE")" "${H2_XBOX_USER:-afr}" ||
    { echo "Missing Xbox Device Portal password in Keychain" >&2; exit 1; }
}

# portal_curl METHOD PATH [curl args...]: a request with the credentials
# (PORTAL_NETRC), the cookie jar (PORTAL_JAR) and, for writes, the CSRF
# header. Prints the body; the HTTP status goes to PORTAL_STATUS_FILE.
portal_curl() {
  method=$1
  path=$2
  shift 2
  if [ "$method" != GET ]; then
    if [ -z "$(portal_csrf "$PORTAL_JAR")" ]; then
      # Any read sets the cookie.
      curl -q -sk --connect-timeout 5 --max-time 30 --netrc-file "$PORTAL_NETRC" -b "$PORTAL_JAR" -c "$PORTAL_JAR" -o /dev/null \
        "$PORTAL_BASE/api/os/info" || true
    fi
    token=$(portal_csrf "$PORTAL_JAR")
    [ -n "$token" ] || { echo "Missing portal CSRF cookie. Check your sign-in." >&2; return 1; }
    printf 'X-CSRF-Token: %s\n' "$token" >"$PORTAL_JAR.header"
    set -- -H "@$PORTAL_JAR.header" "$@"
  fi
  curl -q -sk --connect-timeout 5 --max-time 30 --netrc-file "$PORTAL_NETRC" -b "$PORTAL_JAR" -c "$PORTAL_JAR" \
    -X "$method" -w '%{http_code}' -o "$PORTAL_BODY" "$@" "$PORTAL_BASE$path" >"$PORTAL_STATUS_FILE" ||
    { echo "Xbox Device Portal request failed. Check the address and network." >&2; return 1; }
  cat "$PORTAL_BODY"
}

portal_status() {
  cat "$PORTAL_STATUS_FILE"
}

# portal_install PACKAGE [CERTIFICATE]: uploads the package, and with it
# the signing certificate when given (the console must trust a
# self-signed package's certificate; the portal installs a .cer sent in
# the same multipart request).
portal_install() {
  pkg=$1
  cer=${2:-}
  path="/api/app/packagemanager/package?package=$(basename "$pkg")"
  if [ -n "$cer" ]; then
    portal_curl POST "$path" --max-time 3600 -F "$(basename "$pkg")=@$pkg" -F "$(basename "$cer")=@$cer"
  else
    portal_curl POST "$path" --max-time 3600 -F "$(basename "$pkg")=@$pkg"
  fi
}

# The installed package whose Name is $2, from the package list JSON in
# file $1: prints "<PackageFullName> <PackageRelativeId>".
portal_find_package() {
  jq -r --arg n "$2" '
    first(.InstalledPackages[] |
      select(.Name == $n or ((.PackageFamilyName // "") | startswith($n + "_")) or
        ((.PackageFullName // "") | startswith($n + "_"))) |
      select(.PackageFullName | strings | test("^[A-Za-z0-9_.-]+$")) |
      select(.PackageRelativeId | strings | test("^[A-Za-z0-9_.!-]+$")) |
      "\(.PackageFullName) \(.PackageRelativeId)")
  ' "$1"
}

# The app's LocalState through the portal's file API (the LocalAppData
# known folder of package $1, path \LocalState). Each prints the body;
# the status goes to PORTAL_STATUS_FILE.
portal_localstate_query() {
  printf 'knownfolderid=LocalAppData&packagefullname=%s&path=%%5CLocalState' "$1"
}

# portal_localstate_get FULLNAME NAME
portal_localstate_get() {
  query="$(portal_localstate_query "$1")&filename=$2"
  shift 2
  portal_curl GET "/api/filesystem/apps/file?$query" "$@"
}

# portal_localstate_put FULLNAME FILE NAME
portal_localstate_put() {
  portal_curl POST "/api/filesystem/apps/file?$(portal_localstate_query "$1")" -F "file=@$2;filename=$3"
}

# portal_localstate_rm FULLNAME NAME
portal_localstate_rm() {
  portal_curl DELETE "/api/filesystem/apps/file?$(portal_localstate_query "$1")&filename=$2"
}

# portal_stop_app FULLNAME: ends the app (the task manager's stop).
portal_stop_app() {
  portal_curl DELETE "/api/taskmanager/app?package=$(portal_b64 "$1")&forcestop=yes"
}

# portal_launch AUMID FULLNAME
portal_launch() {
  portal_curl POST "/api/taskmanager/app?appid=$(portal_b64 "$1")&package=$(portal_b64 "$2")" -H "Content-Length: 0" -d ""
}
