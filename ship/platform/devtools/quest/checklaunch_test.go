package quest

import (
	"bytes"
	"errors"
	"strings"
	"testing"
	"time"
)

type call struct {
	args    []string
	timeout time.Duration
	discard bool
}

// fakeRun answers each call in order: a Result, or ErrTimeout for a nil result.
type fakeRun struct {
	calls   []call
	answers []any
}

func (f *fakeRun) run(args []string, timeout time.Duration, discard bool) (Result, error) {
	f.calls = append(f.calls, call{args, timeout, discard})
	if len(f.calls) > len(f.answers) {
		return f.answers[len(f.answers)-1].(Result), nil
	}
	switch a := f.answers[len(f.calls)-1].(type) {
	case error:
		return Result{}, a
	default:
		return a.(Result), nil
	}
}

func result(text string, code ...int) Result {
	if len(code) > 0 && code[0] != 0 {
		return Result{Stderr: text, Code: code[0]}
	}
	return Result{Stdout: text}
}

func report(marker, pid string) Result {
	return result("since=1700000000\r\npid=" + pid + "\r\n" + marker + "\r\n")
}

func launchWith(serial string, answers ...any) (*fakeRun, *bytes.Buffer, Launch) {
	f := &fakeRun{answers: answers}
	out := &bytes.Buffer{}
	return f, out, Launch{Run: f.run, Out: out, Getenv: func(string) string { return serial }}
}

func wantExit(t *testing.T, err error, substring string) {
	t.Helper()
	var exit Exit
	if !errors.As(err, &exit) || !strings.Contains(string(exit), substring) {
		t.Fatalf("got %v, want an exit containing %q", err, substring)
	}
}

func TestWaitForThisProcessThenReadMarker(t *testing.T) {
	f, out, l := launchWith("chosen", report("starting 0", "123"), result(""), report("frame 832", "123"))
	if err := l.Check(true); err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(out.String(), "0.83 s") || len(f.calls) != 3 {
		t.Fatalf("output %q, %d calls", out, len(f.calls))
	}
	wait := f.calls[1]
	if got := strings.Join(wait.args[:5], " "); got != "adb logcat --pid=123 -T 1700000000.000" {
		t.Errorf("wait args %q", got)
	}
	if wait.timeout != 45*time.Second || !wait.discard {
		t.Errorf("wait timeout %v discard %v", wait.timeout, wait.discard)
	}
}

func TestLogAloneNeverProvesSuccess(t *testing.T) {
	for _, c := range []struct {
		final Result
		error string
	}{
		{report("starting 0", "123"), "unconfirmed"},
		{report("", "123"), "unconfirmed"},
		{report("failed 2", "123"), "error"},
		{report("frame 1", "124"), "restarted"},
		{report("frame 1", ""), "unconfirmed"},
	} {
		_, _, l := launchWith("chosen", report("", "123"), result("First local game frame presented"), c.final)
		wantExit(t, l.Check(true), c.error)
	}
}

func TestTimeoutDoesOneLastRead(t *testing.T) {
	f, _, l := launchWith("chosen", report("", "123"), ErrTimeout, report("frame 3432", "123"))
	if err := l.Check(true); err != nil {
		t.Fatal(err)
	}
	if len(f.calls) != 3 {
		t.Fatalf("%d calls", len(f.calls))
	}
}

func TestHistoricalFrameIsLabelledWhenClosedAndDoesNotWait(t *testing.T) {
	f, out, l := launchWith("", report("frame 1111", ""))
	if err := l.Check(false); err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(out.String(), "App is closed.") || !strings.Contains(out.String(), "Last launch") {
		t.Errorf("output %q", out)
	}
	if len(f.calls) != 1 || strings.Join(f.calls[0].args[:3], " ") != "adb -d shell" {
		t.Errorf("calls %v", f.calls)
	}
}

func TestInvalidOrUnavailableReports(t *testing.T) {
	for _, c := range []struct {
		bad   Result
		error string
	}{
		{result("no-app"), "missing"},
		{result("no-data"), "incomplete"},
		{result("other-device"), "not a Quest"},
		{result("unauthorized", 1), "USB debugging"},
		{result("offline", 1), "USB headset"},
		{report("frame -1", "123"), "verify"},
		{report("frame 5\nfailed 7", "123"), "verify"},
		{report("frame 3", "1;echo"), "verify"},
	} {
		_, _, l := launchWith("chosen", c.bad)
		wantExit(t, l.Check(false), c.error)
	}
	_, _, l := launchWith("")
	wantExit(t, l.Check(true), "No headset")
}
