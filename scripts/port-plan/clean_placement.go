package main

import (
	"fmt"
	"maps"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
)

type cleanPlace struct {
	Container               string
	Crate, Folder, Existing string
	PointerResult           bool
	ScalarResult            string
}

// Match only unambiguous scalar declarations in the 32-bit MSVC symbols.
// In particular, long has the same width as int even on a 64-bit host.
var scalarDeclaration = regexp.MustCompile(`^(?:(?:public|protected|private):\s+)?(?:(?:static|virtual)\s+)?(.+?)\s+__(?:stdcall|cdecl|thiscall|fastcall)\s+`)

func scalarResult(declaration string) string {
	m := scalarDeclaration.FindStringSubmatch(declaration)
	if m == nil {
		return ""
	}
	switch m[1] {
	case "short":
		return "i16"
	case "unsigned short":
		return "u16"
	case "int", "long":
		return "i32"
	case "unsigned int", "unsigned long":
		return "u32"
	case "signed char":
		return "i8"
	case "unsigned char":
		return "u8"
	case "bool":
		return "bool"
	}
	return ""
}

var (
	placementModule = regexp.MustCompile(`^[A-Za-z0-9_]+(:[A-Za-z0-9_]+)*$`)
	placementCrate  = regexp.MustCompile(`^[a-z][a-z0-9_-]*$`)
	placementFolder = regexp.MustCompile(`^[a-z][a-z0-9_]*$`)
	placementOwner  = regexp.MustCompile(`^[a-z][a-z0-9_]*(::[A-Za-z_][A-Za-z0-9_]*)+$`)
)

// cleanPlacements joins raw symbol signatures to the exact module key, including
// its library prefix. An empty folder means the crate root only if Crate is set.
func cleanPlacements(signatures, modules, native string) (map[string]cleanPlace, error) {
	byModule, err := cleanModulePlaces(modules)
	if err != nil {
		return nil, err
	}
	symbols, err := oxTable(filepath.Dir(signatures), filepath.Base(signatures), "entry\tmodule\tmangled\tsignature")
	if err != nil {
		return nil, err
	}
	owners, err := oxTable(filepath.Dir(native), filepath.Base(native), "entry\tcrate\trust_path\tevidence")
	if err != nil {
		return nil, err
	}

	places := make(map[string]cleanPlace, len(symbols))
	for _, entry := range slices.Sorted(maps.Keys(symbols)) {
		module := symbols[entry][1]
		if module != "" && !placementModule.MatchString(module) {
			return nil, fmt.Errorf("%s: %s: invalid module %q", signatures, entry, module)
		}
		p := byModule[module]
		// Demangled pointer returns can become plain integers in a replayed body.
		// Keep them out of owned code even when no memory operation is visible.
		declaration, _, _ := strings.Cut(symbols[entry][3], "(")
		p.PointerResult = strings.ContainsAny(declaration, "*&")
		p.ScalarResult = scalarResult(declaration)
		places[entry] = p
	}
	// A ledger claim blocks duplicate work even without proof or a signature.
	// Keep it separate from the suggested destination, which may disagree.
	for _, entry := range slices.Sorted(maps.Keys(owners)) {
		row := owners[entry]
		crate, owner := row[1], row[2]
		if !placementCrate.MatchString(crate) || !placementOwner.MatchString(owner) ||
			!strings.HasPrefix(owner, strings.ReplaceAll(crate, "-", "_")+"::") {
			return nil, fmt.Errorf("%s: %s: invalid native owner %q for %q", native, entry, owner, crate)
		}
		p := places[entry]
		p.Existing = owner
		places[entry] = p
	}
	return places, nil
}

func cleanModulePlaces(path string) (map[string]cleanPlace, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	lines := strings.Split(strings.TrimSuffix(string(data), "\n"), "\n")
	if lines[0] != "module\tcrate\tside\tevidence\tfolder" {
		return nil, fmt.Errorf("%s: unexpected module header %q", path, lines[0])
	}
	places := make(map[string]cleanPlace, len(lines)-1)
	for i, line := range lines[1:] {
		row := strings.Split(line, "\t")
		if len(row) != 5 || !placementModule.MatchString(row[0]) || !placementCrate.MatchString(row[1]) ||
			(row[4] != "" && !placementFolder.MatchString(row[4])) {
			return nil, fmt.Errorf("%s:%d: invalid module placement", path, i+2)
		}
		if _, exists := places[row[0]]; exists {
			return nil, fmt.Errorf("%s:%d: duplicate module %q", path, i+2, row[0])
		}
		places[row[0]] = cleanPlace{Crate: row[1], Folder: row[4]}
	}
	return places, nil
}

const copiesHeader = "entry\tname\tinside\tinside_name\tsites"

// Keep the entry in the target graph. Only its outermost body owns source.
func placeCopies(dir string, allowed map[string]bool, places map[string]cleanPlace) error {
	rows, err := oxTable(dir, "entry-copies.tsv", copiesHeader)
	if err != nil {
		return err
	}
	for _, entry := range slices.Sorted(maps.Keys(rows)) {
		root := entry
		seen := map[string]bool{}
		for rows[root] != nil {
			if seen[root] || !allowed[root] {
				return fmt.Errorf("entry-copies.tsv: cyclic or unknown entry %s", root)
			}
			seen[root] = true
			root = rows[root][2]
		}
		if !allowed[root] {
			return fmt.Errorf("entry-copies.tsv: unknown container %q for %s", root, entry)
		}
		p := places[entry]
		p.Container, p.Crate, p.Folder = root, places[root].Crate, places[root].Folder
		places[entry] = p
	}
	return nil
}
