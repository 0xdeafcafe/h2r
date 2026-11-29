# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy", "pillow", "scipy"]
# ///
"""Bake Centraal's four platform roofs from PDOK AHN4 lidar and 2025 orthophotography.
Run: uv run play/scripts/centraal.py. Both sources are available as open data (CC0).
"""
import io
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
from urllib.parse import urlencode
from urllib.request import urlopen

import numpy as np
from PIL import Image
from scipy.ndimage import map_coordinates, percentile_filter

# RD New (EPSG:28992), metres. Digitised edges and shed ends in the orthophoto.
NW = np.array([121741.0, 488205.0])
ALONG = np.array([0.862, -0.507])
ACROSS = np.array([-0.507, -0.862])
SHEDS = [(0, 360, 0, 54), (-2, 355, 54, 90), (-2, 355, 90, 109), (55, 355, 109, 156)]
BBOX = (121527, 487812, 122187, 488252)
CACHE = Path(os.environ.get("TMPDIR", tempfile.gettempdir())) / "h2r-centraal"
CACHE.mkdir(exist_ok=True)


def fetch(name, base, params):
    path = CACHE / name
    if not path.exists():
        with urlopen(base + "?" + urlencode(params), timeout=60) as reply:
            path.write_bytes(reply.read())
    return Image.open(path)


def make_asset():
    common = dict(crs="EPSG:28992", bbox=",".join(map(str, BBOX)))
    height = fetch(
        "ahn4.tif",
        "https://service.pdok.nl/rws/ahn/wcs/v1_0",
        dict(
            **common,
            service="WCS",
            version="1.0.0",
            request="GetCoverage",
            coverage="dsm_05m",
            resx=1,
            resy=1,
            format="GEOTIFF"
        ),
    )
    aerial = fetch(
        "photo.jpg",
        "https://service.pdok.nl/hwh/luchtfotorgb/wms/v1_0",
        dict(
            service="WMS",
            version="1.1.1",
            request="GetMap",
            layers="2025_ortho25",
            styles="",
            srs=common["crs"],
            bbox=common["bbox"],
            width=1320,
            height=880,
            format="image/jpeg",
        ),
    )
    surface = np.array(height)
    assert surface.shape == (440, 660) and aerial.size == (1320, 880)
    surface = np.where(np.isfinite(surface) & (surface < 100), surface, 0)
    # At the glass strips lidar also returns points from the platforms below.
    # Take the upper envelope along the length of each shed at each cross-section.
    positions, uv, indices = [], [], []
    for s0, s1, t0, t1 in SHEDS:
        start = len(positions)
        along = np.linspace(s0, s1, round((s1 - s0) / 5) + 1)
        across = np.linspace(t0, t1, round((t1 - t0) / 2) + 1)
        s, t = np.meshgrid(along, across, indexing="ij")
        xy = NW + s[..., None] * ALONG + t[..., None] * ACROSS
        col = xy[..., 0] - BBOX[0]
        row = BBOX[3] - xy[..., 1]
        heights = map_coordinates(surface, [row - 0.5, col - 0.5], order=1)
        heights = percentile_filter(heights, 85, size=(11, 1), mode="nearest")
        for i in range(len(along)):
            for j in range(len(across)):
                positions.append((s[i, j], heights[i, j], t[i, j]))
                uv.append(((s[i, j] + 2) / 362, t[i, j] / 156))
                if i + 1 < len(along) and j + 1 < len(across):
                    a = start + i * len(across) + j
                    b = a + len(across)
                    indices.extend([a, a + 1, b, a + 1, b + 1, b])
    # Preserve the bus canopy's photographed AMSTERDAM glazing. Its amber
    # letters and neutral glass translate into distinct values in moonlight.
    # Rectify before grading so only the glass north of the first gutter
    # uses the amber-vs-green separation visible in the 2025 photograph.
    image = aerial.transform(
        (724, 312),
        Image.Transform.AFFINE,
        (
            ALONG[0],
            ACROSS[0],
            2 * (NW[0] - 2 * ALONG[0] - BBOX[0]),
            -ALONG[1],
            -ACROSS[1],
            2 * (BBOX[3] - NW[1] + 2 * ALONG[1]),
        ),
        resample=Image.Resampling.BICUBIC,
    )

    rgb = np.asarray(image, dtype=float) / 255
    luminance = rgb @ [0.27, 0.54, 0.19]
    value = 0.22 + 1.35 * luminance
    copper = np.clip((rgb[:87, :, 0] - rgb[:87, :, 1] + 0.063) * 30, 0, 1)
    value[:87] += 0.08 - 0.22 * copper
    photo = Image.fromarray((np.clip(value, 0, 1) * 255).astype(np.uint8))
    tex = io.BytesIO()
    photo.save(tex, "JPEG", quality=86, optimize=True)
    binary = bytearray()
    views = []

    def view(data, target=None):
        binary.extend(bytes(-len(binary) % 4))
        v = dict(buffer=0, byteOffset=len(binary), byteLength=len(data))
        binary.extend(data)
        if target:
            v["target"] = target
        views.append(v)
        return len(views) - 1

    xyz = np.asarray(positions, dtype="<f4")
    attrs = [
        dict(
            bufferView=view(xyz.tobytes(), 34962),
            componentType=5126,
            count=len(xyz),
            type="VEC3",
            min=xyz.min(0).tolist(),
            max=xyz.max(0).tolist(),
        ),
        dict(
            bufferView=view(np.asarray(uv, dtype="<f4").tobytes(), 34962),
            componentType=5126,
            count=len(uv),
            type="VEC2",
        ),
        dict(
            bufferView=view(np.asarray(indices, dtype="<u2").tobytes(), 34963),
            componentType=5123,
            count=len(indices),
            type="SCALAR",
        ),
    ]
    doc = dict(
        asset=dict(
            version="2.0", copyright="AHN4 DSM and PDOK 2025 orthophotography, CC0"
        ),
        scene=0,
        scenes=[dict(nodes=[0])],
        nodes=[dict(mesh=0, name="Amsterdam Centraal platform roofs")],
        meshes=[
            dict(
                primitives=[
                    dict(
                        attributes=dict(POSITION=0, TEXCOORD_0=1), indices=2, material=0
                    )
                ]
            )
        ],
        materials=[
            dict(
                doubleSided=True,
                pbrMetallicRoughness=dict(
                    baseColorTexture=dict(index=0),
                    metallicFactor=0,
                    roughnessFactor=0.65,
                ),
            )
        ],
        textures=[dict(source=0)],
        images=[dict(bufferView=view(tex.getvalue()), mimeType="image/jpeg")],
        bufferViews=views,
        accessors=attrs,
    )
    binary.extend(bytes(-len(binary) % 4))
    doc["buffers"] = [dict(byteLength=len(binary))]
    header = json.dumps(doc, separators=(",", ":")).encode()
    header += b" " * (-len(header) % 4)
    glb = (
        struct.pack("<4sII", b"glTF", 2, 28 + len(header) + len(binary))
        + struct.pack("<I4s", len(header), b"JSON")
        + header
        + struct.pack("<I4s", len(binary), b"BIN\0")
        + binary
    )
    original = CACHE / "source.glb"
    original.write_bytes(glb)
    out = Path(__file__).resolve().parents[1] / "public" / "centraal-roofs.glb"
    subprocess.run(
        [
            "npx",
            "--yes",
            "gltfpack@1.3.0",
            "-i",
            str(original),
            "-o",
            str(out),
            "-cc",
            "-ce",
            "ext",
            "-gn",
            "70",
            "-vp",
            "15",
        ],
        check=True,
    )


if __name__ == "__main__":
    make_asset()
