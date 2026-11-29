#!/usr/bin/env python3
"""Export the retail menu carrier from Studio's open mainmenu.map.

    h2-editor --serve --map /path/to/mainmenu.map --socket /path/to/studio.sock
    python3 play/scripts/carrier.py --socket /path/to/studio.sock /outside/git/carrier

The output directory receives capital-ship.glb and its source textures/shader
descriptions, plus the flares_generic2 sequence images used by cov_flak.
The GLB uses glTF's Y-up coordinates, with the bow toward -X.
The hull uses original colour maps. P8Bump exports are palette indices, so
they stay with the source files. The lift uses the original transparent mesh
and bitmaps; glTF represents the static appearance of the animated shaders.
"""

import argparse
import collections
import json
import math
from pathlib import Path
import socket
import struct

SHIP = r"scenarios\objects\covenant\military\capital_ship\capital_ship"
# Compiled colour-map slots in the five retail shaders (shader.read).
COLOUR_SLOT = {
    "capital_ship_a": 2,
    "capital_ship_b": 2,
    "capital_ship_c": 0,
    "antigrav_effects": 2,
    "antigrav_effects2": 0,
}


def rpc_client(path):
    def call(method, **params):
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
            sock.settimeout(120)
            sock.connect(str(path))
            message = dict(jsonrpc="2.0", id=1, method=method, params=params)
            sock.sendall(json.dumps(message).encode() + b"\n")
            with sock.makefile("rb") as stream:
                reply = json.loads(stream.readline())
        if "error" in reply:
            raise RuntimeError(f"{method}: {reply['error']}")
        return reply["result"]

    return call


def y_up(position):
    x, y, z = position
    return (x, z, -y)


def cross(a, b):
    return (
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    )


def subtract(a, b):
    return tuple(x - y for x, y in zip(a, b))


def triangles(mesh, coordinates):
    """Group triangle corners by material, retaining the UV seams at welded vertices."""
    positions = {vertex["id"]: y_up(vertex["position"]) for vertex in mesh["verts"]}
    uvs = collections.defaultdict(list)
    for corner in coordinates["corners"]:
        uvs[corner["face"]].append(tuple(corner["uv"]))
    groups = collections.defaultdict(list)
    normals = collections.defaultdict(lambda: [0.0, 0.0, 0.0])
    for face in mesh["faces"]:
        polygon = list(zip(face["verts"], uvs[face["id"]], strict=True))
        for index in range(1, len(polygon) - 1):
            triangle = (polygon[0], polygon[index], polygon[index + 1])
            a, b, c = (positions[v] for v, _ in triangle)
            normal = cross(subtract(b, a), subtract(c, a))
            if math.hypot(*normal) < 1e-14:
                continue
            for vertex, _ in triangle:
                for component, value in enumerate(normal):
                    normals[vertex][component] += value
            groups[face["material"]].extend(triangle)
    for slot, corners in groups.items():
        unique = dict.fromkeys(corners)
        indices = {corner: index for index, corner in enumerate(unique)}
        yield slot, [positions[v] for v, _ in unique], [
            tuple(x / math.hypot(*normals[v]) for x in normals[v]) for v, _ in unique
        ], [uv for _, uv in unique], [(indices[c],) for c in corners]


def export_flak(call, output):
    particle = call("tag.read", tag=r"prt3:effects\cinematics\c01_outro\cov_flak")["fields"]
    mask = next(p["bitmap"] for p in particle["parameters"] if p["name"] == "alpha_map_texture")
    bitmap = call("tag.read", tag=mask)
    sequences = bitmap["fields"]["block +0x3c"]
    first = particle["first_sequence"]
    for index, sequence in enumerate(sequences[first:first + particle["sequence_count"]]):
        call("bitmap.export", bitmap=bitmap["id"], image=sequence["first_image"],
             out=str(output / f"cov-flak-{index}.png"))


def export(call, output):
    call("session.methods")
    source = output / "carrier-source"
    source.mkdir(exist_ok=True)
    mode = call("tag.read", tag=f"mode:{SHIP}")
    (source / "mode.json").write_text(json.dumps(mode, indent=2))
    model = mode["fields"]
    sections = {
        permutation["lod5_section"]
        for region in model["regions"]
        for permutation in region["permutations"][:1]
        if permutation["lod5_section"] >= 0
    }
    tag = mode["id"]
    available = call("geometry.list", model=tag)
    targets = [
        row["target"]
        for row in available
        if row["tag"] == tag and int(row["target"].split(":")[-1]) in sections
    ]
    if len(targets) != len(sections) or not targets:
        raise ValueError("Studio could not open the highest-detail render sections")

    primitive_list = []
    nodes = [{"name": "capital_ship", "mesh": 0}]
    # Marker positions are local to the carrier's single root bone.
    (bone,) = model["nodes"]
    root = {
        "name": bone["name"],
        "translation": y_up(bone["translation"]),
        "rotation": (*y_up(bone["orientation"][:3]), bone["orientation"][3]),
        "children": [],
    }
    nodes.append(root)
    nodes[0]["children"] = [1]
    for group in model["marker_groups"]:
        for marker in group["markers"]:
            root["children"].append(len(nodes))
            rotation = marker["rotation"]
            nodes.append(
                {
                    "name": group["name"],
                    "translation": y_up(marker["translation"]),
                    "rotation": (*y_up(rotation[:3]), rotation[3]),
                }
            )
    gltf = {
        "asset": {
            "version": "2.0",
            "generator": "h2r Studio",
            "extras": {"source": "mainmenu.map", "tag": SHIP},
        },
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": nodes,
        "meshes": [{"name": "capital_ship", "primitives": primitive_list}],
        "materials": [],
        "textures": [],
        "images": [],
        "bufferViews": [],
        "accessors": [],
    }
    payload = bytearray()

    def view(data, target=None):
        payload.extend(bytes(-len(payload) % 4))
        result = {"buffer": 0, "byteOffset": len(payload), "byteLength": len(data)}
        if target is not None:
            result["target"] = target
        gltf["bufferViews"].append(result)
        payload.extend(data)
        return len(gltf["bufferViews"]) - 1

    def accessor(rows, kind, bounds=False):
        code, count = {"SCALAR": ("I", 1), "VEC2": ("f", 2), "VEC3": ("f", 3)}[kind]
        data = b"".join(struct.pack("<" + code * count, *row) for row in rows)
        index = kind == "SCALAR"
        result = {
            "bufferView": view(data, 34963 if index else 34962),
            "componentType": 5125 if index else 5126,
            "count": len(rows),
            "type": kind,
        }
        if bounds:
            result.update(
                min=list(map(min, zip(*rows))), max=list(map(max, zip(*rows)))
            )
        gltf["accessors"].append(result)
        return len(gltf["accessors"]) - 1

    exports = {}
    for ref in model["materials"]:
        shader = call("shader.read", tag=ref["shader"])
        name = ref["shader"].split("\\")[-1]
        (source / f"{name}-shader.json").write_text(json.dumps(shader, indent=2))
        slot = shader["bitmaps"][COLOUR_SLOT[name]]
        diffuse = slot["bitmap"]
        for bitmap in shader["bitmaps"]:
            reference = bitmap["bitmap"]
            if (
                not reference
                or reference in exports
                or not reference.startswith(
                    "bitm:" + SHIP.rsplit("\\", 1)[0] + "\\bitmaps"
                )
            ):
                continue
            filename = source / (reference.split("\\")[-1] + ".png")
            call(
                "bitmap.export",
                bitmap=reference.removeprefix("bitm:"),
                image=bitmap["image"],
                out=str(filename),
            )
            exports[reference] = filename
        texture_name = exports[diffuse].name
        image_index = next(
            (i for i, v in enumerate(gltf["images"]) if v["name"] == texture_name), None
        )
        if image_index is None:
            image_index = len(gltf["images"])
            gltf["images"].append(
                {
                    "name": texture_name,
                    "mimeType": "image/png",
                    "bufferView": view(exports[diffuse].read_bytes()),
                }
            )
            gltf["textures"].append({"source": image_index})
        texture = {"index": image_index}
        material = {
            "name": name,
            "doubleSided": True,
            "pbrMetallicRoughness": {
                "baseColorTexture": texture,
                "metallicFactor": 0,
                "roughnessFactor": 0.75,
            },
        }
        if name.startswith("antigrav"):
            material.update(
                alphaMode="BLEND", emissiveTexture=texture, emissiveFactor=[0.5] * 3
            )
        gltf["materials"].append(material)

    for target in targets:
        call("geometry.open", target=target)
        try:
            mesh = call("geometry.read", target=target)
            call("mesh.mode", target=target, mode="face")
            call("mesh.select", target=target, all=True)
            uv = call("mesh.uv.get", target=target)
        finally:
            call("geometry.close", target=target)
        for material, pos, normal, coords, indices in triangles(mesh, uv):
            attributes = {
                "POSITION": accessor(pos, "VEC3", True),
                "NORMAL": accessor(normal, "VEC3"),
                "TEXCOORD_0": accessor(coords, "VEC2"),
            }
            primitive_list.append(
                {
                    "material": material,
                    "attributes": attributes,
                    "indices": accessor(indices, "SCALAR"),
                }
            )
    payload.extend(bytes(-len(payload) % 4))
    gltf["buffers"] = [{"byteLength": len(payload)}]
    header = json.dumps(gltf, separators=(",", ":")).encode()
    header += b" " * (-len(header) % 4)
    glb = output / "capital-ship.glb"
    glb.write_bytes(
        struct.pack("<4sII", b"glTF", 2, 28 + len(header) + len(payload))
        + struct.pack("<I4s", len(header), b"JSON")
        + header
        + struct.pack("<I4s", len(payload), b"BIN\0")
        + payload
    )
    export_flak(call, output)
    print(glb)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--socket", type=Path, required=True)
    parser.add_argument(
        "output",
        type=Path,
        help="directory for the GLB and source textures, outside Git",
    )
    args = parser.parse_args()
    output = args.output.resolve()
    if any((folder / ".git").exists() for folder in (output, *output.parents)):
        parser.error("choose an output directory outside Git for local disc assets")
    output.mkdir(parents=True, exist_ok=True)
    export(rpc_client(args.socket), output)
