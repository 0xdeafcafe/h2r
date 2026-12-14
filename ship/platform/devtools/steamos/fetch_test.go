package steamos

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"crypto/sha256"
	"encoding/hex"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func archive(t *testing.T, entries ...tar.Header) []byte {
	var buf bytes.Buffer
	gz := gzip.NewWriter(&buf)
	tw := tar.NewWriter(gz)
	for _, h := range entries {
		body := ""
		if h.Typeflag == tar.TypeReg {
			body = "data:" + h.Name
			h.Size = int64(len(body))
		}
		if err := tw.WriteHeader(&h); err != nil {
			t.Fatal(err)
		}
		tw.Write([]byte(body))
	}
	tw.Close()
	gz.Close()
	return buf.Bytes()
}

func TestFetchDevkitUtils(t *testing.T) {
	data := archive(t,
		tar.Header{Name: "steamos-devkit-abc/client/devkit-utils/", Typeflag: tar.TypeDir, Mode: 0o755},
		tar.Header{Name: "steamos-devkit-abc/client/devkit-utils/steam-devkit-rpc", Typeflag: tar.TypeReg, Mode: 0o775},
		tar.Header{Name: "steamos-devkit-abc/client/devkit-utils/lib/helper.txt", Typeflag: tar.TypeReg, Mode: 0o644},
		tar.Header{Name: "steamos-devkit-abc/client/devkit-utils/link", Typeflag: tar.TypeSymlink, Linkname: "x"},
		tar.Header{Name: "steamos-devkit-abc/client/other/skip.txt", Typeflag: tar.TypeReg, Mode: 0o644},
	)
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { w.Write(data) }))
	defer server.Close()
	sum := sha256.Sum256(data)
	pin := hex.EncodeToString(sum[:])

	out := filepath.Join(t.TempDir(), "devkit-utils")
	if err := FetchDevkitUtils(server.URL, pin, out); err != nil {
		t.Fatal(err)
	}
	info, err := os.Stat(filepath.Join(out, "steam-devkit-rpc"))
	if err != nil || info.Mode().Perm() != 0o755 {
		t.Errorf("rpc: %v %v", info, err)
	}
	if b, _ := os.ReadFile(filepath.Join(out, "lib/helper.txt")); !strings.HasPrefix(string(b), "data:") {
		t.Errorf("helper %q", b)
	}
	if _, err := os.Lstat(filepath.Join(out, "link")); err == nil {
		t.Error("symlink extracted")
	}
	if _, err := os.Stat(filepath.Join(out, "skip.txt")); err == nil {
		t.Error("file outside devkit-utils extracted")
	}
	// The output directory is created, so a second run fails rather than mixing.
	if err := FetchDevkitUtils(server.URL, pin, out); err == nil {
		t.Error("existing output accepted")
	}
}

func TestFetchRejectsWrongHashAndUnsafePaths(t *testing.T) {
	data := archive(t, tar.Header{Name: "x/client/devkit-utils/../../escape", Typeflag: tar.TypeReg, Mode: 0o644})
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { w.Write(data) }))
	defer server.Close()
	dir := t.TempDir()
	err := FetchDevkitUtils(server.URL, "00", filepath.Join(dir, "a"))
	if err == nil || !strings.Contains(err.Error(), "does not match the pinned 00") {
		t.Errorf("hash: %v", err)
	}
	if _, statErr := os.Stat(filepath.Join(dir, "a")); statErr == nil {
		t.Error("output created before the hash was checked")
	}
	sum := sha256.Sum256(data)
	err = FetchDevkitUtils(server.URL, hex.EncodeToString(sum[:]), filepath.Join(dir, "b"))
	if err == nil || !strings.Contains(err.Error(), "unsafe path") {
		t.Errorf("unsafe: %v", err)
	}
}
