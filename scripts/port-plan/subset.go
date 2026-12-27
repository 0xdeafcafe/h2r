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
	case "shared", "readers", "writers", "memory", "records", "related", "linked":
		return true
	}
	return false
}

// Only an explicit part record extends the allowlist. Layer names and
// suffixes alone say nothing about a crate's dependencies.
func subsetPackages(export string, index map[string][]string) (map[string]bool, error) {
	allowed := map[string]bool{}
	indexed := map[string]bool{}
	for _, row := range index {
		indexed[row[2]] = true
		if subsetCrate(row[2]) {
			allowed[row[2]] = true
		}
	}
	data, err := os.ReadFile(filepath.Join(export, "crate-parts.tsv"))
	if os.IsNotExist(err) {
		return allowed, nil
	}
	if err != nil {
		return nil, err
	}
	lines := strings.Split(strings.TrimSuffix(string(data), "\n"), "\n")
	if lines[0] != "crate\tparent\tpart" {
		return nil, fmt.Errorf("crate-parts.tsv: invalid header")
	}
	parents := map[string]string{}
	seen := map[[2]string]bool{}
	for i, line := range lines[1:] {
		row := strings.Split(line, "\t")
		if len(row) != 3 {
			return nil, fmt.Errorf("crate-parts.tsv:%d: expected three columns", i+2)
		}
		name, parent := row[0], row[1]
		n, err := strconv.Atoi(row[2])
		key := [2]string{parent, row[2]}
		if err != nil || n < 2 || strconv.Itoa(n) != row[2] || seen[key] || parents[name] != "" ||
			!cleanName.MatchString(name) || !cleanName.MatchString(parent) || name == "runtime" ||
			name == "math" || subsetCrate(name) || !indexed[name] || !indexed[parent] {
			return nil, fmt.Errorf("crate-parts.tsv:%d: invalid or duplicate part", i+2)
		}
		parents[name], seen[key] = parent, true
	}
	for name, parent := range parents {
		if parents[parent] != "" {
			return nil, fmt.Errorf("crate-parts.tsv: nested part")
		}
		if subsetCrate(parent) {
			allowed[name] = true
		}
	}
	return allowed, nil
}

// Filtering registrations alone still builds every dependency of the export
// root. Re-export the same symbols from only the packages actually installed.
// Keep the original export untouched for inventory and image comparisons.
func subsetPackage(export, out string, index map[string][]string, installed, allowed map[string]bool) (string, error) {
	dir, err := filepath.Abs(filepath.Join(out, "subset"))
	if err != nil {
		return "", err
	}
	names := map[string]bool{"runtime": true}
	for va := range installed {
		idx := index[va]
		if len(idx) < 3 || !allowed[idx[2]] {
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
