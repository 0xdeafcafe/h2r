#!/usr/bin/env python3
"""Turns one Assembly retail Halo 3 plugin (XML) into a h3-map definition file
(crates/games/h3-map/src/defs/<group>.txt, format in docs/games/h3/tags.md).

    python3 -I scripts/h3-plugin-to-def.py <Plugins/Halo3/chdt.xml> <group> <label> > chdt.txt

Names and layouts only; descriptions are not carried over. Fields the plugin
calls Unknown are left to the parser's raw spans. A name used twice in a
struct takes the plugin's section comment (`<comment title="Active" />`)
in front of it, then a number.
"""
import re
import sys
import xml.etree.ElementTree as ET

TYPES = {
    "int8": "i8", "uint8": "u8", "int16": "i16", "uint16": "u16", "int32": "i32",
    "uint32": "u32", "float32": "f32", "degree": "degree", "stringid": "stringid",
    "color32": "color32", "point2": "point2", "rangef": "rangef", "tagref": "tagref",
    "vector3": "vector3", "point3": "point3", "degree2": "degree2", "degree3": "degree3",
    "vector2": "vector2", "vector4": "vector4", "colorf": "colorf", "ranged": "ranged",
    "plane2": "plane2", "plane3": "plane3", "quaternion": "vector4", "rect16": "rect16",
    "range16": "range16", "point16": "point16", "datum": "datum",
}


def snake(s):
    s = re.sub(r"[^0-9a-zA-Z]+", "_", s.strip().lower()).strip("_")
    if not s:
        s = "unnamed"
    return "f_" + s if s[0].isdigit() else s


def num(s):
    return int(s, 16) if s.lower().startswith("0x") else int(s)


def emit(struct, depth, out):
    seen = {}
    ctx = ""
    rows = []
    for el in struct:
        tag = el.tag.lower()
        if tag == "comment":
            # A self-closing comment is a section marker.
            if el.get("title") and not (el.text or "").strip():
                ctx = snake(el.get("title"))
            continue
        if "offset" not in el.attrib:
            continue
        name = snake(el.get("name", ""))
        if name == "unknown" or name.startswith("unknown_"):
            continue
        base = name
        if base in seen and ctx:
            base = f"{ctx}_{base}"
        n, k = base, 2
        while n in seen:
            n, k = f"{base}_{k}", k + 1
        seen[n] = True
        rows.append((num(el.get("offset")), el, tag, n))
    rows.sort(key=lambda r: r[0])
    pad = "  " * depth
    for off, el, tag, name in rows:
        if tag == "tagblock":
            out.append(f"{pad}{off:#x} block {name} {num(el.get('elementSize')):#x}")
            emit(el, depth + 1, out)
        elif tag.startswith(("enum", "flags")):
            names, kept = set(), []
            for o in el:
                t = o.tag.lower()
                if t == "option":
                    v, nm = num(o.get("value")), snake(o.get("name"))
                elif t == "bit":
                    v, nm = num(o.get("index")), snake(o.get("name"))
                else:
                    continue
                base, k = nm, 2
                while nm in names:
                    nm, k = f"{base}_{k}", k + 1
                names.add(nm)
                kept.append(f"{v}={nm}")
            out.append(f"{pad}{off:#x} {tag} {name} " + " ".join(kept))
        elif tag == "dataref":
            out.append(f"{pad}{off:#x} dataref {name}")
        elif tag in ("undefined", "tagdata"):
            continue
        elif tag in TYPES:
            out.append(f"{pad}{off:#x} {TYPES[tag]} {name}")
        else:
            sys.exit(f"unhandled element <{tag}> {el.get('name')}")


def main():
    path, group, label = sys.argv[1:4]
    root = ET.parse(path).getroot()
    code = group.replace(" ", "_")
    out = [
        f"# {label}: Halo 3 (Xbox 360) tag layout, big-endian. Offsets are bytes into the element.",
        "# Names and layout from Assembly's retail Halo 3 plugin, proven on retail maps (docs/games/h3/tags.md);",
        "# made by scripts/h3-plugin-to-def.py. Bytes no field names are raw spans.",
        f"group {code} {num(root.get('baseSize')):#x} {label}",
    ]
    emit(root, 1, out)
    print("\n".join(out))


main()
