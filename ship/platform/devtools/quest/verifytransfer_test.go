package quest

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

const incoming = ".h2-pack-0123456789abcdef0123456789abcdef"

func TestIncomingNameIsStrict(t *testing.T) {
	for name, ok := range map[string]bool{
		incoming: true,
		".h2-pack-0123456789ABCDEF0123456789abcdef": false,
		".h2-pack-short": false,
		incoming + "x":   false,
		"x" + incoming:   false,
		incoming + "\n":  false,
	} {
		if IncomingName.MatchString(name) != ok {
			t.Errorf("%q: want %v", name, ok)
		}
	}
}

func transferPack(t *testing.T) string {
	pack := t.TempDir()
	for path, data := range map[string]string{
		"disc/maps/mainmenu.map":                "menu",
		"disc/fonts/Owner's type; 1/a font.ttf": "font",
		"bootcache/h2data/tag":                  "tag",
	} {
		must(t, os.MkdirAll(filepath.Dir(filepath.Join(pack, path)), 0o755))
		must(t, os.WriteFile(filepath.Join(pack, path), []byte(data), 0o644))
	}
	must(t, os.MkdirAll(filepath.Join(pack, "disc/empty"), 0o755))
	return pack
}

type recorder struct {
	runs    [][]string
	outputs []string
	start   string
	code    int
}

func (r *recorder) transfer(out *bytes.Buffer) *Transfer {
	return &Transfer{
		Adb: "adb",
		Run: func(args ...string) error { r.runs = append(r.runs, args); return nil },
		Output: func(args ...string) (string, error) {
			o := r.outputs[0]
			r.outputs = r.outputs[1:]
			return o, nil
		},
		Start: func(args ...string) (func() (string, int, error), error) {
			return func() (string, int, error) { return r.start, r.code, nil }, nil
		},
		Out: out,
	}
}

func TestPrepareMakesEveryParentIncludingEmptyOnes(t *testing.T) {
	pack := transferPack(t)
	r := &recorder{}
	must(t, r.transfer(&bytes.Buffer{}).Prepare("/sdcard/files", pack, incoming))
	if len(r.runs) != 1 || r.runs[0][0] != "shell" {
		t.Fatalf("runs %v", r.runs)
	}
	cmd := r.runs[0][1]
	for _, want := range []string{
		"cd /sdcard/files && mkdir -p", " disc ", " disc/empty", "disc/maps",
		` 'disc/fonts/Owner'"'"'s type; 1'`, " " + incoming + "/bootcache", " " + incoming + "/bootcache/h2data",
	} {
		if !strings.Contains(cmd+" ", want) {
			t.Errorf("missing %q in %q", want, cmd)
		}
	}
}

func TestPrepareBatchesLongCommands(t *testing.T) {
	pack := t.TempDir()
	must(t, os.Mkdir(filepath.Join(pack, "bootcache"), 0o755))
	must(t, os.Mkdir(filepath.Join(pack, "disc"), 0o755))
	for i := 0; i < 400; i++ {
		must(t, os.Mkdir(filepath.Join(pack, "disc", strings.Repeat("d", 60)+string(rune('a'+i%26))+strings.Repeat("x", i/26)), 0o755))
	}
	r := &recorder{}
	must(t, r.transfer(&bytes.Buffer{}).Prepare("/f", pack, incoming))
	if len(r.runs) < 2 {
		t.Fatalf("one command of %d bytes", len(r.runs[0][1]))
	}
	for _, run := range r.runs {
		if len(run[1]) > 8192 || !strings.HasPrefix(run[1], "cd /f && mkdir -p") {
			t.Errorf("bad batch of %d bytes", len(run[1]))
		}
	}
}

func TestPrepareRefusesLinksAndMissingDirectories(t *testing.T) {
	pack := transferPack(t)
	must(t, os.Symlink("/etc", filepath.Join(pack, "disc/link")))
	wantMessage(t, (&recorder{}).transfer(&bytes.Buffer{}).Prepare("/f", pack, incoming), "Unexpected link")
	wantMessage(t, (&recorder{}).transfer(&bytes.Buffer{}).Prepare("/f", t.TempDir(), incoming), "Missing Quest disc directory")
}

func sums(pack string, mutate func(map[string]string)) string {
	m := map[string]string{}
	for path, data := range map[string]string{
		"disc/maps/mainmenu.map":                "menu",
		"disc/fonts/Owner's type; 1/a font.ttf": "font",
		incoming + "/bootcache/h2data/tag":      "tag",
	} {
		m[path] = sha([]byte(data))
	}
	if mutate != nil {
		mutate(m)
	}
	var b strings.Builder
	for path, sum := range m {
		b.WriteString(sum + "  " + path + "\r\n")
	}
	return b.String()
}

func TestVerify(t *testing.T) {
	pack := transferPack(t)
	t.Run("matches", func(t *testing.T) {
		out := &bytes.Buffer{}
		r := &recorder{start: sums(pack, nil)}
		must(t, r.transfer(out).Verify("/f", pack, incoming))
		if !strings.Contains(out.String(), "Verified 3 game files on Quest.") {
			t.Errorf("output %q", out)
		}
	})
	t.Run("recopies one stale file then passes", func(t *testing.T) {
		out := &bytes.Buffer{}
		r := &recorder{start: sums(pack, func(m map[string]string) { m["disc/maps/mainmenu.map"] = "bad" }),
			outputs: []string{sums(pack, nil)}}
		must(t, r.transfer(out).Verify("/f", pack, incoming))
		if len(r.runs) != 1 || strings.Join(r.runs[0], "|") != "push|"+filepath.Join(pack, "disc/maps/mainmenu.map")+"|/f/disc/maps/mainmenu.map" {
			t.Errorf("runs %v", r.runs)
		}
	})
	t.Run("recopies a staged file from the pack bootcache", func(t *testing.T) {
		r := &recorder{start: sums(pack, func(m map[string]string) { delete(m, incoming+"/bootcache/h2data/tag") }),
			outputs: []string{sums(pack, nil)}}
		must(t, r.transfer(&bytes.Buffer{}).Verify("/f", pack, incoming))
		if r.runs[0][1] != filepath.Join(pack, "bootcache/h2data/tag") || r.runs[0][2] != "/f/"+incoming+"/bootcache/h2data/tag" {
			t.Errorf("runs %v", r.runs)
		}
	})
	t.Run("fails when still wrong", func(t *testing.T) {
		bad := sums(pack, func(m map[string]string) { m["disc/maps/mainmenu.map"] = "bad" })
		r := &recorder{start: bad, outputs: []string{bad}}
		wantMessage(t, r.transfer(&bytes.Buffer{}).Verify("/f", pack, incoming), "Quest file check failed for ")
	})
	t.Run("fails at once when nothing matches", func(t *testing.T) {
		r := &recorder{start: ""}
		wantMessage(t, r.transfer(&bytes.Buffer{}).Verify("/f", pack, incoming), "Quest file check failed for ")
		if len(r.runs) != 0 {
			t.Errorf("copied with nothing on the headset: %v", r.runs)
		}
	})
	t.Run("refuses an unexpected staged file", func(t *testing.T) {
		r := &recorder{start: sums(pack, func(m map[string]string) { m[incoming+"/extra"] = "x" })}
		wantMessage(t, r.transfer(&bytes.Buffer{}).Verify("/f", pack, incoming), "Unexpected file")
	})
	t.Run("reports an unreadable headset", func(t *testing.T) {
		r := &recorder{code: 1}
		wantMessage(t, r.transfer(&bytes.Buffer{}).Verify("/f", pack, incoming), "Could not read headset checksums")
	})
}
