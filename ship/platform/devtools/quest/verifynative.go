package quest

import (
	"archive/zip"
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
)

// Libs maps every library the standalone APK carries to the symbols it must export.
var Libs = map[string][]string{
	"libh2quest.so":       {"ANativeActivity_onCreate"},
	"libopenxr_loader.so": {"xrGetInstanceProcAddr", "xrInitializeLoaderKHR"},
	"libquest_host.so": {
		"quest_init", "quest_release", "quest_start", "quest_frame", "quest_pause", "quest_stop",
		"quest_screen_new", "quest_screen_step", "quest_screen_free",
	},
	"libh2game.so": {"h2gen_module", "h2gen_module_abi_version", "h2boot_install_v3", "h2x87bridge_install"},
}

func libNames() []string {
	names := make([]string, 0, len(Libs))
	for name := range Libs {
		names = append(names, name)
	}
	sort.Strings(names)
	return names
}

func require(ok bool, message string) error {
	if !ok {
		return Exit(message)
	}
	return nil
}

// Checksum is the receipt text for an APK: "<sha256>  <name>\n".
func Checksum(apk string) ([]byte, error) {
	f, err := os.Open(apk)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	h := sha256.New()
	if _, err := io.Copy(h, f); err != nil {
		return nil, err
	}
	return []byte(hex.EncodeToString(h.Sum(nil)) + "  " + filepath.Base(apk) + "\n"), nil
}

// XbeHash is the identity of the game executable. It is the same hash as
// recomp::fallback::fnv64 in the game stamp.
func XbeHash(path string) (string, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return "", err
	}
	value := uint64(0xCBF29CE484222325)
	for _, b := range data {
		value = (value ^ uint64(b)) * 0x100000001B3
	}
	return fmt.Sprintf("%016x", value), nil
}

func readEntry(f *zip.File) ([]byte, error) {
	r, err := f.Open()
	if err != nil {
		return nil, err
	}
	defer r.Close()
	return io.ReadAll(r)
}

func isFile(path string) (size int64, ok bool) {
	info, err := os.Stat(path)
	if err != nil || !info.Mode().IsRegular() {
		return 0, false
	}
	return info.Size(), true
}

// CheckContents holds the checks shared by full SDK verification and an offline install.
func CheckContents(archive *zip.Reader, pack string) error {
	seen := map[string]*zip.File{}
	for _, f := range archive.File {
		if _, dup := seen[f.Name]; dup {
			return Exit("Duplicate APK entries")
		}
		seen[f.Name] = f
	}
	if err := require(seen["AndroidManifest.xml"] != nil, "Missing Android manifest"); err != nil {
		return err
	}
	for name := range seen {
		if strings.HasSuffix(strings.ToLower(name), ".dex") {
			return Exit("Unexpected DEX code in standalone APK")
		}
	}
	expected := map[string]bool{}
	for name := range Libs {
		expected["lib/arm64-v8a/"+name] = true
	}
	actual := map[string]bool{}
	for name := range seen {
		if !strings.HasSuffix(name, "/") && strings.HasPrefix(name, "lib/") {
			actual[name] = true
		}
	}
	same := len(actual) == len(expected)
	for name := range expected {
		same = same && actual[name]
	}
	if err := require(same, "Expected exactly the standalone arm64-v8a libraries"); err != nil {
		return err
	}
	paths := make([]string, 0, len(expected))
	for path := range expected {
		paths = append(paths, path)
	}
	sort.Strings(paths)
	for _, path := range paths {
		// ELF64, little endian, ET_DYN, EM_AARCH64. The full verifier
		// additionally checks exports, dependencies and alignment.
		data, err := readEntry(seen[path])
		if err != nil {
			return err
		}
		if len(data) > 64 {
			data = data[:64]
		}
		ok := len(data) == 64 && bytes.Equal(data[:7], []byte("\x7fELF\x02\x01\x01")) &&
			bytes.Equal(data[16:20], []byte("\x03\x00\xb7\x00"))
		if err := require(ok, path+" is not a shared arm64 library"); err != nil {
			return err
		}
	}
	stampEntry := seen["assets/libh2game.so.stamp"]
	if err := require(stampEntry != nil && stampEntry.UncompressedSize64 <= 65536, "Missing or invalid Android stamp"); err != nil {
		return err
	}
	stamp, err := readEntry(stampEntry)
	if err != nil {
		return err
	}
	packStamp, err := os.ReadFile(filepath.Join(pack, "libh2game.so.stamp"))
	if err != nil {
		return err
	}
	if err := require(bytes.Equal(stamp, packStamp) &&
		bytes.HasSuffix(bytes.TrimRight(stamp, " \t\r\n\v\f"), []byte(" target aarch64-linux-android32")),
		"Missing or mismatched Android stamp"); err != nil {
		return err
	}
	for _, name := range []string{"default.xbe", "maps/mainmenu.map", "maps/shared.map", "maps/single_player_shared.map"} {
		size, ok := isFile(filepath.Join(pack, "disc", name))
		if err := require(ok && size > 0, "Missing disc file "+name); err != nil {
			return err
		}
	}
	image, err := XbeHash(filepath.Join(pack, "disc/default.xbe"))
	if err != nil {
		return err
	}
	return require(bytes.HasPrefix(stamp, []byte("xbe "+image+" ")), "Game executable does not match the APK")
}

var (
	reMachine = regexp.MustCompile(`Machine:\s+AArch64`)
	reType    = regexp.MustCompile(`Type:\s+DYN`)
	reNeeded  = regexp.MustCompile(`\(NEEDED\)\s+Shared library: \[([^\]]+)\]`)
)

// VerifyELF rejects desktop artifacts, invisible entry points and stray host paths.
func VerifyELF(out func(...any), output func(name string, args ...string) (string, error), lib, ndk string) error {
	name := filepath.Base(lib)
	tools := filepath.Join(ndk, "toolchains/llvm/prebuilt/darwin-x86_64")
	readelf := filepath.Join(tools, "bin/llvm-readelf")
	platform := filepath.Join(tools, "sysroot/usr/lib/aarch64-linux-android/32")
	info, err := output(readelf, "--wide", "-h", "-l", "-d", "--dyn-syms", lib)
	if err != nil {
		return err
	}
	if err := require(reMachine.MatchString(info) && reType.MatchString(info), name+" is not a shared arm64 library"); err != nil {
		return err
	}
	var segments []string
	for _, line := range strings.Split(info, "\n") {
		if strings.HasPrefix(strings.TrimLeft(line, " \t"), "LOAD ") {
			f := strings.Fields(line)
			segments = append(segments, f[len(f)-1])
		}
	}
	aligned := len(segments) > 0
	for _, s := range segments {
		n, err := strconv.ParseInt(s, 0, 64)
		if err != nil {
			return fmt.Errorf("invalid literal for int() with base 0: %q", s)
		}
		aligned = aligned && n >= 16384
	}
	if err := require(aligned, name+" has no 16 KiB segment alignment"); err != nil {
		return err
	}
	// The Android loader cannot supply compiler-rt's outline atomic helpers.
	// A Rust cdylib may still link successfully with those imports unresolved.
	builtins := map[string]bool{}
	exports := map[string]bool{}
	for _, line := range strings.Split(info, "\n") {
		row := strings.Fields(line)
		if len(row) < 8 || (row[4] != "GLOBAL" && row[4] != "WEAK") || row[5] != "DEFAULT" {
			continue
		}
		symbol, _, _ := strings.Cut(row[7], "@")
		if row[6] != "UND" {
			exports[symbol] = true
		} else if row[4] == "GLOBAL" && strings.HasPrefix(symbol, "__aarch64_") {
			builtins[symbol] = true
		}
	}
	if len(builtins) > 0 {
		list := sortedKeys(builtins)
		return Exit(fmt.Sprintf("%s needs unresolved NDK builtins %s. Rebuild the standalone APK with the NDK compiler-rt archive.",
			name, pyList(list)))
	}
	var missing []string
	for _, sym := range Libs[name] {
		if !exports[sym] {
			missing = append(missing, sym)
		}
	}
	sort.Strings(missing)
	if len(missing) > 0 {
		return Exit(fmt.Sprintf("%s lacks exports %s", name, pyList(missing)))
	}
	needed := map[string]bool{}
	for _, m := range reNeeded.FindAllStringSubmatch(info, -1) {
		needed[m[1]] = true
	}
	for _, dep := range sortedKeys(needed) {
		_, known := Libs[dep]
		_, present := isFile(filepath.Join(platform, dep))
		if err := require(!strings.Contains(dep, "/") && (known || present), name+" needs unpackaged library "+dep); err != nil {
			return err
		}
	}
	if name == "libh2quest.so" {
		if err := require(needed["libquest_host.so"] && needed["libopenxr_loader.so"],
			"Expected standalone activity with OpenXR and Rust game dependencies"); err != nil {
			return err
		}
	}
	out(fmt.Sprintf("%s: arm64, %d aligned segments, %d required exports", name, len(segments), len(Libs[name])))
	return nil
}

func sortedKeys(m map[string]bool) []string {
	keys := make([]string, 0, len(m))
	for k := range m {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	return keys
}

// pyList formats strings the way a Python list does, which the messages keep.
func pyList(items []string) string {
	quoted := make([]string, len(items))
	for i, s := range items {
		quoted[i] = "'" + s + "'"
	}
	return "[" + strings.Join(quoted, ", ") + "]"
}

// Native verifies a packaged standalone APK and its pack.
type Native struct {
	Run    func(name string, args ...string) error
	Output func(name string, args ...string) (string, error)
	// ELF checks one extracted library. It defaults to VerifyELF.
	ELF    func(lib, ndk string) error
	Getenv func(string) string
	Home   string
	Out    io.Writer
}

// NewNative runs the real SDK and NDK tools.
func NewNative(out io.Writer, getenv func(string) string, home string) *Native {
	n := &Native{Getenv: getenv, Home: home, Out: out}
	n.Run = func(name string, args ...string) error {
		cmd := exec.Command(name, args...)
		cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
		return cmd.Run()
	}
	n.Output = func(name string, args ...string) (string, error) {
		cmd := exec.Command(name, args...)
		cmd.Stderr = os.Stderr
		b, err := cmd.Output()
		return string(b), err
	}
	return n
}

func (n *Native) println(args ...any) { fmt.Fprintln(n.Out, args...) }

func (n *Native) elf(lib, ndk string) error {
	if n.ELF != nil {
		return n.ELF(lib, ndk)
	}
	return VerifyELF(n.println, n.Output, lib, ndk)
}

// Mode picks what Verify does beyond the structural checks.
type Mode int

const (
	Full Mode = iota
	WriteSidecar
	CheckSidecar
)

// Verify checks apk against pack. Failures that are not an Exit are I/O or tool errors.
func (n *Native) Verify(apk, pack string, mode Mode) error {
	sidecar := apk + ".sha256"
	if mode == CheckSidecar {
		// The receipt detects corruption in transit. The APK and receipt
		// must come from the same trusted builder. Android verifies signing
		// at install time.
		want, err := Checksum(apk)
		if err != nil {
			return err
		}
		info, statErr := os.Lstat(sidecar)
		got, _ := os.ReadFile(sidecar)
		ok := statErr == nil && info.Mode().IsRegular() && info.Size() < 1024 && bytes.Equal(got, want)
		if err := require(ok, "Quest APK checksum mismatch. Copy a fresh kit from the build Mac."); err != nil {
			return err
		}
		zr, err := zip.OpenReader(apk)
		if err != nil {
			return err
		}
		defer zr.Close()
		if err := CheckContents(&zr.Reader, pack); err != nil {
			return err
		}
		n.println("Verified prebuilt standalone APK and matching pack")
		return nil
	}

	var before []byte
	if mode == WriteSidecar {
		var err error
		if before, err = Checksum(apk); err != nil {
			return err
		}
	}
	sdk := n.Getenv("ANDROID_HOME")
	if sdk == "" {
		sdk = filepath.Join(n.Home, "Library/Android/sdk")
	}
	ndk := n.Getenv("H2_ANDROID_NDK")
	if ndk == "" {
		ndk = filepath.Join(sdk, "ndk/27.0.12077973")
	}
	bt := filepath.Join(sdk, "build-tools/34.0.0")
	if err := n.Run(filepath.Join(bt, "apksigner"), "verify", apk); err != nil {
		return fmt.Errorf("apksigner verify failed: %w", err)
	}
	manifest, err := n.Output(filepath.Join(bt, "aapt2"), "dump", "badging", apk)
	if err != nil {
		return fmt.Errorf("aapt2 failed: %w", err)
	}
	if err := require(strings.Contains(manifest, "package: name='com.h2recomp.quest.game'"), "Wrong application ID"); err != nil {
		return err
	}
	zr, err := zip.OpenReader(apk)
	if err != nil {
		return err
	}
	defer zr.Close()
	if err := CheckContents(&zr.Reader, pack); err != nil {
		return err
	}
	scratch, err := os.MkdirTemp("", "h2quest-verify-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(scratch)
	byName := map[string]*zip.File{}
	for _, f := range zr.File {
		byName[f.Name] = f
	}
	for _, name := range libNames() {
		data, err := readEntry(byName["lib/arm64-v8a/"+name])
		if err != nil {
			return err
		}
		lib := filepath.Join(scratch, name)
		if err := os.WriteFile(lib, data, 0o644); err != nil {
			return err
		}
		if err := n.elf(lib, ndk); err != nil {
			return err
		}
	}
	if mode == WriteSidecar {
		after, err := Checksum(apk)
		if err != nil {
			return err
		}
		if err := require(bytes.Equal(before, after), "APK changed during verification. Retry with a stable build."); err != nil {
			return err
		}
		dir, err := os.MkdirTemp(filepath.Dir(apk), ".sidecar-")
		if err != nil {
			return err
		}
		defer os.RemoveAll(dir)
		receipt := filepath.Join(dir, filepath.Base(sidecar))
		if err := os.WriteFile(receipt, before, 0o644); err != nil {
			return err
		}
		if err := os.Rename(receipt, sidecar); err != nil {
			return err
		}
		n.println("Wrote " + sidecar)
	}
	n.println("Verified signed standalone APK and matching pack")
	return nil
}
