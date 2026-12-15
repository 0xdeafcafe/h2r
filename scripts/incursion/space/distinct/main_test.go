package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func row(m, id, l, r, c string) string {
	return fmt.Sprintf(`{"map":%q,"id":%q,"faction":"human","left":%s,"right":%s,"ceiling":%s}`, m, id, l, r, c)
}
func file(t *testing.T, rows ...string) string {
	t.Helper()
	p := filepath.Join(t.TempDir(), "observations.jsonl")
	if err := os.WriteFile(p, []byte(strings.Join(rows, "\n")), 0600); err != nil {
		t.Fatal(err)
	}
	return p
}
func collect(t *testing.T, global bool, paths ...string) ([]record, stats, string) {
	t.Helper()
	var out, log bytes.Buffer
	if err := merge(paths, global, &out, &log); err != nil {
		t.Fatal(err)
	}
	var s stats
	if err := json.Unmarshal(log.Bytes(), &s); err != nil {
		t.Fatal(err)
	}
	var got []record
	for _, line := range bytes.Split(bytes.TrimSpace(out.Bytes()), []byte("\n")) {
		r, err := parse(line)
		if err != nil {
			t.Fatal(err)
		}
		got = append(got, r)
	}
	if s.Kept != len(got) || s.Kept+s.Within+s.SameID+s.Across != s.Input {
		t.Fatalf("incorrect summary %+v", s)
	}
	return got, s, out.String()
}
func TestFingerprint(t *testing.T) {
	for _, tc := range []struct {
		l, r, c string
		want    fingerprint
	}{
		{"1.125", "16", "16", fingerprint{5, 64, 64}},
		{"null", "1.124", "16.01", fingerprint{4, 64, 65}},
		{"15.99", "45", "null", fingerprint{64, 64, 65}},
		{"14.87", "1", "1.125", fingerprint{4, 59, 5}},
	} {
		got, err := parse([]byte(row("a", "s", tc.l, tc.r, tc.c)))
		if err != nil || got.key != tc.want {
			t.Fatalf("%+v got %v %v", tc, got.key, err)
		}
	}
}
func TestDistinctMapBSP(t *testing.T) {
	a := row("a", "sample", "1", "42", "null")
	b := strings.Replace(row("a", "sample", "1", "16", "16"), "{", `{"bsp":1,`, 1)
	p := file(t, a, b)
	q := file(t, a, row("a", "other", "null", "1.1", "72"), row("b", "sample", "1", "null", "null"))
	rows, s, out := collect(t, false, p, q)
	if s.Kept != 3 || s.Within != 1 || s.SameID != 1 {
		t.Fatalf("%+v", s)
	}
	_, _, rev := collect(t, false, q, p)
	if out != rev {
		t.Fatal("file order matters")
	}
	rows, s, _ = collect(t, false, p)
	if rows[0].ID == rows[1].ID || rows[0].BSP == rows[1].BSP || s.Renamed != 1 {
		t.Fatal("lost distinct BSP readings")
	}
	for _, r := range rows {
		if r.BSP == "" && !bytes.Contains(r.data, []byte(`"right":42`)) {
			t.Fatal("rewrote raw distance")
		}
	}
}
func TestGlobalRoundRobin(t *testing.T) {
	var paths []string
	for _, m := range []string{"a", "b", "c"} {
		var lines []string
		for i := 1; i <= 9; i++ {
			v := fmt.Sprint(i)
			lines = append(lines, row(m, v, v, "null", "null"))
		}
		paths = append(paths, file(t, lines...))
	}
	rows, s, out := collect(t, true, paths...)
	if s.Kept != 9 || s.Across != 18 {
		t.Fatalf("%+v", s)
	}
	seen := map[fingerprint]bool{}
	for _, r := range rows {
		if seen[r.key] || s.Maps[r.Level] != 3 {
			t.Fatalf("duplicate or unbalanced %+v", s)
		}
		seen[r.key] = true
	}
	_, _, rev := collect(t, true, paths[2], paths[1], paths[0])
	if rev != out {
		t.Fatal("global merge depends on argument order")
	}
}
func TestInvalidInputIsAtomic(t *testing.T) {
	a := row("a", "x", "1", "1", "1")
	for _, bad := range []string{"", "null", "{", a + "{}", row("a", "x", "2", "2", "2"), row("a", "y", "-1", "null", "1"), row("a", "y", "1", "null", `"x"`), strings.Replace(a, `"id":`, `"id":"s","id":`, 1), strings.Replace(a, "ceiling", "missing", 1)} {
		var out, log bytes.Buffer
		if err := merge([]string{file(t, a), file(t, bad)}, false, &out, &log); err == nil || out.Len() != 0 {
			t.Errorf("accepted or partially emitted %s", bad)
		}
	}
}

func TestLabelsUseOriginalDistances(t *testing.T) {
	for _, tc := range []struct{ l, r, c, want string }{
		{"4", "4", "16", "overhead_confined"},
		{"4.01", "4", "16", "one_sided_overhang"},
		{"4.01", "null", "16", "overhead_open_sides"},
		{"4", "3", "16.01", "exposed_confined"},
		{"null", "2", "17", "exposed_one_side"},
		{"null", "null", "null", "exposed"},
	} {
		_, _, out := collect(t, false, file(t, row("a", "s", tc.l, tc.r, tc.c)))
		if !strings.Contains(out, `"area_label":"`+tc.want+`"`) {
			t.Errorf("want %s in %s", tc.want, out)
		}
	}
}

func TestIDRoundTrip(t *testing.T) {
	var rows []string
	for i := 0; i < 5; i++ {
		rows = append(rows, strings.Replace(row("a", "sample", fmt.Sprint(i+1), "2", "16"), "{", fmt.Sprintf(`{"bsp":%d,`, i), 1))
	}
	for _, global := range []bool{false, true} {
		_, _, out := collect(t, global, file(t, rows...))
		_, stats, replay := collect(t, global, file(t, out))
		if replay != out || stats.Renamed != 0 {
			t.Fatal("IDs changed on second pass")
		}
	}
}
