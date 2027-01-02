# Licenses and trademarks

An engineering summary, not legal advice.

| Part | License | Notes |
|---|---|---|
| Aegis (`src/`, `setup/`, `tests/`, `docs/`, `branding/`) | MPL 2.0 | Text in `LICENSE` |
| Servo 0.9.0 | MPL 2.0 | Used as a library. `servo-net`, `servo-script`, `servo-fonts`, `servo-layout`, `servo-paint` and `servo-paint-api` are changed; their source is in `vendor/`, each change marked `Aegis patch` |
| SpiderMonkey (Servo's JavaScript engine) | MPL 2.0 | Made by Mozilla, used unmodified |
| Arti 0.49.0 (Tor) | MIT or Apache 2.0 | Made by the Tor Project, used unmodified |
| `derive_more` 2.1.1 (`vendor/`) | MIT | One feature changed (D-031); its license is in the folder |
| `ipc-channel` 0.23.2 (`vendor/`) | MIT or Apache 2.0 | Made by the Servo project, changed for the sandbox (D-032); its licenses are in the folder |
| `servo-script-bindings` 0.9.0 (`vendor/`) | MPL 2.0 | Part of Servo. The names of `MediaSource` and a few others are added (D-058, D-064, D-068) |
| `stylo` 0.25.0 (`vendor/`) | MPL 2.0 | Reads the styles of pages. Made by Mozilla and the Servo project; a few places are changed, each marked `Aegis patch` (D-061, D-063, D-064, D-068 to D-070) |
| `surfman` 0.14.0 (`vendor/`) | MIT, Apache 2.0 or MPL 2.0 | Made by the Servo project. It no longer takes Windows' software for a graphics card (D-059); its licenses are in the folder |
| `libsqlite3-sys` 0.36.0 (`vendor/`) | MIT | Made by the authors of rusqlite. SQLite inside is newer (D-100); SQLite itself is in the public domain |
| `wr_glyph_rasterizer` 0.70.1 (`vendor/`) | MPL 2.0 | Part of WebRender, made by Mozilla. It draws emojis with their colors (D-099) |
| ANGLE (`mozangle` 0.7.1), as `libEGL.dll` and `libGLESv2.dll` | BSD 3-Clause | By the ANGLE Project Authors, who are part of the Chromium project; Mozilla's copy, also used by Firefox, unmodified. It translates drawing commands and is no browser engine (D-059). Inside are zlib, xxHash, volk and code by Apple, all named in `LICENSES.txt` |
| `adblock` 0.14.0 (`vendor/`) | MPL 2.0 | Made by Brave Software. One feature of another library is off (D-050) |
| EasyList, EasyPrivacy and Adblock Warning Removal List (`src/lists/`) | CC BY-SA 3.0 or later | By the EasyList authors, https://easylist.to/. Unchanged, and named in `LICENSES.txt` and in the settings. Newer ones come from the authors themselves (D-056) |
| Other Rust libraries | Listed in `LICENSES.txt` | Mostly MIT and Apache 2.0; not reviewed one by one |
| Segoe fonts and icons | Part of Windows | Read from the user's Windows, never shipped with Aegis |
| Microsoft's C++ runtime (three files, installer only) | Visual Studio license terms | Copied from the Visual Studio that built Aegis |

## In a release

- `setup/examples/licenses.rs` writes `LICENSES.txt`: every library with its version, license, source
  address and license text. It stops the release if a text is missing. About 150 libraries name
  a license without including its text; for them it adds the standard text and their authors.
- `LICENSES.txt` also says where the source is. Changing an MPL file means publishing that file.
- **Not done:** have a lawyer review encryption export rules and any video formats added later.

## Names

Aegis is made by Kavryn and was created by Ishan Munday. Registers of trademarks and companies were
not searched for either name, and other products are called Aegis too.

Aegis is independent. It is not made or endorsed by Mozilla, the Servo project or the
Tor Project. Do not use their logos, or names that suggest a connection. Saying
truthfully that Aegis uses Servo and SpiderMonkey is fine.
