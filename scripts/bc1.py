# /// script
# dependencies = ["pillow==13.0.0"]
# ///
"""Optional offline GPU-ready DDS mip chains. Keep JPEGs for WebGL2."""

import io
import json
import struct
import sys
from pathlib import Path

from PIL import Image

root = Path(sys.argv[1] if len(sys.argv) > 1 else "assets/world")
index = root / "index.json"
world = json.loads(index.read_bytes())
source = next(s for s in world["sources"] if s["id"] == "naip")
for tile in world["tiles"]:
    target = root / "imagery" / tile["id"]
    with Image.open(target.with_suffix(".jpg")) as im:
        assert im.size == (260, 260)
        image = im.convert("RGB").resize((256, 256), Image.Resampling.LANCZOS)
    data = bytearray()
    for level in range(9):
        encoded = io.BytesIO()
        image.save(encoded, "DDS", pixel_format="DXT1")
        if not level:
            data.extend(encoded.getvalue()[:128])
            struct.pack_into(
                "<I", data, 8, 0xA1007
            )  # DDSD_MIPMAPCOUNT | LINEARSIZE ...
            struct.pack_into("<I", data, 20, 32768)
            struct.pack_into("<I", data, 28, 9)
            struct.pack_into("<I", data, 108, 0x401008)
        data.extend(encoded.getvalue()[128:])
        if level < 8:
            size = 128 >> level
            image = image.resize((size, size), Image.Resampling.BOX)
    assert len(data) == 128 + 43704
    target.with_suffix(".dds").write_bytes(data)
source["bc1"] = True
index.write_text(json.dumps(world, separators=(",", ":"), ensure_ascii=False))
