package main

import (
	"fmt"
	"os"
	"path"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
)

const (
	oxIndexHeader     = "entry\tsymbol\tcrate\tfile\tline\tcallees"
	oxEntriesHeader   = "entry\tstatus\tname_or_reason\tviews\tevidence\tdepth\tcallees\textra_registers\taddress\tinstruction\tblocked_by\troot_blocker\tblocked_depth\tchecks_frame\tchecks_target"
	oxOwnershipHeader = "address\tstatus\twriter_ids\tread_only_ids\twriter_crates\treader_crates\tunresolved_ids\texcluded_ids"
)

// annotate adds a 0xidise export's evidence to the methods it names by entry.
// The export's paths are recorded, never opened. On error inv is unchanged.
func annotate(dir string, inv *Inventory) error {
	return joinExport(dir, inv, true)
}
func joinExport(dir string, inv *Inventory, requireOwnership bool) error {
	index, err := oxTable(dir, "index.tsv", oxIndexHeader)
	if err != nil {
		return err
	}
	entries, err := oxTable(dir, "entries.tsv", oxEntriesHeader)
	if err != nil {
		return err
	}
	ownership, err := oxTable(dir, "ownership.tsv", oxOwnershipHeader)
	if !requireOwnership && os.IsNotExist(err) {
		err = nil
	}
	if err != nil {
		return err
	}

	for va, row := range index {
		file, line := row[3], row[4]
		if !filepath.IsLocal(file) || path.Clean(file) != file || strings.Contains(file, `\`) {
			return fmt.Errorf("index.tsv: %s: unsafe file %q", va, file)
		}
		if n, err := strconv.Atoi(line); err != nil || n < 1 || strconv.Itoa(n) != line {
			return fmt.Errorf("index.tsv: %s: bad line %q", va, line)
		}
		if e, ok := entries[va]; ok && e[1] != "emitted" && e[1] != "bridged" {
			return fmt.Errorf("index.tsv: %s is %q in entries.tsv", va, e[1])
		}
	}
	for va, row := range entries {
		if row[1] != "emitted" && row[1] != "bridged" && row[1] != "skipped" {
			return fmt.Errorf("entries.tsv: %s: unknown status %q", va, row[1])
		}
	}

	shared := map[string][]string{}
	for address, row := range ownership {
		if row[1] != "unknown" {
			continue
		}
		// Writers, readers and unresolved users; excluded ones are not consumers.
		for _, column := range []int{2, 3, 6} {
			for _, va := range strings.Split(row[column], ",") {
				if va == "" {
					continue
				}
				if !oxAddress(va) {
					return fmt.Errorf("ownership.tsv: %s: bad entry %q", address, va)
				}
				shared[va] = append(shared[va], address)
			}
		}
	}

	for va, method := range inv.Methods {
		if row, ok := entries[va]; ok {
			if row[1] == "skipped" {
				method.Status, method.Reason, method.Blocker = "skipped", row[2], row[11]
			} else {
				method.Status = "generated"
			}
		}
		if row, ok := index[va]; ok {
			method.Status, method.File, method.Line = "generated", row[3], row[4]
		}
		addresses := shared[va]
		slices.Sort(addresses)
		method.Shared = slices.Compact(addresses)
	}
	return nil
}

// oxTable reads an unquoted TSV with exactly this header, keyed by the
// address in its first column.
func oxTable(dir, name, header string) (map[string][]string, error) {
	data, err := os.ReadFile(filepath.Join(dir, name))
	if err != nil {
		return nil, err
	}
	lines := strings.Split(strings.TrimSuffix(string(data), "\n"), "\n")
	if lines[0] != header {
		return nil, fmt.Errorf("%s: unexpected header %q", name, lines[0])
	}
	width := strings.Count(header, "\t") + 1
	rows := make(map[string][]string, len(lines)-1)
	for i, line := range lines[1:] {
		row := strings.Split(line, "\t")
		if len(row) != width {
			return nil, fmt.Errorf("%s:%d: %d columns, want %d", name, i+2, len(row), width)
		}
		if !oxAddress(row[0]) {
			return nil, fmt.Errorf("%s:%d: bad address %q", name, i+2, row[0])
		}
		if _, ok := rows[row[0]]; ok {
			return nil, fmt.Errorf("%s:%d: duplicate %s", name, i+2, row[0])
		}
		rows[row[0]] = row
	}
	return rows, nil
}

// oxAddress reports whether s is eight lowercase hex digits.
func oxAddress(s string) bool {
	return len(s) == 8 && strings.Trim(s, "0123456789abcdef") == ""
}
