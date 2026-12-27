package main

import (
	"fmt"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
)

// These leaf packages in the unsigned export use only the runtime or shared
// helpers. Exclude address groups, whose dependencies can pull in the image.
func subsetCrate(name string) bool {
	switch name {
	case "shared", "math", "readers", "writers", "memory", "records", "related", "linked":
		return true
	}
	return false
}

// Filtering registrations alone still builds every dependency of the export
// root. Re-export the same symbols from only the packages actually installed.
// Keep the original export untouched for inventory and image comparisons.
func subsetPackage(export, out string, index map[string][]string, installed map[string]bool) (string, error) {
	dir, err := filepath.Abs(filepath.Join(out, "subset"))
	if err != nil {
		return "", err
	}
	names := map[string]bool{"runtime": true}
	for va := range installed {
		idx := index[va]
		if len(idx) < 3 || !subsetCrate(idx[2]) {
			return "", fmt.Errorf("invalid subset crate")
		}
		names[idx[2]] = true
	}
	var manifest, lib strings.Builder
	manifest.WriteString("[package]\nname = \"oxidised\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[workspace]\n\n[dependencies]\n")
	for _, name := range slices.Sorted(maps.Keys(names)) {
		path := filepath.Join(export, "crates", name)
		if _, err := os.Stat(filepath.Join(path, "Cargo.toml")); err != nil {
			return "", err
		}
		fmt.Fprintf(&manifest, "ox_%s = { path = %s }\n", name, strconv.Quote(path))
		fmt.Fprintf(&lib, "pub use ::ox_%s::*;\n", name)
	}
	if err := os.MkdirAll(filepath.Join(dir, "src"), 0700); err != nil {
		return "", err
	}
	if err := os.WriteFile(filepath.Join(dir, "Cargo.toml"), []byte(manifest.String()), 0600); err != nil {
		return "", err
	}
	return dir, os.WriteFile(filepath.Join(dir, "src", "lib.rs"), []byte(lib.String()), 0600)
}
