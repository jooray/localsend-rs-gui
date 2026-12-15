#!/usr/bin/env python3
"""Draw the application icon: two line arrows (send, receive) in the app's own
accent colour on its dark background. Needs Pillow; run it in a virtualenv:

    uv run --with pillow packaging/icon/make-icon.py packaging/icon/localsend-gui.png
"""
import sys
from PIL import Image, ImageDraw

SIZE, SCALE = 1024, 4
BG, EDGE, ACCENT = (0x13, 0x15, 0x19), (0x2e, 0x33, 0x3c), (0x6f, 0xd3, 0xb4)


def main(out):
    n = SIZE * SCALE
    img = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    m = int(n * 0.098)  # macOS icon grid: 824 of 1024 is the shape
    d.rounded_rectangle((m, m, n - m, n - m), radius=int(n * 0.185), fill=EDGE)
    b = int(n * 0.006)
    d.rounded_rectangle((m + b, m + b, n - m - b, n - m - b), radius=int(n * 0.18), fill=BG)

    w = int(n * 0.052)

    def arrow(x, up):
        top, bot = n * 0.30, n * 0.70
        y0, y1 = (bot, top) if up else (top, bot)  # from, to
        d.line((x, y0, x, y1), fill=ACCENT, width=w)
        s = n * 0.105
        dy = s if up else -s
        for dx in (-s, s):
            d.line((x, y1, x + dx, y1 + dy), fill=ACCENT, width=w)
        for cx, cy in ((x, y0), (x, y1), (x - s, y1 + dy), (x + s, y1 + dy)):
            d.ellipse((cx - w / 2, cy - w / 2, cx + w / 2, cy + w / 2), fill=ACCENT)

    arrow(n * 0.385, True)
    arrow(n * 0.615, False)
    img.resize((SIZE, SIZE), Image.LANCZOS).save(out)


main(sys.argv[1])
