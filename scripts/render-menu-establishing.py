#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["playwright", "pillow"]
# ///
"""Capture the establishing frame from a running play/ preview in installed Chrome."""
import argparse
from io import BytesIO
from pathlib import Path

from PIL import Image
from playwright.sync_api import sync_playwright

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("url", help="URL of the local play/ preview")
args = parser.parse_args()
with sync_playwright() as driver:
    browser = driver.chromium.launch(channel="chrome")
    for name, width, height in [("centraal", 1280, 720), ("centraal-portrait", 390, 844)]:
        page = browser.new_page(viewport={"width": width, "height": height}, reduced_motion="reduce")
        page.goto(args.url)
        page.locator("canvas.ready").wait_for()
        page.add_style_tag(content="""
            .land > :not(canvas) { visibility: hidden !important; }
            .land-city { filter: none; }
        """)
        # Capture the opaque live canvas, independent of the still beneath it.
        page.locator("canvas").evaluate("el => el.getAnimations().map(a => a.finish())")
        page.evaluate("() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))")
        frame = Image.open(BytesIO(page.screenshot()))
        frame.save(Path(__file__).resolve().parents[1] / f"docs/images/web-menu/{name}.webp",
                   format="WEBP", quality=79, method=6)
        page.close()
    browser.close()
