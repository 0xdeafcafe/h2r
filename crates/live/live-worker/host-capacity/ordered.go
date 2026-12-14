package main

import (
	"bytes"
	"fmt"
	"math"
	"os"
	"strconv"
	"strings"

	"github.com/pelletier/go-toml/v2/unstable"
)

// Obj is a TOML table that keeps its keys in file order, as the JSON written
// for Wrangler does.
type Obj struct {
	keys []string
	vals map[string]any
}

func newObj() *Obj { return &Obj{vals: map[string]any{}} }

func (o *Obj) Get(key string) (any, bool) {
	v, ok := o.vals[key]
	return v, ok
}

func (o *Obj) Set(key string, value any) {
	if _, ok := o.vals[key]; !ok {
		o.keys = append(o.keys, key)
	}
	o.vals[key] = value
}

func (o *Obj) Delete(key string) {
	if _, ok := o.vals[key]; !ok {
		return
	}
	delete(o.vals, key)
	for i, k := range o.keys {
		if k == key {
			o.keys = append(o.keys[:i:i], o.keys[i+1:]...)
			break
		}
	}
}

func keyParts(n *unstable.Node) []string {
	var parts []string
	for it := n.Key(); it.Next(); {
		parts = append(parts, string(it.Node().Data))
	}
	return parts
}

// descend returns the table at `key` inside o, creating it; an array of
// tables resolves to its last element.
func descend(o *Obj, key string) (*Obj, error) {
	switch v := o.vals[key].(type) {
	case nil:
		child := newObj()
		o.Set(key, child)
		return child, nil
	case *Obj:
		return v, nil
	case []any:
		if len(v) > 0 {
			if last, ok := v[len(v)-1].(*Obj); ok {
				return last, nil
			}
		}
	}
	return nil, fmt.Errorf("key %q is not a table", key)
}

func convert(n *unstable.Node) (any, error) {
	switch n.Kind {
	case unstable.String:
		return string(n.Data), nil
	case unstable.Bool:
		return string(n.Data) == "true", nil
	case unstable.Integer:
		i, err := strconv.ParseInt(strings.ReplaceAll(string(n.Data), "_", ""), 0, 64)
		return i, err
	case unstable.Float:
		f, err := strconv.ParseFloat(strings.ReplaceAll(string(n.Data), "_", ""), 64)
		return f, err
	case unstable.Array:
		out := []any{}
		for it := n.Children(); it.Next(); {
			v, err := convert(it.Node())
			if err != nil {
				return nil, err
			}
			out = append(out, v)
		}
		return out, nil
	case unstable.InlineTable:
		obj := newObj()
		for it := n.Children(); it.Next(); {
			if err := assign(obj, it.Node()); err != nil {
				return nil, err
			}
		}
		return obj, nil
	}
	return nil, fmt.Errorf("unsupported TOML value (%s)", n.Kind)
}

func assign(table *Obj, kvNode *unstable.Node) error {
	parts := keyParts(kvNode)
	for _, p := range parts[:len(parts)-1] {
		var err error
		if table, err = descend(table, p); err != nil {
			return err
		}
	}
	value, err := convert(kvNode.Value())
	if err != nil {
		return err
	}
	table.Set(parts[len(parts)-1], value)
	return nil
}

// parseOrdered reads a TOML document into ordered tables.
func parseOrdered(path string) (*Obj, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	var p unstable.Parser
	p.Reset(bytes.Clone(data))
	root := newObj()
	current := root
	for p.NextExpression() {
		e := p.Expression()
		switch e.Kind {
		case unstable.Table:
			current = root
			for _, part := range keyParts(e) {
				if current, err = descend(current, part); err != nil {
					return nil, err
				}
			}
		case unstable.ArrayTable:
			parts := keyParts(e)
			parent := root
			for _, part := range parts[:len(parts)-1] {
				if parent, err = descend(parent, part); err != nil {
					return nil, err
				}
			}
			last := parts[len(parts)-1]
			list, _ := parent.vals[last].([]any)
			current = newObj()
			parent.Set(last, append(list, current))
		case unstable.KeyValue:
			if err := assign(current, e); err != nil {
				return nil, err
			}
		}
	}
	if err := p.Error(); err != nil {
		return nil, err
	}
	return root, nil
}

// writeJSON writes v as Python's json.dumps does: ASCII only; compact with
// ", " and ": " when indent is negative, else indented with "," and ": ".
func writeJSON(b *strings.Builder, v any, indent, level int) {
	switch v := v.(type) {
	case string:
		b.WriteString(jsonString(v))
	case bool:
		b.WriteString(strconv.FormatBool(v))
	case int64:
		b.WriteString(strconv.FormatInt(v, 10))
	case int:
		b.WriteString(strconv.Itoa(v))
	case float64:
		switch {
		case math.IsInf(v, 1):
			b.WriteString("Infinity")
		case math.IsInf(v, -1):
			b.WriteString("-Infinity")
		case math.IsNaN(v):
			b.WriteString("NaN")
		case v == math.Trunc(v) && math.Abs(v) < 1e16:
			b.WriteString(strconv.FormatFloat(v, 'f', 1, 64))
		default:
			b.WriteString(strconv.FormatFloat(v, 'g', -1, 64))
		}
	case []any:
		if len(v) == 0 {
			b.WriteString("[]")
			return
		}
		b.WriteString("[")
		for i, item := range v {
			separator(b, i, indent, level+1)
			writeJSON(b, item, indent, level+1)
		}
		closing(b, indent, level)
		b.WriteString("]")
	case *Obj:
		if len(v.keys) == 0 {
			b.WriteString("{}")
			return
		}
		b.WriteString("{")
		for i, k := range v.keys {
			separator(b, i, indent, level+1)
			b.WriteString(jsonString(k) + ": ")
			writeJSON(b, v.vals[k], indent, level+1)
		}
		closing(b, indent, level)
		b.WriteString("}")
	default:
		panic(fmt.Sprintf("writeJSON: unsupported %T", v))
	}
}

func separator(b *strings.Builder, i, indent, level int) {
	if indent < 0 {
		if i > 0 {
			b.WriteString(", ")
		}
		return
	}
	if i > 0 {
		b.WriteString(",")
	}
	b.WriteString("\n" + strings.Repeat(" ", indent*level))
}

func closing(b *strings.Builder, indent, level int) {
	if indent >= 0 {
		b.WriteString("\n" + strings.Repeat(" ", indent*level))
	}
}

func jsonString(s string) string {
	var b strings.Builder
	b.WriteByte('"')
	for _, r := range s {
		switch {
		case r == '"':
			b.WriteString(`\"`)
		case r == '\\':
			b.WriteString(`\\`)
		case r == '\n':
			b.WriteString(`\n`)
		case r == '\r':
			b.WriteString(`\r`)
		case r == '\t':
			b.WriteString(`\t`)
		case r == '\b':
			b.WriteString(`\b`)
		case r == '\f':
			b.WriteString(`\f`)
		case r < 0x20:
			fmt.Fprintf(&b, `\u%04x`, r)
		case r <= 0x7f:
			b.WriteRune(r)
		case r > 0xFFFF:
			r -= 0x10000
			fmt.Fprintf(&b, `\u%04x\u%04x`, 0xd800+(r>>10), 0xdc00+(r&0x3ff))
		default:
			fmt.Fprintf(&b, `\u%04x`, r)
		}
	}
	b.WriteByte('"')
	return b.String()
}
