#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["pillow>=11,<13"]
# ///
"""Render the homepage's two carrier photographs from retail mainmenu.map.

Start h2-editor --serve --map /path/to/mainmenu.map --socket /path/to/studio.sock.
Run scripts/render-menu-carrier.py --socket /path/to/studio.sock from any directory.
Studio writes lossless frames outside the checkout. Only the two processed renders
go in docs/images/web-menu. Requires a working GPU for Studio's model renderer.
"""
import argparse
import json
from pathlib import Path
import socket
import tempfile

from PIL import Image, ImageChops, ImageDraw, ImageOps

ROOT = Path(__file__).resolve().parents[1]
TAG = r"scen:scenarios\objects\covenant\military\capital_ship\capital_ship"
SHOTS = {
    "close": {
        "camera": dict(target=[-154, -8, -9], yaw=-50, pitch=45, distance=94),
        "grade": [
            (0, (2, 3, 10)), (14, (6, 8, 21)), (30, (11, 15, 43)),
            (45, (29, 39, 101)), (58, (57, 75, 179)), (82, (80, 103, 230)),
            (120, (106, 126, 238)), (180, (136, 153, 248)), (255, (190, 204, 255)),
        ],
    },
    "wide": {
        "camera": dict(target=[-44, 0, 0], yaw=67, pitch=-17, distance=337),
        "grade": [
            (0, (9, 14, 37)), (18, (16, 21, 49)), (40, (26, 34, 74)),
            (70, (50, 62, 118)), (120, (77, 94, 164)), (255, (150, 168, 220)),
        ],
    },
}


def render(studio, name, camera, directory):
    path = Path(directory) / f"carrier-{name}.png"
    params = dict(tag=TAG, map="mainmenu", camera=camera, size=[1920, 1080], out=str(path))
    request = dict(jsonrpc="2.0", id=1, method="model.render", params=params)
    with socket.socket(socket.AF_UNIX) as sock:
        sock.settimeout(180)
        sock.connect(str(studio))
        sock.sendall(json.dumps(request).encode() + b"\n")
        reply = json.loads(sock.makefile().readline())
    if "error" in reply:
        raise RuntimeError(reply["error"])
    result = reply["result"]
    if not result["covered"] or not all(not p["untextured"] for p in result["pieces"]):
        raise ValueError(f"Studio produced an empty or untextured {name} shot")
    print(name, result["pieces"])
    return Image.open(path).convert("RGB")


def alpha_mask(frame):
    """Remove the flat Studio background connected to any edge of the image."""
    background = Image.new("RGB", frame.size, frame.getpixel((0, 0)))
    r, g, b = ImageChops.difference(frame, background).split()
    mask = ImageChops.lighter(ImageChops.lighter(r, g), b).point(lambda x: 255 if x else 0)
    padded = ImageOps.expand(mask, border=1, fill=0)
    ImageDraw.floodfill(padded, (0, 0), 128)
    return padded.crop((1, 1, frame.width + 1, frame.height + 1)).point(lambda x: 0 if x == 128 else 255)


def colorize(frame, stops):
    luminance = frame.convert("L", (.21, .72, .07, 0))
    palette = []
    for (low, start), (high, end) in zip(stops, stops[1:]):
        for value in range(low, high):
            t = (value - low) / (high - low)
            palette.extend(round(a + (b - a) * t) for a, b in zip(start, end))
    palette.extend(stops[-1][1])
    luminance.putpalette(palette)
    return luminance.convert("RGB")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--socket", type=Path, required=True)
    args = parser.parse_args()
    output = ROOT / "docs/images/web-menu"
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as directory:
        for name, shot in SHOTS.items():
            frame = render(args.socket, name, shot["camera"], directory)
            photo = colorize(frame, shot["grade"])
            photo.putalpha(alpha_mask(frame))
            if name == "wide":
                crop = photo.getbbox()
                print("Wide crop in the 1920 x 1080 capture:", crop)
                photo = photo.crop(crop)
            photo.save(output / f"carrier-{name}.webp", quality=91, method=6)


if __name__ == "__main__":
    main()
