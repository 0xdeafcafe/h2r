package main

import (
	"fmt"
	"io"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
)

// lift is the call graph of the functions still lifted. It answers what
// replacing some of them removes.
type lift struct {
	inv     *Inventory
	calls   map[string][]string // By call, held address or table read.
	callers map[string][]string
	stored  map[string][]string // The data words that point to a function.
	rust    map[string]bool     // Functions Rust calls or hooks.
	found   map[string]bool     // Functions only discovery roots.
}

func readLift(dir string) (*lift, error) {
	inv, err := readInventory(dir)
	if err != nil {
		return nil, err
	}
	data, err := os.ReadFile(filepath.Join(dir, "edges.tsv"))
	if err != nil {
		return nil, err
	}
	l := &lift{inv: inv, calls: map[string][]string{}, callers: map[string][]string{}, stored: map[string][]string{}, rust: map[string]bool{}, found: map[string]bool{}}
	for _, line := range strings.Split(strings.TrimSpace(string(data)), "\n")[1:] {
		row := strings.Split(line, "\t")
		from, kind, owner := row[0], row[1], row[3]
		switch kind {
		case "stored":
			l.stored[owner] = append(l.stored[owner], from)
		case "rust":
			l.rust[owner] = true
		default:
			l.calls[from] = append(l.calls[from], owner)
			l.callers[owner] = append(l.callers[owner], from)
		}
	}
	reached := l.kept(nil)
	for entry := range inv.Methods {
		if !reached[entry] {
			l.found[entry] = true
		}
	}
	return l, nil
}

// kept walks from the roots, stopping at the replaced functions.
func (l *lift) kept(replaced map[string]bool) map[string]bool {
	var queue []string
	kept := map[string]bool{}
	reach := func(entry string) {
		if !replaced[entry] && !kept[entry] {
			kept[entry] = true
			queue = append(queue, entry)
		}
	}
	for entry := range l.stored {
		reach(entry)
	}
	for entry := range l.rust {
		reach(entry)
	}
	for entry := range l.found {
		reach(entry)
	}
	for len(queue) > 0 {
		entry := queue[len(queue)-1]
		queue = queue[:len(queue)-1]
		for _, callee := range l.calls[entry] {
			reach(callee)
		}
	}
	return kept
}

// private is the replaced functions and the code no other function leads to.
// Data words, Rust and discovery can still hold part of it.
func (l *lift) private(replaced map[string]bool) map[string]bool {
	private := map[string]bool{}
	var queue []string
	for entry := range replaced {
		private[entry] = true
		queue = append(queue, entry)
	}
	for len(queue) > 0 {
		entry := queue[len(queue)-1]
		queue = queue[:len(queue)-1]
		for _, callee := range l.calls[entry] {
			if !private[callee] {
				private[callee] = true
				queue = append(queue, callee)
			}
		}
	}
	for entry := range private {
		queue = append(queue, entry)
	}
	for len(queue) > 0 {
		entry := queue[len(queue)-1]
		queue = queue[:len(queue)-1]
		outside := func(caller string) bool { return !private[caller] }
		if private[entry] && !replaced[entry] && slices.ContainsFunc(l.callers[entry], outside) {
			delete(private, entry)
			queue = append(queue, l.calls[entry]...)
		}
	}
	return private
}

// tableGap is the most bytes between two pointers taken to be one table.
const tableGap = 64

// withTables is private, and the functions beside its own in a data table when
// nothing else calls them: a table of records links only its first to a reader.
func (l *lift) withTables(replaced map[string]bool) map[string]bool {
	seeds := maps.Clone(replaced)
	for {
		private := l.private(seeds)
		var words []uint64
		for entry := range private {
			// A function called from elsewhere proves nothing about its table.
			if !replaced[entry] {
				words = append(words, l.words(entry)...)
			}
		}
		slices.Sort(words)
		grown := false
		for entry := range l.stored {
			outside := func(caller string) bool { return !private[caller] }
			if private[entry] || l.rust[entry] || slices.ContainsFunc(l.callers[entry], outside) {
				continue
			}
			if alongside(words, l.words(entry)) {
				seeds[entry], grown = true, true
			}
		}
		if !grown {
			return private
		}
	}
}

// words is the addresses of the data words that point to the function.
func (l *lift) words(entry string) (words []uint64) {
	for _, at := range l.stored[entry] {
		word, _ := strconv.ParseUint(at, 16, 32)
		words = append(words, word)
	}
	slices.Sort(words)
	return words
}

// alongside reports whether every one of own continues the tables of words.
func alongside(words, own []uint64) bool {
	words = slices.Clone(words)
	for _, word := range own {
		if !near(words, word) {
			return false
		}
		at, _ := slices.BinarySearch(words, word)
		words = slices.Insert(words, at, word)
	}
	return true
}

// near reports whether a sorted word lies within tableGap of word.
func near(words []uint64, word uint64) bool {
	at, _ := slices.BinarySearch(words, max(word, tableGap)-tableGap)
	return at < len(words) && words[at] <= word+tableGap
}

func (l *lift) bytes(entries map[string]bool) (total int) {
	for entry := range entries {
		total += l.inv.Methods[entry].Bytes
	}
	return total
}

// impact reports what replacing the entries removes, and what holds the rest
// of the code only they lead to.
func (l *lift) impact(w io.Writer, entries []string) error {
	replaced := map[string]bool{}
	for _, entry := range entries {
		if l.inv.Methods[entry] == nil {
			return fmt.Errorf("%s is not a lifted function", entry)
		}
		replaced[entry] = true
	}
	removed, held := map[string]bool{}, map[string]bool{}
	kept := l.kept(replaced)
	for entry := range l.withTables(replaced) {
		if kept[entry] {
			held[entry] = true
		} else {
			removed[entry] = true
		}
	}
	report := func(what string, group map[string]bool) {
		fmt.Fprintf(w, "%s: %d functions, %d bytes\n", what, len(group), l.bytes(group))
		names := make([]string, 0, len(group))
		for entry := range group {
			names = append(names, entry)
		}
		slices.Sort(names)
		for _, entry := range names {
			m := l.inv.Methods[entry]
			fmt.Fprintf(w, "  %s %5d %s", entry, m.Bytes, m.Name)
			if group[entry] && held[entry] {
				if words := l.stored[entry]; words != nil {
					fmt.Fprintf(w, " [data at %s]", strings.Join(words, " "))
				}
				if l.rust[entry] {
					fmt.Fprint(w, " [Rust call or hook]")
				}
				if l.found[entry] {
					fmt.Fprint(w, " [discovery root]")
				}
			}
			fmt.Fprintln(w)
		}
	}
	report("removed", removed)
	report("held by something other than a call", held)
	return nil
}

// rank lists the functions with the most code only they lead to.
func (l *lift) rank(w io.Writer, count int) {
	type row struct {
		entry            string
		functions, bytes int
	}
	var rows []row
	for entry := range l.inv.Methods {
		private := l.private(map[string]bool{entry: true})
		rows = append(rows, row{entry, len(private), l.bytes(private)})
	}
	slices.SortFunc(rows, func(a, b row) int {
		if a.bytes != b.bytes {
			return b.bytes - a.bytes
		}
		return strings.Compare(a.entry, b.entry)
	})
	fmt.Fprintln(w, "entry\tbytes\tfunctions\tprivate_bytes\tmodule\tname")
	for _, r := range rows[:min(count, len(rows))] {
		m := l.inv.Methods[r.entry]
		fmt.Fprintf(w, "%s\t%d\t%d\t%d\t%s\t%s\n", r.entry, m.Bytes, r.functions, r.bytes, m.Module, m.Name)
	}
}
