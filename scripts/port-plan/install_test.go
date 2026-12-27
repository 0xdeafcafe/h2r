package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestEntryABI(t *testing.T) {
	src := "pub fn lookup<E>(ecx: u32, stack: u32, host: &mut impl WordHost<Error = E>,) -> Result<(u32, u32), E> {"
	got, err := invocation("table::lookup", "edi", src)
	if err != nil || got != "let input = *h.cpu; (h.cpu.eax,h.cpu.edi) = oxidised::table::lookup(input.ecx,input.esp,&mut *h)?;" {
		t.Fatal(got, err)
	}
	for _, bad := range []string{"xmm0", "eax", "edi,edi", ""} {
		if _, err := invocation("lookup", bad, src); err == nil {
			t.Errorf("accepted result %q", bad)
		}
	}
	if _, err := invocation("lookup", "edi", strings.Replace(src, "ecx", "xmm0", 1)); err == nil {
		t.Error("accepted XMM argument")
	}
	if _, err := invocation("bad();::lookup", "edi", src); err == nil {
		t.Error("accepted invalid symbol")
	}
}

func TestHostTargetsIncludeLinkedCalls(t *testing.T) {
	dir := t.TempDir()
	write := func(name, text string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, name), []byte(text), 0600); err != nil {
			t.Fatal(err)
		}
	}
	write("native-hosts.tsv", "entry\n00012340\n")
	write("bridges.tsv", "caller\ttarget\tcleanup_bytes\treason\n00012010\t00012340\t4\tcycle\n00012020\tindirect\t0\tunknown\n")
	entries := map[string][]string{
		"00012000": {1: "bridged", 6: "00012010"},
		"00012010": {1: "bridged", 6: ""},
		"00012020": {1: "bridged", 6: ""},
		"00012030": {1: "bridged", 6: "00012010,00012020"},
	}
	got, err := hostTargets(dir, dir, entries)
	if err != nil || got["00012000"] != "(0x00012340,4)," || got["00012030"] != "" {
		t.Fatal(got, err)
	}
}

// Sparse results are valid in these fixtures only for direct callers.
func directInstallFixture() map[string]string {
	files := discoveryFixture()
	files["functions.tsv"] = strings.NewReplacer("00400000", "", "00400004", "").Replace(files["functions.tsv"])
	files["edges.tsv"] = strings.ReplaceAll(files["edges.tsv"], "00400000\tstored\t00001000\t00001000\n", "")
	files["edges.tsv"] = strings.ReplaceAll(files["edges.tsv"], "00002000\ttable\t00003000", "00002000\ttransfer\t00003000")
	return files
}

func TestInstallOverlay(t *testing.T) {
	files := directInstallFixture()
	files["returns.tsv"] = "entry\tcleanup_bytes\tfnv64\n00001000\t4\t123456789abcdef0\n00002000\t0\t123456789abcdef0\n"
	files["native-hosts.tsv"] = "entry\n00004000\n"
	discovery := discoveryWrite(t, files)
	export := discoveryWrite(t, map[string]string{
		"image.sha256": strings.Repeat("ab", 32),
		"entries.tsv": oxEntriesHeader + "\n" +
			oxRow(oxEntriesHeader, map[int]string{0: "00001000", 1: "bridged", 2: "game::lookup"}) + "\n" +
			oxRow(oxEntriesHeader, map[int]string{0: "00002000", 1: "emitted", 2: "other"}) + "\n",
		"index.tsv":   oxIndexHeader + "\n00001000\tgame::lookup\tgame\tgame.rs\t1\t\n00002000\tother\tgame\tgame.rs\t2\t\n",
		"bridges.tsv": "caller\ttarget\tcleanup_bytes\treason\n00001000\t00004000\t8\tcycle\n",
		"game.rs":     "pub fn lookup<E>(host: &mut impl WordHost<Error=E>, ecx: u32) -> Result<u32, E> {\npub fn other() -> u32 {",
	})
	tree := t.TempDir()
	boot := filepath.Join(tree, "crates/apps/boot")
	if err := os.MkdirAll(filepath.Join(boot, "src/registration"), 0700); err != nil {
		t.Fatal(err)
	}
	for path, contents := range map[string]string{
		"Cargo.toml":                "[dependencies]\n[dev-dependencies]\n",
		"src/lib.rs":                ".chain(std::iter::once(native_callbacks(&sim_bridge::boundary::FAMILY)))",
		"src/registration/tests.rs": "        (\"host:simulation_boundary\", 1, 2),",
	} {
		if err := os.WriteFile(filepath.Join(boot, path), []byte(contents), 0600); err != nil {
			t.Fatal(err)
		}
	}
	out := filepath.Join(tree, "report")
	if err := generate(discovery, export, tree, out); err != nil {
		t.Fatal(err)
	}
	for path, fragments := range map[string][]string{
		filepath.Join(out, "bindings.tsv"):               {"00001000\tinstalled", "00002000\tretained"},
		filepath.Join(boot, "Cargo.toml"):                {"oxidised = ", "callback-tests = "},
		filepath.Join(boot, "src/oxidised_boundary.rs"):  {"references:&[0x00002000,0x00002004,0x00003000,]", "targets = &[(0x00004000,8),]", "game::lookup(&mut *h,input.ecx)?", "Ok(4)", "site(0x00001000,10,0x123456789abcdef0,run,&[])"},
		filepath.Join(boot, "src/lib.rs"):                {"native_callbacks(&oxidised_boundary::FAMILY)", "mod oxidised_boundary;"},
		filepath.Join(boot, "src/registration/tests.rs"): {"(\"host:oxidised\", 1, 10)"},
	} {
		b, err := os.ReadFile(path)
		for _, fragment := range fragments {
			if err != nil || !strings.Contains(string(b), fragment) {
				t.Errorf("%s missing %q (%v)", path, fragment, err)
			}
		}
	}
}

func TestCoverageWideHost(t *testing.T) {
	src := "pub fn lookup<E: From<FrameError> + From<TargetError>>(stack: u32, host: &mut (impl WordHost<Error = E> + WideMemory),) -> Result<u32, E> {"
	got, err := invocation("lookup", "", src)
	if err != nil || !strings.Contains(got, "oxidised::lookup(input.esp,&mut *h)?") {
		t.Fatal(got, err)
	}
}

func TestInnerFrameResult(t *testing.T) {
	src := "pub fn inner(stack: u32) -> (u32, u32, u32) {"
	got, err := invocation("inner", "edi,esp", src)
	if err != nil || !strings.Contains(got, "(h.cpu.eax,h.cpu.edi,h.cpu.esp)") {
		t.Fatal(got, err)
	}
	for _, invalid := range []string{"esp,edi", "esp,esp"} {
		if _, err := invocation("inner", invalid, src); err == nil {
			t.Fatalf("invalid result order %q", invalid)
		}
	}
}
