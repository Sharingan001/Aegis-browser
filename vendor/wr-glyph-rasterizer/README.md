# wr_glyph_rasterizer 0.70.1, changed

This part of WebRender draws letters. On Windows it drew all of them in one color, also emojis.

Patch 98, `platform/windows/color.rs` and `platform/windows/font.rs`: emojis have their colors (D-099).

The parts for other systems, the examples, and two tests that need a font of Mozilla were removed. Compare it again at every Servo update.
