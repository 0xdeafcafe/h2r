// Package shq quotes words for a POSIX shell, like Python's shlex.quote.
package shq

import (
	"strings"
	"unicode"
)

// Quote returns s as one shell word.
func Quote(s string) string {
	if s == "" {
		return "''"
	}
	safe := true
	for _, r := range s {
		if !(r == '_' || strings.ContainsRune("@%+=:,./-", r) || unicode.IsLetter(r) || unicode.IsDigit(r)) {
			safe = false
			break
		}
	}
	if safe {
		return s
	}
	return "'" + strings.ReplaceAll(s, "'", `'"'"'`) + "'"
}

// Join quotes every word and joins them with spaces.
func Join(words []string) string {
	quoted := make([]string, len(words))
	for i, w := range words {
		quoted[i] = Quote(w)
	}
	return strings.Join(quoted, " ")
}
