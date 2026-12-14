package main

// Writes the [host_toolchain] section of .buckconfig.local.
//
// Buck2 actions receive every compiler, linker and interpreter as an
// absolute path from this section rather than resolving them through PATH.
// The prelude's internal tools are Python scripts, so the section names an
// interpreter for them (PYTHON overrides the search for python3).
//
// Overrides: CC, CXX and AR select the C toolchain on Linux and macOS.

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"sort"
	"strconv"
	"strings"
)

const hostToolchainSection = "host_toolchain"

func run(repo string, name string, args ...string) (string, error) {
	cmd := exec.Command(name, args...)
	cmd.Dir = repo
	out, err := cmd.Output()
	if err != nil {
		return "", fmt.Errorf("%s %s: %w", name, strings.Join(args, " "), err)
	}
	return string(out), nil
}

func requireFile(path, description string) (string, error) {
	if info, err := os.Stat(path); err != nil || info.IsDir() {
		return "", fmt.Errorf("%s not found: %s", description, path)
	}
	return path, nil
}

func absLookPath(name string) (string, bool) {
	path, err := exec.LookPath(name)
	if err != nil {
		return "", false
	}
	abs, err := filepath.Abs(path)
	if err != nil {
		return "", false
	}
	return abs, true
}

func pythonInterpreter() (string, error) {
	names := []string{"python3", "python"}
	if v := os.Getenv("PYTHON"); v != "" {
		names = []string{v}
	}
	for _, n := range names {
		if p, ok := absLookPath(n); ok {
			return p, nil
		}
	}
	return "", fmt.Errorf("none of %s found on PATH (set PYTHON)", strings.Join(names, ", "))
}

func rustTools(repo string) (map[string]string, error) {
	exe := ""
	if runtime.GOOS == "windows" {
		exe = ".exe"
	}
	var rustc string
	if _, ok := absLookPath("rustup"); ok {
		// rustup resolves rust-toolchain.toml relative to the working directory.
		out, err := run(repo, "rustup", "which", "rustc")
		if err != nil {
			return nil, err
		}
		rustc = strings.TrimSpace(out)
	} else {
		p, ok := absLookPath("rustc")
		if !ok {
			return nil, errors.New("rustc not found on PATH")
		}
		rustc = p
	}
	binDir := filepath.Dir(rustc)
	out, err := run(repo, rustc, "-vV")
	if err != nil {
		return nil, err
	}
	host := regexp.MustCompile(`(?m)^host: (\S+)$`).FindStringSubmatch(out)
	if host == nil {
		return nil, errors.New("`rustc -vV` reported no host triple")
	}
	rustdoc, err := requireFile(filepath.Join(binDir, "rustdoc"+exe), "rustdoc")
	if err != nil {
		return nil, err
	}
	clippy, err := requireFile(filepath.Join(binDir, "clippy-driver"+exe), "clippy-driver")
	if err != nil {
		return nil, err
	}
	return map[string]string{
		"rustc":               rustc,
		"rustdoc":             rustdoc,
		"clippy_driver":       clippy,
		"rustc_target_triple": host[1],
	}, nil
}

func msvcTools(repo string) (map[string]string, error) {
	pf86 := os.Getenv("ProgramFiles(x86)")
	if pf86 == "" {
		pf86 = `C:\Program Files (x86)`
	}
	vswhere, err := requireFile(filepath.Join(pf86, "Microsoft Visual Studio", "Installer", "vswhere.exe"), "vswhere (Visual Studio Installer)")
	if err != nil {
		return nil, err
	}
	out, err := run(repo, vswhere, "-latest", "-products", "*", "-requires",
		"Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath")
	if err != nil {
		return nil, err
	}
	install := strings.TrimSpace(out)
	if install == "" {
		return nil, errors.New("no Visual Studio installation with the MSVC x64 tools found")
	}
	versionFile, err := requireFile(filepath.Join(install, "VC", "Auxiliary", "Build", "Microsoft.VCToolsVersion.default.txt"), "MSVC version file")
	if err != nil {
		return nil, err
	}
	data, err := os.ReadFile(versionFile)
	if err != nil {
		return nil, err
	}
	msvc := filepath.Join(install, "VC", "Tools", "MSVC", strings.TrimSpace(string(data)))
	msvcBin := filepath.Join(msvc, "bin", "Hostx64", "x64")

	reg, err := run(repo, "reg", "query", `HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots`, "/v", "KitsRoot10")
	if err != nil {
		return nil, err
	}
	m := regexp.MustCompile(`(?m)KitsRoot10\s+REG_SZ\s+(.+?)\s*$`).FindStringSubmatch(reg)
	if m == nil {
		return nil, errors.New("Windows Kits root not found in the registry")
	}
	kits := m[1]

	exists := func(p string) bool { _, err := os.Stat(p); return err == nil }
	complete := func(version string) bool {
		return exists(filepath.Join(kits, "Include", version, "um", "Windows.h")) &&
			exists(filepath.Join(kits, "Lib", version, "um", "x64", "kernel32.lib")) &&
			exists(filepath.Join(kits, "bin", version, "x64", "rc.exe"))
	}
	entries, err := os.ReadDir(filepath.Join(kits, "Include"))
	if err != nil {
		return nil, err
	}
	var best string
	var bestParts []int
	for _, e := range entries {
		v := e.Name()
		if !strings.HasPrefix(v, "10.") || !complete(v) {
			continue
		}
		var parts []int
		for _, p := range strings.Split(v, ".") {
			n, err := strconv.Atoi(p)
			if err != nil {
				parts = nil
				break
			}
			parts = append(parts, n)
		}
		if parts == nil {
			continue
		}
		if best == "" || lessInts(bestParts, parts) {
			best, bestParts = v, parts
		}
	}
	if best == "" {
		return nil, errors.New("no complete Windows 10/11 SDK found under " + kits)
	}

	tool := func(name string) string { p, _ := requireFile(filepath.Join(msvcBin, name), name); return p }
	var missing []string
	for _, n := range []string{"lib.exe", "cl.exe", "link.exe", "ml64.exe", "cvtres.exe"} {
		if tool(n) == "" {
			missing = append(missing, n)
		}
	}
	if len(missing) > 0 {
		return nil, fmt.Errorf("%s not found: %s", missing[0], filepath.Join(msvcBin, missing[0]))
	}
	rc, err := requireFile(filepath.Join(kits, "bin", best, "x64", "rc.exe"), "rc.exe")
	if err != nil {
		return nil, err
	}
	include := []string{filepath.Join(msvc, "include")}
	for _, d := range []string{"ucrt", "um", "shared"} {
		include = append(include, filepath.Join(kits, "Include", best, d))
	}
	libPaths := []string{filepath.Join(msvc, "lib", "x64")}
	for _, d := range []string{"ucrt", "um"} {
		libPaths = append(libPaths, filepath.Join(kits, "Lib", best, d, "x64"))
	}
	return map[string]string{
		"ar": tool("lib.exe"), "cc": tool("cl.exe"), "cxx": tool("cl.exe"),
		"link": tool("link.exe"), "ml64": tool("ml64.exe"), "cvtres": tool("cvtres.exe"),
		"rc":        rc,
		"include":   strings.Join(include, ";"),
		"lib_paths": strings.Join(libPaths, ";"),
	}, nil
}

func lessInts(a, b []int) bool {
	for i := 0; i < len(a) && i < len(b); i++ {
		if a[i] != b[i] {
			return a[i] < b[i]
		}
	}
	return len(a) < len(b)
}

func unixTools(repo string) (map[string]string, error) {
	find := func(env string, candidates []string) (string, error) {
		names := candidates
		if v := os.Getenv(env); v != "" {
			names = []string{v}
		}
		for _, n := range names {
			if p, ok := absLookPath(n); ok {
				return p, nil
			}
		}
		return "", fmt.Errorf("none of %s found on PATH (set %s)", strings.Join(names, ", "), env)
	}
	cc, err := find("CC", []string{"clang", "cc", "gcc"})
	if err != nil {
		return nil, err
	}
	cxx, err := find("CXX", []string{"clang++", "c++", "g++"})
	if err != nil {
		return nil, err
	}
	ar, err := find("AR", []string{"llvm-ar", "ar"})
	if err != nil {
		return nil, err
	}
	version, err := run(repo, cc, "--version")
	if err != nil {
		return nil, err
	}
	compilerType := "gcc"
	if strings.Contains(strings.ToLower(version), "clang") {
		compilerType = "clang"
	}
	if runtime.GOOS == "linux" {
		// The prelude's C++ toolchain links with -fuse-ld=lld on Linux.
		if _, ok := absLookPath("ld.lld"); !ok {
			return nil, errors.New("ld.lld not found on PATH; install lld")
		}
	}
	return map[string]string{"ar": ar, "cc": cc, "cxx": cxx, "native_link": cxx, "compiler_type": compilerType}, nil
}

func writeSection(path string, values map[string]string) {
	existing, _ := os.ReadFile(path)
	// Drop a previous [host_toolchain] section and keep everything else.
	header := regexp.MustCompile(`^\s*\[([^\]]+)\]\s*$`)
	var kept []string
	skipping := false
	for _, line := range strings.Split(strings.ReplaceAll(string(existing), "\r\n", "\n"), "\n") {
		if m := header.FindStringSubmatch(line); m != nil {
			skipping = strings.TrimSpace(m[1]) == hostToolchainSection
		}
		if !skipping {
			kept = append(kept, line)
		}
	}
	body := strings.TrimSpace(strings.Join(kept, "\n"))
	section := "[" + hostToolchainSection + "]\n"
	keys := make([]string, 0, len(values))
	for k := range values {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	for _, k := range keys {
		section += "  " + k + " = " + values[k] + "\n"
	}
	text := section
	if body != "" {
		text = body + "\n\n" + section
	}
	// No BOM: Buck2 rejects one.
	writeFile(path, []byte(text))
}

func configureMain(args []string) int {
	repo := repoRoot()
	values := map[string]string{}
	steps := []func() (map[string]string, error){
		func() (map[string]string, error) {
			p, err := pythonInterpreter()
			return map[string]string{"python": p}, err
		},
		func() (map[string]string, error) { return rustTools(repo) },
	}
	if runtime.GOOS == "windows" {
		steps = append(steps, func() (map[string]string, error) { return msvcTools(repo) })
	} else {
		steps = append(steps, func() (map[string]string, error) { return unixTools(repo) })
	}
	for _, step := range steps {
		got, err := step()
		if err != nil {
			fmt.Fprintf(os.Stderr, "error: %v\n", err)
			return 1
		}
		for k, v := range got {
			values[k] = v
		}
	}
	path := filepath.Join(repo, ".buckconfig.local")
	writeSection(path, values)
	fmt.Printf("wrote [%s] to %s\n", hostToolchainSection, path)
	return 0
}
