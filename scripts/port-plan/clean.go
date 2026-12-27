package main

import (
	"crypto/sha256"
	"fmt"
	"io"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
)

const legacyCleanHeader = "entry\tname\tsignature\tfile\treplay_cases\tpaths_covered"
const cleanHeader = legacyCleanHeader + "\taddress_taken"

func fractionComplete(s string) (bool, error) {
	a, b, ok := strings.Cut(s, "/")
	n, e1 := strconv.ParseUint(a, 10, 64)
	d, e2 := strconv.ParseUint(b, 10, 64)
	if !ok || e1 != nil || e2 != nil || d == 0 || n > d || fmt.Sprintf("%d/%d", n, d) != s {
		return false, fmt.Errorf("invalid evidence fraction %q", s)
	}
	return n == d, nil
}

// The digest binds addresses to file bytes. Replay metadata comes from the
// trusted converter run, and does not attest integration or graph removal.
func cleanIntake(dir, tables, signatures, targets, out string) error {
	places, err := cleanPlacements(signatures, filepath.Join(tables, "modules.tsv"), filepath.Join(tables, "native.tsv"))
	if err != nil {
		return err
	}
	raw, err := os.ReadFile(targets)
	if err != nil {
		return err
	}
	allowed := map[string]bool{}
	for _, line := range strings.Split(strings.TrimSuffix(string(raw), "\n"), "\n") {
		entry, _, _ := strings.Cut(line, "\t")
		if !oxAddress(entry) || allowed[entry] {
			return fmt.Errorf("invalid or duplicate target %q", entry)
		}
		allowed[entry] = true
	}
	if err := placeCopies(filepath.Dir(targets), allowed, places); err != nil {
		return err
	}
	return stageClean(dir, out, allowed, places)
}

func cleanRead(root *os.Root, file string) ([]byte, error) {
	if !filepath.IsLocal(file) || filepath.Clean(file) != file || strings.ContainsAny(file, "\\:") {
		return nil, fmt.Errorf("unsafe path %q", file)
	}
	f, err := root.Open(file)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	info, err := f.Stat()
	if err != nil {
		return nil, err
	}
	if !info.Mode().IsRegular() {
		return nil, fmt.Errorf("expected a regular file: %s", file)
	}
	return io.ReadAll(f)
}

func stageClean(dir, out string, allowed map[string]bool, places map[string]cleanPlace) error {
	root, err := os.OpenRoot(dir)
	if err != nil {
		return err
	}
	defer root.Close()
	manifest, err := cleanRead(root, "README.tsv")
	if err != nil {
		return err
	}
	if !strings.HasSuffix(string(manifest), "\n") || strings.ContainsRune(string(manifest), '\r') {
		return fmt.Errorf("README.tsv requires LF endings")
	}
	lines := strings.Split(strings.TrimSuffix(string(manifest), "\n"), "\n")
	legacy := lines[0] == legacyCleanHeader
	if !legacy && lines[0] != cleanHeader {
		return fmt.Errorf("unexpected clean header")
	}
	expected, err := cleanRead(root, "DIGEST")
	if err != nil {
		return err
	}
	digest := sha256.New()
	type item struct {
		source           []byte
		row              []string
		location, reason string
	}
	var items []item
	paths := map[string]int{}
	files := map[string]bool{}
	last := ""
	for _, line := range lines[1:] {
		r := strings.Split(line, "\t")
		if legacy {
			// Earlier publishers supplied no evidence excluding indirect callers.
			if len(r) != 6 {
				return fmt.Errorf("invalid legacy clean row after %q", last)
			}
			r = append(r, "1")
		}
		if len(r) != 7 || (r[6] != "0" && r[6] != "1") || !oxAddress(r[0]) || r[0] <= last || !allowed[r[0]] || r[2] == "" {
			return fmt.Errorf("invalid, unknown or unordered clean entry after %q", last)
		}
		entry, name, file := r[0], r[1], r[3]
		last = entry
		if filepath.Ext(file) != ".rs" || files[file] {
			return fmt.Errorf("%s: invalid or repeated file", entry)
		}
		files[file] = true
		source, err := cleanRead(root, file)
		if err != nil {
			return err
		}
		fmt.Fprintf(digest, "%s\t%x\n", entry, sha256.Sum256(source))
		replay, err := fractionComplete(r[4])
		if err != nil || !replay {
			return fmt.Errorf("%s: invalid replay result %q", entry, r[4])
		}
		covered, err := fractionComplete(r[5])
		if err != nil {
			return fmt.Errorf("%s: %w", entry, err)
		}
		p := places[entry]
		it := item{source: source, row: r}
		switch {
		case p.Container != "":
			it.reason = "secondary-entry"
		case p.Existing != "":
			it.reason = "review-existing"
		case r[6] == "1":
			it.reason = "review-callers"
		case p.Crate == "":
			it.reason = "unplaced"
		case p.PointerResult:
			it.reason = "review-pointer-result"
		case !covered:
			it.reason = "partial-paths"
		default:
			it.reason = cleanSourceReason(string(source), name)
			if it.reason == "" && p.ScalarResult != "" {
				code, _ := cleanCode(string(source))
				signature, _, _ := strings.Cut(code, "{")
				if !matchesScalarResult(signature, p.ScalarResult) || !matchesScalarResult(r[2], p.ScalarResult) {
					it.reason = "review-scalar-result"
				}
			}
			if it.reason == "" {
				it.location = filepath.Join(p.Crate, "src", p.Folder, name+".rs")
				if !filepath.IsLocal(it.location) {
					return fmt.Errorf("%s: nonlocal destination", entry)
				}
				paths[strings.ToLower(it.location)]++
			}
		}
		items = append(items, it)
	}
	if string(expected) != fmt.Sprintf("%x\n", digest.Sum(nil)) {
		return fmt.Errorf("clean source digest mismatch")
	}
	if _, err := os.Lstat(out); !os.IsNotExist(err) {
		return fmt.Errorf("output must be a new directory")
	}
	stage, err := os.MkdirTemp(filepath.Dir(out), ".clean-*")
	if err != nil {
		return err
	}
	defer os.RemoveAll(stage)
	var ledger strings.Builder
	fmt.Fprintln(&ledger, cleanHeader+"\tcrate\tdestination\texisting\tcontainer\tdecision")
	counts := map[string]int{}
	for _, it := range items {
		p := places[it.row[0]]
		if it.reason == "" && paths[strings.ToLower(it.location)] != 1 {
			it.reason = "destination-conflict"
			it.location = ""
		}
		if it.reason == "" {
			it.reason = "candidate"
			dest := filepath.Join(stage, it.location)
			if err := os.MkdirAll(filepath.Dir(dest), 0700); err != nil {
				return err
			}
			if err := os.WriteFile(dest, it.source, 0600); err != nil {
				return err
			}
		}
		counts[it.reason]++
		fmt.Fprintf(&ledger, "%s\t%s\t%s\t%s\t%s\t%s\n", strings.Join(it.row, "\t"), p.Crate, it.location, p.Existing, p.Container, it.reason)
	}
	if err := os.WriteFile(filepath.Join(stage, "intake.tsv"), []byte(ledger.String()), 0600); err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(stage, "DIGEST"), expected, 0600); err != nil {
		return err
	}
	if err := os.Rename(stage, out); err != nil {
		return err
	}
	for _, reason := range slices.Sorted(maps.Keys(counts)) {
		fmt.Printf("%s\t%d\n", reason, counts[reason])
	}
	return nil
}
