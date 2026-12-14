package main

import (
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
)

// readEvent decodes a hook's JSON input; ok is false when it is not JSON.
func readEvent(r io.Reader) (ev map[string]any, ok bool) {
	if err := json.NewDecoder(r).Decode(&ev); err != nil || ev == nil {
		return nil, false
	}
	return ev, true
}

func str(v any) string {
	s, _ := v.(string)
	return s
}

func obj(v any) map[string]any {
	m, _ := v.(map[string]any)
	if m == nil {
		return map[string]any{}
	}
	return m
}

// truthy is Python's truthiness for decoded JSON.
func truthy(v any) bool {
	switch x := v.(type) {
	case nil:
		return false
	case bool:
		return x
	case string:
		return x != ""
	case float64:
		return x != 0
	case []any:
		return len(x) > 0
	case map[string]any:
		return len(x) > 0
	}
	return true
}

func eventCommand(ev map[string]any) string {
	return str(obj(ev["tool_input"])["command"])
}

func eventCwd(ev map[string]any) string {
	if c := str(ev["cwd"]); c != "" {
		return c
	}
	d, _ := os.Getwd()
	return d
}

func expandUser(p string) string {
	if p == "~" || strings.HasPrefix(p, "~/") {
		if home, err := os.UserHomeDir(); err == nil {
			return filepath.Join(home, p[1:])
		}
	}
	return p
}

// unquote strips one layer of matching quotes.
func unquote(s string) string {
	if len(s) >= 2 && (s[0] == '\'' || s[0] == '"') && s[len(s)-1] == s[0] {
		return s[1 : len(s)-1]
	}
	return s
}

func joinDir(cwd, d string) string {
	if filepath.IsAbs(d) || cwd == "" {
		return d
	}
	return filepath.Join(cwd, d)
}
