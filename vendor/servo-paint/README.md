# servo-paint 0.9.0, changed

1. Patch 41, `webview_renderer.rs`: a page scrolls without waiting for its scripts, once they have
   let the wheel scroll it (D-067).
2. Patch 60, `shared_pictures.rs`: pictures are read where the page has put them (D-072).
3. Patch 61, `shader_store.rs`: programs of the graphics card are kept for the next start (D-072).
4. Patch 62, `scroll_steps.rs`: a step of the wheel is in the next picture (D-072).
5. Patch 63, `painter.rs`: a page that is closed deletes its fonts after its last picture (D-072).
6. Patch 67, `painter.rs`: WebRender takes surfaces that fit (D-075).
7. Patch 83, `page_color.rs`: a page that gets larger keeps its color where it has not painted
   yet, and is not white there (D-084).
8. Patch 85, `painter.rs`, `pipeline_details.rs`: a new opacity comes without a new list (D-093).
9. Patch 86, `painter.rs`: pages are asked what lies under the mouse only after something has moved (D-093).
10. Patch 88, `shared_pictures.rs`: only pictures that WebRender has a place for (D-094).
11. Patch 92, `screenshot.rs`: a picture of a page is not taken before its newest list is drawn (D-094).
13. Patch 100, `next_width.rs`: a page can be laid out for its coming width while its surface is still wider (D-100).
12. Patch 95, `spare_surfaces.rs`: surfaces that no picture needs go when it is quiet (D-097).

The dependency for tests was removed. Compare it again at every Servo update.
