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

//go:embed templates/dispatch_tests.rs
var dispatchTests string

var fingerprint = regexp.MustCompile("^[0-9a-f]{16}$")

type bindingCandidate struct {
	call         string
	pop          uint64
	callbackSafe bool
}

func generate(discovery, export, tree, out string) error {
	return generateInstall(discovery, export, tree, out, false)
}

func generateInstall(discovery, export, tree, out string, subset bool) error {
	if tree == "" {
		return fmt.Errorf("install requires a disposable checkout")
	}
	return screenInstall(discovery, export, tree, out, subset)
}

// An empty checkout runs only the ABI audit. It has no authority to emit
// bindings, even when every entry passes the calling-convention checks.
func screenInstall(discovery, export, tree, out string, subset bool) error {
	audit := tree == ""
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
	if err != nil && !(audit && os.IsNotExist(err)) {
		return err
	}
	if err == nil && strings.TrimSpace(string(digest)) != inv.Image {
		return fmt.Errorf("export image differs from discovery")
	}
	if err = joinExport(export, inv, false); err != nil {
		return err
	}
	var contracts map[string][]string
	if !audit {
		contracts, err = oxTable(discovery, "returns.tsv", "entry\tcleanup_bytes\tfnv64")
		if err != nil {
			return err
		}
	}
	entries, err := oxTable(export, "entries.tsv", oxEntriesHeader)
	if err != nil {
		return err
	}
	index, err := oxTable(export, "index.tsv", oxIndexHeader)
	if err != nil {
		return err
	}
	proofs, err := readResults(export, entries)
	if err != nil {
		return err
	}
	lanes, err := readXMMResults(export, entries)
	if err != nil {
		return err
	}
	var allowedPackages map[string]bool
	if subset {
		allowedPackages, err = subsetPackages(export, index)
		if err != nil {
			return err
		}
	}
	root, err := os.OpenRoot(export)
	if err != nil {
		return err
	}
	defer root.Close()
	var arms, sites, ledger bytes.Buffer
	installed := map[string]bool{}
	fmt.Fprintln(&ledger, "entry\tstatus\tsymbol\treason")
	abi, err := readEntryABI(export, entries)
	if err != nil {
		return err
	}
	var declarations map[string]string
	var unsupported map[string]bool
	wide := proofs != nil && lanes != nil
	if audit && abi == nil {
		return fmt.Errorf("ABI audit requires abi.tsv")
	}
	if abi == nil {
		declarations, unsupported, err = screenDispatch(root, index, entries, wide)
	} else if !wide {
		return fmt.Errorf("structured ABI requires integer and XMM result ledgers")
	} else {
		unsupported, err = screenABICalls(export, entries, wide)
	}
	if err != nil {
		return err
	}
	candidates := map[string]bindingCandidate{}
	held := replayHolds(entries)
	retained := map[string]string{}
	order := slices.Sorted(maps.Keys(inv.Methods))
	for _, va := range order {
		m, row, idx, contract := inv.Methods[va], entries[va], index[va], contracts[va]
		if row == nil || row[1] == "skipped" {
			continue
		}
		if held[va] {
			retained[va] = "original replay hold"
			continue
		}
		if idx == nil || row[2] != idx[1] {
			retained[va] = "missing or inconsistent index"
			continue
		}
		if subset && (row[1] != "emitted" || !allowedPackages[idx[2]]) {
			retained[va] = "outside host-free subset"
			continue
		}
		if (!audit && contract == nil) || m.Bytes <= 0 || len(m.Interior) > 0 {
			retained[va] = "no isolated return contract"
			continue
		}
		// Direct caller liveness cannot prove a virtual caller ignores a
		// result. An omitted word would silently retain its incoming value.
		callbackSafe := completeWordResults(row[7])
		if proofs != nil {
			callbackSafe = !proofs[va].directOnly
		}
		indirect := m.AddressTaken || len(m.Slots) != 0 || (abi != nil && abi[va][15] == "yes")
		if indirect && !callbackSafe {
			retained[va] = "incomplete callback results"
			continue
		}
		if lanes[va].unproven {
			retained[va] = "unproven XMM result"
			continue
		}
		if lanes[va].hostMask != 0 && abi == nil {
			retained[va] = "host lanes require structured ABI"
			continue
		}
		// A stored callback gets the whole CpuAbi. A generated host target
		// can also be called with just seven words and no incoming lanes.
		callbackSafe = callbackSafe && lanes[va].unchanged && (abi == nil || abi[va][9] == "00000000")
		if indirect && !lanes[va].unchanged && !(abi != nil && lanes[va].cpuComplete) {
			retained[va] = "incomplete callback XMM results"
			continue
		}
		var pop uint64
		if audit {
			pop, err = strconv.ParseUint(abi[va][13], 10, 16)
			if err != nil {
				retained[va] = "unknown ABI cleanup"
				continue
			}
		} else if pop, err = strconv.ParseUint(contract[1], 10, 16); err != nil || !fingerprint.MatchString(contract[2]) {
			return fmt.Errorf("bad return contract at %s", va)
		}
		if proofs[va].unknownESP {
			retained[va] = "unproven stack delta"
			continue
		}
		if proof, ok := proofs[va]; ok && !proof.returnsESP && proof.delta != int64(pop)+4 {
			retained[va] = "stack delta mismatch"
			continue
		}
		if unsupported[va] {
			retained[va] = "unsupported host dispatch width"
			continue
		}
		var call string
		if abi != nil {
			call, err = entryInvocation(abi[va], pop, lanes[va].hostMask)
		} else {
			call, err = invocation(idx[1], row[7], declarations[va])
		}
		if err != nil {
			retained[va] = err.Error()
			continue
		}
		// An inner entry returns ESP after RET. Point back to the actual
		// return word so Guest.ret reads it and advances exactly once.
		if strings.HasSuffix(","+row[7], ",esp") {
			call += fmt.Sprintf(" h.cpu.esp = h.cpu.esp.wrapping_sub(%d);", 4+pop)
		}
		candidates[va] = bindingCandidate{call: call, pop: pop, callbackSafe: callbackSafe}
	}
	if audit {
		return reportABI(out, order, entries, retained)
	}
	targets, err := resolveHostTargets(discovery, export, entries, candidates)
	if err != nil {
		return err
	}
	count, total := 0, 0
	for _, va := range order {
		row := entries[va]
		if row == nil || row[1] == "skipped" {
			continue
		}
		reason := retained[va]
		binding := ""
		if reason == "" && row[1] == "bridged" {
			if targets[va] == "" {
				reason = "unresolved host call"
			} else {
				binding = "h.targets = &[" + targets[va] + "];"
			}
		}
		if reason != "" {
			fmt.Fprintf(&ledger, "%s\tretained\t%s\t%s\n", va, row[2], reason)
			continue
		}
		candidate := candidates[va]
		size := inv.Methods[va].Bytes
		fmt.Fprintf(&arms, "0x%s => { %s %s Ok(%d) },\n", va, binding, candidate.call, candidate.pop)
		fmt.Fprintf(&sites, "site(0x%s,%d,0x%s,run,&[]),\n", va, size, contracts[va][2])
		fmt.Fprintf(&ledger, "%s\tinstalled\t%s\t\n", va, row[2])
		installed[va] = true
		count++
		total += size
	}
	if err = os.Mkdir(out, 0700); err != nil {
		return err
	}
	if err = os.WriteFile(filepath.Join(out, "bindings.tsv"), ledger.Bytes(), 0600); err != nil {
		return err
	}
	if err := printCoverage(entries, ledger.Bytes()); err != nil {
		return err
	}
	// Export discovery also includes functions outside the game's graph.
	// Account separately for every graph entry absent from the binding ledger.
	var missing, skipped int
	for _, va := range order {
		if entries[va] == nil {
			missing++
		} else if entries[va][1] == "skipped" {
			skipped++
		}
	}
	fmt.Printf("coverage graph=%d missing=%d skipped=%d retained=%d installed=%d\n",
		len(order), missing, skipped, len(order)-missing-skipped-count, count)
	if count == 0 {
		return fmt.Errorf("no compatible entries")
	}
	code := host + "\n" + dispatchTests + "\nfn converted(pc:u32,h:&mut Bridge<'_>)->Result<u32,Failure>{match pc {\n" + arms.String() + "_=>Err(UNSUPPORTED)}}\n" +
		"pub(super) static FAMILY:Family=Family{feature:\"host:oxidised\",name:\"0xidise\",sites:&[\n" + sites.String() + "],callees:&[],references:&[" + callbackReferences(inv, installed) + "]};\n"
	if subset {
		export, err = subsetPackage(export, out, index, installed, allowedPackages)
		if err != nil {
			return err
		}
	}
	return wire(filepath.Join(tree, "crates/apps/boot"), export, code, count, total)
}

func wire(dir, export, code string, count, total int) error {
	const chain = ".chain(std::iter::once(native_callbacks(&sim_bridge::boundary::FAMILY)))"
	const tests = "src/registration/tests.rs"
	const audio = "src/registration/prune_check.rs"
	const module = "src/oxidised_boundary.rs"
	if _, err := os.Lstat(filepath.Join(dir, module)); err == nil {
		return fmt.Errorf("unexpected boot source %s", module)
	} else if !os.IsNotExist(err) {
		return err
	}
	files := map[string]string{module: code}
	edits := [][3]string{
		{"Cargo.toml", "[dependencies]\n", "[dependencies]\noxidised = { path = " + strconv.Quote(export) + " }\n"},
		{"Cargo.toml", "[dev-dependencies]\n", "[dev-dependencies]\ncallback-tests = { path = \"../../runtime/callback-tests\" }\n"},
		{"src/lib.rs", chain, chain + "\n                .chain(std::iter::once(native_callbacks(&oxidised_boundary::FAMILY)))"},
		{tests, "        (\"host:simulation_boundary\",", fmt.Sprintf("        (\"host:oxidised\", %d, %d),\n        (\"host:simulation_boundary\",", count, total)},
	}
	// Undo the generated family before the fixed retail graph replays. Rebuild
	// the original call roots too: an existing family may target a new site,
	// and a generated reference may also be rooted by another family.
	const restore = `
pub(super) fn restore_oxidised(plan: &mut emit::pruned::Replaced) {
    use crate::{deleting, exception_callbacks as eh, static_lifetime as crt};
    let generated = &crate::oxidised_boundary::FAMILY;
    for pc in generated.entries() {
        assert_eq!(plan.entries.remove(&pc).unwrap().feature, generated.feature);
    }
    plan.calls = super::profiles::profile_calls(&super::profiles::profile_plans());
    let targets = eh::targets().chain(eh::cleanups::targets()).chain(crt::targets())
        .chain(deleting::targets()).chain(crate::CALLBACK_FAMILIES.iter()
            .filter(|f| f.feature != generated.feature).flat_map(|f| f.targets.iter().copied()));
    plan.calls.extend(targets.filter(|pc| !plan.entries.contains_key(pc)));
}
`
	const after = "    let mut after = plan.keep_graph(&xbe, &graph).keep;"
	const replay = `
    // Measure the overlay against the unmodified desktop plan, before
    // any evaluator or callback is restored by the individual replays.
    {
        for (feature, _, _, targets, _) in &families {
            for &pc in targets {
                assert!(after.kept.contains(&pc) || plan.entries.contains_key(&pc)
                    || (graph.jump_targets.contains(&pc)
                        && graph.interior.get(&pc).is_some_and(|owner| after.kept.contains(owner))),
                    "{feature} lost target {pc:#x} in the installed image");
            }
        }
        let index = families.iter().position(|f| f.0 == "host:oxidised").unwrap();
        let (_, name, addresses, _, bytes) = families.remove(index);
        for &pc in &addresses {
            assert_eq!(dispatch.override_name(pc), Some(name));
            assert!(dispatch.is_context_only(pc));
        }
        restore_oxidised(&mut plan);
        let before = plan.keep_graph(&xbe, &graph).keep;
        let (old, new) = (lifted(&before), lifted(&after));
        assert!(new.is_subset(&old));
        let removed: BTreeSet<_> = old.difference(&new).copied().collect();
        assert_eq!(removed, addresses.into_iter().collect());
        assert_eq!(removed.iter().map(|pc| after.dropped[pc].bytes).sum::<u32>(), bytes);
        after = before;
    }`
	const numbers = "    let mut numbers = analyze::prune::NOT_CODE_REFS.to_vec();\n    let all = numbers.len();"
	const audioTest = "fn the_audio_cut_keeps_the_container_and_voice_callbacks() {\n    let Some(c) = ctx() else { return };"
	const audioEntries = `
    // The audio audit names specific live entries. Each must still be
    // lifted or have its exact, byte-checked generated replacement.
    let mut available = c.keep.kept.clone();
    for pc in crate::oxidised_boundary::FAMILY.entries() {
        assert_eq!(c.replaced.entries[&pc].feature, "host:oxidised");
        assert!(c.keep.dropped.contains_key(&pc) && available.insert(pc));
    }
    let mut baseline = c.replaced.clone();
    super::tests::restore_oxidised(&mut baseline);
    assert_eq!(available, baseline.keep_graph(c.x, &c.graph).keep.kept);`
	registration, err := os.ReadFile(filepath.Join(dir, tests))
	if err != nil {
		return err
	}
	files[tests] = string(registration)
	// A standalone expected-family row has no graph replays.
	if !regexp.MustCompile(`^\s*\("host:simulation_boundary", [0-9]+, [0-9]+\),\s*$`).Match(registration) {
		edits = append(edits, [][3]string{
			{tests, after, after + replay},
			{tests, numbers, "    restore_oxidised(&mut plan);\n" + numbers},
			{tests, "    let cut = |rule: bool| {", "    restore_oxidised(&mut replaced);\n    let cut = |rule: bool| {"},
			{audio, audioTest, audioTest + audioEntries},
			{audio, `c.keep.kept.contains(&entry), "missing guest audio code`, `available.contains(&entry), "missing guest audio code`},
			{audio, "c.keep.kept.contains(&0x366465)", "available.contains(&0x366465)"},
			{audio, "c.keep.kept.contains(&next)", "available.contains(&next)"},
			{audio, "if c.keep.kept.contains(&target) {", "if available.contains(&target) {"},
		}...)
		files[tests] += restore
	}
	if bytes.Contains(registration, []byte("host:oxidised")) || bytes.Contains(registration, []byte("oxidised_boundary")) {
		return fmt.Errorf("unexpected boot source %s", tests)
	}
	for _, edit := range edits {
		rel, from, to := edit[0], edit[1], edit[2]
		source, ok := files[rel]
		if !ok {
			b, err := os.ReadFile(filepath.Join(dir, rel))
			if err != nil {
				return err
			}
			source = string(b)
			if strings.Contains(source, "oxidised_boundary") || strings.Contains(source, "host:oxidised") {
				return fmt.Errorf("unexpected boot source %s", rel)
			}
		}
		if strings.Count(source, from) != 1 {
			return fmt.Errorf("unexpected boot source %s: expected one %q", rel, from)
		}
		files[rel] = strings.Replace(source, from, to, 1)
	}
	files["src/lib.rs"] += "\nmod oxidised_boundary;\n"
	for _, rel := range slices.Sorted(maps.Keys(files)) {
		if err := os.WriteFile(filepath.Join(dir, rel), []byte(files[rel]), 0600); err != nil {
			return err
		}
	}
	return nil
}

func hostTargets(discovery, export string, entries map[string][]string) (map[string]string, error) {
	return resolveHostTargets(discovery, export, entries, nil)
}

// Linked Rust calls share the current bridge allowlist. A WordHost call to a
// generated entry instead uses that entry's own allowlist through FAMILY.sites.
func resolveHostTargets(discovery, export string, entries map[string][]string, candidates map[string]bindingCandidate) (map[string]string, error) {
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
	generated := map[string]uint64{}
	if len(candidates) != 0 {
		hooked, err := oxTable(discovery, "hooked.tsv", "entry")
		// Older discovery exports cannot prove that a generated target is unhooked.
		if err != nil && !os.IsNotExist(err) {
			return nil, err
		}
		if err == nil {
			for va, candidate := range candidates {
				if hooked[va] == nil && candidate.callbackSafe {
					generated[va] = candidate.pop
				}
			}
		}
	}
	lines := strings.Split(strings.TrimSuffix(string(data), "\n"), "\n")
	if lines[0] != "caller\ttarget\tcleanup_bytes\treason" {
		return nil, fmt.Errorf("unknown bridges.tsv schema")
	}
	type edge struct {
		target string
		pop    uint64
	}
	edges := map[string][]edge{}
	blocked := map[string]bool{}
	for _, line := range lines[1:] {
		fields := strings.Split(line, "\t")
		if len(fields) != 4 || !oxAddress(fields[0]) {
			return nil, fmt.Errorf("invalid bridge row")
		}
		from, to := fields[0], fields[1]
		pop, err := strconv.ParseUint(fields[2], 10, 16)
		if err != nil || !oxAddress(to) {
			blocked[from] = true
			continue
		}
		edges[from] = append(edges[from], edge{target: to, pop: pop})
	}

	type resolution struct {
		calls []string
		ok    bool
	}
	resolved := map[string]resolution{}
	var visit func(string) resolution
	visit = func(at string) resolution {
		if found, ok := resolved[at]; ok {
			return found
		}
		// An entry under evaluation also rejects any path back to itself.
		rejected := resolution{}
		resolved[at] = rejected
		row := entries[at]
		if blocked[at] || row == nil || row[1] == "skipped" {
			return rejected
		}
		var calls []string
		for _, edge := range edges[at] {
			if allowed[edge.target] == nil {
				pop, ok := generated[edge.target]
				if !ok || pop != edge.pop || !visit(edge.target).ok {
					return rejected
				}
			}
			calls = append(calls, fmt.Sprintf("(0x%s,%d),", edge.target, edge.pop))
		}
		if list := row[6]; list != "" {
			for linked := range strings.SplitSeq(list, ",") {
				child := visit(linked)
				if !child.ok {
					return rejected
				}
				calls = append(calls, child.calls...)
			}
		}
		if (row[1] == "bridged") != (len(calls) != 0) {
			return rejected
		}
		slices.Sort(calls)
		found := resolution{calls: slices.Compact(calls), ok: true}
		resolved[at] = found
		return found
	}
	result := map[string]string{}
	for va, row := range entries {
		if row[1] == "bridged" {
			result[va] = strings.Join(visit(va).calls, "")
		}
	}
	return result, nil
}

func completeWordResults(extra string) bool {
	results := strings.Split(extra, ",")
	for _, reg := range [...]string{"ecx", "edx", "ebx", "ebp", "esi", "edi"} {
		if !slices.Contains(results, reg) {
			return false
		}
	}
	return true
}
