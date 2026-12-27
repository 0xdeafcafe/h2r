package main

import (
	"regexp"
	"strings"
)

var (
	cleanName        = regexp.MustCompile("^" + rustIdent + "$")
	cleanKeyword     = regexp.MustCompile(`^(as|async|await|break|const|continue|crate|dyn|else|enum|extern|false|fn|for|gen|if|impl|in|let|loop|match|mod|move|mut|pub|ref|return|self|Self|static|struct|super|trait|true|type|unsafe|use|where|while|abstract|become|box|do|final|macro|override|priv|try|typeof|unsized|virtual|yield|_)$`)
	cleanRegister    = regexp.MustCompile(`(^|_)([er]?(ax|bx|cx|dx|sp|bp|si|di|ip)|[er]flags|[abcd][hl]|[xyz]mm[0-9]+|st[0-7]|[fg]s_base|regs?|registers?|x87|fpu)(_|$|[0-9])`)
	cleanPlaceholder = regexp.MustCompile(`(^|_)((sub|fun|func|fn|loc|unk|field|off|byte|word|dword|qword|v|t|tmp|temp|arg|param|var|local|a|r)_?[0-9]+|[0-9a-f]{6,8}|(sub|fun|func|fn|loc|unk|field|off|byte|word|dword|qword|f)_?(0x)?[0-9a-f]{5,8}|unknown|unnamed|placeholder|todo|stub)(_|$)`)
	cleanState       = regexp.MustCompile(`(^|_)(guest|cpu|memory|mem|wide_memory|host|word_host|callout|call_indirect|bridge|dispatch_guest|stack|ptr|wordhost|hostcall|frame_pointer|read_mem|write_mem|(read|write|load|store)(8|16|32|64|128)?)(_|$)`)
	cleanMacro       = regexp.MustCompile(rustIdent + `\s*!\s*[({\[]`)
	cleanWord        = regexp.MustCompile(`\b` + rustIdent + `\b`)
)

// cleanSourceReason screens one exported item before installation. It permits
// typed records, semantic helper calls and comments. This is a lexical filter:
// Rust still checks syntax and types, and callees need their own screening.
func cleanSourceReason(source, name string) string {
	if !cleanName.MatchString(name) || cleanKeyword.MatchString(name) {
		return "invalid-name"
	}
	code, ok := cleanCode(source)
	if !ok {
		return "unsupported-syntax"
	}
	decl := rustFn.FindStringSubmatch(code)
	if decl == nil || !strings.HasPrefix(code[len(decl[0]):], "(") {
		return "expected-plain-pub-fn"
	}
	if decl[1] != name {
		return "name-mismatch"
	}
	if cleanMacro.MatchString(code) {
		return "macro"
	}
	for _, word := range cleanWord.FindAllString(code, -1)[2:] {
		switch word {
		case "unsafe", "extern", "asm", "transmute":
			return "unsafe-code"
		case "pub", "fn", "mod", "impl", "trait", "struct", "enum", "union", "type", "use", "static", "const":
			return "extra-item"
		}
		id := strings.ToLower(word)
		switch {
		case cleanRegister.MatchString(id):
			return "register"
		case cleanPlaceholder.MatchString(id):
			return "placeholder"
		case cleanState.MatchString(id), strings.Contains(id, "guest"),
			strings.HasSuffix(word, "Host"), strings.Contains(id, "memory"),
			strings.Contains(id, "stack"), strings.HasPrefix(word, "Host"):
			return "guest-state"
		}
	}
	return cleanFunctionShape(code[len(decl[0]):])
}

// Strip comments without joining identifiers. Reject literals that can hide
// punctuation and attributes instead of guessing at Rust's quoting rules.
func cleanCode(source string) (string, bool) {
	var code strings.Builder
	for i := 0; i < len(source); {
		switch {
		case strings.HasPrefix(source[i:], "//"):
			i += 2
			for i < len(source) && source[i] != '\n' {
				i++
			}
			code.WriteByte(' ')
		case strings.HasPrefix(source[i:], "/*"):
			i += 2
			for depth := 1; depth != 0; {
				if i == len(source) {
					return "", false
				}
				switch {
				case strings.HasPrefix(source[i:], "/*"):
					depth++
					i += 2
				case strings.HasPrefix(source[i:], "*/"):
					depth--
					i += 2
				default:
					i++
				}
			}
			code.WriteByte(' ')
		default:
			c := source[i]
			if c >= 127 || (c < 32 && c != '\n' && c != '\r' && c != '\t') || strings.ContainsRune("\"'#`$\\", rune(c)) {
				return "", false
			}
			code.WriteByte(c)
			i++
		}
	}
	return strings.TrimSpace(code.String()), true
}

// tail begins at the opening parenthesis. The outer body must close at EOF.
func matchesScalarResult(signature, want string) bool {
	_, args, found := strings.Cut(signature, "(")
	if !found {
		return false
	}
	_, rest, ok := abiFields("(" + args)
	result, arrow := strings.CutPrefix(rest, "->")
	return ok && arrow && strings.TrimSpace(result) == want
}

func cleanFunctionShape(tail string) string {
	params, rest, ok := abiFields(tail)
	if !ok {
		return "invalid-signature"
	}
	for _, param := range params {
		binding, typ, ok := strings.Cut(param, ":")
		if !ok || !abiBinding.MatchString(strings.TrimSpace(binding)) || strings.TrimSpace(typ) == "" {
			return "invalid-signature"
		}
	}
	sig, body, found := strings.Cut(rest, "{")
	if !found || strings.ContainsAny(sig, ";}") {
		return "invalid-body"
	}
	if sig = strings.TrimSpace(sig); sig != "" {
		result, ok := strings.CutPrefix(sig, "->")
		fields, trailing, balanced := abiFields("(" + result + ")")
		if !ok || !balanced || len(fields) != 1 || trailing != "" {
			return "invalid-signature"
		}
	}
	closes := []byte{'}'}
	for i := 0; i < len(body); i++ {
		switch body[i] {
		case '(':
			closes = append(closes, ')')
		case '[':
			closes = append(closes, ']')
		case '{':
			closes = append(closes, '}')
		case ')', ']', '}':
			if closes[len(closes)-1] != body[i] {
				return "invalid-body"
			}
			closes = closes[:len(closes)-1]
			if len(closes) == 0 {
				if i != len(body)-1 {
					return "trailing-code"
				}
				return ""
			}
		}
	}
	return "invalid-body"
}
