# servo-script 0.9.0, changed

Aegis patch 5 (D-046): pages and workers inside another site get no cookies, no storage and no
messages from other pages of their site, unless the user allowed it there. It also tells `servo-net`
which site is in the address bar. Each place is marked `Aegis patch 5`.
The `docs` folder was removed. Compare it again at every Servo update.

Aegis patch 84 (D-092): `navigator.mediaDevices` gives the pictures of a camera without a camera in this process.
`dom/media/camera.rs` asks the browser for each picture; `mediadevices.rs`, `mediastream.rs` and `mediastreamtrack.rs`
say what pages expect of it.
