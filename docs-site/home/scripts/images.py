"""Pack the photo atlas and export the page's pictures. Run: python scripts/images.py

Reads the full-size photos from originals/, which is not in git.
"""
from pathlib import Path

from PIL import Image, ImageOps

ROOT = Path(__file__).resolve().parents[1]
ORIGINALS = ROOT / "originals"
EARLIER = ROOT.parent / "landing" / "img"
OUT = ROOT / "public" / "img"

# The same order as CAST in src/story/photos.js.
CAST = [
    "meera-jalebi", "meera-mehndi", "kabir-dhol", "kabir-asleep", "riya-dawn", "riya-shades", "trio",
    "dance", "hug", "toast", "waltz", "sparkler", "couple",
]
CROWD_SHEETS = ["crowd-one", "crowd-two", "crowd-three"]
SELFIES = ["meera", "kabir", "riya"]
SCENES = ["home", "walk"]
# Cell size and quality. The page starts on the preview, then swaps in the sheet that fits the screen.
ATLASES = {"preview": ((144, 192), 35), "small": ((240, 320), 50), "large": ((384, 512), 50)}
ATLAS_GRID = (8, 4)
SHEET_GRID = (3, 2)
SHEET_RULE = 9  # pixels trimmed so the white lines between photos never show


def load(name):
    for path in (ORIGINALS / f"{name}.jpg", EARLIER / f"{name}.webp"):
        if path.exists():
            return Image.open(path).convert("RGB")
    raise SystemExit(f"Missing photo: {name}")


def save(image, name, quality=80):
    image.save(OUT / f"{name}.webp", quality=quality, method=6)


def split_sheet(sheet):
    columns, rows = SHEET_GRID
    width, height = sheet.width / columns, sheet.height / rows
    for row in range(rows):
        for column in range(columns):
            left, top = column * width, row * height
            edges = (left + SHEET_RULE, top + SHEET_RULE, left + width - SHEET_RULE, top + height - SHEET_RULE)
            yield sheet.crop(tuple(round(edge) for edge in edges))


def pack_atlas(photos, cell):
    columns, rows = ATLAS_GRID
    width, height = cell
    atlas = Image.new("RGB", (width * columns, height * rows), "#39252e")
    for i, photo in enumerate(photos):
        row, column = divmod(i, columns)
        atlas.paste(ImageOps.fit(photo, cell, Image.LANCZOS, centering=(0.5, 0.4)), (column * width, row * height))
    return atlas


def main():
    cast = {name: load(name) for name in CAST}
    crowd = [photo for name in CROWD_SHEETS for photo in split_sheet(load(name))]
    for label, (cell, quality) in ATLASES.items():
        pack_atlas([*cast.values(), *crowd], cell).save(OUT / f"atlas-{label}.avif", quality=quality, speed=2)
    for name, photo in cast.items():
        save(ImageOps.fit(photo, (540, 720), Image.LANCZOS), name)
    for name in SELFIES:
        save(load(name), name, quality=88)
    for name in SCENES:
        photo = load(name)
        save(photo, name, quality=84)
        save(photo.resize((760, round(760 * photo.height / photo.width)), Image.LANCZOS), f"{name}-small")


if __name__ == "__main__":
    main()
