package quest

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"io"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"

	"h2recomp/ship/platform/devtools/shq"
)

// IncomingName is the only staging directory name a transfer accepts.
var IncomingName = regexp.MustCompile(`^\.h2-pack-[a-f0-9]{32}$`)

// Transfer checks every transferred Quest file before the launcher can use the pack.
type Transfer struct {
	Adb string
	// Run runs adb with the given arguments. Output goes to the terminal.
	Run func(args ...string) error
	// Output runs adb and returns its stdout.
	Output func(args ...string) (string, error)
	// Start runs adb to completion in the background. Wait returns its stdout and exit code.
	Start func(args ...string) (wait func() (string, int, error), err error)
	Out   io.Writer
}

// NewTransfer runs the real adb.
func NewTransfer(adb string, out io.Writer) *Transfer {
	t := &Transfer{Adb: adb, Out: out}
	t.Run = func(args ...string) error {
		cmd := exec.Command(adb, args...)
		cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
		return cmd.Run()
	}
	t.Output = func(args ...string) (string, error) {
		cmd := exec.Command(adb, args...)
		cmd.Stderr = os.Stderr
		b, err := cmd.Output()
		return string(b), err
	}
	t.Start = func(args ...string) (func() (string, int, error), error) {
		cmd := exec.Command(adb, args...)
		var buf bytes.Buffer
		cmd.Stdout, cmd.Stderr = &buf, os.Stderr
		if err := cmd.Start(); err != nil {
			return nil, err
		}
		return func() (string, int, error) {
			err := cmd.Wait()
			if exit, ok := err.(*exec.ExitError); ok {
				return buf.String(), max(exit.ExitCode(), 1), nil
			}
			return buf.String(), 0, err
		}, nil
	}
	return t
}

func digest(path string) (string, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer f.Close()
	h := sha256.New()
	if _, err := io.Copy(h, f); err != nil {
		return "", err
	}
	return hex.EncodeToString(h.Sum(nil)), nil
}

type stage struct{ name, prefix string }

func stages(incoming string) []stage {
	return []stage{{"disc", ""}, {"bootcache", incoming + "/"}}
}

// Prepare makes every parent directory before either push. Some Quest builds
// let the USB shell create directories in Android/data while the sync
// service's secure_mkdirs fails there. This covers empty directories and
// imported tag trees too.
func (t *Transfer) Prepare(directory, pack, incoming string) error {
	var parents []string
	for _, s := range stages(incoming) {
		root := filepath.Join(pack, s.name)
		if info, err := os.Stat(root); err != nil || !info.IsDir() {
			return Exit("Missing Quest " + s.name + " directory")
		}
		parents = append(parents, s.prefix+s.name)
		err := filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
			if err != nil {
				return err
			}
			if path == root {
				return nil
			}
			if d.Type()&fs.ModeSymlink != 0 {
				return Exit("Unexpected link in Quest pack: " + path)
			}
			if d.IsDir() {
				rel, _ := filepath.Rel(pack, path)
				parents = append(parents, s.prefix+filepath.ToSlash(rel))
			}
			return nil
		})
		if err != nil {
			return err
		}
	}
	base := "cd " + shq.Quote(directory) + " && mkdir -p"
	command := base
	for _, parent := range parents {
		arg := " " + shq.Quote(parent)
		if len(command+arg) > 8192 {
			if err := t.Run("shell", command); err != nil {
				return fmt.Errorf("adb shell failed: %w", err)
			}
			command = base
		}
		command += arg
	}
	if err := t.Run("shell", command); err != nil {
		return fmt.Errorf("adb shell failed: %w", err)
	}
	return nil
}

func parseSums(output string) map[string]string {
	actual := map[string]string{}
	for _, row := range strings.Split(strings.ReplaceAll(output, "\r\n", "\n"), "\n") {
		row = strings.TrimLeft(row, " \t")
		i := strings.IndexAny(row, " \t")
		if i < 0 {
			continue
		}
		path := strings.TrimLeft(row[i:], " \t")
		if path == "" {
			continue
		}
		actual[path] = row[:i]
	}
	return actual
}

// Verify compares the headset's checksums with the pack, recopying a stale
// file once, and refuses a staged boot cache with an unexpected file.
func (t *Transfer) Verify(directory, pack, incoming string) error {
	// The command has only fixed paths. Never use a name read from the device
	// as a path on the Mac or as an argument to a remote shell.
	// Imported stores contain many small tag files. Batch hashes instead of
	// starting an Android process per file. NUL delimiters preserve spaces.
	query := fmt.Sprintf("cd %s && find disc %s/bootcache -type f -print0 | xargs -0 -n 128 sha256sum", directory, incoming)
	fmt.Fprintln(t.Out, "Checking the disc and boot cache on the headset…")
	wait, err := t.Start("shell", query)
	if err != nil {
		return err
	}
	expected := map[string]string{}
	var order []string
	for _, s := range stages(incoming) {
		root := filepath.Join(pack, s.name)
		var files []string
		err := filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
			if err == nil && !d.IsDir() && d.Type().IsRegular() {
				files = append(files, path)
			}
			return err
		})
		if err != nil {
			wait()
			return err
		}
		for _, file := range files {
			rel, _ := filepath.Rel(pack, file)
			sum, err := digest(file)
			if err != nil {
				wait()
				return err
			}
			key := s.prefix + filepath.ToSlash(rel)
			expected[key] = sum
			order = append(order, key)
		}
	}
	output, code, err := wait()
	if err != nil {
		return err
	}
	if code != 0 {
		return Exit("Could not read headset checksums. Reconnect and run push-game.sh.")
	}
	for attempt := 0; attempt < 2; attempt++ {
		actual := parseSums(output)
		var missing []string
		for _, path := range order {
			if actual[path] != expected[path] {
				missing = append(missing, path)
			}
		}
		for path := range actual {
			if strings.HasPrefix(path, incoming+"/") {
				if _, ok := expected[path]; !ok {
					return Exit("Unexpected file in staged Quest boot cache. Run push-game.sh again.")
				}
			}
		}
		if len(missing) == 0 {
			fmt.Fprintf(t.Out, "Verified %d game files on Quest.\n", len(expected))
			return nil
		}
		shared := false
		for path := range actual {
			if _, ok := expected[path]; ok {
				shared = true
			}
		}
		if attempt > 0 || !shared {
			return Exit(fmt.Sprintf("Quest file check failed for %s. Run push-game.sh again.", missing[0]))
		}
		// --sync can skip a stale file with the right timestamp. Retry only
		// the affected files, unconditionally, and check again before publish.
		for _, path := range missing {
			fmt.Fprintln(t.Out, "Recopying "+path)
			local := filepath.Join(pack, strings.TrimPrefix(path, incoming+"/"))
			if err := t.Run("push", local, directory+"/"+path); err != nil {
				return fmt.Errorf("adb push failed: %w", err)
			}
		}
		if output, err = t.Output("shell", query); err != nil {
			return err
		}
	}
	return nil
}
