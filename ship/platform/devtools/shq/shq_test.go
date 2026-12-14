package shq

import "testing"

func TestQuote(t *testing.T) {
	for in, want := range map[string]string{
		"":              "''",
		"abc/def-1.2":   "abc/def-1.2",
		"a b":           "'a b'",
		"Owner's type;": `'Owner'"'"'s type;'`,
		"$(x)":          "'$(x)'",
	} {
		if got := Quote(in); got != want {
			t.Errorf("Quote(%q) = %q, want %q", in, got, want)
		}
	}
	if got := Join([]string{"ssh", "-o", "A B"}); got != "ssh -o 'A B'" {
		t.Errorf("Join = %q", got)
	}
}
