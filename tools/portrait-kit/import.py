# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy", "pillow", "scipy"]
# ///
"""Turn a base picture and its edits into the layers of a live portrait.

    uv run tools/portrait-kit/import.py <raw folder> <ship name>     # e.g. raw/nagato nagato
    uv run tools/portrait-kit/import.py <raw folder> _fx             # the shared effect sprites

For a ship: base.png is cut out of its flat background; every other picture is aligned on it and only what differs
is kept, feathered, as a transparent layer of the same size. rig.json lists the layers and where the eyes and mouth
are (found from the layers themselves). See PROMPTS.md.
"""
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image
from scipy import ndimage

SHOTS = ["eyes_half", "eyes_closed", "eyes_smile", "eyes_left", "eyes_right", "eyes_up",
         "mouth_half", "mouth_open", "mouth_smile", "brows_worried", "brows_focus", "blush"]
SIZE = 512  # the largest a portrait is shown is ~320 px; 512 stays sharp on HiDPI


def load(p: Path, size=None) -> np.ndarray:
    im = Image.open(p).convert("RGBA")
    if size and im.size != size:
        im = im.resize(size, Image.LANCZOS)
    return np.asarray(im).astype(np.float32) / 255


def cut_out(a: np.ndarray) -> np.ndarray:
    """Make the flat background transparent: its colour is read on the border, the edge is soft and despilled."""
    if a[..., 3].min() < 0.5:  # already transparent
        return a
    rgb = a[..., :3]
    border = np.concatenate([rgb[0], rgb[-1], rgb[:, 0], rgb[:, -1]])
    key = np.median(border, axis=0)
    d = np.linalg.norm(rgb - key, axis=-1)
    alpha = np.clip((d - 0.12) / 0.22, 0, 1)
    # A background pocket enclosed by hair is as flat as the border: keep it transparent too.
    out = a.copy()
    out[..., 3] = alpha
    # Despill: the key colour that bled into the edge is pulled out.
    edge = (alpha > 0) & (alpha < 1)
    spill = np.clip(rgb - key[None, None] * (1 - alpha[..., None]), 0, 1)
    out[..., :3] = np.where(edge[..., None], spill / np.maximum(alpha[..., None], 1e-3), rgb)
    out[..., :3] = np.clip(out[..., :3], 0, 1)
    # The edge: a pixel or so is eaten, and what is left of the key's hue is taken out of the rim.
    near = ndimage.binary_dilation(alpha < 0.98, iterations=2) & (alpha > 0)
    hue = key / max(key.max(), 1e-3)
    strong = hue > 0.5                      # the key's dominant channels (red and blue for magenta)
    if strong.any() and (~strong).any():
        excess = np.clip(out[..., :3][..., strong].min(-1) - out[..., :3][..., ~strong].max(-1), 0, 1)
        for c in np.nonzero(strong)[0]:
            out[..., c] = np.where(near, out[..., c] - excess, out[..., c])
    out[..., 3] = np.clip((alpha - 0.15) / 0.85, 0, 1)
    return out


def shift(a: np.ndarray, dy: int, dx: int) -> np.ndarray:
    out = np.zeros_like(a)
    h, w = a.shape[:2]
    ys, yd = (slice(0, h - dy), slice(dy, h)) if dy >= 0 else (slice(-dy, h), slice(0, h + dy))
    xs, xd = (slice(0, w - dx), slice(dx, w)) if dx >= 0 else (slice(-dx, w), slice(0, w + dx))
    out[yd, xd] = a[ys, xs]
    return out


def align(base: np.ndarray, v: np.ndarray, r=10) -> tuple[np.ndarray, tuple[int, int]]:
    """An edit tool may nudge the picture by a few pixels: find the shift that fits it back on the base."""
    def lum(x):
        return (x[..., :3] @ np.array([.3, .59, .11])) * x[..., 3]
    b, s = lum(base), lum(v)
    best = (1e9, 0, 0)
    for dy in range(-r, r + 1):
        for dx in range(-r, r + 1):
            e = np.abs(b[r:-r, r:-r] - np.roll(np.roll(s, dy, 0), dx, 1)[r:-r, r:-r]).mean()
            if e < best[0]:
                best = (e, dy, dx)
    return shift(v, best[1], best[2]), (best[1], best[2])


def layer(base: np.ndarray, v: np.ndarray) -> tuple[np.ndarray, list | None]:
    """What changed, as a feathered layer; small specks of regeneration noise are dropped."""
    diff = np.abs(v[..., :3] * v[..., 3:] - base[..., :3] * base[..., 3:]).max(-1)
    mask = diff > 0.10
    lab, n = ndimage.label(ndimage.binary_closing(mask, iterations=2))
    if n == 0:
        return np.zeros_like(base), None
    sizes = ndimage.sum(mask, lab, range(1, n + 1))
    keep = np.zeros(n + 1, bool)
    # The big regions that hold most of the change; a regenerated edit also changes faint noise everywhere.
    order = np.argsort(sizes)[::-1]
    total, acc = sizes.sum(), 0
    for i in order:
        if acc >= 0.9 * total or sizes[i] < 30:
            break
        keep[i + 1] = True
        acc += sizes[i]
    m = keep[lab]
    m = ndimage.binary_fill_holes(ndimage.binary_dilation(m, iterations=3))
    soft = np.clip(ndimage.gaussian_filter(m.astype(np.float32), 1.6) * 1.4, 0, 1)
    out = v.copy()
    out[..., 3] = soft * np.maximum(v[..., 3], base[..., 3])
    ys, xs = np.nonzero(m)
    return out, [int(xs.min()), int(ys.min()), int(xs.max()), int(ys.max())]


def blobs(base: np.ndarray, v: np.ndarray, k: int) -> list[list[float]]:
    """The k largest changed regions, as centre and half-size: the two eyes, the mouth."""
    diff = np.abs(v[..., :3] - base[..., :3]).max(-1) > 0.12
    lab, n = ndimage.label(ndimage.binary_closing(diff, iterations=2))
    if n == 0:
        return []
    sizes = ndimage.sum(diff, lab, range(1, n + 1))
    out = []
    for i in np.argsort(sizes)[::-1][:k]:
        ys, xs = np.nonzero(lab == i + 1)
        out.append([float(xs.mean()), float(ys.mean()), float((xs.max() - xs.min()) / 2), float((ys.max() - ys.min()) / 2)])
    return sorted(out)


def save(a: np.ndarray, p: Path):
    Image.fromarray((np.clip(a, 0, 1) * 255).astype(np.uint8), "RGBA").save(p, optimize=True)


def sprites(raw: Path, dest: Path):
    dest.mkdir(parents=True, exist_ok=True)
    for p in sorted(raw.glob("*.png")):
        a = cut_out(load(p))
        ys, xs = np.nonzero(a[..., 3] > 0.05)
        if len(xs) == 0:
            print(f"  {p.name}: empty, skipped")
            continue
        a = a[ys.min():ys.max() + 1, xs.min():xs.max() + 1]
        im = Image.fromarray((a * 255).astype(np.uint8), "RGBA")
        im.thumbnail((256, 256), Image.LANCZOS)
        im.save(dest / p.name, optimize=True)
        print(f"  {p.name}: {im.size[0]}x{im.size[1]}")


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    raw, name = Path(sys.argv[1]), sys.argv[2].lower()
    root = Path(__file__).resolve().parents[2] / "ui" / "portraits" / name
    if name == "_fx":
        return sprites(raw, root)
    if not (raw / "base.png").exists():
        sys.exit(f"{raw}/base.png is missing")
    im = Image.open(raw / "base.png")
    size = (SIZE, round(SIZE * im.height / im.width))
    base = cut_out(load(raw / "base.png", size))
    # The pictures the ship had before are kept aside once, not overwritten.
    old = [p for p in root.glob("*.png")] if root.exists() else []
    if old and not (root / "old").exists():
        (root / "old").mkdir()
        for p in old + ([root / "rig.json"] if (root / "rig.json").exists() else []):
            p.rename(root / "old" / p.name)
        print(f"  previous pictures moved to {root / 'old'}")
    out = root / "layers"
    out.mkdir(parents=True, exist_ok=True)
    save(base, out / "base.png")
    # The stage shows the base as default.png too (chat avatars, the toggle off).
    save(base, root / "default.png")
    rig = {"layers": {}}
    found = {}
    for shot in SHOTS:
        p = raw / f"{shot}.png"
        if not p.exists():
            continue
        v, (dy, dx) = align(base, cut_out(load(p, size)))
        lay, box = layer(base, v)
        if box is None:
            print(f"  {shot}: no change found, skipped (same picture as the base?)")
            continue
        area = (box[2] - box[0]) * (box[3] - box[1]) / (size[0] * size[1])
        warn = "  ← large: the edit may have redrawn more than asked" if area > 0.12 else ""
        print(f"  {shot}: shift {dx:+d},{dy:+d} px, region {box}{warn}")
        save(lay, out / f"{shot}.png")
        rig["layers"][shot] = {"box": box}
        found[shot] = v
    # Where the face is: the eyes from a closed-eye edit, the mouth from an open-mouth one.
    for shot in ("eyes_closed", "eyes_half", "eyes_smile"):
        if shot in found and len(e := blobs(base, found[shot], 2)) == 2:
            rig["eyes"] = [{"x": round(x), "y": round(y), "rx": round(rx), "ry": round(ry)} for x, y, rx, ry in e]
            break
    for shot in ("mouth_open", "mouth_half"):
        if shot in found and (m := blobs(base, found[shot], 1)):
            x, y, rx, _ = m[0]
            rig["mouth"] = {"x": round(x), "y": round(y), "w": round(rx * 2)}
            break
    # The head turns into the body under the chin; the head starts at the first opaque row.
    rows = np.nonzero(base[..., 3].max(1) > 0.5)[0]
    side = min(size)
    rig["headTop"] = round(float(rows.min()) / side, 3) if len(rows) else 0.05
    if "mouth" in rig and "eyes" in rig:
        ey = sum(e["y"] for e in rig["eyes"]) / 2
        rig["neck"] = round(min(0.95, (rig["mouth"]["y"] + (rig["mouth"]["y"] - ey) * 1.1) / side), 3)
    else:
        rig["neck"] = 0.75
    (root / "rig.json").write_text(json.dumps(rig, indent=1))
    print(f"{name}: {len(rig['layers'])} layers, eyes {'found' if 'eyes' in rig else 'not found'}, "
          f"mouth {'found' if 'mouth' in rig else 'not found'} → {root}")


if __name__ == "__main__":
    main()
