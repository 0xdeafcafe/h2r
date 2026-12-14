package quest

import (
	"os"
	"os/exec"
	"path/filepath"
	"sync"
	"testing"
)

var (
	buildOnce sync.Once
	builtTool string
	buildErr  error
)

// buildTools builds the h2quest-tools command once for the tests that run it.
func buildTools(t *testing.T) string {
	t.Helper()
	buildOnce.Do(func() {
		dir, err := os.MkdirTemp("", "h2quest-tools-")
		if err != nil {
			buildErr = err
			return
		}
		builtTool = filepath.Join(dir, "h2quest-tools")
		cmd := exec.Command("go", "build", "-o", builtTool, "../cmd/h2quest-tools")
		if out, err := cmd.CombinedOutput(); err != nil {
			buildErr = &buildFailure{string(out), err}
		}
	})
	if buildErr != nil {
		t.Fatal(buildErr)
	}
	return builtTool
}

type buildFailure struct {
	output string
	err    error
}

func (b *buildFailure) Error() string { return "go build: " + b.err.Error() + "\n" + b.output }

func TestMain(m *testing.M) {
	code := m.Run()
	if builtTool != "" {
		os.RemoveAll(filepath.Dir(builtTool))
	}
	os.Exit(code)
}
