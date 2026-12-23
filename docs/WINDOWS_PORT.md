# Aegis for Windows, in Rust

Aegis is its own browser: a Rust program with its own window, tabs, storage and
protection rules. It no longer starts or configures Firefox (decision D-025).
Work goes one phase at a time, and a phase is done when its checks pass on Windows.

## What is ours and what is not

- **Ours:** everything in `src/`: the window, presets, Link Cleaner, Download
  Inspector, Site X-ray, Session Sweeper, Command Palette and downloads.
- **The engine is [Servo](https://servo.org) 0.9.0**, an independent engine written
  in Rust. It is used unmodified, as a library. It draws pages and runs their code.
- **Servo runs JavaScript with SpiderMonkey**, a C++ component made by Mozilla. No
  mature JavaScript engine for browsers exists in Rust. This is the one large part
  Aegis shares with Firefox.

The Python and shell version stays as the reference until each part has a Rust
replacement that passes the same checks. It only works with Firefox on Linux.

## Phases

| Phase | Result | Done when |
|---|---|---|
| **1. Launcher** | Replaced by phase 2; it configured Firefox | Closed by D-025 |
| **2. Browser, extensions and Banking** | Standard, Guarded and Banking open in our own window; the five extensions are built in | Every rule has a test against the running engine |
| **3. Several presets at once** | Link hand-off between windows, with Banking receiving none; audit log | The Python launcher's tests have passing Rust versions |
| **4. Network** | Encrypted DNS, then Tor with fail-closed start and stop | Leak tests pass with real Tor |
| **5. Isolation** | Page code in a Windows sandbox; Cells; disposable profiles | A page process cannot read the user's files; no data crosses Cells |
| **6. Link Guard and Trust Ledger** | Phishing checks and explained decisions | Each rule is tested; false positives are measured |
| **7. Release** | Installer, signed updates, license file | Clean-machine install works; outside security review is done |

## What phase 2 enforces

| Rule | Standard | Guarded | Banking |
|---|---|---|---|
| Unencrypted pages and downloads | Allowed | Refused, except on this computer | Refused, except on this computer |
| Continuing past a certificate error | Refused | Refused | Refused |
| Link Cleaner, Site X-ray, Session Sweeper | On | On | Off |
| Features that need a site permission (location, camera, notifications) | Off | Off | Off |
| Words typed in the address bar | Search DuckDuckGo | Search DuckDuckGo | Refused |
| Own cookies and storage | Yes | Yes | Yes |

In every preset, downloads need the user's agreement before anything is requested,
suspicious files are held back, and saved files carry the Windows internet mark.
Strict, both Research presets and both Detonation presets refuse to start, because
the engine cannot keep their promises yet.

## Known limits

- **Not ready for real banking or for hostile pages.** Page code runs in the same
  process as the browser, with the user's rights. Servo has no Windows sandbox, so
  an engine bug could expose the whole account until phase 5.
- **No fingerprinting protection and no encrypted DNS yet.** The I3 and N1 levels
  of the running presets are therefore only partly met. The preset panel says so.
- Servo is young. Some sites look wrong or do not work, and video does not play.
- A download is recognized by its address (`.zip`, `.pdf` and so on). Files served
  from other addresses need "Download Current Address" in the Command Palette.
- A form that sends data to such an address is requested again without that data.
- When Link Cleaner changes a link, the destination does not learn which page it
  came from.
- Servo closes a dropdown when it gains focus, so Aegis repeats the click that opened
  it. The page sees that click twice.
- Site X-ray sends one extra request, without cookies. The answer can differ from
  what a signed-in visitor receives.
- Session Sweeper clears cookies, local storage and session storage. Servo offers
  no way to clear a single site's IndexedDB.
- Not built yet: right-click menus, typing through an input method (such as for
  Japanese), color pickers, browser sign-in dialogs, bookmarks and history.
