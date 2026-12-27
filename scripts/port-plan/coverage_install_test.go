package main

import (
	"io/fs"
	"maps"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// coverageInstall is one end-to-end install: 00001000 is a bridged lookup
// with a single host call, and 00003000 is a plain leaf that always binds.
type coverageInstall struct {
	discovery, export map[string]string
	boot              map[string]string
}

func coverageFixture() *coverageInstall {
	discovery := directInstallFixture()
	discovery["returns.tsv"] = "entry\tcleanup_bytes\tfnv64\n00001000\t4\t123456789abcdef0\n00003000\t0\tfedcba9876543210\n"
	discovery["native-hosts.tsv"] = "entry\n00004000\n"
	discovery["hooked.tsv"] = "entry\n"
	return &coverageInstall{
		discovery: discovery,
		export: map[string]string{
			"image.sha256": strings.Repeat("ab", 32) + "\n",
			"entries.tsv": oxEntriesHeader + "\n" +
				oxRow(oxEntriesHeader, map[int]string{0: "00001000", 1: "bridged", 2: "game::lookup"}) + "\n" +
				oxRow(oxEntriesHeader, map[int]string{0: "00003000", 1: "emitted", 2: "plain"}) + "\n",
			"index.tsv":   oxIndexHeader + "\n00001000\tgame::lookup\tgame\tgame.rs\t1\t\n00003000\tplain\tgame\tgame.rs\t2\t\n",
			"bridges.tsv": "caller\ttarget\tcleanup_bytes\treason\n00001000\t00004000\t8\tcycle\n",
			"game.rs":     "pub fn lookup<E>(host: &mut impl WordHost<Error=E>, ecx: u32) -> Result<u32, E> {\npub fn plain() -> u32 {",
		},
		boot: map[string]string{
			"Cargo.toml":                "[dependencies]\n[dev-dependencies]\n",
			"src/lib.rs":                ".chain(std::iter::once(native_callbacks(&sim_bridge::boundary::FAMILY)))",
			"src/registration/tests.rs": "        (\"host:simulation_boundary\", 1, 2),",
		},
	}
}

func TestSparseCallbackResults(t *testing.T) {
	for _, kind := range []string{"stored", "held", "table", "slot"} {
		t.Run(kind, func(t *testing.T) {
			c := coverageFixture()
			switch kind {
			case "slot":
				c.discovery["functions.tsv"] = strings.Replace(c.discovery["functions.tsv"], "Entry\t\t\t", "Entry\t\t00400000\t", 1)
			case "stored":
				c.discovery["edges.tsv"] += "00400000\tstored\t00001000\t00001000\n"
			default:
				c.discovery["edges.tsv"] += "00002000\t" + kind + "\t00001000\t00001000\n"
				c.discovery["functions.tsv"] = strings.Replace(c.discovery["functions.tsv"], "Entry\t\t", "Entry\t00002000\t", 1)
			}
			c.retained(t, "incomplete callback results")
		})
	}
}

func (c *coverageInstall) replace(t *testing.T, files map[string]string, name, old, new string) {
	t.Helper()
	if !strings.Contains(files[name], old) {
		t.Fatalf("%s: fixture lacks %q", name, old)
	}
	files[name] = strings.Replace(files[name], old, new, 1)
}

func (c *coverageInstall) write(t *testing.T) (discovery, export, tree, out string) {
	t.Helper()
	tree = t.TempDir()
	for name, body := range c.boot {
		path := filepath.Join(tree, "crates/apps/boot", name)
		if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(body), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	return discoveryWrite(t, c.discovery), discoveryWrite(t, c.export), tree, filepath.Join(t.TempDir(), "report")
}

func coverageTree(t *testing.T, dir string) map[string]string {
	t.Helper()
	files := map[string]string{}
	err := filepath.WalkDir(dir, func(path string, entry fs.DirEntry, err error) error {
		if err != nil || entry.IsDir() {
			return err
		}
		data, err := os.ReadFile(path)
		files[path] = string(data)
		return err
	})
	if err != nil {
		t.Fatal(err)
	}
	return files
}

func coverageRead(t *testing.T, path string) string {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return string(data)
}

// refused runs the install, wants an error naming want, and checks that the
// checkout is byte for byte what it was.
func (c *coverageInstall) refused(t *testing.T, want string) (out string) {
	t.Helper()
	discovery, export, tree, out := c.write(t)
	before := coverageTree(t, tree)
	err := generate(discovery, export, tree, out)
	if err == nil || !strings.Contains(err.Error(), want) {
		t.Fatalf("got %v; want error with %q", err, want)
	}
	if !maps.Equal(before, coverageTree(t, tree)) {
		t.Error("refused install changed the checkout")
	}
	return out
}

// retained installs, wants 00001000 left out for reason, and 00003000 bound.
func (c *coverageInstall) retained(t *testing.T, reason string) {
	t.Helper()
	discovery, export, tree, out := c.write(t)
	if err := generate(discovery, export, tree, out); err != nil {
		t.Fatal(err)
	}
	ledger := coverageRead(t, filepath.Join(out, "bindings.tsv"))
	for _, row := range []string{"00001000\tretained\tgame::lookup\t" + reason + "\n", "00003000\tinstalled\tplain\t\n"} {
		if !strings.Contains(ledger, row) {
			t.Errorf("ledger lacks %q:\n%s", row, ledger)
		}
	}
	code := coverageRead(t, filepath.Join(tree, "crates/apps/boot/src/oxidised_boundary.rs"))
	for _, absent := range []string{"0x00001000", "oxidised::game::lookup", "h.targets = &["} {
		if strings.Contains(code, absent) {
			t.Errorf("retained entry left %q in the overlay", absent)
		}
	}
	tests := coverageRead(t, filepath.Join(tree, "crates/apps/boot/src/registration/tests.rs"))
	if !strings.Contains(tests, "(\"host:oxidised\", 1, 30)") {
		t.Errorf("registration counts the retained entry: %s", tests)
	}
}

func TestCoverageInstallBaseline(t *testing.T) {
	discovery, export, tree, out := coverageFixture().write(t)
	if err := generate(discovery, export, tree, out); err != nil {
		t.Fatal(err)
	}
	code := coverageRead(t, filepath.Join(tree, "crates/apps/boot/src/oxidised_boundary.rs"))
	for _, fragment := range []string{"h.targets = &[(0x00004000,8),];", "site(0x00001000,10,0x123456789abcdef0,run,&[])", "site(0x00003000,30,0xfedcba9876543210,run,&[])"} {
		if !strings.Contains(code, fragment) {
			t.Errorf("overlay lacks %q", fragment)
		}
	}
	tests := coverageRead(t, filepath.Join(tree, "crates/apps/boot/src/registration/tests.rs"))
	if !strings.Contains(tests, "(\"host:oxidised\", 2, 40)") {
		t.Error(tests)
	}
}

func TestCoverageInstallRefusesMalformedExports(t *testing.T) {
	for _, test := range []struct{ name, file, old, new, want string }{
		{"entries header", "entries.tsv", "entry\t", "address\t", "unexpected header"},
		{"index columns", "index.tsv", "\tgame.rs\t2\t", "\tgame.rs\t2", "columns"},
		{"duplicate index", "index.tsv", "00003000\tplain", "00001000\tplain", "duplicate"},
		{"source escape", "index.tsv", "\tgame.rs\t1\t", "\t../game.rs\t1\t", "unsafe file"},
		{"line beyond source", "index.tsv", "\tgame.rs\t1\t", "\tgame.rs\t99\t", "line beyond source"},
		{"bridge schema", "bridges.tsv", "\treason\n", "\treason\textra\n", "unknown bridges.tsv schema"},
		{"bridge columns", "bridges.tsv", "\tcycle", "", "invalid bridge row"},
		{"bridge caller", "bridges.tsv", "00001000\t", "1000\t", "invalid bridge row"},
	} {
		t.Run(test.name, func(t *testing.T) {
			c := coverageFixture()
			c.replace(t, c.export, test.file, test.old, test.new)
			out := c.refused(t, test.want)
			if _, err := os.Stat(out); !os.IsNotExist(err) {
				t.Errorf("malformed export left a report: %v", err)
			}
		})
	}
	for _, missing := range []string{"entries.tsv", "index.tsv", "game.rs"} {
		t.Run("missing "+missing, func(t *testing.T) {
			c := coverageFixture()
			delete(c.export, missing)
			c.refused(t, missing)
		})
	}
}

func TestCoverageInstallRequiresMatchingDigest(t *testing.T) {
	for _, test := range []struct{ name, digest, want string }{
		{"absent", "", "image.sha256"},
		{"other image", strings.Repeat("cd", 32), "differs from discovery"},
		{"truncated", strings.Repeat("ab", 31), "differs from discovery"},
		{"empty", "\n", "differs from discovery"},
	} {
		t.Run(test.name, func(t *testing.T) {
			c := coverageFixture()
			c.export["image.sha256"] = test.digest
			if test.name == "absent" {
				delete(c.export, "image.sha256")
			}
			out := c.refused(t, test.want)
			if _, err := os.Stat(out); !os.IsNotExist(err) {
				t.Errorf("wrong image left a report: %v", err)
			}
		})
	}
}

// Discovery leaves an entry out of returns.tsv when its cleanup is
// ambiguous, so a missing row must never fall back to a guess.
func TestCoverageInstallReturnAmbiguity(t *testing.T) {
	t.Run("no contract", func(t *testing.T) {
		c := coverageFixture()
		c.replace(t, c.discovery, "returns.tsv", "00001000\t4\t123456789abcdef0\n", "")
		c.retained(t, "no isolated return contract")
	})
	for _, test := range []struct{ name, old, new, want string }{
		{"two contracts", "00003000\t0\tfedcba9876543210", "00001000\t0\t123456789abcdef0", "duplicate"},
		{"two cleanups", "00001000\t4\t", "00001000\t4,8\t", "bad return contract at 00001000"},
		{"oversized cleanup", "00001000\t4\t", "00001000\t65536\t", "bad return contract at 00001000"},
		{"no fingerprint", "123456789abcdef0", "", "bad return contract at 00001000"},
	} {
		t.Run(test.name, func(t *testing.T) {
			c := coverageFixture()
			c.replace(t, c.discovery, "returns.tsv", test.old, test.new)
			c.refused(t, test.want)
		})
	}
}

func TestCoverageInstallUnresolvedHostCalls(t *testing.T) {
	for _, test := range []struct{ name, rows string }{
		{"indirect", "00001000\tindirect\t0\tunknown\n"},
		{"not a native host", "00001000\t00005000\t0\tcycle\n"},
		{"ambiguous cleanup", "00001000\t00004000\t?\tcycle\n"},
		// One good edge must not become a partial target table.
		{"partly resolved", "00001000\t00004000\t8\tcycle\n00001000\tindirect\t0\tunknown\n"},
		{"no bridge rows", ""},
	} {
		t.Run(test.name, func(t *testing.T) {
			c := coverageFixture()
			c.export["bridges.tsv"] = "caller\ttarget\tcleanup_bytes\treason\n" + test.rows
			c.retained(t, "unresolved host call")
		})
	}
	t.Run("no bridges table", func(t *testing.T) {
		c := coverageFixture()
		delete(c.export, "bridges.tsv")
		c.retained(t, "unresolved host call")
	})
	t.Run("skipped linked callee", func(t *testing.T) {
		c := coverageFixture()
		c.replace(t, c.export, "entries.tsv",
			oxRow(oxEntriesHeader, map[int]string{0: "00001000", 1: "bridged", 2: "game::lookup"}),
			oxRow(oxEntriesHeader, map[int]string{0: "00001000", 1: "bridged", 2: "game::lookup", 6: "00002000"})+"\n"+
				oxRow(oxEntriesHeader, map[int]string{0: "00002000", 1: "skipped"}))
		c.retained(t, "unresolved host call")
	})
}

// A call to another generated entry is allowed only when discovery proves
// that entry unhooked and its export returns every word register.
func TestCoverageInstallGeneratedHostCalls(t *testing.T) {
	const registers = "ecx,edx,ebx,ebp,esi,edi"
	linked := func(t *testing.T) *coverageInstall {
		c := coverageFixture()
		c.export["results-xmm.tsv"] = unchangedXMM()
		c.export["bridges.tsv"] = "caller\ttarget\tcleanup_bytes\treason\n00001000\t00003000\t0\tcycle\n"
		c.replace(t, c.export, "entries.tsv",
			oxRow(oxEntriesHeader, map[int]string{0: "00003000", 1: "emitted", 2: "plain"}),
			oxRow(oxEntriesHeader, map[int]string{0: "00003000", 1: "emitted", 2: "plain", 7: registers}))
		c.replace(t, c.export, "game.rs", "plain() -> u32", "plain() -> (u32, u32, u32, u32, u32, u32, u32)")
		return c
	}
	t.Run("unhooked", func(t *testing.T) {
		c := linked(t)
		c.discovery["edges.tsv"] += "00400004\tstored\t00003000\t00003000\n"
		discovery, export, tree, out := c.write(t)
		if err := generate(discovery, export, tree, out); err != nil {
			t.Fatal(err)
		}
		code := coverageRead(t, filepath.Join(tree, "crates/apps/boot/src/oxidised_boundary.rs"))
		if !strings.Contains(code, "h.targets = &[(0x00003000,0),];") {
			t.Error("generated callee was not bound")
		}
	})
	for name, change := range map[string]func(*testing.T, *coverageInstall){
		"hooked":          func(_ *testing.T, c *coverageInstall) { c.discovery["hooked.tsv"] = "entry\n00003000\n" },
		"no hooked table": func(_ *testing.T, c *coverageInstall) { delete(c.discovery, "hooked.tsv") },
		"no lane proof":   func(_ *testing.T, c *coverageInstall) { delete(c.export, "results-xmm.tsv") },
		"conditional lane": func(t *testing.T, c *coverageInstall) {
			c.replace(t, c.export, "results-xmm.tsv", "00003000\txmm7_3\tunchanged", "00003000\txmm7_3\trestored")
		},
		"other cleanup": func(t *testing.T, c *coverageInstall) {
			c.replace(t, c.export, "bridges.tsv", "\t0\tcycle", "\t4\tcycle")
		},
		"partial registers": func(t *testing.T, c *coverageInstall) {
			c.replace(t, c.export, "entries.tsv", registers, "ecx")
			c.replace(t, c.export, "game.rs", "(u32, u32, u32, u32, u32, u32, u32)", "(u32, u32)")
		},
	} {
		t.Run(name, func(t *testing.T) {
			c := linked(t)
			change(t, c)
			c.retained(t, "unresolved host call")
		})
	}
	for _, test := range []struct{ name, table, want string }{
		{"extra header column", "entry\treason\n", "unexpected header"},
		{"extra row column", "entry\n00003000\tchain\n", "columns"},
	} {
		t.Run(test.name, func(t *testing.T) {
			c := linked(t)
			c.discovery["hooked.tsv"] = test.table
			c.refused(t, test.want)
		})
	}
}

func TestCoverageInstallNeverWiresPartially(t *testing.T) {
	// Every file but the last one edited is valid, so an eager writer would
	// already have changed the others.
	for _, name := range []string{"Cargo.toml", "src/lib.rs", "src/registration/tests.rs"} {
		t.Run("no anchor in "+name, func(t *testing.T) {
			c := coverageFixture()
			c.boot[name] = "// moved\n"
			c.refused(t, "unexpected boot source "+name)
		})
		t.Run("two anchors in "+name, func(t *testing.T) {
			c := coverageFixture()
			c.boot[name] += "\n" + c.boot[name]
			c.refused(t, "unexpected boot source "+name)
		})
	}
	t.Run("already wired", func(t *testing.T) {
		discovery, export, tree, out := coverageFixture().write(t)
		if err := generate(discovery, export, tree, out); err != nil {
			t.Fatal(err)
		}
		before := coverageTree(t, tree)
		if err := generate(discovery, export, tree, filepath.Join(t.TempDir(), "again")); err == nil {
			t.Fatal("wired twice")
		}
		if !maps.Equal(before, coverageTree(t, tree)) {
			t.Error("second install changed the checkout")
		}
	})
	t.Run("nothing compatible", func(t *testing.T) {
		c := coverageFixture()
		c.discovery["returns.tsv"] = "entry\tcleanup_bytes\tfnv64\n"
		out := c.refused(t, "no compatible entries")
		ledger := coverageRead(t, filepath.Join(out, "bindings.tsv"))
		if strings.Count(ledger, "\tretained\t") != 2 || strings.Contains(ledger, "\tinstalled\t") {
			t.Error(ledger)
		}
	})
}

func TestCoverageInstallExplicitESP(t *testing.T) {
	frame := func(t *testing.T, extra, result string) *coverageInstall {
		c := coverageFixture()
		c.replace(t, c.export, "entries.tsv",
			oxRow(oxEntriesHeader, map[int]string{0: "00001000", 1: "bridged", 2: "game::lookup"}),
			oxRow(oxEntriesHeader, map[int]string{0: "00001000", 1: "bridged", 2: "game::lookup", 7: extra}))
		c.replace(t, c.export, "game.rs", "ecx: u32) -> Result<u32, E>", "stack: u32) -> Result<"+result+", E>")
		return c
	}
	t.Run("last result", func(t *testing.T) {
		c := frame(t, "edi,esp", "(u32, u32, u32)")
		rows := strings.Replace(registerProofRows("00001000", "8"), "edi\tunchanged", "edi\treturned", 1)
		rows = strings.Replace(rows, "esp\trestored\t\t8", "esp\treturned\t\t", 1)
		c.export["results.tsv"] = resultsHeader + "\n" + rows + registerProofRows("00003000", "4")
		discovery, export, tree, out := c.write(t)
		if err := generate(discovery, export, tree, out); err != nil {
			t.Fatal(err)
		}
		code := coverageRead(t, filepath.Join(tree, "crates/apps/boot/src/oxidised_boundary.rs"))
		// 4 bytes of return address plus the 4 of cleanup, once.
		want := "(h.cpu.eax,h.cpu.edi,h.cpu.esp) = oxidised::game::lookup(&mut *h,input.esp)?; h.cpu.esp = h.cpu.esp.wrapping_sub(8); Ok(4)"
		if strings.Count(code, want) != 1 || strings.Count(code, "wrapping_sub(") != strings.Count(host, "wrapping_sub(")+1 {
			t.Errorf("overlay lacks a single %q", want)
		}
	})
	for name, test := range map[string]struct{ extra, result, reason string }{
		"not last": {"esp,edi", "(u32, u32, u32)", "unknown result register"},
		"repeated": {"esp,esp", "(u32, u32, u32)", "unknown result register"},
		"untyped":  {"esp", "u32", "unknown return type"},
	} {
		t.Run(name, func(t *testing.T) {
			frame(t, test.extra, test.result).retained(t, test.reason)
		})
	}
}

func TestHostFreeSubset(t *testing.T) {
	c := coverageFixture()
	c.export["index.tsv"] = strings.ReplaceAll(c.export["index.tsv"], "\tgame\t", "\tshared\t")
	discovery, export, tree, out := c.write(t)
	for _, name := range []string{"runtime", "shared"} {
		path := filepath.Join(export, "crates", name)
		if err := os.MkdirAll(path, 0700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(path, "Cargo.toml"), []byte("[package]\n"), 0600); err != nil {
			t.Fatal(err)
		}
	}
	if err := generateInstall(discovery, export, tree, out, true); err != nil {
		t.Fatal(err)
	}
	ledger := coverageRead(t, filepath.Join(out, "bindings.tsv"))
	if !strings.Contains(ledger, "00001000\tretained\tgame::lookup\toutside host-free subset") || !strings.Contains(ledger, "00003000\tinstalled\tplain\t") {
		t.Fatal(ledger)
	}
	lib := coverageRead(t, filepath.Join(out, "subset", "src", "lib.rs"))
	if lib != "pub use ::ox_runtime::*;\npub use ::ox_shared::*;\n" {
		t.Fatal(lib)
	}
	if subsetCrate("group_00012000") || subsetCrate("../shared") {
		t.Fatal("unexpected package")
	}
}
