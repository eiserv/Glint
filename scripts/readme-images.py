"""Creates the pictures of the README: windows and samples in an aurora frame on a transparent background.

    cargo run -p glint-core --example assets
    cargo build --profile quick -p glint-settings
    python scripts/readme-images.py

Requires Pillow and NumPy. The settings run with an own profile, close an open settings window first.
"""

import ctypes
import json
import os
import pathlib
import subprocess
import tempfile
import time
from ctypes import wintypes

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "images"
SETTINGS = ROOT / "target" / "quick" / "glint-settings.exe"
VIOLET, CYAN = (124, 92, 255), (24, 199, 216)
STYLES = ["Silk", "Shutter", "Comet", "Ink", "Mist", "Frame blend", "Echo"]

user32, gdi32 = ctypes.windll.user32, ctypes.windll.gdi32
user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
for function in (user32.FindWindowW, user32.GetWindowDC, gdi32.CreateCompatibleDC, gdi32.CreateCompatibleBitmap):
    function.restype = ctypes.c_void_p
pointer = ctypes.c_void_p


def find_window():
    return user32.FindWindowW("Glint.Settings", None)


def grab(window):
    """Copies a window even if others cover it, so nothing else of the desktop can get into the picture."""
    rect = wintypes.RECT()
    user32.GetWindowRect(pointer(window), ctypes.byref(rect))
    w, h = rect.right - rect.left, rect.bottom - rect.top
    source = user32.GetWindowDC(pointer(window))
    dc = gdi32.CreateCompatibleDC(pointer(source))
    bitmap = gdi32.CreateCompatibleBitmap(pointer(source), w, h)
    gdi32.SelectObject(pointer(dc), pointer(bitmap))
    user32.PrintWindow(pointer(window), pointer(dc), 2)
    info = (ctypes.c_uint32 * 10)(40, w, (-h) & 0xFFFFFFFF, 1 | 32 << 16)
    pixels = ctypes.create_string_buffer(w * h * 4)
    gdi32.GetDIBits(pointer(dc), pointer(bitmap), 0, h, pixels, info, 0)
    gdi32.DeleteObject(pointer(bitmap))
    gdi32.DeleteDC(pointer(dc))
    user32.ReleaseDC(pointer(window), pointer(source))
    # The invisible sizing border is part of the window rectangle.
    return Image.frombuffer("RGB", (w, h), pixels, "raw", "BGRX", 0, 1).crop((8, 1, w - 8, h - 8))


def settings(page, profile, preview=True):
    """Opens a page and keeps the frame in which the preview shows the most movement."""
    if find_window():
        raise SystemExit("Close the settings window first.")
    with tempfile.TemporaryDirectory() as home:
        config = {"profiles": [{"name": "Default", **profile}]}
        pathlib.Path(home, "config.json").write_text(json.dumps(config))
        env = dict(os.environ, GLINT_HOME=home, GLINT_THEME="dark", GLINT_ACCENT="6EA0FF")
        process = subprocess.Popen([SETTINGS, page], env=env)
        while not (window := find_window()):
            time.sleep(0.05)
        time.sleep(1.3)
        best, most = grab(window), -1
        for _ in range(90 if preview else 0):
            image = grab(window)
            area = np.asarray(image.crop((240, 95, 995, 280))).astype(int)
            moving = (abs(area - np.median(area, axis=(0, 1))) > 7).sum()
            if moving > most:
                best, most = image, moving
            time.sleep(0.03)
        user32.PostMessageW(pointer(window), 0x10, 0, 0)
        process.wait(5)
    return best


def frame(image, radius=12, border=2, margin=56):
    """Adds round corners, a gradient border and a soft shadow in the same colors."""
    scale = 4
    w, h = image.width + border * 2, image.height + border * 2
    size = (w + margin * 2, h + margin * 2)

    def rounded(inset):
        mask = Image.new("L", (w * scale, h * scale))
        box = (inset * scale, inset * scale, (w - inset) * scale - 1, (h - inset) * scale - 1)
        ImageDraw.Draw(mask).rounded_rectangle(box, (radius + border - inset) * scale, fill=255)
        return mask.resize((w, h), Image.LANCZOS)

    y, x = np.mgrid[0 : size[1], 0 : size[0]]
    t = np.clip((x / size[0] + y / size[1]) / 2, 0, 1)[..., None]
    aurora = Image.fromarray((np.array(VIOLET) * (1 - t) + np.array(CYAN) * t).astype("uint8"))

    canvas = Image.new("RGBA", size)
    for color, offset, blur, strength in ((None, 10, 22, 0.55), ((8, 12, 30), 14, 14, 0.35)):
        shadow = Image.new("L", size)
        shadow.paste(rounded(0), (margin, margin + offset))
        shadow = shadow.filter(ImageFilter.GaussianBlur(blur)).point(lambda v: int(v * strength))
        layer = aurora.copy() if color is None else Image.new("RGB", size, color)
        layer.putalpha(shadow)
        canvas = Image.alpha_composite(canvas, layer)
    outline = aurora.copy()
    mask = Image.new("L", size)
    mask.paste(rounded(0), (margin, margin))
    outline.putalpha(mask)
    canvas = Image.alpha_composite(canvas, outline)
    content = Image.new("RGBA", size)
    content.paste(image, (margin + border, margin + border))
    mask = Image.new("L", size)
    mask.paste(rounded(border), (margin, margin))
    content.putalpha(mask)
    return Image.alpha_composite(canvas, content)


def styles():
    """All blur styles on a dark card, each with its name."""
    with tempfile.TemporaryDirectory() as folder:
        file = pathlib.Path(folder, "gallery.png")
        command = ["cargo", "run", "-q", "-p", "glint-render", "--example", "gallery", "--", str(file)]
        subprocess.run(command, cwd=ROOT, check=True)
        sheet = Image.open(file).convert("RGB")
    row = sheet.height // len(STYLES)
    dark = sheet.crop((sheet.width // 2, 0, sheet.width, sheet.height))
    card = Image.new("RGB", (760, sheet.height + 24), (0x20,) * 3)
    card.paste(dark, (190, 12))
    draw = ImageDraw.Draw(card)
    font = ImageFont.truetype("seguisb.ttf", 19)
    for i, name in enumerate(STYLES):
        middle = 12 + row * i + row // 2
        draw.text((36, middle), name, font=font, fill=(235, 238, 245), anchor="lm")
        if i:
            draw.line((36, 12 + row * i, 724, 12 + row * i), fill=(0x2E,) * 3)
    return card


def save(image, name):
    image.save(OUT / name, optimize=True)
    print(f"{name}: {image.width} x {image.height}, {(OUT / name).stat().st_size // 1024} KB")


aurora = {"design": "builtin:aurora"}
OUT.mkdir(parents=True, exist_ok=True)
save(frame(settings("motion", {**aurora, "size": 1.25})), "motion.png")
save(frame(settings("cursors", aurora, preview=False)), "cursors.png")
save(frame(settings("text", {**aurora, "caret": {"tint": "accent"}})), "text-cursor.png")
save(frame(styles()), "styles.png")
save(frame(Image.open(ROOT / "assets" / "designs.png").convert("RGB")), "designs.png")
