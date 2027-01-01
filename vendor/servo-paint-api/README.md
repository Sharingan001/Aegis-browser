# servo-paint-api 0.9.0, changed

Patch 85, `lib.rs` and `display_list.rs`: a page can tell the painter the new opacity of a box that is already in its list (D-093).

Compare it again at every Servo update.

Patch 95, `rendering_context.rs`: the window has no depth buffer, and the surface of a page no smaller copies (D-097).
