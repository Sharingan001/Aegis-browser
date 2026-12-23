# Aegis Browser

[![Aegis CI](https://github.com/Sharingan001/Aegis-browser/actions/workflows/ci.yml/badge.svg)](https://github.com/Sharingan001/Aegis-browser/actions/workflows/ci.yml)
[![Engine: Servo](https://img.shields.io/badge/engine-Servo_0.9.0-orange.svg)](https://servo.org)
[![License: MPL 2.0](https://img.shields.io/badge/license-MPL_2.0-blue.svg)](https://www.mozilla.org/en-US/MPL/2.0/)
[![Status: Phase 2d Complete](https://img.shields.io/badge/status-Phase_2d_Complete-brightgreen.svg)](docs/spec/part-13-unified-roadmap.md)

A privacy- and security-first desktop browser. The Windows version is its own Rust browser on the **Servo** engine; the earlier Linux version configures Firefox ESR. Aegis aims to provide multi-level attack-surface reduction, isolated task-specific **Cells**, adaptive phishing protection (Link Guard), and an explainable, auditable security architecture.

---

## ⚠️ Honest Limits (Safety Boundaries First)

In accordance with the foundational tenets of the Aegis blueprint:
- **No Absolute Anonymity Claims:** No browser configuration, security tier, or Tor circuit guarantees complete anonymity or invulnerability. Aegis claims *reduced cross-site linkability* and *attack surface reduction*, never absolute anonymity.
- **HTTPS ≠ Safe:** HTTPS confirms connection encryption and endpoint identity; it does **not** indicate whether a page is safe, benign, or trustworthy.
- **Expected Web Incompatibility:** High-security tiers (S3 Strict, S4 Static) intentionally disable JIT compilation, WebAssembly, WebGL, and JavaScript. Websites requiring these active technologies will degrade or fail by design.
- **Honest Phishing Limits:** Link Guard employs deterministic, local heuristics and reputation signals. It cannot detect zero-day or expertly crafted targeted phishing lures.
- **RFP Crowd Claim:** Under I2 (Uniform), `privacy.resistFingerprinting` is enabled. This is described as "RFP, intended to resemble Tor Browser defaults, unmeasured". No claim is made that the crowd is matched or that blending is achieved.
- **Pre-Release Research Code:** This codebase is currently under active research and rapid engineering. Do **not** deploy in hostile production environments without external review.
- **Developer-Only Settings / Release Blockers:** For local test harness convenience, `config/autoconfig/aegis.cfg` sets `xpinstall.signatures.required=false` and `extensions.autoDisableScopes=0`. These bypass extension signature verification and auto-disable scoping to allow testing unsigned sideloaded extensions. These are strictly developer-only and must be removed prior to any public release. See `docs/VERIFY.md` (VERIFY-DEV-001, VERIFY-DEV-002).

---

## The Three-Axis Security Model

Aegis organizes browser protections along three independent, cumulative axes:

```
                      [S] Surface (Engine Exposure)
                                  ▲
                                  │   S4: Static (No JS, No WebFonts, No WebRTC)
                                  │   S3: Strict (No JIT, No WASM, No WebGL)
                                  │   S2: Guarded (HTTPS-Only, Autoplay Muted)
                                  │   S1: Standard Baseline
                                  │
                                  └────────────────────────► [I] Identity (Fingerprinting)
                                 /    I1: Native (unperturbed)
                                /     I3: FPP Baseline (no canvas noise on ESR 153.5.1)
                               /      I2: Uniform (RFP, intended to resemble, unmeasured)
                              ▼       I4: Minimal-Signals (passive non-script signals hardened)
                      [N] Network (Routing)
                          N0: Direct (Non-canonical / test only)
                          N1: Encrypted DNS (Strict DoH, Network-enabled)
                          N2: Tor (3-Hop Onion + Remote DNS)
                          N3: Tor + User Bridges (Unimplemented / Rejected)
```

### 1. Axis S: Surface (What engine features a page can reach)
* **S1 (Standard):** Baseline security. WebGL, WebAssembly, and JIT compilers enabled. Mixed content blocked; third-party cookie partitioning enforced (dFPI).
* **S2 (Guarded):** HTTPS-only mode enforced; audible autoplay blocked; WebRTC ICE candidates restricted to default local address.
* **S3 (Strict):** JIT compilers (Baseline & IonMonkey) locked **OFF** (pure interpreter); WebAssembly locked **OFF**; WebGL locked **OFF**; MathML and OpenType-SVG fonts disabled.
* **S4 (Static / Detonation):** Client-side JavaScript completely disabled (`<noscript>` beacon verified); remote web fonts disabled; WebRTC completely disabled.

### 2. Axis N: Network (Where traffic is routed)
* **N0 (Direct):** Standard network stack (non-canonical in product path; direct egress without proxy/DoH enforcement). Distinct from true "offline" mode which locks Gecko offline (`network.online = false`, `network.manage-offline-status = false`) and isolates egress.
* **N1 (Strict DoH):** TRR-only mode (locked), no silent plaintext fallback; default resolver Quad9 (user-configurable). Network-enabled clearnet browsing.
* **N2 (Tor):** All traffic routed through a 3-hop Tor SOCKS proxy with remote DNS resolution and strict leak isolation.
* **N3 (Tor + Bridges):** UNIMPLEMENTED. In accordance with R06, N3 is unconditionally REJECTED in the product path and autoconfig `ALLOWED_COMBINATIONS` until Pluggable Transports / bridge plumbing exists.

### 3. Axis I: Identity (What fingerprinting surfaces observe)
* **I1 (Native):** Standard platform headers and capabilities; no fingerprint noise. Referer: full URL; WebRTC: host candidates exposed.
* **I3 (FPP Baseline):** Gecko FPP (`privacy.fingerprintingProtection`) enabled for its engine-default targets (font visibility, timer precision, and others), with remote overrides locked false (D-012). Referer trimmed to origin. WebRTC host candidates suppressed. Preserves local timezone and native window geometry. **HONEST LIMIT (owner decision 2026-10-24, option (a) of A-002 section 0; renamed from 'Site-Keyed Noise'):** the shipped ESR 153.5.1 build applies NO canvas randomization under default FPP — canvas pixels are identical to I1 native on loopback, LAN, and public channels, in normal and private windows; bare `+CanvasRandomization`/`+EfficientCanvasRandomization` overrides are no-ops (pixel-level evidence: `tests/axes/probe_canvas_keying.py`). Sources: mozilla-esr153 `RFPTargetsDefault.inc` + `nsRFPService.cpp` (hg.mozilla.org) define the default target set and the FPP/RFP activation split (`IsTargetActiveForMode`), with per-channel randomization-key gating in `GenerateKey`. **Future option (measured, not adopted):** `privacy.fingerprintingProtection.overrides = "-AllTargets,+CanvasRandomization"` DOES enable stable per-site canvas noise on this build — and the noise is keyed per-container as well (overturning the old 'containers share the noise key' assumption) — but adopting it would disable FPP's other default targets unless explicitly re-added; recorded in A-002 section 0 for a future decision.
* **I2 (Uniform):** `privacy.resistFingerprinting` enabled. UTC timezone, quantized viewport (letterboxing), ~16.67ms timer clamping, spoofed hardware metrics. RFP, intended to resemble Tor Browser defaults, unmeasured crowd.
* **I4 (Minimal-Signals):** Extends I2 with hardening of **non-script passive signals** reachable even when JavaScript is disabled: Accept-Language header normalized to `en-US, en`; remote font loading disabled; cross-origin referrer policy restricted to origin-only. CSS media query normalization (color scheme, resolution, pointer) tracked as OPEN (no pref available in ESR 153, Phase 3).

> **I4 design rationale:** Under S4 (JavaScript disabled), script APIs (`navigator.getGamepads`, etc.) are unreachable regardless of any pref, so pref-gating them in I4 would be security theater. I4 targets passive HTTP and CSS-visible signals that remain active in a static document renderer.

---

## Canonical Presets & Process-Tiered Architecture

Runtime verification on Firefox ESR 153.5.1esr confirmed that compiler and proxy primitives operate at the process level (Decision **D-008**). Under Specification Amendment **A-001**, Aegis enforces levels using a **Process-Tiered Architecture** mapped into canonical presets:

| Preset | N | S | I | Storage | Notes |
| :--- | :---: | :---: | :---: | :--- | :--- |
| **standard** | N1 | S1 | I3 | Persistent | Daily browsing; FPP baseline (no canvas noise on ESR 153.5.1) |
| **guarded** | N1 | S2 | I3 | Persistent | HTTPS-only; FPP baseline |
| **banking** | N1 | S2 | I3 | Persistent | Extensions off instance-wide (D-014); dedicated profile |
| **strict** | N1 | S3 | I2 | Session | JIT/WASM/WebGL off; RFP, unmeasured crowd |
| **research_tor** | N2 | S1 | I2 | Session | Tor; RFP (R2 enforced) |
| **research_strict** | N2 | S3 | I2 | Session | Tor + JIT off; crowd-splitting ACK required |
| **detonation** | N2 | S4 | I2 | Ephemeral RAM | JS off over Tor; R2 enforced |
| **detonation_local** | N1 | S4 | I4 | Ephemeral RAM | Network-enabled static quarantine over DoH (JS off, remote fonts off; passive signals hardened) |

**Concurrency cap:** Maximum 4 concurrently running instances (default, configurable). Presets may exceed 4 and spawn on demand.

**Omitted identity fail-closed:** If `AEGIS_IDENTITY_TIER` is not supplied by the launcher and no profile token is set, the cfg **fails closed to I4**. Auto-resolution from the surface tier is prohibited: it could yield I3 on a Tor surface tier, violating Rule R2 (Tor mode strictly locks Identity to I2). Only the launcher may select a tier, from the preset table.

**Combination rules:** All 64 combinations of (S × I × N) are evaluated by `tools/tier_matrix.py`. 6 are ALLOWED (exact preset match), 24 are MAPPED (promoted to a preset without downgrade), and 34 are REJECTED with a security rationale (including all 16 N3 combinations unconditionally rejected until Pluggable Transports exist). No mapping may decrease the S or I protection level.

---

## What is Built vs. What is Not Yet Built

> **VERIFY Ledger (docs/VERIFY.md) — Honest count as of AUDIT-2026-10:**
> | Status | Count | Meaning |
> |:---|:---|:---|
> | **EFFECTIVE** | **15** | Behavior-tested in a live Firefox instance (not just set) |
> | **SET** | **20** | Pref/policy confirmed present in config; runtime effect unverified |
> | **OPEN** | **17** | Not yet verified against pinned ESR 153.5.1 |
>
> Controls marked SET or OPEN are **not behavior-verified**. Do not treat them as proven security controls. See `docs/VERIFY.md` for the full list.

### ✅ Built, verified, and committed

| Component | Files | Status |
| :--- | :--- | :--- |
| Autoconfig compiler (dual-axis: S + I) | `tools/generate_autoconfig.py`, `config/autoconfig/aegis.cfg` | Generates and drift-checks from JSON specs |
| Surface axis S1..S4 definitions | `config/axes/surface/s*.json` | Cumulative, verified at runtime |
| Identity axis I1..I4 definitions | `config/axes/identity/i*.json` | Cumulative, verified at runtime |
| Multi-axis 4×4×4 combination matrix | `tools/tier_matrix.py` | 64 combinations classified; property test verifies zero downgrades |
| Enterprise policy (tier-independent) | `config/policy/policies.json` | Telemetry, tracking protection, no tier conflicts |
| Runtime test suite (Surface + Identity) | `tests/axes/test_surface_levels.py`, `test_identity_levels.py`, `test_tier_failclosed.py` | Marionette live pref queries + behavioral probes + fail-closed tests |
| Preset-vs-cfg consistency test | `test_identity_levels.py::test_preset_identity_matches_cfg` | Asserts every preset identity is a valid cfg tier; enforces R2 for Tor presets |
| Omitted-identity fail-closed test | `test_identity_levels.py::test_identity_omitted_fails_closed_per_surface` | Proves I4 fail-closed on every surface tier when identity is unset |
| Spec coverage matrix (Part 5.2 + 5.3) | `docs/SPEC_COVERAGE.md` | Four-level grades: Behavior-tested / Pref verified live / Config only / Not yet |
| Cell Indicator WebExtension | `ui/extensions/cell-indicator/` | Placeholder posture display with honest language lint |
| Tier-1 built-in extensions (all 5) | `modules/link-cleaner`, `modules/download-inspector`, `modules/session-sweeper`, `modules/site-xray`, `modules/command-palette` | Live browser tests per module; kill switches; honest permission disclosure; see `docs/SPEC_COVERAGE.md` section 5 for per-module status and measured engine limits |
| N1 strict-DoH tier (Quad9 via IP-literal URL; network fail-closed = NO NETWORK) | `config/axes/network/n*.json`, `tools/generate_autoconfig.py` (triple-axis), `tests/axes/test_network_n1.py` | TRR mode 3 locked; hostname-form DoH leak measured and fixed; netns plaintext-DNS witness; install hard-block |
| FPP canvas pixel-level probe | `tests/axes/probe_canvas_keying.py`, `test_identity_levels.py::test_fpp_canvas_behavior_pixel_level` | Non-loopback origins via `network.dns.localDomains`; raw `getImageData` pixel hashes; proves no default FPP canvas noise on ESR 153.5.1 |
| Option (e) noise-configuration matrix (RECORD ONLY) | `tests/axes/probe_canvas_noise_matrix.py` | Five override configurations x site/container/launch + canvas compatibility self-test; parked, not adopted (A-002) |
| Prototype modules | `prototypes/aegis_modules.py` | Reference implementations: LinkCleaner, DownloadInspector, SessionSweeper, SiteXray |
| SPIKE-005 (surface granularity) | `docs/spikes/SPIKE-005-surface-granularity.md` | Process-tiered hypothesis, approved as working design |
| SPIKE-006 (launcher/orchestrator) | `docs/spikes/SPIKE-006-launcher-orchestrator.md` | Design only; no implementation |
| Spec amendments A-001..A-003 | `docs/spec-amendments/` | PROPOSED; require ratification |
| Decisions log D-001..D-014 | `docs/DECISIONS.md` | Full record of all architectural decisions |

### 🔲 Not yet built

| Component | Spec Reference | Phase |
| :--- | :--- | :--- |
| Launcher / orchestrator (full production implementation, Option S receiver) | SPIKE-008 v2.1 (D-016), A-001 | Phase 3 (Python MVP shipped in `services/launcher/`, D-015; receiver design accepted, no code yet) |
| Network axis 3b (N2 Tor: provisioning, fail-closed, kill tests) | Part 5.4, D-013, D-017, D-018 | torrc + Firefox-pref PROPOSAL awaiting owner review (`docs/design-notes/PHASE3B_TOR_TORRC_PREFS_PROPOSAL.md`); first real Tor run requires in-chat confirmation |

Background-service coverage is bounded to the recorded test windows. Paired fake-SOCKS checks on WSL 2 captured attempts to the expected hostnames for Remote Settings, application updates, extension updates and region lookup only after removing each feature's lock group. Telemetry/Glean, push, device geolocation, media plugins and other background services have **no positive control**. See the [M0 verification status](docs/VERIFY.md#m0-final-fixes-verification).
| Session-sweeper per-origin purge execution | browsingData `origins` is Chrome-only (measured); needs native helper / engine patch / owner decision | Phase 3 |
| Ctrl+Shift+P real-key precedence check (vs New Private Window) | Manual hardware-key verification; automation cannot reach shortcut dispatch | Open |
| Tor integration (N2/N3 network axis, circuit isolation) | SPIKE-004, Part 5.4 | Phase 3 |
| Engine build from source (patches, JIT overrides) | D-010, BUILD.md | Phase 3 |
| CSS media query normalization for I4 (color scheme, resolution, pointer) | VERIFY-I-010 | Phase 3 |
| WebRTC ICE candidate behavioral test (actual candidate inspection) | VERIFY-I-006 | Phase 2d |
| S4 per-origin JavaScript allow-list | SPIKE-001, Part 5.2 row 14 | Phase 3 |
| Per-Cell storage (session/ephemeral RAM profiles) | SPIKE-006, Part 5.2 row 15 | Phase 3 |
| Extension policy enforcement (S3 built-in only, S4 none) | VERIFY-S-015, Part 5.2 row 16 | Phase 2d |
| Permission matrix (notifications, location, camera, mic deny) | VERIFY-S-005 | Phase 2d |
| HTTPS-first upgrade behavioral test | VERIFY-S-002, Part 5.2 row 1 | Phase 2d |
| Download quarantine browser integration | VERIFY-S-016, Part 5.2 row 8 | Phase 2d |

---

## Repository Structure

```
Aegis/
├── .github/
│   └── workflows/ci.yml            # Automated CI workflow for tests & static checks
├── config/
│   ├── autoconfig/
│   │   ├── autoconfig.js           # Mozilla autoconfig loader (sandbox enabled)
│   │   └── aegis.cfg               # Generated ASCII autoconfig (lockPref & fail-closed logic)
│   ├── axes/
│   │   ├── surface/                # s1.json .. s4.json (Surface axis S1..S4)
│   │   └── identity/               # i1.json .. i4.json (Identity axis I1..I4)
│   └── policy/
│       └── policies.json           # Tier-independent Mozilla enterprise policies
├── docs/
│   ├── spec/                       # Complete 20-part master blueprint
│   ├── spec-amendments/
│   │   ├── A-001.md                # Process-Tiered Architecture (PROPOSED)
│   │   ├── A-002.md                # I3 renamed FPP Baseline (owner-accepted with section 0 corrections)
│   │   └── A-003.md                # Anchored Cells use I3 + extension isolation (PROPOSED)
│   ├── spikes/
│   │   ├── SPIKE-005-surface-granularity.md
│   │   └── SPIKE-006-launcher-orchestrator.md
│   ├── design-notes/
│   │   └── PHASE2C_PRESETS_AND_TIER_MAPPING.md
│   ├── BUILD.md                    # Environment preparation and fast-path setup
│   ├── DECISIONS.md                # Architectural decisions log (D-001 – D-014)
│   ├── LICENSES_AND_TRADEMARKS.md  # Legal audit and Mozilla trademark compliance
│   ├── SPEC_COVERAGE.md            # Part 5.2 & 5.3 implementation & verification matrix
│   └── VERIFY.md                   # Living verification log against pinned ESR
├── prototypes/
│   ├── aegis_modules.py            # Reference implementations (LinkCleaner, DownloadInspector, SessionSweeper, SiteXray)
│   ├── aegis_psl.py                # Public Suffix List multi-tenant isolation engine
│   ├── linkguard_prototype.py      # Link Guard heuristics & lure scoring
│   └── test_aegis.py               # 27 unit tests verifying prototype functionality
├── tests/
│   ├── axes/
│   │   ├── test_surface_levels.py  # Surface S1..S4 runtime enforcement & Marionette assertions
│   │   ├── test_identity_levels.py # Identity I1..I4 runtime enforcement, fail-closed, FPP override
│   │   ├── test_tier_failclosed.py # Surface fail-closed tier validation (unset, invalid, mismatch)
│   │   └── test_tier_matrix.py     # 4×4×4 combination matrix; property: zero downgrades
│   ├── fixtures/                   # Test pages, mock beacons, and micro-benchmarks
│   ├── tools/
│   │   └── local_test_server.py    # Local HTTP test server fixture handler
│   ├── ui/
│   │   └── test_cell_indicator.py  # UI, theme, manifest, and honest language lint tests
│   └── runner.sh                   # Master local test runner (11 test suites)
├── tools/
│   ├── generate_autoconfig.py      # Dual-axis (S+I) generator & drift checker
│   ├── tier_matrix.py              # 4×4×4 multi-axis combination matrix engine
│   └── setup_fastpath_profile.sh   # ESR fast-path profile setup & verification tool
├── ui/
│   ├── extensions/cell-indicator/  # Built-in Cell Indicator WebExtension prototype
│   └── theme/                      # Aegis branding palette, manifest, and icons
├── upstream/
│   └── VERSION                     # Pinned engine version (153.5.1esr)
├── CLAUDE.md                       # Development instructions and reporting constraints
└── SECURITY.md                     # Security policy and vulnerability disclosure guide
```

---

## Windows (Rust)

On Windows, Aegis is its own browser, written in Rust on the independent
[Servo](https://servo.org) engine. It does not use or change Firefox.
[docs/WINDOWS_PORT.md](docs/WINDOWS_PORT.md) lists what works, what each preset enforces, and the limits.

**Do not use it for real banking yet.** Page code is not in a sandbox on Windows until phase 5.

You need Rust and the Visual Studio C++ build tools. The first build downloads about 260 MB and
compiles the whole engine; later builds only compile Aegis.

```powershell
cargo build --release
.\target\release\aegis.exe standard
.\target\release\aegis.exe banking https://example.com
```

If linking fails with `LNK1104`, the folder path is too long: set `CARGO_TARGET_DIR` to a short path.

Tests: `cargo test --release` runs the unit tests and the rules against the running engine,
using only servers on your own computer.

The sections below describe the earlier Linux version, which configured Firefox.
## Getting Started & Fast-Path Setup

### Prerequisites
- Linux x86_64 desktop (tested on Arch Linux / Ubuntu).
- Python 3.10+ with standard library.
- Git, GnuPG, and standard POSIX utilities (`curl`, `awk`, `tar`).

### Fast-Path Environment Setup
To download and run against the verified, pinned Firefox ESR 153.5.1esr binary without compiling from source:

```bash
# 1. Download Firefox ESR tarball and cryptographic checksums
mkdir -p downloads
cd downloads
curl -LO https://ftp.mozilla.org/pub/firefox/releases/153.5.1esr/linux-x86_64/en-US/firefox-153.5.1esr.tar.xz
curl -LO https://ftp.mozilla.org/pub/firefox/releases/153.5.1esr/SHA256SUMS
curl -LO https://ftp.mozilla.org/pub/firefox/releases/153.5.1esr/SHA256SUMS.asc

# 2. Verify SHA-256 hash and Mozilla GPG signature
sha256sum --ignore-missing -c SHA256SUMS
gpg --verify SHA256SUMS.asc SHA256SUMS

# 3. Extract into ignored firefox-esr/ directory
cd ..
tar -xf downloads/firefox-153.5.1esr.tar.xz
mv firefox firefox-esr

# 4. Provision fast-path configuration and profiles
bash tools/setup_fastpath_profile.sh
```

---

## Running Verification Tests

Aegis includes automated tests across unit logic, static compliance, and live browser runtime enforcement:

### Windows development checks

With Git, PowerShell and Python 3.10 or newer, run this from the checkout:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\tests\runner.ps1
```

The Windows runner checks test counts, generated configuration and selected portable
suites. Run the full Bash suite on Linux or a working WSL 2 distribution. For M0
Firefox and namespace verification, use the
[M0 acceptance commands](docs/M0-FINAL-REVIEW.md#linux-acceptance-runs).

### 1. Master Test Suite (All 11 Check Suites)
```bash
bash tests/runner.sh
```
Executes:
1. Prototype unit tests (27 tests: PSL, Link Guard, Modules, Session Sweeper).
2. `docs/VERIFY.md` format and section verification.
3. `docs/DECISIONS.md` existence and format validation.
4. `upstream/VERSION` integrity check.
5. `config/policy/policies.json` validation (disallows unauthorized underscore keys).
6. Autoconfig ASCII check & Single-Source-of-Truth drift verification (`tools/generate_autoconfig.py --check`).
7. `docs/LICENSES_AND_TRADEMARKS.md` presence and legal requirement check.
8. UI, theme, branding, and Cell Indicator tests (including honest language lint).
9. Surface levels runtime enforcement (S1..S4), Marionette effective pref queries, and fail-closed tests.
10. Multi-axis 4×4×4 combination matrix tests (all rules verified, zero-downgrade property).
11. Identity levels runtime enforcement (I1..I4), FPP override probes, omitted-identity fail-closed, and preset-vs-cfg consistency.

### 2. Python Prototype Unit Tests
```bash
cd prototypes && python3 -m unittest test_aegis -v
```

### 3. Autoconfig Drift Check
```bash
python3 tools/generate_autoconfig.py --check
```

### 4. Individual Test Suites
```bash
python3 -m unittest tests/axes/test_identity_levels.py -v
python3 -m unittest tests/axes/test_tier_matrix.py -v
```

---

## Security & Vulnerability Reporting

If you discover a vulnerability or security bypass in Aegis:
- **Do not open a public GitHub issue.**
- Review our disclosure guidelines in [`SECURITY.md`](SECURITY.md).
- Follow responsible disclosure practices.

---

## License

Aegis Browser is free and open-source software licensed under the **Mozilla Public License 2.0 (MPL-2.0)**. See [`docs/LICENSES_AND_TRADEMARKS.md`](docs/LICENSES_AND_TRADEMARKS.md) for full licensing, third-party component acknowledgments, and Mozilla trademark guidelines.
