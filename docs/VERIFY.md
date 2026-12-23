# Aegis Browser - VERIFY Log

All unverified preferences, policies, and APIs must appear here before they are used in
code or config. Status: OPEN (not yet verified), VERIFIED (checked against pinned ESR),
RESOLVED (implemented and tested).

**Pinned ESR:** Firefox 153.5.1esr  
**Source for verification:** Mozilla policy templates, about:config, and Firefox source docs
at https://firefox-source-docs.mozilla.org/ - always against the 153 ESR tag.

---

## ESR Version

| ID | Item | Status | Notes |
|---|---|---|---|
| VERIFY-ESR-001 | Firefox ESR current version = 153.5.1 | VERIFIED | Confirmed 2026-10-23 from Mozilla organizations/all/ (data-esr-versions="153.5.1"). Tarball SHA-256 e289bdc532decf2b54dea9b5ac64cf6f84a62eeec4d4a9ec2f69590f61b0ff1c verified against SHA256SUMS. GPG detached signature SHA256SUMS.asc verified using Mozilla Software Releases key (Primary Fingerprint: 14F2 6682 D091 6CDD 81E3 7B6D 61B7 B526 D98F 0353, Subkey: 827E 6586 0867 9618 CD34 9F93 678E 455D 7676 7AA3). Signing key fingerprint compared against official Mozilla support page: https://support.mozilla.org/en-US/kb/authenticate-firefox-architecture-integrity |

---

## Axis S: Surface level preferences

All policy/pref names below are from spec Part 5.2 and must be verified against ESR 153.

| ID | Pref / Policy name | Axis level | Status | Notes |
|---|---|---|---|---|
| VERIFY-S-001 | `dom.security.https_only_mode` | S2+ | VERIFIED (SET via autoconfig) | In aegis.cfg: locked true in S2, S3, S4 tiers. Verified in prefs. |
| VERIFY-S-002 | `dom.security.https_only_mode_ever_enabled` | S1+ | OPEN | Verify family of prefs |
| VERIFY-S-003 | `network.cookie.cookieBehavior` (partitioning value) | S1+ | VERIFIED (SET via autoconfig) | Value 5 (dFPI total cookie protection) locked in aegis.cfg baseline. |
| VERIFY-S-004 | `media.autoplay.default` | S2/S3 | VERIFIED (SET via autoconfig) | In aegis.cfg: locked 1 (block audible) in S2; locked 5 (block all) in S3/S4. |
| VERIFY-S-005 | Permission policy prefs (notifications, location, camera, mic) | S2/S3/S4 | OPEN | Verify pref names for default-deny behavior |
| VERIFY-S-006 | Protocol handler policy | S2+ | OPEN | Verify policy/pref name for dangerous handler blocking |
| VERIFY-S-007 | `javascript.options.baselinejit` | S3/S4 | VERIFIED (EFFECTIVE via autoconfig) | In policies.json: REJECTED by ESR 153 for stability reasons. In aegis.cfg: VERIFIED EFFECTIVE via lockPref; execution bench showed 103ms vs 27ms JIT on S1. |
| VERIFY-S-008 | `javascript.options.ion` | S3/S4 | VERIFIED (EFFECTIVE via autoconfig) | In policies.json: REJECTED by ESR 153 for stability reasons. In aegis.cfg: VERIFIED EFFECTIVE via lockPref. |
| VERIFY-S-009 | `javascript.options.wasm` | S3/S4 | VERIFIED (EFFECTIVE via autoconfig) | In policies.json: REJECTED by ESR 153 for stability reasons. In aegis.cfg: VERIFIED EFFECTIVE via lockPref; typeof WebAssembly is undefined in DOM on S3/S4. |
| VERIFY-S-010 | `webgl.disabled` | S3/S4 | VERIFIED (EFFECTIVE via autoconfig) | In policies.json: REMOVED to avoid global conflict with S1/S2. In aegis.cfg: default false in S1/S2; locked true in S3/S4. getContext("webgl") returns null in S3/S4. |
| VERIFY-S-011 | WebGPU pref name | S3/S4 | OPEN | Spec says "WebGPU pref" - find actual pref name in ESR 153 |
| VERIFY-S-012 | `gfx.font_rendering.opentype_svg.enabled` | S3/S4 | VERIFIED (SET via autoconfig) | Locked false in aegis.cfg for S3/S4. |
| VERIFY-S-013 | `mathml.disabled` | S3/S4 | VERIFIED (SET via autoconfig) | Locked true in aegis.cfg for S3/S4. |
| VERIFY-S-014 | `gfx.downloadable_fonts.enabled` | S4 | VERIFIED (SET via autoconfig) | Locked false in aegis.cfg for S4 minimal surface. |
| VERIFY-S-015 | Extension policy (built-in only in S3, none in S4) | S3/S4 | OPEN | Verify enterprise policy key name in ESR 153 |
| VERIFY-S-016 | Download policy (quarantine, no auto-open) | S3/S4 | OPEN | Verify mechanism in ESR 153 |
| VERIFY-S-017 | Policy key `HttpsOnlyMode` | S2+ | VERIFIED (REMOVED from policies.json) | Removed from policies.json to avoid locking S1. Enforced per-tier via `dom.security.https_only_mode` in aegis.cfg (false in S1; locked true in S2+). |
| VERIFY-S-018 | Policy key `DisableTelemetry` | all | VERIFIED (SET via policy) | In policies.json: ACCEPTED. about:policies shows DisableTelemetry=true. |
| VERIFY-S-019 | Policy key `EnableTrackingProtection` with `Fingerprinting` + `Cryptomining` | all | VERIFIED (SET via policy) | In policies.json: ACCEPTED. about:policies shows EnableTrackingProtection with Value=true, Locked=true. |
| VERIFY-S-020 | Policy key `DNSOverHTTPS` with `Locked` flag | N1 | OPEN | Removed from global policies.json to allow direct DNS in N0; reserved for N1 tier-specific configuration. |
| VERIFY-S-021 | Autoconfig mechanism: `autoconfig.js` + `.cfg` file | all | VERIFIED (EFFECTIVE) | Confirmed functional in ESR 153; successfully applies lockPref calls for prefs restricted by policies.json. |
| VERIFY-S-022 | Autoconfig sandbox: check whether `getenv` or profile path inspection is available | S-axis | VERIFIED (EFFECTIVE via getenv and getPref) | In ESR 153 with `general.config.sandbox_enabled: true`, XPCOM (`Components` & `Services`) is strictly undefined in the autoconfig sandbox (correcting earlier spike finding where env var masked XPCOM failure). `getenv('AEGIS_SURFACE_TIER')` is natively available in the sandbox. Profile-level tier selection is read via `getPref('aegis.profile.tier')` (populated from profile `user.js` before cfg evaluation). Proven effective at runtime with zero environment variable present. |
| VERIFY-S-023 | `javascript.enabled` | S4 | VERIFIED (EFFECTIVE via autoconfig) | Locked false in S4 tier and fail-closed state. Proven effective at runtime via `<noscript>` beacon triggering and zero `<script>` execution. |
| VERIFY-S-024 | `media.peerconnection.enabled` | S4 | VERIFIED (SET via autoconfig) | Locked false in aegis.cfg for S4 minimal surface. |

---

## Axis I: Identity level preferences

**Status definitions:**
- **VERIFIED (EFFECTIVE):** A behavioral test (DOM probe, timing check, network probe) confirmed the protection has a measurable effect in the running engine. This is the highest grade.
- **VERIFIED (SET):** A live Marionette chrome-context query (`Services.prefs`) confirmed the pref is set/locked to the expected value in-memory. The pref was not independently exercised at the behavioral level beyond the query itself.
- **OPEN:** Not yet verified against the pinned ESR.

| ID | Pref / Policy name | Axis level | Status | Notes |
|---|---|---|---|---|
| VERIFY-I-001 | `privacy.resistFingerprinting` | I2/I4 | VERIFIED (EFFECTIVE) | Behavioral: Phase 2b probe confirmed UTC timezone spoofing (`getTimezoneOffset() == 0`), rounded viewport geometry, and timer clamping to ~16.67ms. `test_i2_runtime_enforcement` (Marionette) confirms pref locked true. Resembles Tor Browser defaults, unmeasured crowd. |
| VERIFY-I-002 | `privacy.fingerprintingProtection` and sub-prefs | I3 | VERIFIED (SET) | Marionette query confirms FPP locked true and remoteOverrides locked false (D-012). The earlier behavioral claim ("-CanvasRandomization alters canvas readback") is WITHDRAWN (2026-10-24): pixel-level, non-loopback testing (`test_fpp_canvas_behavior_pixel_level`, `tests/axes/probe_canvas_keying.py`) shows default FPP applies NO canvas randomization on ESR 153.5.1, and the prior toDataURL evidence was a session-unique PNG encoding artifact (PNG hashes differ across launches while pixel hashes are identical). The overrides pref mechanism itself IS behaviorally effective for `+AllTargets` (per-readback random noise). Kept at VERIFIED (SET). |
| VERIFY-I-003 | `privacy.resistFingerprinting.letterboxing` | I2/I4 | VERIFIED (SET) | Marionette query confirmed pref locked true in I2/I4. Behavioral test (viewport quantization measurement) not yet run; labeled VERIFIED (SET) only. |
| VERIFY-I-004 | Timer precision reduction: `privacy.reduceTimerPrecision` + RFP | I2+ | VERIFIED (EFFECTIVE) | Behavioral: Phase 2b probe confirmed timer clamping to 16.667ms frame-rate steps under RFP. Marionette confirms `privacy.reduceTimerPrecision: true`. |
| VERIFY-I-005 | Canvas randomization under FPP (`CanvasRandomization` / `EfficientCanvasRandomization` targets) | I3 | OPEN (prior EFFECTIVE claim invalidated) | INVALIDATED 2026-10-24: pixel-level behavioral testing on NON-LOOPBACK origins (a.test/b.test via `network.dns.localDomains`, SHA-256 of `getImageData` raw pixels; see `tests/axes/probe_canvas_keying.py` and `test_fpp_canvas_behavior_pixel_level`) proves default FPP applies NO canvas randomization on ESR 153.5.1 — pixel hash equals I1 native, stable across launches, identical on loopback and non-loopback, in normal and private windows. `+CanvasRandomization` and `+EfficientCanvasRandomization` overrides have no behavioral effect on this build; only `+AllTargets` enables canvas noise, and that noise is per-readback random (RFP-like), NOT stable site-keyed noise. The old "site-keyed noise / container-keying" evidence (toDataURL on 127.0.0.1) was a PNG encoding artifact. OWNER DECISION 2026-10-24 (A-002 section 0 option (a)): I3 renamed 'FPP Baseline' with NO canvas-noise claim; +AllTargets not adopted. Sources: mozilla-esr153 `RFPTargetsDefault.inc` (default target list) and `nsRFPService.cpp` (`IsTargetActiveForMode`: RFP activates ALL targets, FPP only `sEnabledFingerprintingProtections`; `GenerateKey` gates per-channel randomization keys) via hg.mozilla.org. NEW MEASUREMENT (2026-10-24): overrides `-AllTargets,+CanvasRandomization` DO produce stable per-site noise, keyed per-container as well (probe: a.test != b.test; container1 != container2; stable within page) — recorded as a future option, not adopted. OPTION (e) MATRIX (2026-10-24, `tests/axes/probe_canvas_noise_matrix.py`, RECORD ONLY — not adopted in any tier): A default = no noise; B `+CanvasRandomization` alone = NO effect (tokens modify the compiled default set incrementally per mozilla-esr153 `CreateOverridesFromText`, and the default set already names CanvasRandomization — the source-vs-binary default-noise discrepancy remains OPEN upstream); C `-AllTargets,+CanvasRandomization` = stable per-site, per-container noise, re-keyed per launch (session-scoped key); D = C plus the five non-canvas ESR153 default targets re-added = same noise behavior with defaults active (the viable string if ever adopted); E = D plus `+EfficientCanvasRandomization` = noise DISAPPEARS (native readback) — Efficient must NOT be included. Compatibility: all configurations pass the canvas self-test (draw/fillText/toDataURL/getImageData/putImageData/drawImage/render sanity) on local test pages. CLASSIFIER HYPOTHESIS (owner question, 2026-10-24): NOT CONFIRMED — source review of mozilla-esr153 `nsContentUtils::ShouldResistFingerprinting(nsIChannel*, RFPTarget)` and `nsRFPService.cpp` finds NO URL-classifier/fingerprinting-annotation gate on FPP activation (gates are: pref target-set membership, PDF.js exemption, ETP-toggle exemption [FPP only], cookie-jar overrides, scheme exemptions, exempted-domains list); empirically negative: `privacy.fingerprintingProtection.testing=true` (no effect), `granularOverrides` in three formats (no effect), PB mode (no noise), classifier table prefs unset on this build. The default-no-noise puzzle remains OPEN; I3 documentation is NOT changed to claim classifier-scoped activation. |
| VERIFY-I-006 | `media.peerconnection.ice.no_host` | I2/I3/I4 | VERIFIED (SET) | Marionette query confirmed pref locked true in I2, I3, I4. Behavioral test (actual WebRTC ICE candidate inspection) not yet run; labeled VERIFIED (SET) only. |
| VERIFY-I-007 | `network.http.referer.trimmingPolicy` | I2/I3/I4 | VERIFIED (SET) | Marionette query confirmed value 2 (origin only cross-origin) in I2, I3, I4. Behavioral test (measured Referer header in HTTP request) not yet run; labeled VERIFIED (SET) only. |
| VERIFY-I-008 | `intl.accept_languages` normalization | I4 | VERIFIED (SET) | I4 locks `intl.accept_languages: "en-US, en"`. Marionette query verifies pref value. Behavioral test (header probe to local server) not yet run; labeled VERIFIED (SET) only. |
| VERIFY-I-009 | `gfx.downloadable_fonts.enabled` disabled in I4 | I4 | VERIFIED (SET) | I4 locks `gfx.downloadable_fonts.enabled: false`. Marionette query verifies pref. Behavioral test (@font-face fallback probe) not yet run; labeled VERIFIED (SET) only. Rationale: closes remote-font timing side channel and CSS glyph enumeration in static quarantine. |
| VERIFY-I-009b | `network.http.referer.XOriginPolicy` | I4 | VERIFIED (SET) | I4 locks `network.http.referer.XOriginPolicy: 2` (origin only on cross-origin). Marionette query verifies pref. |
| VERIFY-I-010 | CSS media query normalization (`prefers-color-scheme`, `resolution`, `pointer`, `hover`) | I4 | OPEN | CSS media query values are emitted passively and are a non-script identity signal. No pref in ESR 153 normalizes these. Normalization requires a patch not yet available. Tracked for Phase 3. |

### Network axis (N1, Phase 3a)

| ID | Pref / Policy name | Axis level | Status | Notes |
|---|---|---|---|---|
| VERIFY-N-001 | `network.trr.mode: 3` (TRR-only) | N1 | VERIFIED (EFFECTIVE) | `test_network_n1.py`: pref LOCKED and equal to 3 in the running engine under N1; resolver-death test proves fail-closed (dead DoH resolver => DNS error page, never a silent plaintext fallback); netns witness proves ZERO plaintext UDP:53 queries under N1 (control N0 shows the witness works). |
| VERIFY-N-002 | `network.trr.uri` (Quad9 default, IP-LITERAL form) | N1 | VERIFIED (SET) | `https://9.9.9.9/dns-query` set (unlocked: user-configurable, D-018). Endpoint live-verified: HTTP 200, cert valid for the IP. MEASURED: the hostname form leaks the resolver hostname to native plaintext DNS when the resolver is unreachable (96-180 queries; bootstrapAddress and ECH-off do not help) — the IP-literal form is witness-verified to produce ZERO plaintext queries. |
| VERIFY-N-003 | TRR exclusion lists | N1 | VERIFIED (EFFECTIVE) | `excluded-domains` (default "") and `builtin-excluded-domains` (default "localhost,local" — a native-DNS bypass channel) are LOCKED EMPTY under N1 (D-018). `.local` itself goes to mDNS multicast, not unicast :53 (measured). |
| VERIFY-N-004 | Offline discipline: `network.dns.localDomains` under TRR-only | N1 | VERIFIED (EFFECTIVE) | localDomains entries resolve internally under mode 3: local fixture pages load with no DNS (test_06), so the offline test suite never contacts Quad9. |
| VERIFY-N-005 | Network fail-closed to NO NETWORK | axis | VERIFIED (EFFECTIVE) | Omitted, invalid (N9), and env/profile-mismatch network tiers all resolve to a LOCKED dead proxy (127.0.0.1:9, no bypass) with `aegis.network.fail_closed=true`; an unknown-tier instance cannot load any non-loopback page (behavioral test). Loopback stays reachable: Firefox hardcodes loopback proxy-bypass (measured engine fact). |
| VERIFY-N-006 | `xpinstall.enabled` hard-block + `InstallAddonsPermission` | all tiers | VERIFIED (EFFECTIVE) | xpinstall.enabled LOCKED false via generated autoconfig; behavioral: navigating to a real .xpi installs NOTHING (AddonManager unchanged); per-profile sideloads still load ACTIVE. PRODUCT DECISION (D-018 §5): this blocks ALL web-initiated installs INCLUDING from addons.mozilla.org. Honest note: `Services.policies.isAllowed("Install")` is not this policy's observable on this build. |
| VERIFY-N-007 | ECH (`network.dns.echconfig.enabled`) | record-only | VERIFIED (SET) | Default TRUE on ESR 153.5.1 (both DoH and HTTP/3 variants). RECORD-ONLY per D-017: observed, not configured. |
| VERIFY-N-008 | Proxy-bypass prefs (3b input) | N2 (future) | VERIFIED (SET) | Names verified live: `network.proxy.no_proxies_on` (default ""), `network.proxy.allow_hijacking_localhost` (default false), `network.proxy.type` (default 5). Tor tiers must lock these; tests in 3b. Loopback proxy-bypass is HARDCODED in the engine (measured) — the Tor tier overrides it via allow_hijacking_localhost=true (verified 2026-10-25: local listener unreached, attempt lands on the SOCKS proxy; D-018 §1 rev). |
| VERIFY-N-010 | Tor Expert Bundle pin (provisioning) | N2 | VERIFIED (SET) | See `tor/PIN.md`: v15.0.26 tarball SHA-256 `19cf1872...e87f4a` matches the GPG-verified `sha256sums-signed-build.txt`; both `.asc` signatures Good from Tor Browser Developers key `EF6E 286D DA85 EA2A 4BA7 DE68 4E2C 6E87 9329 8290` (owner-verified fingerprint); primary expiry 2030-11-18, signing subkey 022D A248... D62D 07D9 expiry 2028-11-28 (gpg-printed; owner-stated 2027-07-15 differs — flagged). Not extracted, not executed. |
| VERIFY-N-009 | Witness window coverage (background services) | N1/N0 | **DOWNGRADED (AUDIT-2026-10, C5)** | Fixed 12s post-startup window + link-status trigger: the N0 control shows the UDP:53 sink observing ~122-130 startup/background-service queries (firefox.settings, aus5, update.googleapis, openh264) plus 200+ nav-driven queries; N1 shows ZERO plaintext UDP:53 queries in that window. **CLAIM CORRECTED: the witness only observes UDP:53. It does NOT cover DoH egress (TLS to 9.9.9.9:443), SOCKS CONNECTs, or HTTP(S) background pings. The cfg contains no prefs that lock off app.update, GMP, remote settings, or openH264 background services. 'Services locked off' is unproven. OPEN pending C5 fix and witness extension.** |


---

## Axis N: Network level preferences

| ID | Pref / Policy name | Axis level | Status | Notes |
|---|---|---|---|---|
| VERIFY-N-001 | `network.proxy.type` values | N2/N3 | OPEN | Verify correct integer values for SOCKS in ESR 153 |
| VERIFY-N-002 | `network.proxy.socks` and `network.proxy.socks_port` | N2/N3 | OPEN | Verify pref names in ESR 153 |
| VERIFY-N-003 | `network.proxy.socks_remote_dns` | N2/N3 | OPEN | Critical for Tor - verify pref name and that remote DNS works in ESR 153 |
| VERIFY-N-004 | `network.trr.mode` (strict mode value) | N1 | OPEN | Verify correct integer for strict DoH (no plaintext fallback) in ESR 153 |
| VERIFY-N-005 | Proxy bypass list emptying mechanism | N2/N3 | OPEN | Verify how to ensure no bypass in ESR 153 |

---

## Open design spikes (not VERIFY items, but tracked here)

| ID | Spike | Phase | Status |
|---|---|---|---|
| SPIKE-001 | S4 per-origin JavaScript control: system extension with privileges vs engine patch. Compare options, risks, recommendation. | Phase 2 | OPEN |
| SPIKE-002 | I3 seeded noise: evaluate `privacy.fingerprintingProtection` sub-prefs in ESR 153 for native seeded canvas/audio noise before building custom implementation. | Phase 2 | RESOLVED (Phase 2b report, D-012) |
| SPIKE-003 | Which S levels are acceptable in Tor mode after crowd-analysis measurements (spec R2 rule)? | Phase 3/R | OPEN |
| SPIKE-004 | Per-Cell Tor circuit isolation: supported by existing proxy mechanisms or requires engine patch? | Phase 4 | OPEN |
| SPIKE-005 | Instance-wide autoconfig vs per-Cell Surface levels: evaluate process-per-tier, per-profile autoconfig (VERIFY-S-022), Tor-style restart, and engine patches (D-008). | Phase 2 | OPEN |

---


## Stabilization review — 2026-11-12

R01/R02 regression coverage is recorded in `docs/evidence/stabilization-1.txt`.
The checks cover exact listener validation, durable domain-only handoff intent,
open/write/fsync failure before dispatch, failure after dispatch, and refusal to
reuse a recorder after an uncertain write. Live browser integration includes an
injected audit failure with unchanged target URL and intent/outcome log ordering.
These checks do not establish real Tor routing or close the egress-witness issues.

CI now checks declared suite counts before execution and runs the stabilization
suite. The shell runner labels its aggregate as SECTION counts; individual test
counts and skip reasons remain in unittest output. Structured aggregate reporting
and mandatory network-witness skip policy remain follow-up R08 work.

---

## ⚠️ Developer-Only / Release-Blocker Settings (Package 2 — R03/R04/R05)

The following preferences are set in `config/autoconfig/aegis.cfg` **for
development and local testing only**. They MUST be removed or reversed before
any public or end-user release. Each is a release blocker.

| ID | Pref | Current dev value | Release action required | Notes |
|---|---|---|---|---|
| VERIFY-DEV-001 | `xpinstall.signatures.required` | `false` (LOCKED) | **Remove lock; set to `true`** | Signature checking is disabled in `aegis.cfg` line 38 to allow loading unsigned test extensions locally. In production, all extensions must be signature-verified by Mozilla. Setting this false in a released build allows arbitrary malicious extensions to load silently. **RELEASE BLOCKER.** |
| VERIFY-DEV-002 | `extensions.autoDisableScopes` | `0` (LOCKED) | **Remove lock; restore default (`15`)** | Setting to 0 prevents Firefox from auto-disabling extensions installed in profile or application scope on first launch, enabling local test extensions to stay active. In production, extensions installed outside the user profile must be re-evaluated by the engine. Leaving this at 0 in a released build allows persistent sideloaded extensions to bypass the auto-disable safety check. **RELEASE BLOCKER.** |

> [!CAUTION]
> These two prefs together effectively bypass Firefox's extension security model.
> Any released build containing both `xpinstall.signatures.required=false` and
> `extensions.autoDisableScopes=0` can be silently exploited by an attacker who
> can write to the Firefox installation directory or profile.
> These are present in the development autoconfig for local test harness convenience
> only and must not ship to end users.


## Update review — 2026-11-17

Package 3 claims require the qualifications in [the package 3 review correction](REVIEW-PACKAGE3-CORRECTIONS.md).
Per-feature activation and individual-lock A/B suppression remain OPEN. Synthetic navigation to a service hostname only proves sensor visibility.
The NONE offline-preference source check does not establish the hostile-content/occupied-proxy-port acceptance criterion for R06.
The inventory report does not run stock-pref or egress measurements; historical numeric summaries are not current verification.


## Static-vs-Behavioral Claim Audit Table (Package 4 / M0 Closure)

Audit of all claims in `README.md`, `docs/DECISIONS.md`, `docs/VERIFY.md`, and `docs/SPEC_COVERAGE.md`.
Every claim resting solely on static checks or doc-greps has been either upgraded with a behavioral test or explicitly downgraded.

| ID | Claim Extract | Source Doc | Test Reference | Classification | Action Taken / Live Status |
|---|---|---|---|---|---|
| CLAIM-01 | N3 (Tor + Bridges) fail-closed rejection | README.md, DECISIONS.md (D-023) | `test_n3_rejected_by_tier_matrix`, `test_n3_fails_closed_in_running_engine` | Behavioral | **Behavioral test added**: Verified in live Firefox ESR engine via Marionette that S1/I2/N3 sets `active_tier=NONE`, `fail_closed=true`, `network.online=false`, and proxy port 9. |
| CLAIM-02 | Fail-closed NONE offline proxy isolation | DECISIONS.md (D-013, D-023) | `test_browser_level_offline_hostile_listener` | Behavioral (historical) | The archived Package 4 run observed a local listener accepting traffic. The expanded WSL 2 comparison failed. See the 2026-11-21 results below. |
| CLAIM-03 | MOZ_REMOTE_SETTINGS_DEVTOOLS scoping | DECISIONS.md (D-022, D-023) | `test_moz_remote_settings_devtools_3way_environment` | Behavioral (launcher unit) | Tests inherited-variable handling in the launcher. This particular three-case test does not launch Gecko or measure polling. |
| CLAIM-04 | xpinstall.signatures.required=false | docs/VERIFY.md, README.md | `test_doc_xpinstall_signatures_in_verify` | Static | **Claim downgraded**: Identified as development-only setting; signature verification is an absolute release blocker. |
| CLAIM-05 | extensions.autoDisableScopes=0 | docs/VERIFY.md, README.md | `test_doc_autoDisableScopes_in_verify` | Static | **Claim downgraded**: Identified as development-only setting; auto-disable restoration is an absolute release blocker. |
| CLAIM-06 | 45-day launcher staleness gate CRLite freshness | docs/DECISIONS.md (D-021, D-022) | `test_doc_d021_staleness_disclaimer`, `test_15_d021_d022_freshness_sentences_replaced_not_appended` | Static | **Claim downgraded**: False "guarantees CRLite freshness" claim replaced with explicit staleness caveat (package age != collection age). |
| CLAIM-07 | Safe Browsing policy options | docs/DECISIONS.md (D-023) | `test_10_safe_browsing_recorded_as_proposal_only` | Static | **Claim downgraded**: Formally recorded as proposal only; not implemented in engine or autoconfig. |
| CLAIM-08 | Central provisioning manifest equality (R05) | docs/VERIFY.md, README.md | `test_verify_manifest_fails_on_altered_policy`, `test_attest_or_refuse_raises_on_tampered_install` | Behavioral | **Behavioral test**: Manifest SHA-256 equality checks enforce install integrity before production runs. |
| CLAIM-09 | Egress witness nonce forwarding (R03) | docs/VERIFY.md | `test_broken_forwarding_fails_test`, `test_forwarding_delivers_nonce_to_browser` | Behavioral | **Behavioral test**: Per-run UUID nonce relayed through SOCKS, asserted in browser DOM source; broken forwarding fails test. |
| CLAIM-10 | Egress witness sensor controls (R04a/b) | docs/VERIFY.md | `test_ab_control_execution_fails_on_missing_host` | Behavioral (helper unit) | The test calls the production evaluator and verifies that a missing exact SOCKS hostname fails. Sensor navigations exercise observation only. |
| CLAIM-11 | Clean clone build and test pipeline (M0-5) | docs/VERIFY.md | `test_clean_clone_check_dry_run_exits_zero`, `test_clean_clone_check_reports_failed_suite`, `tools/clean_clone_check.sh` | OPEN | The archived Package 4 clean-clone run skipped Firefox provisioning and logged a Package 4 import failure before exiting zero. The regression test verifies that the script reports a failed suite and exits nonzero. A fresh Linux checkout with the pinned ESR must rerun this gate. |
| CLAIM-12 | Linux network namespace witness execution (M0-6) | docs/VERIFY.md | `test_unshare_capability_probe` | Capability | A successful probe establishes runner capability. Hosted CI skips these checks when unavailable. Run the witness itself on a capable machine. |

## M0 final fixes verification

- Remote Settings, application updates, extension updates and region lookup have paired Gecko service triggers in `tools/egress_witness.py --feature-controls`. The unlocked run must record the exact SOCKS hostname and the locked run must have zero contacts to that host during the observation window. All four paired checks passed on WSL 2 after disabling Marionette's recommended preferences. Telemetry/Glean, push, device geolocation, media plugins and other background services have **no positive control**.
- The Linux launcher refuses startup if the dead proxy port is unprivileged in the inherited network namespace or the sysctl cannot be checked. The guard is independently testable with a fake sysctl. It cannot exclude a listener with bind privileges. The namespace-only Gecko comparison separately exercises the actual offline service state with the loopback proxy still configured. The hardened configuration passed the comparison with Gecko offline active. Automatic activation at startup remains open.
- The origin clean-clone check requires a local pinned Firefox archive and treats a missing or mismatched archive as failure. See the WSL 2 results below and the [role and evidence audit](M0-FINAL-REVIEW.md).

### WSL 2 verification on 2026-11-21

Candidate: `515b52dc585b22ae478954d8444f9741070cbfc3`. Ubuntu 24.04 on
WSL 2, run as an unprivileged user against Firefox ESR 153.5.1esr. The
pinned archive hash, provisioning manifest and kernel namespace probe passed.

| Check | Result | Locally recorded evidence |
| --- | --- | --- |
| Production namespace witness | PASS. The N0, N1 and N2 observations met the witness criteria within the recorded test windows. | `namespace-witness-targeted.txt` |
| Offline comparison against an occupied proxy port | FAIL. The isolated listener observed ten matching requests with Gecko offline inactive and ten with it active. A diagnostic read back the offline flag after navigation and confirmed it was still true in the second case. | `offline-comparison.txt`, `offline-diagnostic.txt` |
| Paired service controls | FAIL. The unlocked runs lacked positive signals for Remote Settings, application updates, extension updates and region lookup. A separate request to a synthetic hostname reached the SOCKS sensor during diagnosis. | `feature-controls-targeted.txt`, `feature-diagnostic.txt` |
| Fresh origin clone | FAIL after successful clone, archive verification and provisioning. The Package 4 offline comparison failed, and the suite also reported a WebGL assertion. The WebGL assertion passed in a targeted software-rendering run. | `clean-clone-rerun.txt`, `webgl-software.txt` |
| Full Linux runner | FAIL after installing ALSA and Node.js. 12 sections passed and 6 failed, including browser runtime and audit sections. | `linux-suite-rerun.txt` |

After installing or updating the Firefox runtime packages in Ubuntu, all
bundled Firefox shared-library dependencies resolved. The targeted preference
and policy run reported 50 passes and two failures. The occupied-proxy test
failed directly and again through the clean-clone dry run. The surface,
identity and N1 run reported 30 passes and one skip after its namespace
probe timed out. The separate production namespace witness passed. The four
paired service controls again lacked positive signals. See the local
`aegis-firefox-compliance` evidence directory.

The launcher now rejects TCP listeners already occupying the dead proxy
port in its inherited network namespace. A WSL 2 test with an actual listener
confirmed launcher exit status 2 and zero connections to the listener. The
startup check has a timing window. The direct Firefox regression remains an
open acceptance criterion. See `launcher-occupied-live.txt`.

The corrected service fixture uses separate Firefox installations with matching
profile settings. It disables Marionette's recommended preferences, which had
suppressed the service requests in earlier runs. Each expected hostname was
absent with its lock group in place. Removing the group yielded 25 Remote
Settings attempts, one application-update attempt, one extension-update
attempt and two region attempts. The sensor also recorded attempts to
`accounts.firefox.com` with the locks in place. That hostname needs a separate
background-service review. The SOCKS sensor denied the requests outside its
explicit local forwarding fixture. See `features-stock-prefs.txt`.

The follow-up Firefox build locked `network.disable-localhost-when-offline`
for the NONE fallback. With an occupied proxy port the browser started
online and sent ten matching requests. After explicitly activating Gecko
offline it sent zero matching requests. This establishes the conditional
browser control. Automatic startup isolation remains open. See
`offline-policy-stock.txt`.

The pinned Firefox policy implementation locks
`identity.fxaccounts.enabled` to false through `DisableAccounts`.
The paired controls confirmed this lock in all eight browser sessions.
They recorded zero attempts to `accounts.firefox.com` and reproduced
all four expected service signals after their named locks were removed.
See `accounts-policy-rerun.txt`.

A fresh GitHub clone at `4cdf426` ran the full Bash runner in WSL 2.
Sixteen sections passed and two failed. The failures included the occupied
proxy comparison, WebGL setup in the profile-only test, and browser audit
fixtures that assumed Marionette would be ready after a fixed delay. The
updated fixtures use the shared readiness check, and the profile-only test
uses the same WebGL preference as the surface fixture. The focused rerun of
surface, stock preferences, sender audits and Package 4 passed all 67 tests.
See `runner-4cdf426.txt` and `runner-failed-sections-rerun.txt`.

The test launcher now checks Gecko's effective surface, identity and network
defaults before sending `READY`. It closes Firefox and refuses the startup
when Gecko reports a fallback tier, a failed axis or missing state. A WSL 2
run against a disposable Firefox instance reporting `NONE` confirmed exit
status 2 before any readiness frame. This check takes place after Firefox
starts. See `m0-readiness-live.txt`.

The N1 witness now checks namespace capability separately from Firefox
startup. It uses a private resolver mount and requires the N0 control to load
the local HTTP fixture by resolving `witness.test` through the UDP port 53
sensor. The first WSL 2 run recorded 22 queries in N0 and zero in N1. N1
loaded the `localDomains` fixture and failed to load the native-DNS fixture.
See `n1-witness-next.txt`. These measurements cover the recorded windows.

M0 acceptance and independent review remain open.
