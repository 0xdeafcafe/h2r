// Command port-plan joins a desktop discovery report to optional 0xidise
// With -install it also generates a private boot overlay from a trusted export.
package main

import (
	"bytes"
	"flag"
	"fmt"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strings"
)

type group struct {
	domain                        string
	members                       []*Method
	bytes, leaves, pinned, shared int
	deps                          map[string]bool
}

// The symbol module owns the entry, even when it has multiple aliases.
// Keep unattributed functions visible without guessing a subsystem from
// the previous symbol. Split those by section and 64 KiB address range.
func domain(m *Method) string {
	if m.Module != "" {
		return m.Module
	}
	return "unassigned/" + m.Section + "/" + m.Entry[:4]
}

func (m *Method) review() string {
	switch {
	case len(m.Interior) > 0 || len(m.Rust) > 0:
		return "entry and resume ownership"
	case len(m.Shared) > 0:
		return "shared state ownership"
	case len(m.Slots) > 0:
		return "stored callbacks"
	case len(m.Callees) > 0:
		return "callee contracts"
	case m.Source == "GapScan":
		return "reachability"
	default:
		return "leaf parity"
	}
}

func groups(inv *Inventory) []*group {
	byDomain := map[string]*group{}
	for _, addr := range slices.Sorted(maps.Keys(inv.Methods)) {
		m := inv.Methods[addr]
		key := domain(m)
		g := byDomain[key]
		if g == nil {
			g = &group{domain: key, deps: map[string]bool{}}
			byDomain[key] = g
		}
		g.members = append(g.members, m)
		g.bytes += m.Bytes
		if len(m.Callees) == 0 {
			g.leaves++
		}
		if len(m.Rust)+len(m.Interior) > 0 {
			g.pinned++
		}
		if len(m.Shared) > 0 {
			g.shared++
		}
		for _, to := range m.Callees {
			if dest := domain(inv.Methods[to]); dest != key {
				g.deps[dest] = true
			}
		}
	}
	result := slices.Collect(maps.Values(byDomain))
	slices.SortFunc(result, func(a, b *group) int {
		if a.leaves != b.leaves {
			return b.leaves - a.leaves
		}
		if a.bytes != b.bytes {
			return b.bytes - a.bytes
		}
		return strings.Compare(a.domain, b.domain)
	})
	return result
}

func list(values []string) string { return strings.Join(values, ",") }

func reports(inv *Inventory) map[string][]byte {
	var summary, methods, dependencies bytes.Buffer
	fmt.Fprintln(&summary, "module\tfunctions\tguest_bytes\tno_known_callees\tpinned\tunknown_shared\tgenerated\tskipped\tabsent\tother_modules")
	fmt.Fprintln(&methods, "entry\tmodule\tname\tguest_bytes\treview\texport\treason\troot_blocker\tfile\tline\tcallers\tcallees\tslots\tinterior\trust\tunknown_shared")
	fmt.Fprintln(&dependencies, "caller_module\tcallee_module\tcaller\tcallee")
	for _, g := range groups(inv) {
		counts := map[string]int{}
		for _, m := range g.members {
			counts[m.Status]++
			fmt.Fprintf(&methods, "%s\t%s\t%s\t%d\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n", m.Entry, g.domain, m.Name, m.Bytes, m.review(), m.Status, m.Reason, m.Blocker, m.File, m.Line, list(m.Callers), list(m.Callees), list(m.Slots), list(m.Interior), list(m.Rust), list(m.Shared))
			for _, to := range m.Callees {
				if dest := domain(inv.Methods[to]); dest != g.domain {
					fmt.Fprintf(&dependencies, "%s\t%s\t%s\t%s\n", g.domain, dest, m.Entry, to)
				}
			}
		}
		fmt.Fprintf(&summary, "%s\t%d\t%d\t%d\t%d\t%d\t%d\t%d\t%d\t%s\n", g.domain, len(g.members), g.bytes, g.leaves, g.pinned, g.shared, counts["generated"], counts["skipped"], counts["absent"], list(slices.Sorted(maps.Keys(g.deps))))
	}
	return map[string][]byte{"modules.tsv": summary.Bytes(), "methods.tsv": methods.Bytes(), "dependencies.tsv": dependencies.Bytes(), "image.txt": []byte(fmt.Sprintf("image_sha256 %s\nkeep_digest %s\nemitted %d\n", inv.Image, inv.Keep, len(inv.Methods)))}
}

func run(discovery, export, baseline, out string) error {
	if discovery == "" || out == "" {
		return fmt.Errorf("provide -discover DIR and -out NEW_DIR")
	}
	inv, err := readInventory(discovery)
	if err != nil {
		return err
	}
	if export != "" {
		if err := annotate(export, inv); err != nil {
			return err
		}
	}
	files := reports(inv)
	if baseline != "" {
		base, err := readInventory(baseline)
		if err != nil {
			return fmt.Errorf("baseline: %w", err)
		}
		if base.Image != inv.Image {
			return fmt.Errorf("baseline image %s differs from current image %s", base.Image, inv.Image)
		}
		files["changes.tsv"], files["totals.tsv"] = changes(base, inv)
	}
	if err := os.Mkdir(out, 0700); err != nil {
		return err
	}
	for name, data := range files {
		if err := os.WriteFile(filepath.Join(out, name), data, 0600); err != nil {
			return err
		}
	}
	fmt.Printf("%d emitted functions assigned in %s\n", len(inv.Methods), out)
	return nil
}

func main() {
	d := flag.String("discover", "", "h2 graph discover output")
	e := flag.String("oxidise", "", "optional 0xidise export for the same image (addresses only)")
	b := flag.String("baseline", "", "optional previous discovery report for the same image")
	out := flag.String("out", "", "new private report directory")
	install := flag.String("install", "", "wire a trusted export into a disposable game checkout")
	verify := flag.String("verify-bindings", "", "check generated bindings.tsv against -baseline and -discover")
	clean := flag.String("clean", "", "replayed one-function-per-file Rust export")
	tables := flag.String("tables", "", "private ownership tables")
	signatures := flag.String("signatures", "", "raw symbol signatures")
	targets := flag.String("targets", "", "target entry list")
	subset := flag.Bool("subset", false, "install host-free entries in small export crates only")
	audit := flag.Bool("audit-abi", false, "screen ABI before image return and host resolution checks")
	impact := flag.String("impact", "", "entries to replace, comma separated: what goes and what holds the rest")
	rank := flag.Int("rank", 0, "list this many functions by how much code replacing each removes")
	flag.Parse()
	if *impact != "" || *rank != 0 {
		if *d == "" || (*impact != "" && *rank != 0) || flag.NFlag() != 2 || flag.NArg() != 0 {
			fmt.Fprintln(os.Stderr, "-impact ENTRIES or -rank COUNT needs only -discover DIR")
			os.Exit(2)
		}
		l, err := readLift(*d)
		if err == nil && *rank != 0 {
			l.rank(os.Stdout, *rank)
		} else if err == nil {
			err = l.impact(os.Stdout, strings.Split(*impact, ","))
		}
		if err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	}
	if *audit {
		if *d == "" || *e == "" || *out == "" || *install != "" || *verify != "" || *clean != "" || *b != "" || *tables != "" || *targets != "" || *signatures != "" || *subset || flag.NArg() != 0 {
			fmt.Fprintln(os.Stderr, "-audit-abi needs only -discover DIR -oxidise DIR -out NEW_DIR")
			os.Exit(2)
		}
		if err := screenInstall(*d, *e, "", *out, false); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	}
	if *subset && *install == "" {
		fmt.Fprintln(os.Stderr, "-subset requires -install")
		os.Exit(2)
	}
	if *clean != "" || *tables != "" || *signatures != "" || *targets != "" {
		if *clean == "" || *tables == "" || *signatures == "" || *targets == "" || *out == "" || *d != "" || *e != "" || *b != "" || *install != "" || *verify != "" || flag.NArg() != 0 {
			fmt.Fprintln(os.Stderr, "clean intake requires only -clean DIR -tables DIR -signatures FILE -targets FILE -out NEW_DIR")
			os.Exit(2)
		}
		if err := cleanIntake(*clean, *tables, *signatures, *targets, *out); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	}
	if *verify != "" {
		if *b == "" || *d == "" || *install != "" || *out != "" || *e != "" {
			fmt.Fprintln(os.Stderr, "-verify-bindings needs only -baseline BEFORE and -discover AFTER")
			os.Exit(2)
		}
		if err := verifyBindings(*b, *d, *verify); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	}
	if *install != "" {
		if err := generateInstall(*d, *e, *install, *out, *subset); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	}
	if err := run(*d, *e, *b, *out); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
