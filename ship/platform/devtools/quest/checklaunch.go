package quest

import (
	"fmt"
	"io"
	"regexp"
	"strconv"
	"strings"
	"time"
)

// One snapshot, even if the cable is moved. Keep the full log, device ID,
// game data and filenames out of the diagnostic output.
const launchQuery = `
case "$(getprop ro.product.model)" in
    *Quest*) ;;
    *) echo other-device; exit 0 ;;
esac
pkg=com.h2recomp.quest.game
files=/sdcard/Android/data/$pkg/files
pm path "$pkg" | grep -q '^package:' || { echo no-app; exit 0; }
[ -s "$files/libh2game.so.stamp" ] && [ -s "$files/disc/default.xbe" ] &&
    [ -s "$files/disc/maps/mainmenu.map" ] || { echo no-data; exit 0; }
echo "since=$(date +%s)"
echo "pid=$(pidof -s "$pkg")"
if [ -f "$files/quest-launch.txt" ]; then
    head -c 48 "$files/quest-launch.txt"
fi
`

var launchReport = regexp.MustCompile(`^since=([0-9]{1,12})\npid=([1-9][0-9]{0,9})?(?:\n(starting|failed|frame) ([0-9]{1,20}))?$`)

// Launch reads the launch report of the Quest game over adb.
type Launch struct {
	Run    Exec
	Getenv func(string) string
	Out    io.Writer
}

type snapshot struct{ since, pid, state, ms string }

func (l Launch) snapshot(adb []string) (snapshot, error) {
	args := append(append([]string{}, adb...), "shell", launchQuery)
	result, err := l.Run(args, 10*time.Second, false)
	if err != nil {
		return snapshot{}, err
	}
	if result.Code != 0 {
		if strings.Contains(result.Stderr, "unauthorized") {
			return snapshot{}, Exit("Allow USB debugging in the headset, then check again.")
		}
		return snapshot{}, Exit("Cannot read Quest status. Connect one authorised USB headset and wake it.")
	}
	text := strings.TrimSpace(strings.ReplaceAll(result.Stdout, "\r\n", "\n"))
	switch text {
	case "other-device":
		return snapshot{}, Exit("The selected USB device is not a Quest.")
	case "no-app":
		return snapshot{}, Exit("H2 Standalone is missing. Install the standalone kit on this Quest.")
	case "no-data":
		return snapshot{}, Exit("Game files are incomplete. Close the app and rerun the installer or just quest-data.")
	}
	m := launchReport.FindStringSubmatch(text)
	if m == nil {
		return snapshot{}, Exit("Could not verify the Quest launch report. Reopen H2 Standalone and check again.")
	}
	return snapshot{m[1], m[2], m[3], m[4]}, nil
}

// Check prints the launch report. A nil error means the launch is confirmed.
func (l Launch) Check(afterInstall bool) error {
	// Only the installer waits. It pins ANDROID_SERIAL and push-game.sh moves
	// the old report aside before publishing the new pack's stamp.
	selected := l.Getenv("ANDROID_SERIAL") != ""
	if afterInstall && !selected {
		return Exit("No headset selected for launch verification.")
	}
	adb := []string{"adb", "-d"}
	if selected {
		adb = []string{"adb"}
	}
	snap, err := l.snapshot(adb)
	if err != nil {
		return err
	}
	pid, state, ms := snap.pid, snap.state, snap.ms
	fmt.Fprintln(l.Out, "Found H2 Standalone, its install stamp and menu files.")
	if afterInstall && pid != "" && (state == "" || state == "starting") {
		fmt.Fprintln(l.Out, "Put on the headset. Waiting up to 45 seconds for a game frame…")
		// Logcat is only a wakeup. Read back the actual marker even on
		// unsupported filters, timeout or early exit. Never clear the log.
		wait := append(append([]string{}, adb...), "logcat", "--pid="+pid, "-T", snap.since+".000",
			"-v", "raw", "-m", "1", "-e",
			"^First local game frame presented$|^standalone: |^render thread done:",
			"h2quest:I", "*:S")
		if _, err := l.Run(wait, 45*time.Second, true); err != nil && err != ErrTimeout {
			return err
		}
		again, err := l.snapshot(adb)
		if err != nil {
			return err
		}
		if again.pid != "" && again.pid != pid {
			return Exit("H2 Standalone restarted during launch. Check again with the headset awake.")
		}
		pid, state, ms = again.pid, again.state, again.ms
	}
	if pid != "" {
		fmt.Fprintln(l.Out, "App is running.")
	} else {
		fmt.Fprintln(l.Out, "App is closed.")
	}
	switch state {
	case "failed":
		return Exit("The game reported a startup or runtime error. Check the headset error card or just quest-debug.")
	case "frame":
		n, _ := strconv.ParseFloat(ms, 64)
		fmt.Fprintf(l.Out, "Last launch reached a game frame in %.2f s.\n", n/1000)
		if !afterInstall || pid != "" {
			return nil
		}
	case "starting":
		fmt.Fprintln(l.Out, "The game started but has not recorded a frame.")
	default:
		fmt.Fprintln(l.Out, "No game frame recorded.")
	}
	return Exit("Launch unconfirmed. Open H2 Standalone and use check.command or make quest-check. No reinstall needed for this check.")
}
