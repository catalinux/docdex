"""Extract requested PDF pages from a private workspace prepared by Docdex."""

import json
import math
import sys

try:
    import pymupdf
except ImportError:
    sys.exit(10)


def extract_pages(allow_ocr, max_chars, numbers):
    with pymupdf.open("source.pdf") as document:
        if not document.is_pdf:
            sys.exit(13)
        if document.needs_pass:
            sys.exit(11)
        if max(numbers) > document.page_count:
            sys.exit(12)
        pages = []
        for number in numbers:
            page = document.load_page(number - 1)
            text = page.get_text("text", sort=True).strip()
            rendered = False
            if not text and allow_ocr:
                longest_side = max(page.rect.width, page.rect.height)
                if longest_side > 0 and math.isfinite(longest_side):
                    scale = min(300 / 72, 3500 / longest_side)
                    image = page.get_pixmap(
                        matrix=pymupdf.Matrix(scale, scale),
                        colorspace=pymupdf.csGRAY,
                        alpha=False,
                        annots=False,
                    )
                    image.save(f"page-{number}.png")
                    rendered = True
            pages.append({
                "page": number,
                "text": text[:max_chars],
                "truncated": len(text) > max_chars,
                "rendered": rendered,
            })
        return {"page_count": document.page_count, "pages": pages}


try:
    result = extract_pages(
        sys.argv[1] == "ocr", int(sys.argv[2]), [int(arg) for arg in sys.argv[3:]]
    )
except (OSError, RuntimeError, ValueError):
    sys.exit(13)
sys.stdout.buffer.write(json.dumps(result, ensure_ascii=False).encode("utf-8", "replace"))
