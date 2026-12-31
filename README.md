<picture>
  <source media="(prefers-color-scheme: dark)" srcset="branding/logo-dark.svg">
  <img src="branding/logo.svg" alt="Aegis" width="280">
</picture>

# Aegis Browser

[![Windows (Rust)](https://github.com/Sharingan001/Aegis-browser/actions/workflows/windows.yml/badge.svg?branch=main)](https://github.com/Sharingan001/Aegis-browser/actions/workflows/windows.yml)
[![License: MPL 2.0](https://img.shields.io/badge/license-MPL_2.0-blue.svg)](https://www.mozilla.org/en-US/MPL/2.0/)

A privacy- and security-first browser for Windows, written in Rust. It has its own
window, tabs, storage and protection rules, and draws pages with
[Servo](https://servo.org), an independent engine. It is not based on Firefox or Chromium.

Made by **Kavryn**. Created by **Ishan Munday**.

**Nobody outside the project has reviewed its security yet.** Page code runs in a Windows
sandbox, but do not use Aegis for real banking or hostile pages until then.

[Install](#install) · [Presets](#presets) · [Protection](#protection) ·
[Everyday browsing](#everyday-browsing) · [Limits](#honest-limits) · [Build](#build-and-run)

## Install

You need 64-bit Windows 11. Windows 10 may work, but was not tried. Aegis also runs without the driver of a graphics
card, only slower.

1. Download `aegis-setup.exe` from [Releases](https://github.com/Sharingan001/Aegis-browser/releases).
2. Open it. Windows warns about an unknown publisher, because the project has no code signing
   certificate. "More info" and "Run anyway" go on. Do this only with a file from that page.

It installs for your Windows account only and needs no administrator rights. You choose whether Aegis
appears in the Start menu and on the desktop. Everything it needs is in this one file. Removing it, in
the settings of Windows, keeps your browsing data unless you choose to delete that too.

Aegis looks for updates shortly after it opens. GitHub then sees your IP address and when you use
Aegis. A message says so the first time, and you can turn it off in the settings, under "About".
Tor and disposable windows never do it by themselves. Aegis accepts only updates signed with the
project's key, and installs them only if you say so.

## Presets

A preset decides how strict a window is. Each is a separate process with its own cookies, storage
and settings, and they can be open at the same time.

| Preset | For | What it adds |
|---|---|---|
| **Standard** | Everyday pages | Tracking removed from links, checked downloads, no pages past certificate errors |
| **Guarded** | Pages you trust less | Standard, plus unencrypted pages are refused |
| **Banking** | One bank at a time | Guarded, without optional modules or address bar searches; keeps no history unless you turn it on; no other window can send it a page |
| **Research (Tor)** | Hiding your IP address | All traffic through Tor or not at all, onion addresses, no history or cookies after closing |

Strict, Research strict and Detonation are designed, but refuse to start until the browser can
keep their promises.

**Cells** divide Standard, Guarded and Banking further, for example into Work and Shopping. Each has
its own name, color, cookies, settings, log and downloads folder. A **disposable** Cell keeps nothing when it
closes, except files you download.

## Protection

- **Sandbox:** page code cannot open your files, use the network or start programs.
- **Encrypted DNS:** outside Tor, site names are looked up over HTTPS only, with no fallback.
- **Your network stays yours:** a site cannot reach your router, printer or programs on this computer until you allow it. Aegis asks
  once for each site.
- **Cookies stay with their site:** a site inside another site, such as a tracker, gets no cookies and
  no storage. Click "Encrypted to ..." to allow it for a site that needs it.
- **Ads and trackers are blocked** before a request leaves, with the EasyList and EasyPrivacy lists. Ads
  inside YouTube's films are taken out, as long as YouTube does not change how it sends them. The
  address bar shows how many. You can allow them on a site that needs them.
- **Pages learn little about your computer:** the same number of processors, screen and fonts for everybody, and canvas
  pictures that differ for each site. Research (Tor) also hides your time zone and language.
- **The camera is off** until you allow it for a page, for photos and QR codes. It works only while you see that page,
  and the toolbar shows it and turns it off. Banking and Research (Tor) have none. There is no microphone, and no video calls yet.
- **Link Guard** looks for signs of phishing before a page is requested, on your computer only,
  and says exactly what it found. It asks before the first password on each site, and holds back
  commands that pages put on your clipboard.
- **Trust Ledger:** after a strong warning, Aegis is stricter with that site. It lists the
  reasons, and only you can lower it.
- **Open This Page in Another Cell** hands a page to another Cell or a stricter preset,
  without your sign-in.
- **Site X-ray and Session Sweeper** review a site's security headers, and clear the data of sites
  you no longer visit.
- **Audit log:** what Aegis blocked, handed over or changed, sealed so that edits show.
  It holds site names, never full addresses, and one click clears it.
- **No telemetry and no account.** History, bookmarks, open tabs and the list of downloads stay on
  your computer, locked to your Windows account.
- **Stricter if you want:** HTTPS only, no WebAssembly or script speed-ups, and forgetting everything
  when the window closes.

## Everyday browsing

- **History, bookmarks and a reading list** with search, folders, and import and export of bookmarks from other browsers.
- **Downloads** with progress, cancel, retry and filter. Nothing is requested before you agree.
- **Tabs above the page,** and beside it the ways to all of these lists. If you prefer, the tabs stand beside the page, too, with or without their names.
- **One light** in a black window. Its color says what kind of window you are in, and it goes around the page in Guarded, Banking and Research.
- **A start page** with the last two sites as small pictures, your own shortcuts, picture and clock. It loads nothing from the internet, and the pictures of sites are never saved.
- **Tabs** that move with the pointer, reopen, duplicate, and come back at the next start if you want.
  Pinned tabs always come back. The address bar finds tabs that are already open.
- **Unused tabs rest:** after an hour they give their memory back, and load again when you open them. Never with typed text, sound or a pin.
- **Default browser:** links in other programs open in Standard, if you choose Aegis in Windows.
- **Settings** in 16 groups with search: seven color themes, each dark and light, accent color, font, text size,
  density, animations, search engine, DNS server, cache, start page and shortcuts.
- **Find in page, zoom for each site, pictures of a page, right-click menus, site icons and address suggestions.** Suggestions come from
  your own history and bookmarks.
- **Developer tools** for the console, elements, requests and answers, storage, timing and source. They are off until you turn them
  on, and never available in Banking.

| Shortcut | Does |
|---|---|
| Ctrl+Alt+P | Shows and searches all commands |
| Ctrl+T, Ctrl+W, Ctrl+Shift+T | Opens, closes, reopens a tab |
| Ctrl+Shift+N | Opens or creates a Cell |
| Ctrl+L, Ctrl+F | Goes to the address bar, finds text |
| Ctrl+D, Ctrl+Shift+O | Bookmarks this page, shows bookmarks |
| Ctrl+H, Ctrl+J | Shows history, downloads |
| Ctrl+Shift+Delete | Clears browsing data |
| Ctrl+, | Opens the settings, where you can change shortcuts |

## Honest limits

- **Link Guard misses most phishing.** It knows common tricks, not which sites are fraudulent. An
  encrypted page is not a trustworthy page, and no warning does not mean safe.
- **Nothing here makes you anonymous.** Pages learn little about your computer, but they can tell that it is Aegis,
  and few people use it.
- **Blocking does not stop all tracking.** The lists are as old as your version of Aegis until you ask for new
  ones in the settings, some ads and trackers get through, and others can still recognise the browser in other ways.
  Some sign-in and payment fields inside other sites need your permission first. In Banking, open only the bank.
- Research (Tor) hides your IP address, but it is not Tor Browser: sites may recognise this
  browser, and a site you sign in to knows who you are.
- Outside Tor, sites see the same IP address in every Cell. The DNS server you choose (Quad9 at first)
  sees the names you look up, and your network can still see the sites you connect to.
- **YouTube plays up to 4K, but not everything plays:** no films with copy protection (Netflix, Prime Video), no HDR,
  and no Dolby Atmos (Dolby Digital plays where the maker of the computer has paid for it). VP9 and AV1, which YouTube uses above 1080p, need decoders from the Microsoft Store that most
  Windows 11 computers already have. On a slower computer, sites offer smaller sizes.
- Servo is young: some sites look wrong or do not work, and live chats often do not connect.
- Screen readers can read Aegis's own interface, but not the pages. Every text is English.
- There are no add-ons.

[docs/WINDOWS_PORT.md](docs/WINDOWS_PORT.md) has the exact rules, the measurements and all known limits.
[docs/SYSTEM_DESIGN.md](docs/SYSTEM_DESIGN.md) shows how the parts work together, and how these limits are removed one by one.

## Build and run

You need [Rust](https://rustup.rs), the Visual Studio C++ build tools and [LLVM](https://releases.llvm.org)
in its usual folder (`winget install LLVM.LLVM`). The first build downloads about 270 MB and compiles the whole engine;
later builds only compile Aegis.

```powershell
cargo run --release
cargo run --release -- banking https://example.com
cargo run --release -- research_tor
cargo run --release -- "standard+Work"    # a Cell called Work
cargo run --release -- standard~          # a disposable Cell
```

Start it with `cargo run`, which finds the two files of ANGLE that Aegis draws with. The installer puts them beside the
program. If the build fails with `LNK1104` or "filename or extension is too long", set `CARGO_TARGET_DIR` to a short path.

## Tests

```powershell
cargo test --release
```

This runs the unit tests, then the protection rules and every control of the interface against
the running engine, using only servers on your own computer. One more test uses the real Tor network and
runs only when named: `cargo test --release --test live -- real_tor`.

## Repository

| Folder | Contents |
|---|---|
| `src/` | The browser; `src/window/` has its window and own pages |
| `tests/live.rs` | Tests against the running engine |
| `setup/` | The installer, the license collector and the release scripts |
| `vendor/` | Eleven changed libraries and our own reader of films (named in `CLAUDE.md`) |
| `docs/` | [Phases and rules](docs/WINDOWS_PORT.md), the [audit](docs/AUDIT.md) of features, [decisions](docs/DECISIONS.md), [open checks](docs/VERIFY.md), protocols and the [full design](docs/spec/INDEX.md) |
| `branding/` | Logo, icons and colors |

The earlier Linux version, which configured Firefox, was removed (decisions D-026
and D-029).

## Security and license

Report vulnerabilities as described in [SECURITY.md](SECURITY.md), not in a public issue.
Aegis is under the [Mozilla Public License 2.0](LICENSE). See
[docs/LICENSES_AND_TRADEMARKS.md](docs/LICENSES_AND_TRADEMARKS.md) for the engine and libraries.
