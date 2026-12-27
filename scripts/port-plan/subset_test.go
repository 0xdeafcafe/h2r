package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestExplicitSubsetParts(t *testing.T) {
	const header = "crate\tparent\tpart\n"
	index := map[string][]string{}
	for _, name := range []string{"math", "math_part_2", "linked", "linked_layer_3", "group_00012000", "child", "other", "../bad"} {
		index[name] = []string{"", "", name}
	}
	read := func(data string) (map[string]bool, error) {
		return subsetPackages(discoveryWrite(t, map[string]string{"crate-parts.tsv": data}), index)
	}
	for _, rows := range []string{"", "math_part_2\tmath\t2\nchild\tlinked\t2\nother\tlinked_layer_3\t2\n"} {
		got, err := read(header + rows)
		if err != nil || got["math"] || !got["linked"] || got["math_part_2"] || got["child"] != (rows != "") || got["other"] {
			t.Fatal(got, err)
		}
	}
	for _, rows := range []string{"bad", "child\tmath", "child\tmath\t1", "child\tmath\t02", "child\tmissing\t2", "missing\tmath\t2", "../bad\tmath\t2", "math\tlinked\t2", "child\tmath\t2\nchild\tlinked\t3", "child\tmath\t2\nother\tmath\t2", "child\tmath\t2\nother\tchild\t2"} {
		if _, err := read(header + rows + "\n"); err == nil {
			t.Errorf("accepted %q", rows)
		}
	}
	if _, err := read("bad\n"); err == nil {
		t.Error("accepted a bad header")
	}
}

func TestSubsetPartManifest(t *testing.T) {
	for _, parent := range []string{"readers", "linked"} {
		c := coverageFixture()
		child := parent + "_part_2"
		c.replace(t, c.export, "index.tsv", "\tgame\tgame.rs\t1", "\t"+parent+"\tgame.rs\t1")
		c.replace(t, c.export, "index.tsv", "\tgame\tgame.rs\t2", "\t"+child+"\tgame.rs\t2")
		c.export["crate-parts.tsv"] = "crate\tparent\tpart\n" + child + "\t" + parent + "\t2\n"
		discovery, export, tree, out := c.write(t)
		for _, name := range []string{"runtime", child} {
			path := filepath.Join(export, "crates", name)
			if err := os.MkdirAll(path, 0700); err != nil {
				t.Fatal(err)
			}
			if err := os.WriteFile(filepath.Join(path, "Cargo.toml"), []byte("[package]\n"), 0600); err != nil {
				t.Fatal(err)
			}
		}
		if err := generateInstall(discovery, export, tree, out, true); err != nil {
			t.Fatal(err)
		}
		lib := coverageRead(t, filepath.Join(out, "subset", "src", "lib.rs"))
		manifest := coverageRead(t, filepath.Join(out, "subset", "Cargo.toml"))
		if !strings.Contains(lib, "pub use ::ox_"+child+"::*;") || !strings.Contains(manifest, "ox_"+child+" = { path = ") {
			t.Fatal(lib, manifest)
		}
	}
}
