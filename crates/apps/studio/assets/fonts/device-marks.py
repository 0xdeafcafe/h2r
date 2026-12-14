"""Rebuild device-marks.ttf from the three 24-unit Simple Icons SVGs.

Run with fonttools installed and the 11.15.0 icons directory as argv[1].
See THIRD_PARTIES.md for provenance and trademarks.
"""
import hashlib
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path

sources = {
    "apple": "2a1509dccd25e6d2bc7a11a8e52941077e1a48555e192ce638699b9f083c2a7c",
    "meta": "e3e9db62f59dc477e5917687349b8aa9685b841d40300c1afad60ad85075cd2e",
    "xbox": "c5ec61839e921542b3581d9aab7d72b822200975c4b508ea4f9bc02ce4c6f025",
}
size = 2400
glyphs = {".notdef": TTGlyphPen(None).glyph()}
for name, digest in sources.items():
    svg = (Path(sys.argv[1]) / (name + ".svg")).read_bytes()
    if hashlib.sha256(svg).hexdigest() != digest:
        raise ValueError("Unexpected SVG for " + name)
    pen = TTGlyphPen(None)
    transformed = TransformPen(Cu2QuPen(pen, 0.4), (100, 0, 0, -100, 0, size))
    for path in ET.fromstring(svg).iter("{http://www.w3.org/2000/svg}path"):
        parse_path(path.attrib["d"], transformed)
    glyphs[name] = pen.glyph()
font = FontBuilder(size, isTTF=True)
font.setupGlyphOrder(list(glyphs))
font.setupCharacterMap({0xE001+i: name for i, name in enumerate(sources)})
font.setupGlyf(glyphs)
font.setupHorizontalMetrics({k: (size, getattr(g, "xMin", 0)) for k, g in glyphs.items()})
font.setupHorizontalHeader(ascent=size, descent=0)
font.setupNameTable({"familyName": "Studio Device Marks", "styleName": "Regular"})
font.setupOS2(sTypoAscender=size, sTypoDescender=0, usWinAscent=size, usWinDescent=0)
font.setupPost()
font.font.recalcTimestamp = False
font.font["head"].created = font.font["head"].modified = 3786912000
font.save(Path(__file__).with_suffix(".ttf"))
