# servo-net 0.9.0, changed

1. `request_interceptor.rs`: after a redirect, the browser is told the address that is requested
   next, not the first one. Without it, Link Guard cannot stop a redirect (D-035).
2. `resource_thread.rs`: passwords of sites never reach the disk (D-043).
3. `http_loader.rs`, `resource_thread.rs`: they do not get into the address of the page (D-043).
4. `cookie.rs` and its callers: `SameSite`, and no cookies for sites inside other sites (D-046).
5. is in `servo-script`.
6. `request_interceptor.rs`: the browser can answer a page's request with a redirect (D-046).
7. (patch 84) `request_interceptor.rs`: a large answer of the browser is not copied byte by byte (D-092).
8. (patch 96) `cached_body.rs`, `http_cache.rs`: the cache keeps files packed (D-097).
9. (patch 97) `drawing_fit.rs`, `image_cache.rs`: a drawing with a `viewBox` keeps its shape (D-099).

Tests of Servo and their dependencies were removed. Compare it again at every Servo update.
