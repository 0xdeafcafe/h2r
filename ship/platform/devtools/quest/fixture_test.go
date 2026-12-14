package quest

import (
	"archive/zip"
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"os"
	"path/filepath"
	"testing"
)

// kitFixture is an offline portable kit: an APK of fake libraries, its pack
// and the matching stamp. No SDK, Java or headset.
type kitFixture struct {
	t       *testing.T
	dir     string
	apk     string
	receipt string
	pack    string
	entries map[string][]byte
	order   []string
}

func newKitFixture(t *testing.T) *kitFixture {
	t.Helper()
	dir := filepath.Join(t.TempDir(), "Quest kit ")
	k := &kitFixture{t: t, dir: dir, apk: filepath.Join(dir, "h2quest-game.apk"),
		receipt: filepath.Join(dir, "h2quest-game.apk.sha256"), pack: filepath.Join(dir, "pack"),
		entries: map[string][]byte{}}
	must(t, os.MkdirAll(filepath.Join(k.pack, "disc/maps"), 0o755))
	must(t, os.Mkdir(filepath.Join(k.pack, "bootcache"), 0o755))
	for _, name := range []string{"mainmenu.map", "shared.map", "single_player_shared.map"} {
		must(t, os.WriteFile(filepath.Join(k.pack, "disc/maps", name), []byte("map"), 0o644))
	}
	image := filepath.Join(k.pack, "disc/default.xbe")
	must(t, os.WriteFile(image, []byte("test game"), 0o644))
	hash, err := XbeHash(image)
	must(t, err)
	stamp := []byte(fmt.Sprintf("xbe %s abi 2 target aarch64-linux-android32\n", hash))
	must(t, os.WriteFile(filepath.Join(k.pack, "libh2game.so.stamp"), stamp, 0o644))
	header := make([]byte, 64)
	copy(header, "\x7fELF\x02\x01\x01")
	copy(header[16:], "\x03\x00\xb7\x00")
	for _, name := range libNames() {
		k.set("lib/arm64-v8a/"+name, header)
	}
	k.set("AndroidManifest.xml", []byte("test manifest"))
	k.set("assets/libh2game.so.stamp", stamp)
	k.writeAPK()
	return k
}

func must(t *testing.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}

func (k *kitFixture) set(name string, data []byte) {
	if _, ok := k.entries[name]; !ok {
		k.order = append(k.order, name)
	}
	k.entries[name] = data
}

func (k *kitFixture) remove(name string) {
	delete(k.entries, name)
	for i, n := range k.order {
		if n == name {
			k.order = append(k.order[:i], k.order[i+1:]...)
			break
		}
	}
}

func (k *kitFixture) clone() *kitFixture {
	c := *k
	c.entries = map[string][]byte{}
	for n, d := range k.entries {
		c.entries[n] = d
	}
	c.order = append([]string{}, k.order...)
	return &c
}

func (k *kitFixture) writeAPK() {
	var buf bytes.Buffer
	zw := zip.NewWriter(&buf)
	for _, name := range k.order {
		w, err := zw.Create(name)
		must(k.t, err)
		_, err = w.Write(k.entries[name])
		must(k.t, err)
	}
	must(k.t, zw.Close())
	must(k.t, os.WriteFile(k.apk, buf.Bytes(), 0o644))
}

func (k *kitFixture) writeReceipt() {
	sum, err := Checksum(k.apk)
	must(k.t, err)
	must(k.t, os.WriteFile(k.receipt, sum, 0o644))
}

func sha(data []byte) string {
	s := sha256.Sum256(data)
	return hex.EncodeToString(s[:])
}
