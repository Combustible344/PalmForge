"""Generate the PalmForge host application / tray icon.

Requires Pillow. Run from the repository root:
    python tools/make_host_icon.py
"""

from pathlib import Path

from PIL import Image, ImageDraw

SIZE = 1024
TOP = (41, 182, 246)
BOTTOM = (13, 71, 161)
OUTPUT = Path(__file__).resolve().parents[1] / "apps" / "host-agent" / "resources" / "palmforge.ico"


def build_icon() -> Image.Image:
    image = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    pixels = image.load()
    for y in range(SIZE):
        k = y / (SIZE - 1)
        color = (
            round(TOP[0] + (BOTTOM[0] - TOP[0]) * k),
            round(TOP[1] + (BOTTOM[1] - TOP[1]) * k),
            round(TOP[2] + (BOTTOM[2] - TOP[2]) * k),
            255,
        )
        for x in range(SIZE):
            pixels[x, y] = color

    mask = Image.new("L", (SIZE, SIZE), 0)
    ImageDraw.Draw(mask).ellipse((36, 36, SIZE - 36, SIZE - 36), fill=255)
    image.putalpha(mask)
    draw = ImageDraw.Draw(image)

    draw.ellipse(
        (36, 36, SIZE - 36, SIZE - 36),
        outline=(255, 255, 255, 72),
        width=16,
    )

    white = (255, 255, 255, 255)
    # Microphone capsule
    draw.rounded_rectangle((426, 214, 598, 506), radius=86, fill=white)
    # Microphone cradle: lower half of a circle
    draw.arc((346, 354, 678, 686), start=0, end=180, fill=white, width=44)
    # Stem and foot
    draw.line((512, 686, 512, 786), fill=white, width=44)
    draw.ellipse((490, 664, 534, 708), fill=white)
    draw.ellipse((490, 764, 534, 808), fill=white)
    draw.line((402, 808, 622, 808), fill=white, width=44)
    draw.ellipse((380, 786, 424, 830), fill=white)
    draw.ellipse((600, 786, 644, 830), fill=white)

    return image


def main() -> None:
    icon = build_icon().resize((256, 256), Image.Resampling.LANCZOS)
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    icon.save(
        OUTPUT,
        format="ICO",
        bitmap_format="bmp",
        sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128)],
    )
    print(f"wrote {OUTPUT} ({OUTPUT.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
