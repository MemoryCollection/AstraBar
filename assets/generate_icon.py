"""Generate 星坞 (AstraBar)'s application icon (rounded tile / sparkle / dock bar).

Run with Pillow installed:
    python assets/generate_icon.py

Outputs assets/astrabar.png (preview) and assets/astrabar.ico (multi-size).
The ICO is embedded into astrabar.exe by ui/build.rs.
"""

from __future__ import annotations

from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

SIZE = 1024
HERE = Path(__file__).resolve().parent


def sparkle(cx: float, cy: float, rx: float, ry: float, inner: float) -> list[tuple[float, float]]:
    """Four-point star: long vertical axis, shorter horizontal axis."""
    return [
        (cx, cy - ry),
        (cx + inner * 0.55, cy - inner * 0.55),
        (cx + rx, cy),
        (cx + inner * 0.55, cy + inner * 0.55),
        (cx, cy + ry * 0.82),
        (cx - inner * 0.55, cy + inner * 0.55),
        (cx - rx, cy),
        (cx - inner * 0.55, cy - inner * 0.55),
    ]


def build() -> Image.Image:
    # Rounded dark tile with a subtle top-to-bottom gradient.
    tile = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    grad = Image.new("RGBA", (1, SIZE))
    px = grad.load()
    for y in range(SIZE):
        t = y / (SIZE - 1)
        px[0, y] = (
            round(43 - 27 * t),
            round(43 - 27 * t),
            round(52 - 30 * t),
            255,
        )
    grad = grad.resize((SIZE, SIZE))
    mask = Image.new("L", (SIZE, SIZE), 0)
    ImageDraw.Draw(mask).rounded_rectangle((6, 6, SIZE - 7, SIZE - 7), radius=226, fill=255)
    tile.paste(grad, (0, 0), mask)

    d = ImageDraw.Draw(tile, "RGBA")
    # Hairline rim keeps the tile readable on both light and dark backgrounds.
    d.rounded_rectangle((12, 12, SIZE - 13, SIZE - 13), radius=220, outline=(126, 128, 148, 70), width=6)

    # Star glow, then the crisp star itself.
    glow = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    gd = ImageDraw.Draw(glow)
    gd.polygon(sparkle(512, 452, 210, 300, 82), fill=(214, 226, 255, 190))
    glow = glow.filter(ImageFilter.GaussianBlur(30))
    tile.alpha_composite(glow)
    d = ImageDraw.Draw(tile, "RGBA")
    d.polygon(sparkle(512, 452, 210, 300, 82), fill=(246, 247, 255, 255))
    d.polygon(sparkle(512, 452, 118, 172, 48), fill=(255, 255, 255, 255))

    # Small companion stars: visible at large sizes, harmless when downsampled.
    d.polygon(sparkle(245, 284, 46, 62, 19), fill=(212, 222, 255, 215))
    d.polygon(sparkle(792, 342, 32, 44, 13), fill=(212, 222, 255, 185))

    # The "Bar": a rounded dock line beneath the star.
    bar = (238, 720, 786, 784)
    d.rounded_rectangle(bar, radius=32, fill=(150, 165, 220, 70))
    d.rounded_rectangle((bar[0] + 4, bar[1] + 2, bar[2] - 4, bar[3] - 6), radius=27, fill=(240, 242, 252, 255))
    return tile


def main() -> None:
    art = build()
    art.save(HERE / "astrabar.png")

    sizes = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
    art.save(
        HERE / "astrabar.ico",
        format="ICO",
        sizes=sizes,
        append_images=[art.resize(s, Image.Resampling.LANCZOS) for s in sizes],
    )
    print("wrote", HERE / "astrabar.png", "and", HERE / "astrabar.ico")


if __name__ == "__main__":
    main()
