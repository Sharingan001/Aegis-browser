# servo-net 0.9.0, changed

One line in `request_interceptor.rs`: after a redirect, the browser is told the address that
is requested next, not the first one. Without it, Link Guard cannot stop a redirect (D-035).
Tests and their dependencies were removed. Compare it again at every Servo update.
