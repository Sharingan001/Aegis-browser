# Aegis Browser

[![Windows (Rust)](https://github.com/Sharingan001/Aegis-browser/actions/workflows/windows.yml/badge.svg?branch=main)](https://github.com/Sharingan001/Aegis-browser/actions/workflows/windows.yml)
[![License: MPL 2.0](https://img.shields.io/badge/license-MPL_2.0-blue.svg)](https://www.mozilla.org/en-US/MPL/2.0/)

A privacy- and security-first browser for Windows, written in Rust. It has its own
window, tabs, storage and protection rules, and draws pages with
[Servo](https://servo.org), an independent engine. It is not based on Firefox or Chromium.

Made by **Kavryn**. Created by **Ishan Munday**.

**Research software. Do not use it for real banking or hostile pages yet:** page code runs
in a Windows sandbox, but nobody outside the project has reviewed it.

## What works

| Preset | For | What it adds |
|---|---|---|
| **Standard** | Everyday pages | Tracking removed from links, checked downloads, no pages past certificate errors |
| **Guarded** | Pages you trust less | Standard, plus unencrypted pages are refused |
| **Banking** | One bank at a time | Guarded, without optional modules; no other window can send it a page |
| **Research (Tor)** | Hiding your IP address | All traffic through Tor or not at all, onion addresses, nothing kept after closing |

- Page code runs in a sandbox that cannot open your files, use the network or start programs.
- Each preset is a separate process with its own cookies, storage and settings. They
  can be open at the same time.
- **Cells** divide a preset further, for example into Work and Shopping. Each has its own
  name, color, cookies, settings, log and downloads folder. A **disposable** Cell keeps
  nothing when it closes, except files you download.
- **Open This Page in Another Cell** hands a page to another Cell or a stricter preset,
  without your sign-in.
- **Link Guard** looks for signs of phishing before a page is requested, on your computer only,
  and says exactly what it found. It also watches passwords on unencrypted pages and commands
  that pages put on your clipboard.
- **Trust Ledger:** after a strong warning, Aegis is stricter with that site. It lists the
  reasons, and only you can lower it.
- **Audit log:** what Aegis blocked, handed over or changed, sealed so that edits show.
  It holds site names, never full addresses, and one click clears it.
- **History, bookmarks and settings** stay on your computer, locked to your Windows account. Each
  Cell has its own, and one switch forgets everything when the window closes.
- Themes, shortcuts you can change, finding text, right-click menus and developer tools.
- Strict, Research strict and Detonation refuse to start until the browser can keep
  their promises.

[docs/WINDOWS_PORT.md](docs/WINDOWS_PORT.md) has the phases, the exact rules and the known limits.

## Honest limits

- No setting makes you anonymous, and there is no fingerprinting protection yet.
- Research (Tor) hides your IP address, but it is not Tor Browser: sites may recognise this
  browser, and a site you sign in to knows who you are.
- Outside Tor, names are looked up over encrypted DNS only. Quad9, or the server you choose, sees them instead of your network,
  which can still see the sites you connect to.
- Cells keep data apart, but outside Tor sites still see the same IP address in all of them.
- An encrypted page is not a trustworthy page. No warning does not mean safe: Link Guard knows
  common tricks, not which sites are fraudulent.
- Servo is young: some sites look wrong or do not work, and video does not play.

## Install

Previews are under [Releases](https://github.com/Sharingan001/Aegis-browser/releases):
download `aegis-setup.exe` and open it. Windows warns about an unknown publisher, because the project has
no code signing certificate. It needs no administrator rights. Aegis checks for updates only when
you ask it to, and accepts only signed ones.

## Build and run

You need [Rust](https://rustup.rs) and the Visual Studio C++ build tools. The first
build downloads about 270 MB and compiles the whole engine; later builds only compile Aegis.

```powershell
cargo build --release
.\target\release\aegis.exe
.\target\release\aegis.exe banking https://example.com
.\target\release\aegis.exe "standard+Work"    # a Cell called Work
.\target\release\aegis.exe standard~          # a disposable Cell
```

If linking fails with `LNK1104`, the folder path is too long: set `CARGO_TARGET_DIR`
to a short path. Press Ctrl+Alt+P in the browser for all commands.

## Tests

```powershell
cargo test --release
```

This runs the unit tests, then every protection rule against the running engine, using
only servers on your own computer. One more test uses the real Tor network and runs only
when named: `cargo test --release --test live -- real_tor`.

## Repository

| Folder | Contents |
|---|---|
| `src/` | The browser |
| `tests/live.rs` | Tests against the running engine |
| `setup/` | The installer, the license collector and the release scripts |
| `vendor/` | Three changed libraries (decisions D-031, D-032, D-035 and D-043) |
| `docs/` | Phases, the [audit](docs/AUDIT.md) of features, decisions, open checks, protocols and the full design (`docs/spec/`) |
| `branding/` | Logo, icons and colors |

The earlier Linux version, which configured Firefox, was removed (decisions D-026
and D-029).

## Security and license

Report vulnerabilities as described in [SECURITY.md](SECURITY.md), not in a public issue.
Aegis is under the Mozilla Public License 2.0. See
[docs/LICENSES_AND_TRADEMARKS.md](docs/LICENSES_AND_TRADEMARKS.md) for the engine and libraries.
