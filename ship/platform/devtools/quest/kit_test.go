package quest

import (
	"bytes"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

const fixtureAdb = `#!/bin/sh
root=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
echo "$*" >> "$root/calls"
if [ "$*" = "-d get-serialno" ]; then echo fixture-quest; exit 0; fi
[ "$ANDROID_SERIAL" = fixture-quest ] || exit 1
case "$1" in
shell)
    case "$2" in
    *"head -c 48"*) printf 'since=1700000000\npid=909\n%s\n' "${MARKER:-frame 1452}" ;;
    getprop) echo "Quest 3" ;;
    pidof) exit 1 ;;
    pm) echo package:/data/app/base.apk ;;
    "cd "*) (cd "$root/pack" && find disc -type f | while IFS= read -r f; do
        printf '%s %s\n' "$(shasum -a 256 < "$f" | cut -d' ' -f1)" "$f"; done) ;;
    esac ;;
install) [ -z "$REFUSE" ] || exit 1 ;;
esac
exit 0
`

func copyFile(t *testing.T, from, to string) {
	t.Helper()
	data, err := os.ReadFile(from)
	must(t, err)
	info, err := os.Stat(from)
	must(t, err)
	must(t, os.WriteFile(to, data, info.Mode().Perm()))
}

// TestInstallerPinsTheSelectedHeadsetThroughLaunch runs the real installer and
// check scripts of a portable kit offline: no SDK, Java or Go, a fake adb and
// the prebuilt h2quest-tools binary beside the scripts.
func TestInstallerPinsTheSelectedHeadsetThroughLaunch(t *testing.T) {
	for _, tool := range []string{"sh", "bash", "shasum", "find"} {
		if _, err := exec.LookPath(tool); err != nil {
			t.Skip(tool + " is not available")
		}
	}
	k := newKitFixture(t)
	k.signFixture()
	src := "../../quest"
	for _, script := range []string{"install.command", "check.command", "quest-tools.sh", "setup.sh", "push-game.sh"} {
		copyFile(t, filepath.Join(src, script), filepath.Join(k.dir, script))
	}
	copyFile(t, buildTools(t), filepath.Join(k.dir, "h2quest-tools"))
	for _, tool := range []string{"brew", "java", "keytool", "sdkmanager"} {
		must(t, os.WriteFile(filepath.Join(k.dir, tool), []byte("#!/bin/sh\nexit 91\n"), 0o755))
	}
	must(t, os.WriteFile(filepath.Join(k.dir, "adb"), []byte(fixtureAdb), 0o755))
	// The kit must not need Go: hide it from the scripts' PATH.
	path := k.dir + ":/usr/bin:/bin:/usr/sbin:/sbin"
	base := []string{
		"HOME=" + k.dir, "PATH=" + path, "ANDROID_SERIAL=", "REFUSE=", "MARKER=",
		"JAVA_HOME=" + filepath.Join(k.dir, "missing-jdk"),
		"ANDROID_HOME=" + filepath.Join(k.dir, "missing-sdk"),
		"H2_ANDROID_NDK=" + filepath.Join(k.dir, "missing-ndk"),
	}
	calls := filepath.Join(k.dir, "calls")

	run := func(script string, flags ...string) (stdout, stderr string, ok bool, log []string) {
		t.Helper()
		must(t, os.WriteFile(calls, nil, 0o644))
		cmd := exec.Command(filepath.Join(k.dir, script))
		cmd.Env = append(base, flags...)
		var out, errOut bytes.Buffer
		cmd.Stdout, cmd.Stderr = &out, &errOut
		err := cmd.Run()
		data, _ := os.ReadFile(calls)
		return out.String(), errOut.String(), err == nil, strings.Split(strings.TrimRight(string(data), "\n"), "\n")
	}
	has := func(log []string, line string) bool {
		for _, l := range log {
			if l == line {
				return true
			}
		}
		return false
	}
	anyPrefix := func(log []string, prefixes ...string) bool {
		for _, l := range log {
			for _, p := range prefixes {
				if strings.HasPrefix(l, p) {
					return true
				}
			}
		}
		return false
	}
	const start = "shell am start -W -n com.h2recomp.quest.game/android.app.NativeActivity"

	stdout, stderr, ok, log := run("install.command")
	if !ok {
		t.Fatalf("install failed: %s", stderr)
	}
	n := 0
	for _, l := range log {
		if l == "-d get-serialno" {
			n++
		}
	}
	if n != 1 || !has(log, "install -r "+k.apk) || !strings.Contains(strings.Join(log, "\n"), "mv -f libh2game.so.stamp.pending libh2game.so.stamp") ||
		!has(log, start) || !strings.Contains(stdout, "game frame in 1.45 s") {
		t.Fatalf("log %q\nstdout %q", log, stdout)
	}

	_, stderr, ok, _ = run("install.command", "MARKER=failed 23")
	if ok || !strings.Contains(stderr, "startup or runtime error") {
		t.Fatalf("failed marker: ok=%v stderr=%q", ok, stderr)
	}
	stdout, stderr, ok, log = run("check.command", "ANDROID_SERIAL=fixture-quest")
	if !ok || !strings.Contains(stdout, "game frame in 1.45 s") {
		t.Fatalf("check: %v %q %q", ok, stdout, stderr)
	}
	if anyPrefix(log, "install ", "push ", "shell am ", "logcat ") {
		t.Fatalf("check changed the headset: %q", log)
	}

	_, _, ok, log = run("install.command", "ANDROID_SERIAL=fixture-quest", "REFUSE=1")
	if ok || has(log, "-d get-serialno") || log[len(log)-1] != "install -r "+k.apk {
		t.Fatalf("refused install: ok=%v log %q", ok, log)
	}

	must(t, os.WriteFile(k.receipt, []byte("corrupt"), 0o644))
	_, stderr, ok, log = run("install.command")
	if ok || !strings.Contains(stderr, "checksum mismatch") || anyPrefix(log, "install ", "push ", "shell am ") {
		t.Fatalf("corrupt receipt: ok=%v stderr=%q log %q", ok, stderr, log)
	}
	must(t, os.Remove(k.receipt))
	_, _, ok, log = run("install.command")
	if ok || len(log) != 1 || log[0] != "" {
		t.Fatalf("no receipt: ok=%v log %q", ok, log)
	}

	viewer := filepath.Join(k.dir, "h2quest.apk")
	must(t, os.WriteFile(viewer, []byte("test viewer"), 0o644))
	sum, err := Checksum(viewer)
	must(t, err)
	// shasum -a 256 prints "<hash>  <name>"; the receipt has the same text.
	must(t, os.WriteFile(filepath.Join(k.dir, "h2quest.apk.sha256"), sum, 0o644))
	_, stderr, ok, log = run("install.command")
	if !ok || !has(log, "install -r "+viewer) ||
		log[len(log)-1] != "shell am start -W -n com.h2recomp.quest/android.app.NativeActivity" || anyPrefix(log, "push ") {
		t.Fatalf("viewer: ok=%v stderr=%q log %q", ok, stderr, log)
	}
	must(t, os.WriteFile(viewer, []byte("corrupted"), 0o644))
	_, _, ok, log = run("install.command")
	if ok || len(log) != 1 || log[0] != "" {
		t.Fatalf("corrupt viewer: ok=%v log %q", ok, log)
	}
}
