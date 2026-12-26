package main

import (
	"fmt"
	"regexp"
	"strings"
)

const (
	rustIdent  = `[A-Za-z_][A-Za-z_0-9]*`
	errorBound = `From\s*<\s*(?:DivideError|FrameError|TargetError)\s*>`
	errorAssoc = `\s*<\s*Error\s*=\s*E\s*>`
)

var (
	symbolPath = regexp.MustCompile(`^` + rustIdent + `(?:::` + rustIdent + `)*$`)
	rustFn     = regexp.MustCompile(`^pub\s+fn\s+(` + rustIdent + `)\s*`)
	register   = regexp.MustCompile(`^(eax|ebx|ecx|edx|esi|edi|ebp)$`)
	abiGeneric = regexp.MustCompile(`^E(?:\s*:\s*` + errorBound + `(?:\s*\+\s*` + errorBound + `)*)?$`)
	abiBinding = regexp.MustCompile(`^(?:mut\s+)?(` + rustIdent + `)$`)
	abiMemory  = regexp.MustCompile(`^&\s*mut\s+impl\s+(?:Memory|WideMemory)` + errorAssoc + `$`)
	abiHost    = regexp.MustCompile(`^&\s*mut(?:\s+impl\s+(?:Host|WordHost)` + errorAssoc +
		`|\s*\(\s*impl\s+(?:Host|WordHost)` + errorAssoc + `\s*\+\s*WideMemory\s*\))$`)
	abiReader = regexp.MustCompile(`^impl\s+FnMut\s*\(\s*u32\s*,\s*u8\s*\)\s*->\s*Result\s*<\s*u32\s*,\s*E\s*>$`)
)

// abiFields splits an exporter parameter, type argument, or tuple list.
func abiFields(source string) ([]string, string, bool) {
	var fields []string
	var closes []byte
	start := 1
	for i := 0; i < len(source); i++ {
		switch c := source[i]; c {
		case '(':
			closes = append(closes, ')')
		case '<':
			closes = append(closes, '>')
		case '[':
			closes = append(closes, ']')
		case ')', '>', ']':
			if c == '>' && i > 0 && source[i-1] == '-' {
				continue
			}
			if len(closes) == 0 || closes[len(closes)-1] != c {
				return nil, "", false
			}
			closes = closes[:len(closes)-1]
			if len(closes) == 0 {
				if field := strings.TrimSpace(source[start:i]); field != "" {
					fields = append(fields, field)
				}
				return fields, strings.TrimSpace(source[i+1:]), true
			}
		case ',':
			if len(closes) == 1 {
				field := strings.TrimSpace(source[start:i])
				if field == "" {
					return nil, "", false
				}
				fields = append(fields, field)
				start = i + 1
			}
		}
	}
	return nil, "", false
}

func abiResult(result string, count int, generic bool) (fallible, ok bool) {
	if inner, found := strings.CutPrefix(result, "Result"); found {
		inner = strings.TrimSpace(inner)
		if !strings.HasPrefix(inner, "<") {
			return false, false
		}
		fields, rest, ok := abiFields(inner)
		if !ok || rest != "" || len(fields) != 2 {
			return false, false
		}
		if (generic && fields[1] != "E") || (!generic && fields[1] != "DivideError") {
			return false, false
		}
		result, fallible = fields[0], true
	} else if generic {
		return false, false
	}
	if count == 1 {
		return fallible, result == "u32"
	}
	if !strings.HasPrefix(result, "(") {
		return false, false
	}
	fields, rest, ok := abiFields(result)
	if !ok || rest != "" || len(fields) != count {
		return false, false
	}
	for _, field := range fields {
		if field != "u32" {
			return false, false
		}
	}
	return fallible, true
}

// Bind only exported inputs and outputs whose guest representation is known.
func invocation(name, extra, source string) (string, error) {
	source = strings.TrimSpace(source)
	sig := rustFn.FindStringSubmatch(source)
	if !symbolPath.MatchString(name) || sig == nil || !(name == sig[1] || strings.HasSuffix(name, "::"+sig[1])) {
		return "", fmt.Errorf("unknown declaration")
	}
	source = source[len(sig[0]):]
	generic := strings.HasPrefix(source, "<")
	if generic {
		params, rest, ok := abiFields(source)
		if !ok || len(params) != 1 || !abiGeneric.MatchString(params[0]) {
			return "", fmt.Errorf("unknown generic parameters")
		}
		source = rest
	}
	if !strings.HasPrefix(source, "(") {
		return "", fmt.Errorf("unknown declaration")
	}
	params, rest, ok := abiFields(source)
	result, arrow := strings.CutPrefix(rest, "->")
	result, _, body := strings.Cut(result, "{")
	if !ok || !arrow || !body {
		return "", fmt.Errorf("unknown declaration")
	}

	args := make([]string, 0, len(params))
	seen := map[string]bool{}
	usesBridge := false
	for _, field := range params {
		key, typ, _ := strings.Cut(field, ":")
		binding := abiBinding.FindStringSubmatch(strings.TrimSpace(key))
		if binding == nil || seen[binding[1]] {
			return "", fmt.Errorf("unknown argument")
		}
		key, typ = binding[1], strings.TrimSpace(typ)
		seen[key] = true
		arg := ""
		switch {
		case typ == "u32" && (register.MatchString(key) || key == "fs_base"):
			args = append(args, "input."+key)
			continue
		case typ == "u32" && key == "stack":
			args = append(args, "input.esp")
			continue
		case key == "memory" && abiMemory.MatchString(typ), key == "host" && abiHost.MatchString(typ):
			arg = "&mut *h"
		case key == "read" && abiReader.MatchString(typ):
			arg = "|p, w| oxidised::Memory::read(&mut *h, p, w)"
		default:
			return "", fmt.Errorf("unknown argument")
		}
		if !generic || usesBridge {
			return "", fmt.Errorf("unknown argument")
		}
		usesBridge = true
		args = append(args, arg)
	}
	if generic && !usesBridge {
		return "", fmt.Errorf("cannot infer error type")
	}

	// The export lists only the extra results that are present. ESP, when
	// present, is last and contains the value after the recovered RET.
	lhs := "h.cpu.eax"
	count := 1
	if extra != "" {
		outputs := strings.Split(extra, ",")
		seen := map[string]bool{"eax": true}
		for i, r := range outputs {
			if seen[r] || (!register.MatchString(r) && !(r == "esp" && i == len(outputs)-1)) {
				return "", fmt.Errorf("unknown result register")
			}
			seen[r] = true
			lhs += ",h.cpu." + r
		}
		lhs = "(" + lhs + ")"
		count += len(outputs)
	}
	fallible, ok := abiResult(strings.TrimSpace(result), count, generic)
	if !ok {
		return "", fmt.Errorf("unknown return type")
	}
	call := "oxidised::" + name + "(" + strings.Join(args, ",") + ")"
	if fallible {
		call += "?"
	}
	return "let input = *h.cpu; " + lhs + " = " + call + ";", nil
}
