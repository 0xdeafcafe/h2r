package main

import (
	"bytes"
	_ "embed"
	"fmt"
	"maps"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
)

//go:embed templates/host.rs
var host string

var symbolPath = regexp.MustCompile("^[A-Za-z_][A-Za-z_0-9]*(::[A-Za-z_][A-Za-z_0-9]*)*$")
var signature = regexp.MustCompile("^pub fn ([A-Za-z_0-9]+)(<[^({]*>)? *[(]([^()]*)[)] *-> *([^{]+)[{]")
var register = regexp.MustCompile("^(eax|ebx|ecx|edx|esi|edi|ebp)$")
var memoryArg = regexp.MustCompile("^(memory|host):&mutimpl(Memory|WordHost|WideMemory|Host)([+]WideMemory)?<Error=E>$")
var fingerprint = regexp.MustCompile("^[0-9a-f]{16}$")

func compact(s string) string { return strings.Join(strings.Fields(s), "") }

// Only generate calls whose entire input and result types are understood.
// In particular an XMM value is not a scalar register of the same width.
func invocation(name, extra, source string) (string, error) {
	source = strings.ReplaceAll(source, "(impl WordHost<Error = E> + WideMemory)", "impl WordHost<Error = E> + WideMemory")
	sig := signature.FindStringSubmatch(source)
	if !symbolPath.MatchString(name) || sig == nil || !(name == sig[1] || strings.HasSuffix(name, "::"+sig[1])) {
		return "", fmt.Errorf("unknown declaration")
	}
	args := []string{}
	for _, field := range strings.Split(sig[3], ",") {
		field = compact(field)
		if field == "" {
			continue
		}
		if memoryArg.MatchString(field) || field == "host:&mutimplWordHost<Error=E>+WideMemory" {
			args = append(args, "&mut *h")
			continue
		}
		key, typ, _ := strings.Cut(field, ":")
		if typ != "u32" || (!register.MatchString(key) && key != "stack" && key != "fs_base") {
			return "", fmt.Errorf("unknown argument")
		}
		if key == "stack" {
			key = "esp"
		}
		args = append(args, "input."+key)
	}
	lhs, typ := "h.cpu.eax", "u32"
	if extra != "" {
		seen := map[string]bool{"eax": true}
		for _, r := range strings.Split(extra, ",") {
			if (!register.MatchString(r) && !(r == "esp" && strings.HasSuffix(","+extra, ",esp"))) || seen[r] {
				return "", fmt.Errorf("unknown result register")
			}
			seen[r] = true
			lhs += ",h.cpu." + r
			typ += ",u32"
		}
		lhs = "(" + lhs + ")"
		typ = "(" + typ + ")"
	}
	call := "oxidised::" + name + "(" + strings.Join(args, ",") + ")"
	switch compact(sig[4]) {
	case typ:
	case "Result<" + typ + ",E>":
		call += "?"
	default:
		return "", fmt.Errorf("unknown return type")
	}
	return "let input = *h.cpu; " + lhs + " = " + call + ";", nil
}

func generate(discovery, export, tree, out string) error {
	if export == "" || discovery == "" || out == "" {
		return fmt.Errorf("install requires -discover, -oxidise and -out")
	}
	inv, err := readInventory(discovery)
	if err != nil {
		return err
	}
	export, err = filepath.Abs(export)
	if err != nil {
		return err
	}
	digest, err := os.ReadFile(filepath.Join(export, "image.sha256"))
	if err != nil {
		return err
	}
	if strings.TrimSpace(string(digest)) != inv.Image {
		return fmt.Errorf("export image differs from discovery")
	}
	if err = joinExport(export, inv, false); err != nil {
		return err
	}
	contracts, err := oxTable(discovery, "returns.tsv", "entry\tcleanup_bytes\tfnv64")
	if err != nil {
		return err
	}
	entries, err := oxTable(export, "entries.tsv", oxEntriesHeader)
	if err != nil {
		return err
	}
	index, err := oxTable(export, "index.tsv", oxIndexHeader)
	if err != nil {
		return err
	}
	root, err := os.OpenRoot(export)
	if err != nil {
		return err
	}
	defer root.Close()
	targets, err := hostTargets(discovery, export, entries)
	if err != nil {
		return err
	}
	var arms, sites, ledger bytes.Buffer
	fmt.Fprintln(&ledger, "entry\tstatus\tsymbol\treason")
	cache := map[string][]string{}
	count, total := 0, 0
	for _, va := range slices.Sorted(maps.Keys(inv.Methods)) {
		m, row, idx, contract := inv.Methods[va], entries[va], index[va], contracts[va]
		if row == nil || row[1] == "skipped" {
			continue
		}
		skip := func(reason string) { fmt.Fprintf(&ledger, "%s\tretained\t%s\t%s\n", va, row[2], reason) }
		if idx == nil || row[2] != idx[1] {
			skip("missing or inconsistent index")
			continue
		}
		if contract == nil || m.Bytes <= 0 || len(m.Interior) > 0 {
			skip("no isolated return contract")
			continue
		}
		pop, err := strconv.ParseUint(contract[1], 10, 16)
		if err != nil || !fingerprint.MatchString(contract[2]) {
			return fmt.Errorf("bad return contract at %s", va)
		}
		binding := ""
		if row[1] == "bridged" {
			if targets[va] == "" {
				skip("unresolved host call")
				continue
			}
			binding = "h.targets = &[" + targets[va] + "];"
		}
		lines, ok := cache[m.File]
		if !ok {
			data, err := root.Open(m.File)
			if err != nil {
				return err
			}
			var buf bytes.Buffer
			_, err = buf.ReadFrom(data)
			data.Close()
			if err != nil {
				return err
			}
			lines = strings.Split(buf.String(), "\n")
			cache[m.File] = lines
		}
		line, _ := strconv.Atoi(m.Line)
		if line > len(lines) {
			return fmt.Errorf("%s: line beyond source", va)
		}
		call, err := invocation(idx[1], row[7], strings.Join(lines[line-1:min(len(lines), line-1+32)], " "))
		if err != nil {
			skip(err.Error())
			continue
		}
		// An inner entry returns ESP after RET. Point back to the actual
		// return word so Guest.ret reads it and advances exactly once.
		if strings.HasSuffix(","+row[7], ",esp") {
			call += fmt.Sprintf(" h.cpu.esp = h.cpu.esp.wrapping_sub(%d);", 4+pop)
		}
		fmt.Fprintf(&arms, "0x%s => { %s %s Ok(%d) },\n", va, binding, call, pop)
		fmt.Fprintf(&sites, "site(0x%s,%d,0x%s,run,&[]),\n", va, m.Bytes, contract[2])
		fmt.Fprintf(&ledger, "%s\tinstalled\t%s\t\n", va, idx[1])
		count++
		total += m.Bytes
	}
	if err = os.Mkdir(out, 0700); err != nil {
		return err
	}
	if err = os.WriteFile(filepath.Join(out, "bindings.tsv"), ledger.Bytes(), 0600); err != nil {
		return err
	}
	if count == 0 {
		return fmt.Errorf("no compatible entries")
	}
	code := host + "\nfn converted(pc:u32,h:&mut Bridge<'_>)->Result<u32,Failure>{match pc {\n" + arms.String() + "_=>Err(UNSUPPORTED)}}\n" +
		"pub(super) static FAMILY:Family=Family{feature:\"host:oxidised\",name:\"0xidise\",sites:&[\n" + sites.String() + "],callees:&[],references:&[]};\n"
	return wire(filepath.Join(tree, "crates/apps/boot"), export, code, count, total)
}

func wire(dir, export, code string, count, total int) error {
	const chain = ".chain(std::iter::once(native_callbacks(&sim_bridge::boundary::FAMILY)))"
	files := map[string]string{"src/oxidised_boundary.rs": code}
	for _, edit := range [][3]string{
		{"Cargo.toml", "[dependencies]\n", "[dependencies]\noxidised = { path = " + strconv.Quote(export) + " }\n"},
		{"Cargo.toml", "[dev-dependencies]\n", "[dev-dependencies]\ncallback-tests = { path = \"../../runtime/callback-tests\" }\n"},
		{"src/lib.rs", chain, chain + "\n                .chain(std::iter::once(native_callbacks(&oxidised_boundary::FAMILY)))"},
		{"src/registration/tests.rs", "        (\"host:simulation_boundary\",", fmt.Sprintf("        (\"host:oxidised\", %d, %d),\n        (\"host:simulation_boundary\",", count, total)},
	} {
		b, err := os.ReadFile(filepath.Join(dir, edit[0]))
		if err != nil {
			return err
		}
		if prior, ok := files[edit[0]]; ok {
			b = []byte(prior)
		}
		if strings.Count(string(b), edit[1]) != 1 || bytes.Contains(b, []byte("oxidised_boundary")) {
			return fmt.Errorf("unexpected boot source %s", edit[0])
		}
		files[edit[0]] = strings.Replace(string(b), edit[1], edit[2], 1)
	}
	files["src/lib.rs"] += "\nmod oxidised_boundary;\n"
	for _, rel := range slices.Sorted(maps.Keys(files)) {
		if err := os.WriteFile(filepath.Join(dir, rel), []byte(files[rel]), 0600); err != nil {
			return err
		}
	}
	return nil
}

// bridges.tsv describes local host calls. The root must also be allowed
// to make calls in linked Rust callees. Never bind a partially resolved set.
func hostTargets(discovery, export string, entries map[string][]string) (map[string]string, error) {
	allowed, err := oxTable(discovery, "native-hosts.tsv", "entry")
	if err != nil {
		return nil, err
	}
	data, err := os.ReadFile(filepath.Join(export, "bridges.tsv"))
	if os.IsNotExist(err) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	lines := strings.Split(strings.TrimSuffix(string(data), "\n"), "\n")
	if lines[0] != "caller\ttarget\tcleanup_bytes\treason" {
		return nil, fmt.Errorf("unknown bridges.tsv schema")
	}
	edges := map[string][]string{}
	blocked := map[string]bool{}
	for _, line := range lines[1:] {
		fields := strings.Split(line, "\t")
		if len(fields) != 4 || !oxAddress(fields[0]) {
			return nil, fmt.Errorf("invalid bridge row")
		}
		from, to := fields[0], fields[1]
		pop, err := strconv.ParseUint(fields[2], 10, 16)
		if err != nil || allowed[to] == nil {
			blocked[from] = true
			continue
		}
		edges[from] = append(edges[from], fmt.Sprintf("(0x%s,%d),", to, pop))
	}
	result := map[string]string{}
	for va, row := range entries {
		if row[1] != "bridged" {
			continue
		}
		seen := map[string]bool{}
		pending := []string{va}
		var calls []string
		for len(pending) > 0 {
			at := pending[len(pending)-1]
			pending = pending[:len(pending)-1]
			if seen[at] {
				continue
			}
			seen[at] = true
			if blocked[at] || entries[at] == nil || entries[at][1] == "skipped" {
				calls = nil
				break
			}
			calls = append(calls, edges[at]...)
			if list := entries[at][6]; list != "" {
				pending = append(pending, strings.Split(list, ",")...)
			}
		}
		slices.Sort(calls)
		result[va] = strings.Join(slices.Compact(calls), "")
	}
	return result, nil
}
