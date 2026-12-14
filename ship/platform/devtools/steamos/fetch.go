// Package steamos deploys the SteamOS package and the disc to a Steam Machine
// (Run) and fetches Valve's devkit-utils (FetchDevkitUtils).
package steamos

import (
	"archive/tar"
	"compress/gzip"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"
)

// FetchDevkitUtils downloads Valve's steamos-devkit archive from url, checks
// its SHA-256 against the pinned one and extracts client/devkit-utils into out.
//
// GitLab answers HEAD with Content-Length 0, which Buck's http_archive
// rejects, so the archive is fetched here instead.
func FetchDevkitUtils(url, expected, out string) error {
	client := &http.Client{Timeout: 60 * time.Second}
	response, err := client.Get(url)
	if err != nil {
		return err
	}
	defer response.Body.Close()
	if response.StatusCode >= 400 {
		return fmt.Errorf("%s: HTTP %s", url, response.Status)
	}
	data, err := io.ReadAll(response.Body)
	if err != nil {
		return err
	}
	sum := sha256.Sum256(data)
	if actual := hex.EncodeToString(sum[:]); actual != expected {
		return fmt.Errorf("%s: SHA-256 %s does not match the pinned %s", url, actual, expected)
	}
	return extractDevkitUtils(data, out)
}

func extractDevkitUtils(data []byte, out string) error {
	const marker = "/client/devkit-utils/"
	if err := os.MkdirAll(filepath.Dir(out), 0o755); err != nil {
		return err
	}
	if err := os.Mkdir(out, 0o755); err != nil {
		return err
	}
	gz, err := gzip.NewReader(bytesReader(data))
	if err != nil {
		return err
	}
	archive := tar.NewReader(gz)
	for {
		header, err := archive.Next()
		if err == io.EOF {
			return nil
		}
		if err != nil {
			return err
		}
		if header.Typeflag != tar.TypeReg && header.Typeflag != tar.TypeDir {
			continue
		}
		_, relative, found := strings.Cut(header.Name, marker)
		if !found || relative == "" {
			continue
		}
		clean := filepath.Clean(relative)
		if filepath.IsAbs(clean) || clean == ".." || strings.HasPrefix(clean, ".."+string(filepath.Separator)) {
			return fmt.Errorf("unsafe path in archive: %s", header.Name)
		}
		target := filepath.Join(out, clean)
		if header.Typeflag == tar.TypeDir {
			if err := os.MkdirAll(target, 0o755); err != nil {
				return err
			}
			continue
		}
		if err := os.MkdirAll(filepath.Dir(target), 0o755); err != nil {
			return err
		}
		if err := writeFile(target, archive, os.FileMode(header.Mode)&0o755); err != nil {
			return err
		}
	}
}

func writeFile(path string, r io.Reader, mode os.FileMode) error {
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o644)
	if err != nil {
		return err
	}
	if _, err := io.Copy(f, r); err != nil {
		f.Close()
		return err
	}
	if err := f.Close(); err != nil {
		return err
	}
	return os.Chmod(path, mode)
}
