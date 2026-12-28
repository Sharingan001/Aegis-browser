# servo-paint 0.9.0, changed

1. Patch 41, `webview_renderer.rs`: a page scrolls without waiting for its scripts, once they have
   let the wheel scroll it (D-067).

The dependency for tests was removed. Compare it again at every Servo update.
