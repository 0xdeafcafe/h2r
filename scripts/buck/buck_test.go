package main

import "testing"

func TestStarlarkMatchesPythonJSON(t *testing.T) {
	cases := map[string]string{
		"plain":             `"plain"`,
		`say "hi"\`:         `"say \"hi\"\\"`,
		"a\nb\tc":           `"a\nb\tc"`,
		"\x01":              `"\u0001"`,
		"\x7f":              "\"\x7f\"",
		"café":              `"caf\u00e9"`,
		"\U0001F600":        `"\ud83d\ude00"`,
		"cfg(all(a=\"b\"))": `"cfg(all(a=\"b\"))"`,
	}
	for in, want := range cases {
		if got := starlark(in); got != want {
			t.Errorf("starlark(%q) = %s, want %s", in, got, want)
		}
	}
	if got := starlark([]string{"a", "b"}); got != `["a", "b"]` {
		t.Errorf("list: %s", got)
	}
	if got := starlark(int64(3)); got != "3" {
		t.Errorf("int: %s", got)
	}
}

func TestCfgExpressions(t *testing.T) {
	c := &Cfg{
		values: map[string]map[cfgValue]bool{"config//os:linux": {
			{key: "unix"}: true, {key: "target_os", value: "linux", hasValue: true}: true,
		}},
		triple: map[string]string{"config//os:linux": "x86_64-unknown-linux-gnu"},
	}
	linux := "config//os:linux"
	cases := map[string]bool{
		"cfg(unix)":                                              true,
		"cfg(windows)":                                           false,
		`cfg(target_os = "linux")`:                               true,
		`cfg(not(target_os = "macos"))`:                          true,
		`cfg(all(unix, target_os = "linux"))`:                    true,
		`cfg(any(windows, target_os = "macos"))`:                 false,
		`cfg(all(unix, not(any(windows, target_os = "macos"))))`: true,
		"x86_64-unknown-linux-gnu":                               true,
		"aarch64-apple-darwin":                                   false,
	}
	for expr, want := range cases {
		if got := c.matches(expr, linux); got != want {
			t.Errorf("%s: got %v, want %v", expr, got, want)
		}
	}
}
