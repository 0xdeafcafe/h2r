package main

import (
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

func discoveryFixture() map[string]string {
	return map[string]string{
		"summary.json": `{"image_sha256":"` + strings.Repeat("ab", 32) + `","keep_digest":"0123456789abcdef",` +
			`"emitted":3,"guest_bytes":60,"named":2,"labelled":1,"batches":{}}`,
		"functions.tsv": discoveryFunctionsHeader + "\n" +
			"00001000\tshell\tmain\t10\t.text\tCall\tEntry\t\t00400000\t\t00001000\t\t\t\t_main\n" +
			"00002000\tshell\t\"quoted\t20\t.text\tCall\tx\t00001000,00001000\t\t00002004\t\t\t\t\t\n" +
			"00003000\t\t\t30\t.text\tGapScan\tx\t00001000,00002000\t00400004\t\t\t0\t0\t\t\n",
		"edges.tsv": discoveryEdgesHeader + "\n" +
			"00000000\trust\t00001000\t00001000\n" +
			"00400000\tstored\t00001000\t00001000\n" +
			"00001000\ttransfer\t00003000\t00003000\n" +
			"00001000\theld\t00002004\t00002000\n" +
			"00001000\ttable\t00002000\t00002000\n" +
			"00002000\ttransfer\t00002004\t00002000\n" +
			"00002000\ttable\t00003000\t00003000\n",
	}
}

func discoveryWrite(t *testing.T, files map[string]string) string {
	t.Helper()
	dir := t.TempDir()
	for name, body := range files {
		if err := os.WriteFile(filepath.Join(dir, name), []byte(body), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	return dir
}

func TestReadInventory(t *testing.T) {
	inv, err := readInventory(discoveryWrite(t, discoveryFixture()))
	if err != nil {
		t.Fatal(err)
	}
	if inv.Image != strings.Repeat("ab", 32) || inv.Keep != "0123456789abcdef" || len(inv.Methods) != 3 {
		t.Fatalf("inventory: %+v", inv)
	}
	main, second, third := inv.Methods["00001000"], inv.Methods["00002000"], inv.Methods["00003000"]
	if main.Name != "main" || main.Module != "shell" || main.Bytes != 10 || main.Status != "absent" {
		t.Errorf("main: %+v", main)
	}
	if second.Name != `"quoted` {
		t.Errorf("name: %q", second.Name)
	}
	for _, check := range []struct {
		what      string
		got, want []string
	}{
		{"main callers", main.Callers, nil},
		{"main callees", main.Callees, []string{"00002000", "00003000"}},
		{"main slots", main.Slots, []string{"00400000"}},
		{"main rust", main.Rust, []string{"00001000"}},
		{"second callers", second.Callers, []string{"00001000"}},
		{"second callees", second.Callees, []string{"00003000"}},
		{"second interior", second.Interior, []string{"00002004"}},
		{"third callers", third.Callers, []string{"00001000", "00002000"}},
		{"third callees", third.Callees, nil},
	} {
		if !slices.Equal(check.got, check.want) {
			t.Errorf("%s: got %v, want %v", check.what, check.got, check.want)
		}
	}
}

func TestReadInventoryRejects(t *testing.T) {
	for _, test := range []struct{ name, file, old, new, want string }{
		{"image", "summary.json", "abab", "ABab", "image_sha256"},
		{"keep", "summary.json", "0123456789abcdef", "", "keep_digest"},
		{"missing count", "summary.json", `"named":2,`, "", "missing"},
		{"count", "summary.json", `"emitted":3`, `"emitted":4`, "emitted is 4"},
		{"bytes total", "summary.json", `"guest_bytes":60`, `"guest_bytes":61`, "guest_bytes is 61"},
		{"header", "functions.tsv", "entry\t", "address\t", "header"},
		{"columns", "functions.tsv", "\t_main", "", "columns"},
		{"bytes", "functions.tsv", "\t10\t", "\t-1\t", "bad bytes"},
		{"list", "functions.tsv", "00400004", "400004", "bad address"},
		{"duplicate entry", "functions.tsv", "00003000\t\t", "00002000\t\t", "duplicate"},
		{"edge columns", "edges.tsv", "\ttable\t00003000", "\t00003000", "4 columns"},
		{"edge address", "edges.tsv", "00002004\t00002000", "2004\t00002000", "bad address"},
		{"duplicate edge", "edges.tsv", "00000000\trust", "00400000\tstored\t00001000\t00001000\n00000000\trust", "duplicate"},
		{"owner", "edges.tsv", "\t00002004\t00002000", "\t00002004\t00009000", "unknown owner"},
		{"caller", "edges.tsv", "00002000\ttable", "00009000\ttable", "unknown caller"},
		{"kind", "edges.tsv", "\theld\t", "\tcall\t", "unknown kind"},
		{"cut edges", "edges.tsv", "00002000\ttable\t00003000\t00003000\n", "", "callers differ"},
	} {
		t.Run(test.name, func(t *testing.T) {
			files := discoveryFixture()
			if !strings.Contains(files[test.file], test.old) {
				t.Fatalf("fixture lacks %q", test.old)
			}
			files[test.file] = strings.Replace(files[test.file], test.old, test.new, 1)
			inv, err := readInventory(discoveryWrite(t, files))
			if err == nil || !strings.Contains(err.Error(), test.want) || inv != nil {
				t.Fatalf("got %v, %v; want error with %q", inv, err, test.want)
			}
		})
	}
}
