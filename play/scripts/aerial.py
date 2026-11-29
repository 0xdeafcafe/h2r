# /// script
# requires-python = ">=3.10"
# dependencies = ["pillow"]
# ///
"""Refresh the 4.2 km Amsterdam orthophoto with uv run play/scripts/aerial.py."""
from concurrent.futures import ThreadPoolExecutor
from io import BytesIO
from pathlib import Path
from urllib.parse import urlencode
from urllib.request import urlopen

from PIL import Image

SOURCE = "https://service.pdok.nl/hwh/luchtfotorgb/wms/v1_0"
WEST, SOUTH, EAST, NORTH = 4.86177, 52.35423, 4.92343, 52.39197
TILE = 2048  # Each response stays below PDOK's 2500-pixel WMS limit.


def quadrant(offset):
    x, y = offset
    dx, dy = (EAST - WEST) / 2, (NORTH - SOUTH) / 2
    bbox = (WEST + dx * x, NORTH - dy * (y + 1), WEST + dx * (x + 1), NORTH - dy * y)
    params = dict(service="WMS", version="1.1.1", request="GetMap", layers="2025_ortho25",
                  styles="", srs="EPSG:4326", width=TILE, height=TILE, format="image/jpeg",
                  bbox=",".join(str(v) for v in bbox))
    with urlopen(SOURCE + "?" + urlencode(params), timeout=120) as response:
        tile = Image.open(BytesIO(response.read())).convert("L")
    if tile.size != (TILE, TILE):
        raise ValueError(f"Unexpected PDOK image size {tile.size}")
    return tile, (x * TILE, y * TILE)


if __name__ == "__main__":
    aerial = Image.new("L", (TILE * 2, TILE * 2))
    with ThreadPoolExecutor(max_workers=4) as pool:
        for tile, point in pool.map(quadrant, [(0, 0), (1, 0), (0, 1), (1, 1)]):
            aerial.paste(tile, point)
    # 1.37 metres per texel across the centre, in one luminance texture.
    aerial = aerial.resize((3072, 3072), Image.Resampling.LANCZOS)
    aerial.save(Path(__file__).resolve().parents[1] / "public/amsterdam-ortho.webp",
                "WEBP", quality=69, method=6)
