#!/usr/bin/env python3
"""Makes a demo set of 'disks' for Catalogger's screenshots: synthetic
landscape pictures (drawn here, so free of any licence), documents, music
and code, with a few pictures copied across disks as identical files."""
import os, random, shutil, sys
from PIL import Image, ImageDraw, ImageFilter

out = sys.argv[1]
W, H = 3000, 2000

PALETTES = [  # sky top, sky bottom, sun, far hills, near hills, sea
    ((24, 40, 92), (250, 150, 90), (255, 220, 150), (90, 60, 110), (40, 30, 60), (60, 70, 120)),
    ((40, 110, 190), (170, 215, 240), (255, 250, 220), (90, 140, 120), (40, 90, 60), (30, 120, 160)),
    ((70, 30, 90), (240, 110, 80), (255, 200, 120), (120, 50, 80), (60, 20, 50), (110, 50, 90)),
    ((15, 25, 60), (70, 90, 160), (240, 240, 255), (40, 50, 90), (20, 25, 50), (30, 40, 80)),
    ((90, 160, 220), (230, 240, 250), (255, 255, 240), (130, 160, 180), (70, 110, 90), (60, 150, 170)),
    ((200, 90, 50), (250, 200, 120), (255, 240, 200), (150, 80, 60), (80, 40, 30), (170, 100, 80)),
]


def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))


def ridge(rng, base, rough, n=60):
    pts, y = [], base
    for i in range(n + 1):
        y += rng.uniform(-rough, rough)
        y = min(max(y, base - rough * 4), base + rough * 4)
        pts.append((i * W / n, y))
    return pts


def picture(path, seed, sea):
    rng = random.Random(seed)
    sky_t, sky_b, sun, far, near, water = PALETTES[seed % len(PALETTES)]
    img = Image.new("RGB", (W, H))
    d = ImageDraw.Draw(img)
    horizon = int(H * rng.uniform(0.55, 0.68))
    for y in range(horizon):
        d.line([(0, y), (W, y)], fill=lerp(sky_t, sky_b, y / horizon))
    sx, sy, r = rng.uniform(0.2, 0.8) * W, horizon * rng.uniform(0.45, 0.9), rng.uniform(90, 170)
    glow = Image.new("RGB", (W, H), sun)
    mask = Image.new("L", (W, H), 0)
    ImageDraw.Draw(mask).ellipse([sx - r * 3, sy - r * 3, sx + r * 3, sy + r * 3], fill=90)
    img = Image.composite(glow, img, mask.filter(ImageFilter.GaussianBlur(r * 1.5)))
    d = ImageDraw.Draw(img)
    d.ellipse([sx - r, sy - r, sx + r, sy + r], fill=sun)
    if sea:
        for y in range(horizon, H):
            t = (y - horizon) / (H - horizon)
            d.line([(0, y), (W, y)], fill=lerp(lerp(water, sky_b, 0.35), water, t))
        for _ in range(140):  # glints under the sun
            y = rng.uniform(horizon, H)
            w = rng.uniform(20, 140) * (1 - (y - horizon) / H)
            x = sx + rng.gauss(0, 60 + (y - horizon) * 0.3)
            d.line([(x - w, y), (x + w, y)], fill=lerp(sun, water, 0.3), width=3)
        hill = ridge(rng, horizon - 60, 18)
        d.polygon(hill + [(W, horizon), (0, horizon)], fill=far)
        sand = ridge(rng, H * 0.9, 10)
        d.polygon(sand + [(W, H), (0, H)], fill=lerp(near, (230, 200, 150), 0.55))
    else:
        for k, col in enumerate((far, lerp(far, near, 0.5), near)):
            base = horizon + k * (H - horizon) * 0.33 - 80
            pts = ridge(rng, base, 30 + k * 10)
            d.polygon(pts + [(W, H), (0, H)], fill=col)
    img = img.filter(ImageFilter.GaussianBlur(1.2))
    grain = Image.effect_noise((W, H), 22).convert("RGB")
    img = Image.blend(img, grain, 0.09)
    img.save(path, quality=97)


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(os.path.basename(path) + "\n" + text)


photos = os.path.join(out, "Photos 2024")
seed = 1
for folder, count, sea, first in (("Bali", 12, True, 4101), ("Lombok", 8, True, 4301), ("Flores", 6, False, 4501), ("Family", 6, False, 4701)):
    os.makedirs(os.path.join(photos, folder), exist_ok=True)
    for i in range(count):
        picture(os.path.join(photos, folder, f"DSC_{first + i}.jpg"), seed, sea and i % 4 != 3)
        seed += 1

archive = os.path.join(out, "Archive HDD")
backup = os.path.join(archive, "Photo Backups", "Bali 2024")
os.makedirs(backup, exist_ok=True)
for n in (4101, 4102, 4105, 4108):
    shutil.copy2(os.path.join(photos, "Bali", f"DSC_{n}.jpg"), backup)
os.makedirs(os.path.join(archive, "Photo Backups", "Flores"), exist_ok=True)
for n in (4501, 4503):
    shutil.copy2(os.path.join(photos, "Flores", f"DSC_{n}.jpg"), os.path.join(archive, "Photo Backups", "Flores"))
for name in ("Invoice 2024-03.pdf", "Tax return 2023.pdf", "Lease agreement.odt", "Travel plan.md", "Passport scan.pdf"):
    write(os.path.join(archive, "Documents", name), "demo\n" * 200)
for i, name in enumerate(("01 Morning Tide.flac", "02 Harbour Lights.flac", "03 Slow Monsoon.flac", "04 Dry Season.flac")):
    write(os.path.join(archive, "Music", "Sea Records - Coastlines", name), "demo\n" * (400 + i * 50))

work = os.path.join(out, "Work SSD")
for name in ("README.md", "Cargo.toml", "src/main.rs", "src/db.rs", "src/scanner.rs", "docs/STATUS.md"):
    write(os.path.join(work, "Projects", "catalog-app", name), "// demo\n" * 80)
os.makedirs(os.path.join(work, "Designs"), exist_ok=True)
for i in range(4):
    picture(os.path.join(work, "Designs", f"poster-{i + 1}.jpg"), 40 + i, i % 2 == 0)
print("done")
