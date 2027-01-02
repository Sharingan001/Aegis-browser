# Aegis Browser: project rules (read first, every session)

Project: "Aegis Browser", our own desktop browser for Windows, written in Rust on the
Servo engine (decision D-025), with multi-level security, isolated Cells, phishing
protection, and modules. It is not based on Firefox.
Company: Kavryn. Author: Ishan Munday. The browser is called Aegis (D-040).
Phases, what is enforced, and known limits: docs/WINDOWS_PORT.md.
The older Linux version that configured Firefox was removed, also from the Git history
(D-026, D-029). Only the owner's backup file has it.
Where the spec describes Firefox or Gecko, D-025 wins.
How the parts work together, and the plan for the known limits: docs/SYSTEM_DESIGN.md.
Spec: docs/spec/INDEX.md lists one file per Part of the master blueprint. Read only the
Parts the current phase needs. The full text in one file is only in the Git history
(`git show d32df79:Aegis_Browser_MASTER_Blueprint_A-to-Z.md`).

## Hard constraints
1. No Chromium, Blink, Electron, CEF, or Chromium WebView.
2. No custom browser engine, TLS, cryptography, or password vault.
3. Order of preference: Servo preferences -> Servo's embedding API -> built-in Rust
   modules and Aegis UI -> engine patches (numbered, each with reason + test). They
   are in `vendor/servo-net`, `vendor/servo-script`, `vendor/servo-script-bindings`, `vendor/servo-layout`, `vendor/servo-paint`, `vendor/servo-paint-api`, `vendor/servo-pixels`, `vendor/servo-constellation`, `vendor/stylo`, `vendor/servo-fonts`, `vendor/wr-glyph-rasterizer` and `vendor/surfman` (D-035, D-043, D-046, D-051, D-052, D-053, D-055, D-056, D-058, D-059, D-060, D-061, D-062, D-063, D-064, D-065, D-066, D-067, D-068, D-069, D-070, D-071, D-072, D-074, D-075, D-076, D-078, D-079, D-080, D-084, D-092 to D-097, D-099 to D-102). Search for `Aegis patch`.
4. Web content is untrusted; never expose privileged APIs to it. Services consume
   structured events only.
5. Fail closed. Never silently fall back (especially in Tor mode).
6. Every control needs an enforcement test that runs against the running browser.
7. Local-first, no telemetry. Off-device data is opt-in and disclosed. One exception, decided by the
   owner: the check for updates starts on, and says so the first time (D-085).
8. Honest claims: never say "anonymous" or "safe". HTTPS is not safety; no warning is not safe.
9. Automatic protection changes may only escalate; only the user may lower protection.
10. Warnings and trust indicators live in Aegis chrome, never in page space.
11. No exploit, attack, evasion, or malware functionality. Lab modules observe, scope, document.
12. Never browse live phishing/malicious sites to test. Use offline datasets, local mock pages.
13. Verify every Servo preference/API name and behavior against the pinned version's
    source; mark VERIFY.

## Working rules
- One phase per session. Start by stating the goal, files to change, open questions.
- Small commits. Run tests after each change and show exact results. Never claim a test
  passed unless you ran it. Say what you did NOT test.
- Maintain docs/DECISIONS.md (what/why/alternatives/date) and docs/VERIFY.md (unverified items).
- Ask me before: large downloads, long builds, installing system packages, deleting files,
  or any decision the spec does not settle.
- If the spec is wrong or ambiguous, say so plainly and propose a fix.
- End every step with: what you did, files changed, tests + results, not tested, decisions
  needed, next step.

## Pinned engine version
Servo **0.9.0** (exact version in Cargo.toml). All VERIFY items for the Windows browser
are checked against this version. Re-run every check before changing it.

## Build and test (Windows)
- Code: `src/`; the window and Aegis's own pages are in `src/window/`. Colors, fonts and icons of the window are in `src/theme.rs` only, movements in `src/window/motion.rs`, glass in `src/window/glass.rs`, buttons and other parts in `src/window/widgets.rs`, the tabs beside the page in `src/window/column.rs` and above it in `src/window/tabs.rs`, wheel and touchpad in `src/window/wheel.rs` (D-053, D-082, D-086 to D-089): use these, do not draw new ones. There is one light in the window (`theme::glow`); do not add others. The logo: `branding/`; after a change run `branding\icons.ps1` (D-083). Tests against the running engine: `tests/live.rs`.
- Sound and video: `src/media.rs` plays in the page sandbox with the decoders in `src/decoder.rs`, `src/sound.rs` mixes, `src/speaker.rs` plays in the starter process (D-052).
  Films in pieces (YouTube): `vendor/aegis-pieces` is our own reader of MP4 and WebM (D-058, D-075, D-098). Large films go to the painter in two parts, without colors: `planes.rs` there (D-094). Test it with `cargo test -p aegis-pieces --lib`.
- Camera: `src/camera.rs` opens it in the window's process, only after a yes, and gives a page one picture for each question (D-092). Never open it in the page sandbox.
- Set `CARGO_TARGET_DIR` to a short path first, or linking can fail with LNK1104.
- Build: `cargo build --release`. Run: `cargo run --release -- [standard|guarded|banking|research_tor] [address]`.
  A Cell is `"standard+Name"`, a disposable one `standard~` (D-034). `aegis.exe link <address>` is for links of other programs (D-049).
- Everybody's Aegis draws with ANGLE (D-059), so building needs LLVM in `C:\Program Files\LLVM` (`.cargo/config.toml`). Start it
  with `cargo run --release`: without `libEGL.dll` and `libGLESv2.dll` beside it or in PATH it stops.
- The engine is built with its feature `subtlecrypto` (D-054). `cargo test --release --test live -- <name> <name>` runs only some live tests.
- Checks: `cargo fmt --check`, `cargo clippy --release --all-targets -- -D warnings`,
  `cargo test --release`.
- What several modules need goes below them: addresses in `src/address.rs`, time in `src/system.rs` (D-076). A test refuses modules that need each other in a circle.
- A new control needs a scene in `src/window/controls.rs` if it is on a new page or panel (D-044).
- Installer: `setup\make.ps1 -Browser <aegis.exe> -Target <short folder>` builds and tests it. `setup/` is a
  crate of its own: run fmt, clippy and `cargo test --release --bins` there too. The last one is safe where Aegis is installed;
  `tests/install.rs` is not and refuses. Its wizard is in `setup/src/window.rs`: places and pages of an MSI package, Windows' own controls (D-073).
- Speed: `tests\smooth.ps1 -Browser <aegis.exe>` fails if a limit in docs/SYSTEM_DESIGN.md, "Speed", is broken (D-067). Run it before every
  release, and after every change to `src/window`, `vendor/servo-paint` or `vendor/servo-layout/display_list`. It needs a screen that is on,
  nothing in front of its window, and a mouse that nobody moves and that does not lie on the taskbar. GitHub cannot run it.
- Release: replace the three files in `src/lists/` with new ones (D-050, D-078), then raise the version in Cargo.toml (and `Cargo.lock`) on `main`. GitHub then builds, signs and
  publishes it (D-039). Never commit, print or read the private update key.
- Tests use servers on this computer only, except `real_tor`, which runs only when named.
- `vendor/derive_more` (D-031), `vendor/libsqlite3-sys` (D-100), `vendor/ipc-channel` (D-032, D-080, D-093), `vendor/adblock` (D-050), `vendor/servo-net` (D-035, D-043, D-046, D-053, D-056, D-060, D-072, D-076, D-079, D-092, D-096, D-097, D-099),
  `vendor/servo-script` (D-046, D-051, D-052, D-055, D-058, D-060, D-063, D-064, D-066 to D-069, D-071, D-072, D-074, D-075, D-076, D-078, D-079, D-080, D-092 to D-096, D-099, D-101, D-102), `vendor/servo-script-bindings` (D-058, D-064, D-068, D-075, D-078, D-092, D-102),
  `vendor/servo-layout` (D-061 to D-072, D-080, D-093 to D-096, D-100, D-102), `vendor/servo-paint` (D-067, D-072, D-075, D-084, D-093, D-094, D-097, D-100), `vendor/servo-paint-api` (D-093, D-097), `vendor/servo-pixels` (D-072), `vendor/servo-constellation` (D-074), `vendor/stylo` (D-061, D-063, D-064, D-068 to D-070, D-093, D-096, D-102), `vendor/surfman` (D-059), `vendor/wr-glyph-rasterizer` (D-099) and `vendor/servo-fonts` (D-055, D-065, D-099) are changed copies. Check them when updating Servo or Arti. GitHub compiles them again only through `.github/changed-libraries.ps1` (D-045). Test the second with `cargo test -p ipc-channel --lib`, `surfman` with `cargo test -p surfman --lib`, and the layout, the painter and the network with `cargo test --release -p servo-layout --lib`, `-p servo-paint --lib`, `-p servo-net --lib` and `-p wr_glyph_rasterizer --lib`.
- `cargo run --release --example site -- <folder> on 12 <address>` opens a real site and prints its errors. For looking by hand.
- `main` is the main branch and must stay green in `.github/workflows/windows.yml`.

## Output format (every step)
1. What you did (short).
2. Files created/changed.
3. Tests run and exact results.
4. What you did NOT test or could not verify.
5. Decisions needed from me.
6. Next step.
