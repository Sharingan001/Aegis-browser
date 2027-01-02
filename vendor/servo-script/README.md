# servo-script 0.9.0, changed

Aegis patch 5 (D-046): pages and workers inside another site get no cookies, no storage and no
messages from other pages of their site, unless the user allowed it there. It also tells `servo-net`
which site is in the address bar. Each place is marked `Aegis patch 5`.
The `docs` folder was removed. Compare it again at every Servo update.

Aegis patch 84 (D-092): `navigator.mediaDevices` gives the pictures of a camera without a camera in this process.
`dom/media/camera.rs` asks the browser for each picture; `mediadevices.rs`, `mediastream.rs` and `mediastreamtrack.rs`
say what pages expect of it.

Aegis patches 86, 87, 88, 90 and 91 (D-093 to D-095): the question for the mouse at most ten times a second; hidden pages take less power; films come
in two parts; the layout finds the place of one element on its own; kinds of elements are found by name.

Aegis patch 94 (D-096): an element points to its registry of custom elements itself.

Aegis patch 99 (D-099): `event_loop/tidy.rs`, a page that rests gives memory back.

Aegis patch 103 (D-101): `dom/svg/icon_file.rs`, icons that lie in a file of their own (`<use href="icons.svg#name">`).
`svgsvgelement.rs` puts them into the drawing. It reads the file with `roxmltree` and `simplecss`, which `usvg` uses too.
