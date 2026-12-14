package quest

import (
	"bytes"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

const aarch64Header = "Machine: AArch64\nType: DYN\nLOAD segment 0x4000\n"

func elfInfo(lib string, undefined string) string {
	info := aarch64Header
	for _, name := range Libs[lib] {
		info += "1: 000100 16 FUNC GLOBAL DEFAULT 11 " + name + "\n"
	}
	return info + undefined
}

func noop(...any) {}

func TestUnresolvedNdkBuiltinStopsInstallation(t *testing.T) {
	const bad = "2: 000000 0 FUNC GLOBAL DEFAULT UND __aarch64_cas4_acq_rel\n"
	lib := "/kit/libquest_host.so"
	output := func(info string) func(string, ...string) (string, error) {
		return func(string, ...string) (string, error) { return info, nil }
	}
	err := VerifyELF(noop, output(elfInfo("libquest_host.so", bad)), lib, "/kit")
	if err == nil || !strings.Contains(err.Error(), "__aarch64_cas4_acq_rel") {
		t.Fatalf("got %v", err)
	}
	// The same symbol defined in the library is fine.
	if err := VerifyELF(noop, output(elfInfo("libquest_host.so", strings.Replace(bad, " UND ", " 11 ", 1))), lib, "/kit"); err != nil {
		t.Fatal(err)
	}
}

func TestELFRejectsMissingExportsAndAlignment(t *testing.T) {
	output := func(info string) func(string, ...string) (string, error) {
		return func(string, ...string) (string, error) { return info, nil }
	}
	lib := "/kit/libquest_host.so"
	if err := VerifyELF(noop, output(aarch64Header), lib, "/kit"); err == nil || !strings.Contains(err.Error(), "lacks exports") {
		t.Errorf("exports: %v", err)
	}
	info := strings.Replace(elfInfo("libquest_host.so", ""), "0x4000", "0x1000", 1)
	if err := VerifyELF(noop, output(info), lib, "/kit"); err == nil || !strings.Contains(err.Error(), "16 KiB") {
		t.Errorf("alignment: %v", err)
	}
	if err := VerifyELF(noop, output("Machine: x86-64\nType: DYN\n"), lib, "/kit"); err == nil || !strings.Contains(err.Error(), "shared arm64") {
		t.Errorf("machine: %v", err)
	}
}

// native is a Native whose SDK and NDK calls are fakes.
func (k *kitFixture) native(out *bytes.Buffer, signer error, elfSeen *[]string) *Native {
	return &Native{
		Run: func(string, ...string) error { return signer },
		Output: func(name string, args ...string) (string, error) {
			return "package: name='com.h2recomp.quest.game'", nil
		},
		ELF: func(lib, ndk string) error {
			*elfSeen = append(*elfSeen, filepath.Base(lib))
			return nil
		},
		Getenv: func(string) string { return "" },
		Home:   k.dir,
		Out:    out,
	}
}

func (k *kitFixture) signFixture() {
	k.t.Helper()
	var seen []string
	out := &bytes.Buffer{}
	must(k.t, k.native(out, nil, &seen).Verify(k.apk, k.pack, WriteSidecar))
	if len(seen) != len(Libs) {
		k.t.Fatalf("verified libraries %v", seen)
	}
	data, err := os.ReadFile(k.receipt)
	must(k.t, err)
	apk, _ := os.ReadFile(k.apk)
	if string(data) != sha(apk)+"  h2quest-game.apk\n" {
		k.t.Fatalf("receipt %q", data)
	}
	if !strings.Contains(out.String(), "Verified signed standalone APK and matching pack") {
		k.t.Fatalf("output %q", out)
	}
}

func (k *kitFixture) check() error {
	// Offline verification must not run a tool.
	n := &Native{
		Run:    func(string, ...string) error { panic("offline verification ran a tool") },
		Output: func(string, ...string) (string, error) { panic("offline verification ran a tool") },
		Getenv: func(string) string { return "" },
		Out:    &bytes.Buffer{},
	}
	return n.Verify(k.apk, k.pack, CheckSidecar)
}

func wantMessage(t *testing.T, err error, substring string) {
	t.Helper()
	var exit Exit
	if !errors.As(err, &exit) || !strings.Contains(string(exit), substring) {
		t.Fatalf("got %v, want an exit containing %q", err, substring)
	}
}

func TestReceiptRequiresFullVerification(t *testing.T) {
	k := newKitFixture(t)
	var seen []string
	if err := k.native(&bytes.Buffer{}, errors.New("apksigner"), &seen).Verify(k.apk, k.pack, WriteSidecar); err == nil {
		t.Fatal("a failed signature check still passed")
	}
	if _, err := os.Stat(k.receipt); err == nil {
		t.Fatal("receipt written after a failed check")
	}
	k.signFixture()
	must(t, k.check())
	f, err := os.OpenFile(k.apk, os.O_APPEND|os.O_WRONLY, 0)
	must(t, err)
	f.WriteString("changed")
	f.Close()
	wantMessage(t, k.check(), "checksum")
}

func TestOfflineStructureChecksEvenWithMatchingHash(t *testing.T) {
	base := newKitFixture(t)
	lib := "lib/arm64-v8a/libquest_host.so"
	cases := []struct {
		message string
		edit    func(*kitFixture)
	}{
		{"exactly", func(k *kitFixture) { k.remove(lib) }},
		{"DEX", func(k *kitFixture) { k.set("classes2.dex", []byte("code")) }},
		{"exactly", func(k *kitFixture) { k.set("lib/x86/extra.so", []byte("code")) }},
		{"shared arm64", func(k *kitFixture) { k.set(lib, make([]byte, 64)) }},
		{"stamp", func(k *kitFixture) { k.set("assets/libh2game.so.stamp", []byte("other")) }},
	}
	for _, c := range cases {
		k := base.clone()
		c.edit(k)
		k.writeAPK()
		k.writeReceipt()
		wantMessage(t, k.check(), c.message)
	}
	base.writeAPK()
	base.writeReceipt()
	must(t, os.WriteFile(filepath.Join(base.pack, "disc/default.xbe"), []byte("different"), 0o644))
	wantMessage(t, base.check(), "executable")
}

func TestVerifyNativeCommandCheckSidecar(t *testing.T) {
	// The command line, built for real, against a fixture with no tools.
	k := newKitFixture(t)
	k.signFixture()
	bin := buildTools(t)
	run := func(args ...string) (string, error) {
		cmd := exec.Command(bin, append([]string{"verify-native"}, args...)...)
		cmd.Env = append(os.Environ(), "H2_QUEST_DIR=")
		out, err := cmd.CombinedOutput()
		return string(out), err
	}
	out, err := run(k.apk, "--pack", k.pack, "--check-sidecar")
	if err != nil || !strings.Contains(out, "Verified prebuilt standalone APK and matching pack") {
		t.Fatalf("%v: %s", err, out)
	}
	must(t, os.WriteFile(k.receipt, []byte("corrupt"), 0o644))
	out, err = run(k.apk, "--pack", k.pack, "--check-sidecar")
	var exit *exec.ExitError
	if !errors.As(err, &exit) || exit.ExitCode() != 1 || !strings.Contains(out, "checksum mismatch") {
		t.Fatalf("%v: %s", err, out)
	}
	if _, err := run("--write-sidecar", "--check-sidecar"); err == nil {
		t.Fatal("both sidecar modes accepted")
	}
}
