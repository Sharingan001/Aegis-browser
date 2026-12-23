# Licenses and trademarks

An engineering summary, not legal advice.

| Part | License | Notes |
|---|---|---|
| Aegis (`src/`, `tests/`, `docs/`, `branding/`) | MPL 2.0 | |
| Servo 0.9.0 | MPL 2.0 | Used as a library. One line of `servo-net` is changed (D-035); its source is in `vendor/` |
| SpiderMonkey (Servo's JavaScript engine) | MPL 2.0 | Made by Mozilla, used unmodified |
| Arti 0.49.0 (Tor) | MIT or Apache 2.0 | Made by the Tor Project, used unmodified |
| `derive_more` 2.1.1 (`vendor/`) | MIT | One feature changed (D-031); its license is in the folder |
| `ipc-channel` 0.23.2 (`vendor/`) | MIT or Apache 2.0 | Made by the Servo project, changed for the sandbox (D-032); its licenses are in the folder |
| Other Rust libraries | Listed by `cargo metadata` | Mostly MIT and Apache 2.0; not reviewed one by one |

## Before a public release (phase 7)

- Add the license text and the notices of every library to the installer.
- Say where the source of the MPL parts can be downloaded. Changing an MPL file means
  publishing that file.
- Have a lawyer review encryption export rules and any video formats added later.

## Names

Aegis is independent. It is not made or endorsed by Mozilla, the Servo project or the
Tor Project. Do not use their logos, or names that suggest a connection. Saying
truthfully that Aegis uses Servo and SpiderMonkey is fine.
