# Aegis Browser — Design Decisions

Format: ID | Date | Decision | Why | Alternatives considered | Open questions

---

## D-001 — 2026-10-23 — Engine choice: Gecko (Firefox ESR)

**Decision:** Use Gecko (Firefox ESR) as the sole browser engine.

**Why:**
- Hard requirement: no Chromium, Blink, Electron, CEF, or Chromium WebView.
- Gecko has strong privacy/anti-tracking foundations, process isolation, RLBox library
  sandboxing, enterprise policy mechanism, large extension API, and a known path used by
  hardened forks (Tor Browser, Mullvad Browser, LibreWolf).
- The ESR line provides ~18 months of security support per major version.

**Alternatives:**
- WebKit: weaker cross-platform story for a Linux-first project.
- Servo/Ladybird: pre-production; research only.
- Custom engine: excluded (non-goal, spec section 1.4).

**Open questions:** none at engine-choice level.

**Spec reference:** Part 2.

---

## D-002 — 2026-10-23 — Pinned ESR version: 153.5.1esr

**Decision:** Pin to Firefox ESR **153.5.1** as the baseline for Phase 0.

**Why:**
- Confirmed as current ESR on 2026-10-23 via Mozilla's organizations/all/ page
  (`data-esr-versions="153.5.1"`).
- Source: https://www.mozilla.org/en-US/firefox/organizations/all/ (live fetch).
- SHA-256 of linux-x86_64/en-US tarball:
  `e289bdc532decf2b54dea9b5ac64cf6f84a62eeec4d4a9ec2f69590f61b0ff1c`

**Context:**
- ESR 128 reached EOL September 2025 (per owner; consistent with Mozilla's ~18-month cycle).
- ESR 140 reached EOL 2026-09-29 (per owner; confirmed consistent with calendar).
- ESR 153 initial release: 2026-07-21 (per owner).

**Alternatives:** pinning 140 (EOL) is not acceptable.

**Open questions:** none.

---

## D-003 — 2026-10-23 — Fast path first; no source build in Phase 0

**Decision:** Phase 0 uses a stock Firefox ESR 153.5.1 tarball extracted to `firefox-esr/`
(not system-installed), with enterprise policies and autoconfig applied. Source build is
deferred until the fast path is working and explicitly approved.

**Why:**
- Source build is slow (hours) and consumes tens of GB of disk. The fast path can verify
  all axis-level policy logic first.
- System Firefox (156) must not be touched.
- Launched with: `firefox-esr/firefox -profile profiles/aegis-fastpath --no-remote`
- Policies file: `firefox-esr/distribution/policies.json`
- Autoconfig: `firefox-esr/defaults/pref/autoconfig.js` + `firefox-esr/aegis.cfg`

**Alternatives:** building from source immediately (rejected per owner instruction).

**Open questions:** owner must explicitly approve before any source build begins.

---

## D-004 — 2026-10-23 — S4 JavaScript per-origin control: design spike deferred to Phase 2

**Decision:** The S4 per-origin JavaScript allow-list is an open design problem. Two options
exist: (a) a built-in system extension with elevated privileges (Tor Browser / NoScript
approach), or (b) an engine patch. A design spike comparing both will be done in Phase 2.
Phase 0 only records the question.

**Why:** Firefox has no public per-origin script-control API for ordinary extensions (confirmed
in spec Part 5, "Engineering risk" note). Neither option can be decided without first
evaluating ESR 153's system extension capabilities and their implications for the patch set.

**Alternatives:** not investigated yet.

**Open questions:** SPIKE-001 — see docs/VERIFY.md.

**Spec reference:** Part 5.2, S axis, JavaScript row.

---

## D-005 — 2026-10-23 — I3 seeded noise: evaluation deferred to Phase 2

**Decision:** Evaluate what Firefox ESR 153's `privacy.fingerprintingProtection` prefs
already provide (seeded randomization, normalization) before designing a custom I3
implementation. Phase 0 lists the relevant pref names as VERIFY items. Phase 2 does the
evaluation and reports.

**Why:** The spec (Part 5.3) says "research first: check whether the engine's newer
fingerprinting protection already provides seeded randomization before building your own."

**Open questions:** VERIFY-006 through VERIFY-009 — see docs/VERIFY.md.

**Spec reference:** Part 5.3, I3 design note.

---

## D-006 — 2026-10-23 — Repository root: ./ (Ageis)

**Decision:** The cloned repository directory (`./`) is the repository root. No rename to `aegis-browser/` is
proposed at this time; the directory name does not affect the build or tests.

**Why:** Owner instruction. Renaming requires explicit approval.

**Open questions:** none.

---

## D-007 — 2026-10-23 — CI: local pre-commit hook + GitHub Actions YAML (not yet active)

**Decision:** Phase 0 ships `tests/runner.sh` (local), a pre-commit hook calling it, and
`build/ci-github.yml` (GitHub Actions YAML, not pushed or activated). Hosted CI is
deferred until the owner sets up a remote repository.

**Why:** No hosted CI system exists yet. Local hook gives immediate feedback.

**Open questions:** owner to decide when to enable the GitHub Actions workflow.

---

## D-008 — 2026-10-23 — Instance-wide scope of autoconfig & locked prefs vs per-Cell Surface levels

**Decision:** Document that autoconfig (`aegis.cfg`) and Firefox locked preferences operate
at the instance/process level. Because autoconfig files reside in the application directory
shared by all profiles using that binary, and engine preferences (`javascript.options.baselinejit`,
`ion`, `wasm`) are global process-wide primitives in Gecko, per-Cell Surface levels (S1–S4)
cannot be enforced by these preferences alone within a single Gecko instance.

**Options for Phase 2 spike (SPIKE-005):**
1. **Separate instance per surface tier:** Launch an isolated process per active S level
   (e.g., S3 instance with JIT disabled, S1 instance with JIT enabled).
2. **Per-profile autoconfig:** Key autoconfig logic to an environment variable or profile
   file. (Requires verifying `VERIFY-S-022`: check whether `getenv` or profile path inspection
   is permitted in the autoconfig sandbox).
3. **Tor-Browser-style global level with restart:** Security level applies globally with
   restart prompt upon change.
4. **Engine patch:** Patch SpiderMonkey / Gecko runtime to evaluate JIT/WASM policy per
   browsing context or container rather than process-wide flags.

**Status:** Marked as an open design spike for early Phase 2. The specification text remains
unmodified, but Parts 5.1, 5.2, and 6.1 are flagged as requiring architectural amendment once
SPIKE-005 is decided.

## D-009 — 2026-10-23 — Phase 0 Approval and Carried-Forward Items

**Decision:** Phase 0 is approved. Four items are carried forward and resolved immediately
as part of completing Phase 0 wrap-up:
1. **CI Activation:** Activate the GitHub Actions workflow (.github/workflows/ci.yml)
   for unit tests and static checks only (no live browser runtime). Verify the initial run.
2. **Build Guide Reproducibility:** Dry-run docs/BUILD.md Part A in an isolated test directory,
   identify missing prerequisites or unstated assumptions, and amend BUILD.md accordingly.
3. **S3 Profile Isolation as Named Fixture:** The default profile (`profiles/aegis-default`)
   must not lock JIT or WebAssembly off, as the default experience must remain functional
   for daily browsing. S3 controls (JIT/WASM disabled) are isolated to a named fixture
   (`profiles/aegis-s3` or invoked via fixture scripts) used for verification tests.
4. **Robust JIT Microbenchmark:** Make the JIT enforcement timing test robust by running
   multiple iterations, computing the median, using a relative ratio threshold against
   the control profile, and explicitly documenting hardware/system load flakiness boundaries.

**Why:** Ensures reproducible baseline, non-destructive defaults, and deterministic CI.

**Spec references:** Parts 10, 13, 14, 16.
---

## D-010 — 2026-10-23 — Phase 1b Deferral and mozconfig Validation Policy

**Decision:** Phase 1b compiled source build is deferred. Do not download source archives or
initiate source compilation at this time. Prior to any future source compilation:
1. **Pre-flight configure validation:** Run `./mach configure` (or dry configure check) to validate
   all mozconfig options against the engine's build system before launching a full compile.
   Specifically verify whether `--disable-telemetry` is a valid configure option in ESR 153
   (modern Gecko typically regulates telemetry via channel/branding and prefs rather than a configure flag)
   and whether exporting `RUSTFLAGS` is accepted or interferes with `mach` build orchestration.
2. **Empirical resource measurement:** All disk (~45-55 GB), RAM (~6-7.5 GB), and time (~50-75 min)
   estimates are recorded strictly as planning estimates and must be measured empirically on the first
   approved run.

**Why:** Avoids premature multi-gigabyte downloads and prevents long compilation aborts caused by
invalid mozconfig flags on a constrained-disk system (~86 GB free).

**Spec reference:** Part 16, Part 18 (Phase 1b).
---

## D-011 — 2026-10-23 — Phase 2a Surface Architecture, Single Source of Truth Generator, and Memory Lower Bound

**Decision:**
1. **Separation of Policy Scope:** Enterprise policy (`config/policy/policies.json`) is strictly restricted to tier-independent controls (`DisableTelemetry`, `DisableFirefoxStudies`, `DisablePocket`, `EnableTrackingProtection`). Tier-specific surface controls (`webgl.disabled`, `dom.security.https_only_mode`, etc.) must never be placed in `policies.json` because enterprise policies apply unconditionally across all instances and profiles, overriding autoconfig.
2. **Single Source of Truth (`tools/generate_autoconfig.py`):** `config/axes/surface/s*.json` is the sole source of truth for surface levels. `tools/generate_autoconfig.py` validates strict cumulativity across tiers (S4 >= S3 >= S2 >= S1 with documented overrides), generates ASCII-only `config/autoconfig/aegis.cfg`, and provides a `--check` flag enforced by CI to prevent configuration drift.
3. **Autoconfig Sandbox Integrity:** `general.config.sandbox_enabled: true` is strictly enforced. In the ESR 153 autoconfig sandbox, XPCOM (`Components` and `Services`) is isolated/undefined. Tier selection is performed safely using native sandbox primitives: `getenv("AEGIS_SURFACE_TIER")` (orchestrator environment) and `getPref("aegis.profile.tier")` (profile `user.js`). Any unset, invalid, or mismatched tier selection fails closed to S4.
4. **Empirical Memory Baseline:** The multi-process Firefox ESR 153 instance consumes ~596 MB RSS under 3 local pages (`/benign`, `/phishing-mock`, `/axes`). This figure is explicitly labeled as an empirical **lower bound** for light local pages, not an upper bound for heavy production web workloads.

**Spec references:** Parts 5.1, 5.2, 7.1, 14.

---

## D-012 — 2026-10-24 — Phase 2b Fingerprinting Evaluation, Identity Direction (Hybrid), and Offline Defaults

**Decision:**
1. **FPP Remote Overrides Disabled by Default:** `privacy.fingerprintingProtection.remoteOverrides.enabled` is locked to `false` across all tiers in accordance with Hard Rule 7 (local-first, no telemetry). Disabling Mozilla's remote WebCompat override lists means domain-specific exemptions pushed by Mozilla will not be received, which may increase breakage on sites that rely on unrandomized canvas or unmasked hardware. An opt-in web-compat module may be designed in later phases with explicit disclosure.
2. **External Fingerprinting Sites:** External fingerprinting test sites (Cover Your Tracks, BrowserLeaks, CreepJS, AmIUnique) remain unapproved. All verification must be performed using local defanged test pages served by `tests/tools/local_test_server.py`.
3. **JIT Measurement Under Quantized Timers:** Because RFP quantizes `performance.now()` (~16.667ms frame-rate clamping by default; 100ms when configured), in-page microbenchmark duration is supplemented with:
   - Behavioral verification (Option B): Operation frequency counting per timer tick edge (measuring completed iterations within a discrete clock quantum).
   - Live pref verification (Option C): Direct query of `javascript.options.baselinejit` and `ion` via Marionette chrome context.
   - Fallback (Option A): Scaled macro-benchmark workload (duration >> 1,000ms so quantum error is < 5%).
4. **Identity Direction (Hybrid Model):**
   - Standard / Guarded tiers (I1, I2): Deploy `privacy.fingerprintingProtection: true` (FPP) with remote overrides disabled. Provides origin-keyed canvas salting (`EfficientCanvasRandomization`), font restrictions (`FontVisibilityLangPack`), and concurrency tiering (`NavigatorHWConcurrencyTiered`) while preserving site compatibility (local timezone, native window sizes, unmasked WebGL).
   - Strict / Research / Detonation tiers (I3, I4): Deploy `privacy.resistFingerprinting: true` (RFP) with standard upstream defaults and no custom deviations. Enforces strict uniformity (UTC timezone, rounded viewports, 1ms/16.67ms timer clamping with jitter, sanitized WebGL vendor/renderer `"Mozilla"`).
5. **Container Canvas Isolation Limitation:** Empirical testing on ESR 153.5.1 confirmed that `EfficientCanvasRandomization` (FPP) keys the random noise seed strictly by site / eTLD+1 principal, NOT by container (`userContextId`). Two tabs visiting the same origin in different containers (`userContextId: 1` vs `userContextId: 2`) within the same instance produce the **exact same canvas noise** (`dataUrlHash` identical). Multi-Account Containers isolate cookies and storage, but do NOT isolate canvas fingerprint noise within a single instance. True canvas isolation across Cell identities requires separate process instances (supporting the Process-Tiered architecture of A-001).
6. **FPP Per-Target Override Mechanism:** Verified that `privacy.fingerprintingProtection.overrides` accepts comma-separated `+TargetName,-TargetName` strings (e.g., `+CanvasRandomization,-EfficientCanvasRandomization,+JSDateTimeUTC`), evaluated on top of `DefaultTargetsFPP`.

**Why:** Balances daily usability in lower tiers against rigorous Tor-aligned uniformity in strict tiers, honors offline constraints, and grounds architecture in empirical Gecko behavior.

**Spec references:** Parts 5.3, 7.1, 7.3, docs/spec-amendments/A-001.md.

---

## D-013 — 2026-10-24 — Tor Launch Failure Policy (Strict Option A: Refuse to Launch)

**Decision:**
1. **Strict Fail-Closed on Tor Failure (Option A):** If the Tor daemon is offline, unavailable, unresponsive, or fails connection to the local SOCKS proxy (`127.0.0.1:9050`) at launch or during route initialization, any tier configured for Tor routing (N2 / N3) MUST fail closed and refuse to launch.
2. **Tor Tier Invariance (A Tor tier must never become non-Tor):** Silent, automatic, or in-place fallback to direct internet access (N0) or clearnet DoH (N1) within the same instance or profile is strictly prohibited. Once an instance is designated as a Tor instance, it is cryptographically and procedurally locked to Tor routing.
3. **Separate, Explicit Non-Tor Action:** If launch fails due to Tor unavailability, the launcher/orchestrator may offer the user a distinct, explicit user action to open a DIFFERENT, clearly named non-Tor tier (such as Tier 1: Standard or Tier 2: Guarded). This ensures the user consciously acknowledges that they are transitioning from an anonymous onion-routed context to a clearnet-routed context under a completely different profile and identity posture.

**Why:** Prevents catastrophic deanonymization and silent cleartext leaks where sensitive onion links, intelligence sessions, or pseudonym identities are unexpectedly transmitted across cleartext clearnet IP addresses.

**Spec references:** Parts 5.4, 6.1, 7.1, 14, docs/spec-amendments/A-001.md.

---

## D-014 — 2026-10-24 — Dedicated Banking Preset Instance and Extension Isolation Policy

**Decision:**
1. **Dedicated Banking Preset (`banking`):** Anchored Cells (banking, high-value accounts) are assigned a dedicated preset instance (`banking`: `{S2, I3, N1}`) operating under an isolated profile directory (`profiles/aegis-banking/`).
2. **Instance-Wide Extension Isolation:** In the Gecko engine, WebExtensions execute process-wide across all containers; Multi-Account Containers (`userContextId`) cannot restrict or disable extension scripts. To satisfy Master Spec Part 5.5 ("extensions off"), the `banking` preset disables extensions instance-wide (`extensions.enabledScopes: 0`), ensuring third-party extensions cannot access banking DOM or intercept credentials.
3. **On-Demand Concurrency:** Because presets spawn on demand up to the configurable concurrency cap (default: max 4 concurrently running instances), the `banking` preset consumes zero RAM when not actively in use. When active, it provides absolute extension isolation without violating memory safety bounds.

**Why:** Enforces the spec's "extensions off" invariant for sensitive banking while acknowledging engine-level container limitations honestly, and prevents anti-fraud account lockouts via I3 site-keyed noise (Amendment A-003).

**Spec references:** Parts 5.2, 5.5, 6.2, docs/spec-amendments/A-001.md, docs/spec-amendments/A-003.md.

---

## D-015 — 2026-10-24 — Banking Instance Extension Policy: Strict Zero Extensions

**Decision:**
1. **Strict Zero Extensions in Banking:** Adopt Proposal 4 (zero extensions by design) for the Banking preset instance. The banking instance operates with strictly zero WebExtensions loaded or active, including Aegis built-in modules (`link-cleaner`, `download-inspector`, `session-sweeper`, etc.).
2. **Technical Enforcement:** Configured via `extensions.enabledScopes: 0` and `extensions.autoDisableScopes: 15`. In Gecko ESR 153.5.1esr, `AddonManager` scopes are bitwise flags:
   - `SCOPE_PROFILE = 1`
   - `SCOPE_USER = 2`
   - `SCOPE_APPLICATION = 4`
   - `SCOPE_SYSTEM = 8`
   - `SCOPE_ALL = 31`
   Setting `extensions.enabledScopes: 0` masks all scopes, disabling all extensions across all directories.
3. **Rejection of Proposal 1 (policies.json ExtensionSettings):**
   Proposal 1 (using enterprise `ExtensionSettings` allowlists to permit built-in extensions in banking while blocking others) was evaluated and REJECTED:
   - **Conflict with Decision D-011:** D-011 establishes that `policies.json` is a single, shared, immutable enterprise policy across all Aegis instances. Introducing per-instance `policies.json` variants directly contradicts D-011.
   - **Attack Surface Minimization:** Master Spec Part 5.5 explicitly designates Anchored Cells as "Extensions: Off". Financial transactions require absolute DOM, header, and network purity. A zero-extension environment guarantees zero tampering from any extension background script or content script.

**Why:** Adheres strictly to Master Spec Part 5.5 without violating Decision D-011, eliminates extension whitelist maintenance, and guarantees zero script injection or interception on banking portals.

**Spec references:** Parts 5.2, 5.5, Decision D-011, Decision D-014.



---

## D-015: Launcher/Orchestrator MVP — Python Prototype, Inherited-Socketpair IPC, Domain-Only HMAC Flight Recorder

**Date:** 2026-10-24
**Status:** DECIDED (MVP shipped; production hardening deferred to Phase 3)
**References:** SPIKE-006 (as amended), A-001, D-008, D-011, D-013

**Decision:**
1. **Language: Python prototype now, Rust for the production launcher (Phase 3).**
   Rationale: the MVP's purpose is to freeze the *protocol and fail-closed semantics* (fd passing, framing, escalation-only hand-off, hash chain), and the project's entire test tooling is Python. The socketpair/fd-inheritance mechanics map 1:1 to Rust later (`socketpair2`, `execve`, `CLOEXEC`); nothing in the protocol depends on Python.
2. **Layout:** `services/launcher/` — `protocol.py` (framing), `validation.py` (scheme + escalation direction), `recorder.py` (HMAC chain), `orchestrator.py` (supervision + hand-off broker), `instance_agent.py` (per-instance connector). Tests in `tests/launcher/` (unit + live integration).
3. **IPC transport:** connected `AF_UNIX` `SOCK_STREAM` socketpair created before spawn; the child end is inherited via `pass_fds` and passed as `--aegis-ipc-fd=N` (argv, not env). No filesystem socket, no env-var token. The instance agent is an external connector process that drives its Firefox over Marionette (Firefox cannot speak the Aegis protocol yet); the production connector is a native component in the Phase 3 build.
4. **Hand-off rules:** only `http`/`https` schemes; the target surface tier must be STRICTLY stricter than the source (same-tier and downgrade rejected); the agent independently re-validates scheme and target tier (defense in depth, exercised by hostile-client tests that bypass the orchestrator).
5. **Flight Recorder:** append-only, HMAC-SHA-256 hash chain keyed by an ephemeral in-memory 256-bit key; entries are DOMAIN-ONLY (registrable domain via the PSL; IP literals as-is). Events: `SPAWN`, `HANDOFF`, `HANDOFF_ERROR` (delivered but load failed), `REJECT`. Honest limits: (a) tail truncation is only detectable against the orchestrator's authoritative entry count (signed checkpoints are Phase 3); (b) the log is tamper-evident, not immutable against root.
6. **Measured engine facts recorded with the MVP:**
   - Marionette is single-client; the agent connects on demand per operation.
   - `WebDriver:Navigate` on ESR 153.5.1 headless can return an error envelope even when navigation succeeds; success is verified via `location.href`.
   - Strict tiers (S2+) upgrade plain-http hand-offs to https (HTTPS-only posture); such hand-offs are delivered but audited as `HANDOFF_ERROR`. Loopback targets are exempt from the upgrade.
7. **Out of scope (deferred):** Tor tiers, heartbeat timers and crash-restart supervision, signed checkpoints, S4/detonation RAM profiles, the Rust rewrite.

**Why:** Delivers the owner-approved smallest slice of SPIKE-006 with live two-tier verification and hostile-client coverage while keeping every claim behavior-tested.

**Spec references:** SPIKE-006 sections 3-6, A-001, Master Spec Part 13 (Phase 3).

---

## D-016: SPIKE-008 Option S Approved (Production Receiver) — Conditions and Filesystem-Socket Reversal

**Date:** 2026-10-24
**Status:** DECIDED (design; no implementation yet — Phase 3)
**References:** SPIKE-008 v2, D-015, D-011, D-014, docs/protocols/handoff-v1.md

**Decision:**
1. **Option S is the production receiver design** (single Firefox-spawned Rust
   connector host; per-instance `ctl.sock` in a 0700 user-owned directory under
   `$XDG_RUNTIME_DIR/aegis/<instance-id>/`; orchestrator authenticates every
   accepted connection by `SO_PEERPIDFD` lineage — `SO_PEERCRED` + start-time
   fallback — to that instance's Firefox; no second host, no HMAC key, no
   rendezvous).
2. **Filesystem-socket reversal, explained.** Earlier rules (SPIKE-006 as
   amended) prohibited filesystem sockets because they are connectable and
   raceable by same-UID processes. Option S accepts one because the
   authentication model changed: v1.0.0 treated the transport as carrying an
   implicit secret (unguessable abstract address + HMAC) — protecting the
   NODE was load-bearing. Option S carries NO secret: the socket path is
   public to the UID, the directory merely namespaces it, and every
   connection is authenticated by kernel-mediated process lineage. A
   same-UID process can connect — and is rejected. Under a threat model that
   already treats same-UID as able to read profiles and ptrace, the
   filesystem socket concedes nothing the abstract socket protected, while
   gaining tmpfs lifecycle (auto-cleanup at logout) and per-instance
   namespacing. Other users are excluded by the 0700 directory (abstract
   sockets cannot exclude them).
3. **Safe directory creation (implementation contract):**
   - The orchestrator creates `$XDG_RUNTIME_DIR/aegis` and each
     `<instance-id>` subdirectory itself, with mode `0700`; it verifies the
     runtime dir is owned by the current EUID before creating anything.
   - **No symlink following:** creation uses `mkdir` (fails if the path
     exists as anything, including a symlink); the socket is bound with
     `bind()` only if the target path does not exist (unlink stale sockets
     only after `stat` confirms socket type + same-UID ownership).
   - On any check failure (wrong owner, wrong mode, existing non-directory,
     symlink anywhere in the path) the instance FAILS CLOSED (refuses to
     launch) and the condition is logged.
4. **Accept-loop rate limiting (implementation contract):** the orchestrator
   caps authentication attempts per instance (default: 10 failures/min);
   beyond the cap the listening socket is drained but further accepts are
   closed immediately for a cool-down window (default 30 s), and every
   rejected attempt is recorded domain-only in the flight recorder. The rate
   limiter must not block the orchestrator's event loop (per-instance
   counters, no per-packet work).
5. **Native host manifest:** unique host name `org.aegis.connector.v1`
   (versioned, distinct from any other native messaging host on the system);
   `allowed_extensions` = exactly `["aegis-connector@aegis.local"]`;
   per-user manifests are same-UID writable (documented in SPIKE-008 §4.3)
   — **root-owned system install (manifest + binary) is required for
   production**; per-user is dev-only.
6. **Install path verified on the stock tarball** (no source build needed
   for the modules; `tests/launcher/test_profile_install.py`): engine
   defaults REJECT unsigned per-profile sideloads
   (`xpinstall.signatures.required` defaults true; V1: not registered);
   with signatures off they register but stay user-disabled pending action
   (V2; `extensions.autoDisableScopes` defaults 15); with both prefs seeded
   (`signatures.required=false`, `autoDisableScopes=0`) **all five Tier-1
   modules load ACTIVE at profile scope in a fresh profile with NO
   Marionette** (V3). The orchestrator seeds exactly these two prefs in
   tier profiles (locked via autoconfig). For DISTRIBUTED Aegis, unsigned
   sideloading is not acceptable: the source build must provide a signed
   connector XPI (and signed modules), or the build config ships a
   trusted-chain exception documented in BUILD.md.

**Why:** owner approval 2026-10-24 with the conditions above; the reversal is
sound because authentication no longer depends on transport secrecy.

**Spec references:** SPIKE-008 §5, handoff-v1 §1, D-011, D-014.

---

## D-014 Addendum: Banking Instances Are Non-Receiving

**Date:** 2026-10-24
**Status:** DECIDED (owner approval with SPIKE-008 v2)

**Decision:** Banking instances run NO connector and NO extensions (the
zero-extension rule is unchanged); the orchestrator REFUSES hand-offs
targeting the banking preset. **The UI must say so when an external link is
refused for this reason**: when a user action would hand a link into (or open
an external link from a non-receiving context toward) a banking instance, the
browser shows an explicit refusal notice ("Banking cells do not accept
external links; open the address manually in the banking cell") — never a
silent no-op, never an automatic fallback to another tier.

**Why:** preserves D-014's absolute extension ban while keeping the user
informed; recorded as an addendum at owner direction (SPIKE-008 condition 4).

**Spec references:** D-014, SPIKE-008 §4.1/§4.2, Part 5.5.


---

## D-017: Phase 3a Decisions — N1 Strict DoH (Quad9), Install Hard-Block, Test Egress Policy

**Date:** 2026-10-25
**Status:** DECIDED (3a implemented; 3b design approved, not implemented)
**References:** Phase 3a/3b design note (owner-approved with changes), D-013, D-015, D-016, handoff-v1

**Decision:**
1. **N1 = Strict DoH:** `network.trr.mode: 3` LOCKED (no plaintext fallback;
   resolver failure is a connection failure). Fail-closed default for the
   whole network axis: an unset/invalid/mismatched network tier resolves to
   N1, never N0 (direct must be explicit).
2. **DoH provider:** default Quad9 (`https://dns.quad9.net/dns-query`,
   bootstrap `9.9.9.9`) — endpoint and bootstrap VERIFIED live on 2026-10-25
   (DNS-wire GET returned 200 via both the hostname and a --resolve pin to
   9.9.9.9). The provider prefs are SET but NOT LOCKED: user-configurable by
   owner decision, with the documented coupling that changing the provider
   requires changing/clearing the bootstrap address.
3. **Install hard-block (owner condition 1, promoted from a Phase-3
   contract to a tested requirement):** `xpinstall.enabled` is LOCKED false
   in the generated autoconfig (every tier), and the deployed
   `policies.json` sets `InstallAddonsPermission: {Default: false}`.
   Behaviorally proven: navigating a page to a real .xpi installs NOTHING
   (AddonManager unchanged), while per-profile sideloading still loads
   modules ACTIVE (the two mechanisms do not interfere). Honest note:
   `Services.policies.isAllowed("Install")` is not the observable for
   InstallAddonsPermission on this build (stays true while the policy is
   active) — the enforced proofs are the lock and the behavioral attempt.
4. **3b decisions recorded for implementation:** K1 = kill the tier on tor
   daemon death, NO auto-restart; restart is user-initiated with full
   re-verification. Tor binary: distro package for development (ask before
   any install; record the version), pinned signature-verified Tor Project
   release for production. Endpoint: `check.torproject.org/api/ip`, Tor
   tier only, gated by BOTH test mode and `AEGIS_ALLOW_EXTERNAL_CHECK=1`,
   at most once per test run. ECH: record-only (default enabled on this
   build; observed, not configured).
5. **Expected external traffic, listed explicitly:** (a) N1 production
   browsing sends DoH queries to the configured resolver (Quad9 by default)
   — this is the product's designed egress, and TESTS never trigger it
   (offline discipline proven: localDomains resolution is internal under
   TRR-only); (b) [3b] Tor network bootstrap traffic when a Tor tier
   launches — expected, and the FIRST real Tor run happens only after the
   owner is asked; (c) [3b] the single check endpoint of item 4.
6. **Plaintext-DNS witness without root:** the leak tests use an
   UNPRIVILEGED user+mount+network namespace (`unshare --map-root-user
   --mount --net`): inside it, loopback is brought up, a resolv.conf
   pointing at 127.0.0.1 is bind-mounted, and a UDP:53 sink COUNTS and
   ANSWERS native queries. The CONTROL (N0) proves the witness sees native
   queries; the N1 run proves ZERO plaintext queries. No host root is used
   or requested; the test self-skips with an explanation if unprivileged
   namespaces are unavailable. Root use of any kind still requires asking
   the owner first.
7. **Proxy-bypass VERIFY items (3b input, names verified live):**
   `network.proxy.no_proxies_on` (default ""), `network.proxy.
   allow_hijacking_localhost` (default false), `network.proxy.type`
   (default 5). Tor tiers must lock these (3b tests).

**Why:** owner approvals 2026-10-25 (design note approved with changes;
SPIKE-008 conditions accepted; FPP classifier puzzle parked as OPEN).

**Spec references:** Part 5.4, PHASE3A_NETWORK_AXIS.md, handoff-v1 §6, D-013.


---

## D-018: Phase 3a Review Fixes — NO-NETWORK Fail-Closed, DoH IP-Literal (Hostname-Leak Finding), Witness Coverage, AMO Note

**Date:** 2026-10-25
**Status:** DECIDED (owner-required fixes for 3a, delivered same day)
**References:** D-017, D-013, PHASE3A design note

**Decision:**
1. **Network fail-closed target changed (owner fix 1):** an
   omitted/invalid/mismatched network tier now fails to **NO NETWORK**, not
   locked N1: a LOCKED dead proxy (all protocols pinned to 127.0.0.1:9,
   SOCKS v5 with remote DNS, `no_proxies_on` locked empty). Rationale
   (owner): when the intended tier is unknown the config cannot tell
   whether Tor was meant; strict DoH would still send the user's IP
   directly, violating D-013. Behaviorally proven: an unknown-tier instance
   cannot load any non-loopback page (fixture on the machine's LAN address
   is unreachable; only loopback stays reachable — MEASURED ENGINE FACT:
   Firefox hardcodes loopback proxy-bypass (`allow_hijacking_localhost`
   semantics); loopback-only connections never leave the machine and are
   recorded as a Tor-tier design consideration).
2. **MEASURED LEAK FINDING + fix (owner fix 2 work):** with the DoH
   resolver unreachable, the HOSTNAME-form DoH URL
   (`https://dns.quad9.net/dns-query`) causes Firefox to re-resolve the
   resolver hostname via NATIVE PLAINTEXT DNS — 96–180 UDP:53 queries
   observed in the netns witness; `network.trr.bootstrapAddress` (default-
   and user-level) and disabling ECH do NOT stop it on ESR 153.5.1.
   **Fix adopted:** the N1 default DoH URL is the IP-LITERAL form
   `https://9.9.9.9/dns-query` (no hostname to resolve → witness-verified
   ZERO plaintext queries). Live-verified: HTTP 200 with a valid
   certificate (IP SAN) for the IP-literal endpoint. The hostname form
   must NOT be used (documented in n1.json).
3. **Live Quad9 checks made (complete list, owner fix 3):**
   (a) `GET https://dns.quad9.net/dns-query?dns=<wire>` → HTTP 200
       (DNS-wire GET, 2026-10-25);
   (b) same request with `--resolve dns.quad9.net:443:9.9.9.9` → HTTP 200
       (bootstrap-IP reachability, 2026-10-25);
   (c) `GET https://9.9.9.9/dns-query?dns=<wire>` → HTTP 200 with
       `ssl_verify_result==0` (IP-literal endpoint + certificate valid for
       the IP; 2026-10-25). These three requests are the only external
   traffic made for 3a; recorded per the egress policy (D-017 §5).
4. **Witness coverage (owner fix 2):** fixed 12s post-startup window plus
   a forced `network:link-status-changed` trigger phase; the CONTROL (N0)
   run shows the sink observes ~122–130 background-service DNS queries at
   startup (firefox.settings.services.mozilla.com, aus5.mozilla.org,
   update.googleapis.com, ciscobinary.openh264.org — update/bundled-media
   services, all default ON) plus 200+ navigation-driven queries. TRR
   exclusion lists: `network.trr.excluded-domains` default "" (locked
   empty under N1); `network.trr.builtin-excluded-domains` default
   **"localhost,local"** — LOCKED EMPTY under N1 (native-bypass channel
   closed). MEASURED: `.local` probes go to mDNS multicast
   (224.0.0.251:5353), not unicast :53 — recorded; the unicast witness
   covers the plaintext channel that exists. Captive-portal and
   connectivity services are LOCKED OFF under N1 (and mandatory-off in the
   Tor-tier design).
5. **AMO note (owner fix 4, product decision):** `xpinstall.enabled=false`
   blocks ALL web-initiated add-on installs, INCLUDING from
   addons.mozilla.org (AMO). Per-profile sideloading of Aegis-blessed
   modules is the only extension install path. This is a deliberate
   product decision: extension installs arrive only via Aegis-controlled
   profile seeding, never via web pages or marketplace flows.

**Why:** owner review of 3a (fixes required before 3b).

**Spec references:** D-013, D-017, config/axes/network/n1.json,
tests/axes/test_network_n1.py, PHASE3A_NETWORK_AXIS.md.

---

## D-019 — 2026-11-08 — Multi-Axis Autoconfig Combination Matrix Allow-List (34 Valid Triples)

**Decision:**
1. **Engine-Side Allow-List (Default-Deny):** In `aegis.cfg`, the runtime check on `(activeSurface, activeIdentity, activeNetwork)` enforces an explicit ALLOW-LIST (`ALLOWED_COMBINATIONS`) containing exactly the 34 valid triples (8 canonical presets + 26 mapped safe promotions) derived from `tools/tier_matrix.py`. Any triple outside this set is strictly rejected with default-deny fail-closed behavior: `activeNetwork = "NONE"`, `isFailClosedNetwork = true`, locking dead loopback proxy (`127.0.0.1:9`).
2. **Security Justification for 34 Triples:**
   - 8 Canonical Presets: The foundational configurations (`standard`: S1/I3/N1, `guarded`: S2/I3/N1, `banking`: S2/I3/N1, `strict`: S3/I2/N1, `research_tor`: S1/I2/N2, `research_strict`: S3/I2/N2, `detonation`: S4/I2/N2, `detonation_local`: S4/I1/N0).
   - 26 Safe Mappings: Triples where the requested combination safely promotes/upgrades to an equal or stronger canonical preset without security downgrade (e.g. S1/I1/N1 promoted to standard; S2/I2/N1 promoted to strict; N0 promoted to N1).
   - 30 Strictly Prohibited Triples: Excluded from the allow-list due to critical security invariants:
     - R2 / D-012: Tor routing without I2 RFP (`S*/I1/N2`, `S*/I3/N2`) is strictly prohibited. Tor browsing requires uniform RFP fingerprinting; clearnet or site-keyed FPP leaks clearnet identity or divides the anonymity pool.
     - D-014: I4 on Tor (`S*/I4/N2`) splits the Tor crowd by exposing minimal/disabled Web APIs.
     - D-011: Strict Surface without FPP/RFP (`S3/I1/*`) violates surface hardening integrity.
     - D-008: Detonation without RAM profile or non-isolated network is prohibited.
3. **Execution Modes (Production vs Test):**
   - In production (`AEGIS_STRICT_CANONICAL=1`), `aegis.cfg` restricts execution strictly to the 8 canonical presets, rejecting any mapped triples.
   - In standard mode / development, all 34 triples in the allow-list are supported.

**Why:** Addresses reviewer Finding 4 (C4); eliminates default-allow failure modes; prevents unsafe Tor/Identity pairings at the autoconfig engine layer.

**Spec references:** D-012, D-013, D-014, tools/tier_matrix.py, config/autoconfig/aegis.cfg.

---

## D-020 — 2026-11-08 — Browser Update Strategy and Staleness Gate (C5)

**Decision:**
1. **Launcher-Owned Side-by-Side Updates:** Browser updates are decoupled from individual tier profiles. The launcher orchestrator manages browser binary installations side-by-side. New Firefox ESR releases are downloaded and signature-verified exclusively by the launcher over clearnet (never through the Tor tier or in-browser background services).
2. **In-App Updaters Locked Off Across All Tiers:** All internal Gecko update mechanisms, background services, and remote asset fetchers are locked false across all profiles and tiers (`app.update.auto = false`, `app.update.enabled = false`, `media.gmp-provider.enabled = false`, `extensions.update.enabled = false`, `browser.search.update = false`, `browser.region.update.enabled = false`). In addition, `policies.json` sets `"DisableAppUpdate": true` app-wide.
3. **Staleness Gate Policy (45 Days):**
   - Tor (N2/N3) and Detonation (S4) tiers: Refuse to launch if the installed browser build date exceeds 45 days from release. Launching an outdated browser in high-risk anonymity or malware-analysis tiers is a critical vulnerability.
   - Standard/Guarded/Strict tiers: Display a prominent warning to the user if the build exceeds 45 days, but allow user override with explicit confirmation.

**Why:** Addresses reviewer Finding 12 (C5); eliminates background telemetry and update leaks while preventing execution of stale browsers against active exploits.

**Spec references:** D-013, Master Spec Part 14, docs/AUDIT-2026-10.md.

---

## D-021 — 2026-11-08 — Remote Settings Trade-Off Decision and Tier Policy (C5)

**Context:**
Gecko's Remote Settings subsystem (`services.settings.*`) synchronizes critical security collections from Mozilla servers:
1. **CRLite Revocation Data:** Fast, privacy-preserving certificate revocation lists avoiding slow OCSP leaks.
2. **Add-on Blocklist:** Remote revocation of malicious or compromised extensions.
3. **Tracking Protection Lists & Interventions:** URL classification lists and anti-fingerprinting site interventions.

**Security Trade-Off Analysis:**
- **Risk of keeping Remote Settings ON in Tor/Detonation tiers:**
  Periodic background synchronization polls Mozilla CDN endpoints (`firefox.settings.services.mozilla.com`). Even routed through SOCKS/Tor, these requests introduce distinct polling cadence, clock skews, and query patterns that can aid circuit linking or cross-session fingerprinting. In detonation (malware analysis) tiers, any external polling is an unacceptable communication channel.
- **Risk of turning Remote Settings OFF:**
  Disabling Remote Settings completely freezes CRLite, extension blocklists, and tracking protection lists to whatever snapshot was baked into the installed package (`omni.ja`). Revoked certificates remain trusted until the next full browser update.

**Proposal for Owner Approval (Tier Partitioning):**
1. **Standard / Guarded / Banking Tiers (Clearnet / DoH N1):**
   - Keep Remote Settings **ON** (`services.settings.server` active).
   - Rationale: High benefit of live CRLite certificate revocation and add-on blocklists on everyday clearnet browsing; egress goes through encrypted DoH / TLS without anonymity risks.
2. **Tor / Detonation Tiers (N2/N3 / S4):**
   - Keep Remote Settings **OFF** (`services.settings.server = ""` locked, `services.settings.loglevel = "off"`).
   - Rationale: Strict isolation and zero background correlation outweigh incremental CRLite updates.
   - Freshness note (corrected, Package 2 / R05): The 45-day staleness gate (D-020) bounds package age, but does not establish or guarantee the currency of the CRLite revocation database or add-on blocklist collections baked into the installed package. Package age and CRLite collection age are distinct properties. This is a known limitation tracked in D-022.

**Implementation Status:**
Proposal accepted and ratified by Owner Decision in AUDIT-2026-10 Round 5 (implemented in D-022).

**Spec references:** D-013, D-019, D-020, Master Spec Part 14.

---

## D-022 — 2026-11-08 — Remote Settings Tier Partitioning Enforcement (Owner Decision)

**Context:**
Owner formal decision in AUDIT-2026-10 Round 5 ratifying D-021: Remote Settings (`services.settings.*`) is kept ON for Standard, Guarded, and Banking tiers, and locked OFF for Tor and Detonation tiers.

**Decision:**
1. **Standard / Guarded / Banking Tiers (`N1` with `S1`, `S2`, or `S3`):**
   - Remote Settings is **ON**:
     - `defaultPref("services.settings.server", "https://firefox.settings.services.mozilla.com/v1");`
     - `defaultPref("services.settings.poll_interval", 86400);`
   - CRLite certificate revocation, add-on blocklists, and security interventions update normally via encrypted DoH resolver `9.9.9.9` and TLS.

2. **Tor and Detonation Tiers (`N2`, `N3`, or `S4`), Direct Clearnet (`N0`), and Fail-Closed Default (`NONE`):**
   - Remote Settings is locked **OFF**:
     - `lockPref("services.settings.server", "data:,#remote-settings-dummy/v1");`
     - `lockPref("services.settings.poll_interval", 0);`
   - **Rationale by tier:**
     - **Tor / Tor+Bridges (`N2`, `N3`):** Eliminates non-Tor background egress and prevents identity correlation across Tor circuits without user intent.
     - **Static surface (`S4`):** Remote Settings is disabled; the network axis still determines browsing connectivity. `detonation_local` uses network-enabled N1.
     - **Fail-Closed Network Default (`NONE`):** Unconfigured or invalid tier selections fail closed to a dead proxy (`127.0.0.1:9`, IANA Discard port), blocking all background egress.
     - **Direct Clearnet (`N0`):** Resolves DNS via unencrypted native OS nameservers (UDP 53). Leaving Remote Settings active would trigger automatic periodic background synchronization resolving `firefox.settings.services.mozilla.com` over unencrypted native system DNS, leaking host presence and IP to local network sniffers in the absence of active user browsing.
   - In addition, the instance launcher sets `MOZ_REMOTE_SETTINGS_DEVTOOLS=1` in the tier environment. On ESR builds, this instructs Gecko's `Utils.allowServerURL` to honor the preference override and sets `Utils.shouldSkipRemoteActivity = true`, ensuring zero background connections to `firefox.settings.services.mozilla.com` or Mozilla CDNs over Tor.
   - **Staleness Caveat (Package 2 / R05 correction):** The 45-day launcher staleness gate (D-020) uses the **package build date** (extracted from the browser binary). This does **not** establish or guarantee the currency of the CRLite revocation database or add-on blocklist collections baked into the installed package. Package age and CRLite collection age are distinct: a package built 44 days ago may contain CRLite data that is weeks older than the build date. The gate provides a coarse lower bound on how stale the entire installation can be, but does NOT guarantee that individual security collections (CRLite, blocklist, tracking protection) are fresh. For tiers where Remote Settings is locked OFF (`N2`, `N3`, `S4`, `N0`, `NONE`), security-collection freshness must be tracked separately from package age and is currently UNVERIFIED beyond the coarse 45-day package bound. This is a known limitation, not a closed guarantee.


**Verification:**
Verified by `tools/egress_witness.py`:
- In N2 (Tor), Remote Settings SOCKS CONNECT requests = 0.
- In N1 (Clearnet DoH), Remote Settings contacts permitted allow-listed endpoints (`firefox.settings.services.mozilla.com`, CDN attachments).

**Spec references:** D-013, D-019, D-020, D-021, AUDIT-2026-10 Round 5.

---

## D-023 — 2026-11-12 — Safe Browsing Policy Outside Tor Tiers, Detonation Presets, and MOZ_REMOTE_SETTINGS_DEVTOOLS Scoping

**Context:**
Audit Round 7 review identified three related policy and mechanism clarifications:
1. **Safe Browsing Outside Tor:** Safe Browsing (`browser.safebrowsing.*`) is locked OFF in Tor tiers (`N2`/`N3`) to prevent query leaks and circuit correlation. The policy for non-Tor tiers required explicit decision evaluation across three options.
2. **Detonation Preset Differentiation:** Distinguishing `detonation_local` vs `detonation_doh`.
3. **MOZ_REMOTE_SETTINGS_DEVTOOLS Scoping:** The exact mechanism and per-tier activation rules for `MOZ_REMOTE_SETTINGS_DEVTOOLS`.

**1. Safe Browsing Policy Options (PROPOSAL ONLY — NOT APPROVED, NOT IMPLEMENTED):**
- **Option A (Keep ON via Encrypted DoH):**
  - Safe Browsing remains enabled in clearnet tiers (`N1`).
  - Hash-prefix list downloads and URL checks resolve strictly via TRR DoH (`9.9.9.9`).
  - *Pros:* Protects users in Standard (`S1/I3/N1`), Guarded (`S2/I3/N1`), and Banking (`S2/I3/N1`) from known phishing, malware, and deceptive sites.
  - *Cons:* Contacts Mozilla/Google SafeBrowsing infrastructure during updates.
- **Option B (Universal Lock OFF):**
  - Disable and lock `browser.safebrowsing.malware.enabled = false` and `browser.safebrowsing.phishing.enabled = false` everywhere.
  - *Pros:* Zero SafeBrowsing egress across all profiles.
  - *Cons:* Complete loss of anti-malware and anti-phishing protection on clearnet, where malicious campaigns actively target end users.
- **Option C (Tier-Partitioned Policy Proposal — PROPOSAL ONLY, NOT APPROVED):**
  - **Tor (`N2`), Detonation (`S4`), and Fail-Closed (`NONE`, `OFFLINE`):** Safe Browsing is strictly LOCKED OFF (`browser.safebrowsing.malware.enabled = false`, `browser.safebrowsing.phishing.enabled = false`, `browser.safebrowsing.downloads.enabled = false`). Tor circuits and offline quarantine must never trigger SafeBrowsing updates or lookups.
  - **Standard (`S1/I3/N1`), Guarded (`S2/I3/N1`), Banking (`S2/I3/N1`):** Safe Browsing remains ON by default, routing all queries through TRR DoH (`9.9.9.9`). Egress is covered under the N1 allow-list (`safebrowsing.googleapis.com` / Mozilla tables).
  - *Note:* This remains an unapproved proposal. No implementation status is claimed.

**2. Detonation Presets and Offline vs Direct Separation (R06, corrected 2026-11-17):**
- The implemented `detonation_local` preset is `S4/I4/N1`: network-enabled static browsing with strict DoH. Its name does not imply offline isolation.
- There is no implemented `detonation_doh` preset or canonical `OFFLINE` preset. Invalid network selections resolve to internal `NONE`, which sets offline preferences and a dead proxy.
- The package 3 static source check establishes that offline preferences are present. It does not establish resistance to hostile content or a listener occupying proxy port 9; that behavioral acceptance test remains open.
- `N0` is direct networking, available only under the non-canonical test override. `N3` is rejected until bridge support exists.

**3. MOZ_REMOTE_SETTINGS_DEVTOOLS Mechanism & Scoping:**
Gecko's Remote Settings client (`modules/services-settings/Utils.sys.mjs`) includes a build guard for ESR/Beta/Release:
```javascript
if (AppConstants.RELEASE_OR_BETA) {
  if (!Services.env.get("MOZ_REMOTE_SETTINGS_DEVTOOLS")) {
    return false; // Ignores non-production services.settings.server URI
  }
}
```
When `MOZ_REMOTE_SETTINGS_DEVTOOLS` is unset, Gecko silently rejects dummy/custom URIs (`data:,#dummy`) and falls back to Mozilla's production servers, causing unexpected egress in Tor and offline tiers.

Setting `MOZ_REMOTE_SETTINGS_DEVTOOLS=1` allows `allowServerURL` to accept `data:,#remote-settings-dummy/v1` and sets `Utils.shouldSkipRemoteActivity = true`.

**Scoping Rule:**
- Set `MOZ_REMOTE_SETTINGS_DEVTOOLS=1` **ONLY** in OFF tiers: `N0`, `N2`, `S4`, and `NONE`.
  (N3 is unconditionally REJECTED per RULE_N3_BRIDGES_UNIMPLEMENTED before any environment is built.)
- `MOZ_REMOTE_SETTINGS_DEVTOOLS` is **stripped** from ON tiers (`N1` presets: `standard`, `guarded`, `banking`, `strict`).
  Stripping ensures that an inherited shell variable cannot disable Remote Settings polling in network-on tiers.

**Spec references:** D-013, D-019, D-020, D-021, D-022, AUDIT-2026-10 Round 7.

**M0 Package 4 — Offline Mode Honest Naming and Design Note:**

The NONE/OFFLINE fallback sets **browser-level offline** preferences and routes
browser traffic to the configured dead proxy. In the WSL 2 comparison, Firefox
sent requests to a local listener occupying port 9 with Gecko offline active.
The launcher now checks for a TCP listener on that port before starting Firefox.
This startup check covers listeners already present in the inherited namespace.
A privileged process can acquire the port after startup.

The NONE fallback also locks `network.disable-localhost-when-offline`.
The paired test against an occupied port observed zero matching requests while
Gecko offline mode was active. The same startup test reads Gecko's initial
offline state before changing it. Provisioned NONE started online in WSL 2,
so activating and enforcing offline mode at startup remains open.
The test launcher checks the effective Gecko tier state before advertising
readiness. It shuts down Firefox if Gecko reports a fallback or a different
preset. Firefox has already started by the time this check runs.

The global policies disable Firefox Accounts and Sync through Firefox ESR's
`DisableAccounts` policy. This implements the local-first default. Built-in
sync remains a separate research item.

**Design Note — Namespace-Enforced Offline (Future Work / Detonation):**
For the Detonation tier (`S4`) used in malware analysis, true isolation requires a kernel-enforced network
namespace (`unshare --net`) so that even a compromised Gecko process cannot reach the host network.
This is distinct from browser-level offline preferences. Implementing namespace-enforced offline for
Detonation is tracked as future work (not yet implemented). Until implemented, any claim of offline egress
isolation for Detonation must qualify: *"browser-level offline preferences set; kernel-namespace enforcement
is not yet implemented."*

**M0 startup correction, 2026-11-21.** The Linux launcher checks the inherited
network namespace's `net.ipv4.ip_unprivileged_port_start` before spawning Firefox.
It refuses startup if the threshold is at or below the configured dead-proxy
port or cannot be read. Any launch may enter the fail-closed configuration if
Gecko rejects a tier or its profile disagrees. The browser offline preferences
stay in place. The guard does not establish kernel isolation or rule out a
privileged local listener. The runtime comparison is tracked in [VERIFY](VERIFY.md#m0-final-fixes-verification).




## D-015 implementation addendum — 2026-11-12 — Durable handoff intent

Status: implementation correction under the existing fail-closed audit contract; no wire-protocol change.

Before dispatching OPEN_TAB, the orchestrator appends HANDOFF_INTENT and waits for
flush/fsync. It then records HANDOFF, HANDOFF_ERROR or REJECT as the observed
outcome. A lost reply, transport failure or unexpected reply is HANDOFF_UNKNOWN:
no claim is made that navigation did not occur. If outcome logging fails, the
exception carries delivery_state and explicitly warns that dispatch has occurred.
A durable intent without an outcome is an incomplete operation, not proof of
success or rejection. This remains session-only tamper evidence.

A recorder whose write/flush/fsync fails refuses further appends for its lifetime;
sequence and MAC state advance only after successful synchronization. Retrying a
possibly partially written chain would otherwise authorize unauditable actions.
No new log fields or IPC messages are introduced; event names are extended.

The Tor listener gate now validates the full quoted endpoint list and the exact
configured 127.0.0.1 port. IPv6 endpoints can be parsed in a list but do not
substitute for the IPv4 endpoint this launcher configures. Unsupported listener
formats fail closed. Real-Tor interoperability remains untested.

Evidence: docs/evidence/stabilization-1.txt (failing baseline and subsequent checks).
Tests: tests/launcher/test_stabilization.py and the live handoff integration suite.

## D-024 — 2026-12-23 — Windows and Rust become the target platform

**Decision (owner):** Aegis targets Windows, and its own programs are written in Rust.
This replaces the Linux-only scope in `CHANGE_PLAN.md` section 8.

**How:** one crate at the repository root, ported in the phases listed in
[WINDOWS_PORT.md](WINDOWS_PORT.md). Firefox ESR stays the engine; extensions stay JavaScript.

**Dead-proxy port:** Windows lets any program open port 9, so the Linux check cannot be
ported. The launcher takes exclusive hold of `127.0.0.1:9` before it starts Firefox and
keeps it until the browser exits. Firefox started without the launcher does not have this protection.

**Base branch:** the work starts from `m0-final-fixes`, whose CI passed, and adds the
`extensions.systemAddon.update.enabled` lock that only `main` had.

## D-025 — 2026-12-23 — Aegis becomes its own browser on Servo

**Decision (owner):** Aegis is its own Rust program, not a configured or modified
Firefox. It embeds Servo 0.9.0. This replaces the engine part of D-024 and the
"research only" status of Servo in spec part 02.

**Alternatives:** keep Firefox ESR (the owner does not want a Firefox-based browser);
Ladybird (no Windows version); write an engine (years of work for a large team).

**Consequences:** the Firefox launcher from phase 1 is removed. The extensions become
built-in Rust modules, because Servo has no extension interface. Presets that need
Tor, a uniform fingerprint or a sandbox refuse to start until those exist.

**Certificate errors:** no preset lets the user continue past one. The button on
Servo 0.9.0's error page does nothing, and Aegis also refuses its request.

**Accepted risk:** Servo has no sandbox on Windows, so Banking must not be used for
real accounts yet. JavaScript still runs in Mozilla's SpiderMonkey.

**Left out of the build:** WebGL, WebGPU, WebXR, Bluetooth, gamepads, media playback
and developer tools. Pages draw through Windows' own OpenGL instead of ANGLE, because
ANGLE needs LLVM installed to build.

## D-026 — 2026-12-23 — Only the Windows browser stays in the repository

**Decision (owner):** the Linux and Firefox files are removed, and the Windows browser on
`main` is the main build.

**Removed:** the Firefox configuration, extensions, Python launcher, prototypes, their
tests, the Linux CI job, and the reports about them. Entries
above this one mention files and commits that no longer exist here (see D-029).

**Kept:** the design (`docs/spec`, amendments, master blueprint), this log and the branding.

## D-027 — 2026-12-23 — Hand-off over named pipes, and a lasting audit log

**Hand-off:** Windows has no inherited socket pair like the one version 1 used. Aegis
uses a named pipe that only the same user can open, and each end checks that the other is
the same program. **Alternatives:** a local network port (any user or web page could reach
it); one parent process for all presets (its failure would close Banking too).

**Audit log:** version 1 kept its key in memory, so the log could be checked only until
the window closed. Now the key is stored locked to the Windows account (DPAPI), and an end
marker shows entries removed from the end. The seals use HMAC-SHA-256 from AWS-LC, which
the engine already includes. **Accepted limit:** a program running as the same user can use the key.

**Stricter than version 1:** documentation, test and shared (100.64.0.0/10) address
ranges, and onion addresses, are refused too.

## D-028 — 2026-12-23 — Encrypted DNS through a relay inside Aegis

**Decision:** Servo cannot use encrypted DNS, but it can use a proxy. Aegis runs a small
one in its own process that looks names up at Quad9 over HTTPS and connects. D-017's
rules stay: Quad9 by default, addressed by number, and no unencrypted fallback.

**Alternatives:** change Windows' DNS settings (affects the whole computer and needs
administrator rights); patch Servo (would have to be repeated for every version);
`hickory-dns` (a large new dependency for two kinds of question).

**Accepted costs:** WebSockets to named sites are refused, because Servo connects them
without the proxy. Revoked certificates are not noticed, because Windows' check would
look up names unencrypted; that check already let a page through when it got no answer.

**Not built:** a switch to unencrypted DNS, a settings page for the server, and a cache.

## D-029 — 2026-12-23 — The Git history starts at the Windows Rust browser

**Decision (owner):** commits, branches and tags from before the Windows Rust version are
removed. The remaining commits were rewritten without the Linux files, so their numbers
changed.

**Cost:** the old version, including the Link Guard prototype phase 6 builds on, exists
only in the owner's backup file (`aegis-history-backup.bundle`).

## D-030 — 2026-12-23 — Tor through Arti, and Research (Tor) may start

**Decision (owner):** Tor is built in as Arti, the Tor Project's Rust version
(`arti-client` 0.49.0). Research (Tor) may start although its uniform fingerprint (I2)
does not exist yet. This is an exception to rule R2. A warning that must be accepted at
each start says that sites may recognise the browser.

**How:** the relay of D-028 passes each name to Tor instead of looking it up. A window's
relay has one route for its whole life, so there is no direct route to fall back to.

**Stricter than the spec asks for S1:** plain HTTP is refused, except for onion addresses,
because the last Tor computer could read and change it. All WebSockets are refused, because
Servo connects them around the relay. Cookies, site data and visits stay in memory, and the
audit log leaves out site names. Pages cannot be handed out of or into this window.

**Different from D-013:** the window opens before Tor is connected and shows its state.
Nothing loads until then.

**Alternatives:** the original `tor.exe` (tested for longer, but a separate C program to
ship, start and watch); keeping the preset locked.

**Accepted costs:** an older page of the Tor Project advises against Arti in production;
newer ones call it ready. Sites are kept apart by the address that is contacted, not by the
page that contacts it, so one tracker used by two sites sees the same exit address on both.

**Not built:** bridges (N3), a "new identity" button, and Research strict, which still waits
for the uniform fingerprint.

## D-031 — 2026-12-23 — A changed copy of `derive_more`

**Decision:** `vendor/derive_more` is version 2.1.1 with one change: its feature `full` no
longer includes `eq`. Neither Servo nor Arti is changed.

**Why:** Arti turns on `full`. Cargo then gives Servo's `webrender` the same features, and
`webrender` picks up `derive_more`'s `PartialEq` instead of Rust's and does not compile. No
Arti package uses that `PartialEq`.

**Alternatives:** a changed copy of `webrender` (4 MB of the engine); Arti in a second
program, built separately.

**Remove it** when either side changes, and check when updating Servo or Arti.

## D-032 — 2026-12-23 — Page code runs in a Windows sandbox

**Decision:** Servo runs with `multiprocess`, and every page process runs in its own Windows
AppContainer without any permission (`src/sandbox.rs`). `hard_fail` is off, so one failing
page no longer ends the browser. Servo itself stays unmodified.

**How:** Servo has no Windows sandbox and starts Aegis again for each group of pages. That
copy runs no page code: it starts a second copy in the AppContainer, inside a job that allows
one process and no access to other windows, and ends it when the browser is gone. The second
copy refuses to run outside a sandbox.

**A changed copy of `ipc-channel` 0.23.2** (`vendor/ipc-channel`): on Windows its processes
open each other to pass handles, and a page process that can open the browser controls it.
In our copy only the browser opens page processes, it accepts only handles the page has, and
pages use pipes without names. Tests, tools and other systems' code were removed. It also
repairs a crash that the original has too: closing a set of channels while one of them ends.

**`file:` addresses are refused** in `load_web_resource`. Servo opens them in the browser
process, so the sandbox does not cover them, and a web page could show a local picture.

**Alternatives:** a registered AppContainer profile (documented, but it leaves registry keys
and folders behind after a crash, so `NtCreateLowBoxToken` is used, which Microsoft does not
document); a restricted token at low integrity (can still read the user's files and use the
network); waiting for Servo.

**Accepted limits:** see "What the sandbox does not stop" in WINDOWS_PORT.md. The changed copy
must be compared again at every Servo update.

## D-033 — 2026-12-23 — GitHub compiles the engine once

**Decision:** GitHub builds on `windows-2022` and keeps the compiled engine between runs, also
after a failed run. Changes to documents only do not start a build. A run ends after 90 minutes.

**Why:** `windows-latest` has C++ headers that its own Clang cannot read. Failed runs kept
nothing, so each one compiled the engine again.

**Limit:** a change to `Cargo.lock` or `vendor/` compiles the changed parts again, and GitHub
deletes a kept engine that is not used for seven days.

## D-034 — 2026-12-23 — A Cell is a process with its own folder

**Decision:** a Cell belongs to a preset and works as presets already do: one process, one
window, one folder. It is written `standard+Work`, or `standard~` for a disposable one
(`src/cell.rs`). A page may now move between Cells of the same preset, but still never to a
weaker preset, to Banking, or out of Tor.

**Why:** Servo has one cookie jar and one set of storage for each running engine, and one
engine for each process. Tabs of different Cells in one window would need engine changes, and
one failure in that code would mix the Cells. With processes, Windows keeps them apart.

**Differences from the design (Part 6):**
- Cells are windows, not groups of tabs in one window. Each needs memory for an engine.
- "Session" and "ephemeral" Cells are one kind, disposable: nothing is written, so there is
  nothing left to clear.
- Research (Tor) has no Cells. A disposable one would choose new Tor entry points each time,
  which weakens Tor.

**Alternatives:** changing Servo to keep a cookie jar for each tab; one folder with a list of
Cells (a second place that could mix them).

**Not built:** Anchored Cells, rules that send a site to its Cell, the Lab Cell (Scope Guard)
and the Detonation Cell; also deleting a Cell and changing its name in the window.

## D-035 — 2026-12-23 — Link Guard, the Trust Ledger, and one changed line in Servo

**Decision:** readable rules give points, and the sum decides between nothing, a mark, a
question and a block (`src/linkguard.rs`). The check runs in the engine's callback for every
request of a page, so no way of opening one passes it by. A stopped request is answered with
status 204, which makes Servo stay on the page it shows. A tab without any page would stop
working after that, so every tab starts with an empty one.

**A changed copy of `servo-net` 0.9.0** (`vendor/servo-net`, engine patch 1): after a redirect
Servo told the browser the first address, not the next one. A harmless link could therefore
lead anywhere unchecked. One line is changed; tests were removed.
Test: `link_guard_follows_every_way_in`, which fails without the change.

**Differences from the prototype and the design (Part 7):**
- The points were set again. "Block" starts at 10 instead of 12, because an unencrypted page
  that asks for a password must reach it alone.
- Wording counts at most 4 points, because articles about scams use the same words.
- Famous names count alone, with words about accounts, or when imitated. The prototype gave 5
  points to every name that contained one.
- The Trust Ledger has one effect: on a raised site Link Guard asks at any sign, which covers
  "HTTP needs an explicit click" of S2. Everything else in S2 and S3 is set for the whole engine.
- The user can turn off cautions and raising for a site together, with one choice. Blocks stay.
- The first-visit, downgrade and earlier-warning signals are used. Certificate problems cannot be
  passed anyway. Third-party counts and long redirect chains are not used: ordinary sites have
  both.

**Alternatives:** checking redirects in the relay (it cannot tell a page from a picture, or see
encrypted addresses); checking after the page opened (too late); a machine-learned score (cannot
be explained); an online list (tells someone which sites you open).

**Not built:** see "What Link Guard does not do" in WINDOWS_PORT.md.

## D-036 — 2026-12-23 — Link Guard measured on real phishing

**Sources:** the 2026 files of JPCERT/CC's phishurl-list (no license stated) and the PhiUSIIL
dataset (UCI, CC BY 4.0, A. Prasad and S. Chandra). The owner agreed to the download. The lists
are not part of the project, and no site was opened.

**Result:** 0.1% of the recent cases are stopped before opening, and 6.7% if a password field is
clicked. The table is in WINDOWS_PORT.md. Before the change it was 0.2% on the first half of that
list and 1.5% on the first half of the older one; after it, 0.3% and 3.7%.

**Decision:** change only what was not found in ordinary addresses: names written with hyphens
(`paypal-com`), a famous name in front of the real site, 15 more names, words about accounts on
free hosting, and a question before a password is typed there. Country sites of Amazon and Google
and Axos Bank are no longer taken for imitations, and names of three letters no longer for
lookalikes.

**Alternatives:** marking every page on free hosting (a third of the older list, but also many
honest pages); points for random names or endings such as `.cn` and `.top` (cannot be explained
fairly, and hits honest sites); a famous name in the path (the ordinary list has no paths, so its
false alarms cannot be measured).

**Open:** whether a list of known fraud on this computer would find more. Answered in D-037: the
free lists do not.

## D-037 — 2026-12-23 — No list of known fraud for now

**Decision:** Aegis gets no fraud list. The limits were set before the test: at least 10% of later
cases found, and at most 10 real sites blocked. The two lists with suitable terms (Phishing.Database
and CERT Polska) found none of 4,894 later cases in a useful way and blocked 50 real sites. Numbers
and method: FRAUD_LIST_PLAN.md. The owner agreed to the downloads; no site was opened.

**Alternatives, not measured:** PhishTank (own key, passing on not stated); Google Safe Browsing (no
commercial use without an agreement, sends part of a hash on a possible match, opt-in only).

## D-038 — 2026-12-23 — Aegis always asks before the first password on a site

**Decision (owner):** when a password field gets the keyboard on a site where the user never agreed
to type a password, Aegis asks first. Neither rules nor lists find most phishing (D-036, D-037), and
this question does not have to recognise it.

- The answers are kept in `ledger.json`. Before, a site counted as known after its first page, so a
  fake front page with a "Sign in" link, or a reload, was enough to pass.
- The question is worded calmly and does not raise the site, because it says nothing against it.
- An earlier yes to another warning does not count. On free hosting a yes covers one address.

**Cost:** one question for each site with a password, honest ones included. People may get used to
clicking "Go on". **Alternative:** asking only on sites never visited (passed too easily, see above).
**Tests:** `the_first_password_is_always_asked_about`, `a_password_raises_what_was_found_before`.

## D-039 — 2026-12-24 — Installer, signed updates and where the key is kept

**Decision (owner):** the update key is kept in GitHub's secrets, releases appear as public previews
once every test passes, and security problems are reported through GitHub.

- **Installer:** a small Rust program of our own in `setup/`. Tools such as Inno Setup or WiX would
  be another download, and its work is seven files, a shortcut and a list entry.
- **Update:** the same installer, so there is one way onto the computer. Ed25519, checked with
  `aws-lc-rs`, covers the version and the SHA-256 of the installer.
- **No automatic check** unless the user turns it on, because it tells GitHub when Aegis is used.
- **Releasing** means raising the version in `Cargo.toml` on `main`. The engine is then compiled
  without ANGLE. The key is used in a job of its own that runs no library code.

**Cost of the key's place:** whoever takes over the GitHub account can sign updates. Keeping it only
on the owner's computer was recommended and would prevent that. If the key is lost, installed copies
refuse every later update, and users must install by hand.

## D-040 — 2026-12-24 — The maker's name, and a window of our own design

**Decision (owner):** the company is called **Kavryn** and the author is Ishan Munday. The browser
stays Aegis. The names are in the About panel, on the start page, in the installer and in the file
details of both programs. A web search found no other Kavryn. Registers of companies and trademarks
were not searched, and other products are called Aegis too.

- **Title bar:** drawn by Aegis, so that the tabs fit in it. Aegis therefore also handles moving,
  resizing and the three window buttons.
- **Start page:** drawn by Aegis in tabs the user opened empty. A tab that a page opened never shows
  it, because pages may write in such a tab. It is not a web page and sends nothing to one.
- **Fonts and icons** are read from Windows (Segoe), so none are shipped. Without them, the built-in
  font is used. Colors come from `branding/palette.json`; a test compares them and their contrast.
- **Wheel:** a turn glides to its place instead of jumping, unless "Animation effects" is off in
  Windows. Panels open at once, because a page would otherwise be laid out again for every step.
- **`winresource`** (build only) writes the icon and file details. Windows' own compiler does the
  work; calling it ourselves would mean finding it on every computer.

**Cost:** the layout menu that Windows 11 shows over the maximize button does not appear.
**Alternative:** the frame of Windows with the tabs below it, which takes more room.
**Tests:** `only_the_edge_of_a_window_resizes_it`, `turning_the_wheel_back_stops_the_page_first`,
`colors_are_readable_and_those_of_the_brand`.

## D-041 — 2026-12-24 — Pages of our own, and what Aegis keeps

**Decision (owner asked for a complete browser):** settings, history, bookmarks and downloads are
pages that open in a tab. [AUDIT.md](AUDIT.md) lists what was missing and what does not apply.

- **They are drawn by Aegis, not by the engine**, like the start page. No site can open, read or
  imitate them, and the addresses such as `aegis://settings` do nothing in a link or a command line.
- **Kept for each window and Cell:** history, bookmarks, the list of downloads and open tabs, in
  files locked to the Windows account (DPAPI). Banking keeps no history unless the user turns it on.
  Research (Tor) and disposable Cells keep nothing.
- **A file that cannot be read** is set aside under another name, and Aegis says so.
- **Settings can only make a window stricter.** What a preset decided is shown as fixed. A change
  that matters for protection is in the audit log first, or it is not made.
- **Backups** hold settings and bookmarks, are not encrypted, and show what they change before they do.

**Cost:** whoever uses the Windows account can read the history. **Alternative:** pages in HTML,
which would need a way from a page to privileged functions (rule 4).
**Tests:** `history_is_kept` and its two opposites, `forget_on_close`, `https_only_setting`,
`plain_scripts_setting`, `settings_need_the_audit_log`, `browsing_data_can_be_cleared`.

## D-042 — 2026-12-24 — Developer tools of our own

**Decision:** console, requests, storage, timing and system, below the page. Servo's own tools were
not used, because they open a port that every program on the computer can reach.

- Off until turned on in the settings, never in Banking, and kept in memory only.
- Values of cookies and storage, sign-in headers and address parts that look like a token are left
  out before anything is stored. The console warns once before a script can be pasted.

**Cost:** Servo does not report answers, so "Requests" has no status, size or duration.
**Tests:** `diagnostics_hide_secrets`, `diagnostics_are_off`.

## D-043 — 2026-12-24 — Patches 2 and 3: passwords of browser sign-ins

Servo 0.9.0 has no preference or interface for either of these, so `vendor/servo-net` changes them:

- **Patch 2** (`resource_thread.rs`): the list of sign-ins starts empty and is never written. Servo
  would keep it as readable text in `auth_cache.json`.
- **Patch 3** (`http_loader.rs`, `resource_thread.rs`): a name and password go into that list and not
  into the address of the page. There, scripts, the address bar, bookmarks and saved tabs would get
  them. Clearing cookies or sites empties the list, so clearing one site signs out of all.

Aegis also takes a password out of an address that the user typed before it shows or keeps it.
**Test:** `sites_can_ask_for_a_sign_in`.

## D-044 — 2026-12-24 — A program uses every control

**Decision:** `src/window/controls.rs` draws the real interface without a window, finds each control
in what a screen reader would be told, and clicks or types. A control without a name, out of reach,
or without any effect fails the test. It runs for Standard, a small window with a Cell, Banking and
a disposable Cell.

**Cost:** it checks that a control does something, not that it does the right thing. Tests against
the engine and a look at the real window cover that. File dialogs of Windows are not opened.
**Tests:** `no_dead_controls_*`.

## D-045 — 2026-12-24 — GitHub compiles changed libraries again

**Problem:** GitHub keeps the built engine, and the workflow gave all files in `vendor/` an old date
so that Cargo would use it. A change to a library there was therefore never compiled. The first build
of 0.4.0 had patch 3 (D-043) in its source but not in its engine. `sites_can_ask_for_a_sign_in`
stopped it, and nothing was published. Release 0.3.0 is not affected: until then, each library had
stayed as it was when it was added.

**Decision:** `.github/changed-libraries.ps1` notes the Git version of each library beside the build.
Only a library with exactly that version gets the old date. The note is removed before a changed
one is compiled and written after everything was, so a build that stops halfway cannot mislead.

**Cost:** a change in `vendor/` makes the build longer, about 11 minutes when it was measured.
**Alternative:** no kept build, which compiles the whole engine each time.
**Test:** a small project with the same steps, by hand: old steps ran the old library, new ones did not.

## D-046 — 2026-12-24 — Sites inside other sites get no cookies and no storage

**Problem:** Servo 0.9.0 has one cookie jar for all sites and sends its cookies with every request. A
tracker used by two sites could recognise the user, and any site could make requests to another one
in the user's name. No preference or interface changes that.

**Decision:** three patches.

- **Patch 4** (`servo-net`): a request carries cookies only if it belongs to the site in the address bar.
  `SameSite` is applied, and a cookie without it counts as `Lax`. Answers follow the same rule.
- **Patch 5** (`servo-script`, a fourth changed library): it tells the network code which site is in the
  address bar, for workers and frames too. A page inside another site finds `document.cookie` empty, and
  gets no local or session storage, shared workers or broadcast channels.
- What cannot be placed counts as inside another site.
- The user can allow it on a site, in the settings, for each Cell. It works at once and is in the audit
  log. The list travels in the engine preference `devtools_server_listen_address`: its own
  feature is not built in, and Servo hands preferences to every page process. A new preference would have
  meant changing a library that the whole engine is built on.
- **Patch 6** (`servo-net`): Aegis can answer a page's request with a redirect. Link Cleaner used a small
  page that forwarded, and a link from another site then looked like one of the site itself.

**Cost:** 11 MB more in `vendor/`, and GitHub compiles that library once after each change to it. Sign-in
or payment fields inside other sites can fail until the user allows them.

**Alternatives:** storage of its own for each pair of sites, as other browsers have. It breaks less and
needs more changes. Only the network patch: scripts in frames would still read and write cookies.

**Tests:** `other_sites_get_no_cookies`, `links_from_other_sites_carry_fewer_cookies`. Both failed before.

## D-047 — 2026-12-24 — Motion in the interface, without a library

**Decision:** tabs grow when they open, close their gap, make room and follow the pointer when they
are dragged. All of it goes through one function, `glide` in `view.rs`, which brings a number a part of
the way to its goal in each frame, so that the goal may change on the way. Menus, suggestions, the find
box, panels and notices fade or slide in. The setting "Animations" turns all of it off.

- The page below is laid out anew only once, when a panel opens, never in each frame.
- When everything is in its place, nothing is drawn.
- Things that close disappear at once, except that the other tabs glide into the gap.

**Alternative:** an animation library. The drawing library has what is needed.
**Tests:** `things_glide_to_their_place_and_then_rest`, and `no_dead_controls_*`, which opens, closes and
drags tabs with animations on and measures each frame.

## D-048 — 2026-12-24 — Five palettes, each dark and light

**Decision:** Aegis (the brand), Midnight, Dusk, Forest and Ember. A palette changes only the shades of
the window. The theme still decides between dark and light, and the accent stays the user's choice.
Colors of warnings, of presets and of Cells are the same in all palettes, so that they stay
recognisable. A test measures the contrast of every palette with every accent.
**Alternative:** colors that the user mixes freely. They could make a warning unreadable.
**Test:** `colors_are_readable_in_every_palette_with_every_accent`.

## D-049 — 2026-12-24 — Links of other programs open in Standard

**Problem:** Windows did not know Aegis as a browser. Starting it while its window was open was an error.

**Decision:**

- The installer tells Windows that Aegis can open `http` and `https` addresses. It never makes Aegis the
  default; the user does that in the settings of Windows, and Aegis has a button that leads there.
- Windows then runs `aegis link <address>`. The address goes to the main Standard window through the
  checked pipe of the hand-off, or starts that window. More than one address is refused.
- Never to Banking, Guarded, Tor or a Cell: those windows are for pages the user chose there.
  Link Guard checks the page as it checks any other.
- Local addresses are allowed, unlike between windows, because the user or a program here chose them and
  no page did. Addresses with a user name or password are refused, because they imitate other sites.
- Starting Aegis again brings the open Standard window to the front with a new tab.

**Alternative:** a disposable Cell for such links. Safer, but sign-ins from e-mails would never last.
**Tests:** `links_of_other_programs_reach_only_the_standard_window`, `a_link_reaches_an_open_window`,
`installs_refuses_while_running_and_removes`.

## D-050 — 2026-12-25 — An ad and tracker blocker with EasyList and EasyPrivacy

**Decision:** Aegis stops requests that these two lists name, before their name is looked up. It is on in
every preset, as Part 5 asks for on each identity level. The owner agreed to the download of the lists.

- **Lists:** `src/lists/` holds both files as published on 2026-12-24 (about 117,000 rules for requests).
  They are part of the program, so no server learns that somebody uses them. They are only as new as the
  release: **replace both files before each one**, from `https://easylist.to/easylist/`.
- **License:** the lists can be used under CC BY-SA 3.0 or later, with the EasyList authors named. The
  lists of Disconnect and DuckDuckGo forbid commercial use, so they were left out.
- **Matching:** `adblock` 0.14.0, the library of the Brave browser, in Rust. About 95,000 rules only name a
  host, but those for Google's and Facebook's scripts need paths, kinds of request and exceptions.
- `vendor/adblock` is a copy with one change in `Cargo.toml`: a feature of `idna` stays off. With it, Cargo
  would compile the whole engine again, here and on GitHub.
- **The page counts, not the frame:** a request belongs to the site in the address bar, as in D-046. While
  a page is on its way, a request is stopped only if that is right for the old and for the new page.
- Pages in the address bar are never stopped by the lists. Link Guard judges those.
- The user can turn it off for a site (About This Site) or everywhere. Both are in the audit log. Single
  blocked requests are not, because they would bury the rest; the address bar and About This Site show them.
- A blocked frame becomes an empty page. Anything else fails, as if the server could not be reached.

**Cost:** 3.7 MB in the program. Reading the lists took 0.06 s, in the background, and one request 3.5 µs.
**Not done:** hiding the empty places of ads (done in D-054); lists for cookie notices or single languages; trackers that hide
behind a name of the site itself.
**Alternatives:** a set of host names only, without a library: it misses the scripts named above. Fetching
newer lists: a server would learn who uses Aegis and when.
**Tests:** `ads_are_blocked_in_standard`, `ads_are_blocked_in_a_cell`, `the_lists_know_ads_and_trackers`,
`rules_for_other_sites_and_exceptions_hold`.

## D-051 - 2026-12-25 - Features that sites need before they show anything

**Found:** YouTube stayed empty, GitHub showed no files and Reddit's scripts failed, because Servo 0.9.0
keeps `IntersectionObserver` and other features off that it does not call finished. The ad blocker had no part in it.

**Decision:**

- Aegis turns on in every preset: `IntersectionObserver`, `adoptedStyleSheets`, and in CSS `aspect-ratio`,
  `backdrop-filter`, variable fonts and `-webkit-text-fill-color`. They are about layout. They reach no
  device, file, network or permission. Pages of 16 real sites ran with them, and none crashed.
- **Columns, container queries and writing modes stay off.** With their switches on, Servo 0.9.0 says that
  it has them, but does not apply them. A site would then leave out what it has for older browsers. Try
  again with every new Servo.
- **`document.all` is `null`.** YouTube's own safety check compares with it. Where it is missing, a missing
  value counts as dangerous and the search results stay hidden. A user script defines it, the engine's
  interface for this; it runs with the rights of the page. `null` keeps old scripts from taking Aegis for
  Internet Explorer, as `undefined` did.
- **Patch 7** in `vendor/servo-script`: an element's text as XML has `xmlns` once. With two, the engine could
  not read its own copy of an icon and drew nothing.
- **Patch 8**, there too: frames get user scripts as well. Upstream forgets those of the same site.
- `examples/site.rs` opens one real site and prints its errors. The tests never use real sites.

**Left off:** `element.animate` (Reddit asks for it, but the engine's animations cannot be played, stopped or
waited for), `OffscreenCanvas` and WebGL 2 (more ways to recognize a device), IndexedDB and service workers
(storage that Cells and Session Sweeper would have to cover first), clipboard and `execCommand`. No page of the
audit reported that it missed them.
**Test:** `pages_have_what_sites_expect`.

## D-052 - 2026-12-25 - Sound and video with the decoders of Windows

**Found:** Servo plays files through GStreamer or not at all. GStreamer is a large set of C libraries that
Aegis would have to ship, update and check. Aegis was built without it, so nothing played.

**Decision:** Aegis brings its own player (`src/media.rs`), which Servo's interface allows without a change of
the engine. It uses Media Foundation, the decoders that Windows has and Microsoft updates.

- **Decoding happens in the page sandbox.** A file from the web may attack its decoder, and then holds only
  a process that can reach nothing.
- **The sandbox has no speakers.** The starter process of D-032, which runs no page code, plays the sound
  (`src/speaker.rs`). It has one pipe to ask for samples and one to get them. It never sees a file, reads
  only as many samples as it asked for, and limits each to the normal range.
- **The speakers set the pace,** so picture and sound stay together. Silent and muted films use the clock and
  leave the speakers closed. Without speakers, the starter process asks at the same pace.
- **Five kinds of files:** MP4, MP3, AAC, WAV and FLAC, recognized by their first bytes, whatever the server
  claims. Windows knows many more, such as playlists that name other addresses. It never sees those.
- **No sound before the user has clicked or typed in the page** (**patch 9** in `vendor/servo-script`).
  Upstream always allows it. Muted films and films without sound may start by themselves.
- At most about 40 MB of a file is in memory. The download stops there and goes on later.
- **Aegis turns pictures into red, green and blue itself.** Windows needs 17 ms for that at 1080p, and large
  films ran at half speed. Aegis asks for the raw picture (NV12) and does it while it copies.
- **Playing films showed faults of the engine,** which are fixed in `vendor/servo-script`:
  - **Patch 10:** writing an object that contains itself to the console left an error behind, and the next
    error ended the whole page. Seen on apple.com.
  - **Patch 11:** the time slider and the full-screen button of the video controls did nothing.
  - **Patch 12:** `play()` on a film that was playing already stopped it for good.
  - **Patch 13:** an `<input>` inside a shadow tree got no pointer events, so sliders in video controls and in
    web components could not be moved.
- The library `windows` is a second version on purpose. The one that was already there is part of nearly all
  of the engine, which would have to be compiled again.
- `mfplat.dll` and `mfreadwrite.dll` are loaded on first use. The "N" editions of Windows lack them; there,
  sites hear that nothing can be played.

**Alternatives:** GStreamer (see above); decoders in Rust (none for H.264 that is complete); decoding in the
browser process (a hostile file would then have the user's rights).

**Left off:** `MediaSource`, which YouTube needs; Web Audio; WebM and Ogg; a mute button for each tab;
keeping the pitch at another speed.
**Test:** `sound_and_video_play` (patches 9, 11, 12 and 13), `pages_have_what_sites_expect` (patch 10), and the
unit tests of `media` and `speaker`.

## D-053 - 2026-12-25 - A new interface, from one set of parts

**Found:** the interface worked, but its colors were navy with a loud mark on every window, each page drew its
own buttons, animations were spread over the files, notices pushed the page down, and two files held most of it.

**Decision:** version 0.9.0 replaces how the window looks, not what protects the user.

- **One place for each thing.** Colors, fonts and icon sizes are in `theme.rs`, movements in `window/motion.rs`,
  and buttons, rows, switches, lists and search fields in `window/widgets.rs`. The window is divided into `tabs`,
  `bar`, `side`, `start`, `pages`, `prefs` and `dock`. No new interface library.
- **Matte colors:** Graphite (the usual one), Carbon, Gunmetal, Moss and Stone, each dark and light. Surfaces differ by
  brightness and thin lines, and only what floats has a shadow. A test measures the contrast of every pair.
- **The lock in the address bar is gray, not green,** and says only "Encrypted to" the site. It is a fact about the
  connection, not praise (rule 8). A page without encryption gets words, not only an icon.
- **A small window shows only the site** instead of the whole address, because the rest pushed the site out of sight.
- **Notices float** over the top edge of the page and never move it. They belong to Aegis: a page cannot draw there
  (rule 10), and warnings that need an answer are still panels.
- **Movements take 0.12 to 0.18 seconds, and none makes the user wait.** They are off when Windows or the settings say so.
- **Developer tools show answers** (**patch 14** in `vendor/servo-net`). The engine tells a program what it asks for, but
  what came back only to a debugger over the network, which stays off. The patch reports the status, the headers, the size
  and whether it came from memory. Aegis listens only while the tools are on and never in Banking. Values that could
  sign somebody in are replaced by `[hidden]` before they are kept, as in requests, page source and elements.
- **Settings that the engine cannot change are shown as facts:** the graphics card, camera, location and notifications.
  Experiments are named as such, are off, and do nothing in Banking.
- **The picture of the start page** is made smaller, copied into the folder of the window, and read by a decoder in Rust.

**Alternatives:** the interface written as a web page (a hostile page would then share an engine with it); a component
library for egui (none with keyboard focus and names for every control).

**Left out:** a password store (rule 2); printing and add-ons (the engine has neither); widgets with news or weather
(they would ask servers).
**Test:** `no_dead_controls_*` uses every control in four kinds of windows, one of them 480 points wide.
`answers_are_shown_to_developers` (patch 14), `elements_and_source_hide_secrets`, `pages_are_kept_in_memory`,
`pages_are_not_kept_in_memory`, `page_text_and_experiments`, `no_experiments_in_banking`, `the_reading_list_is_kept`,
`no_reading_list_in_disposable_cells`, and unit tests of colors, movements, bookmarks, history and pictures.

## D-054 - 2026-12-26 - Cryptography for pages, hidden places of ads, and floating questions

**Found** by opening 12 everyday sites and by using the window: LinkedIn failed because `crypto.subtle` was missing;
every question of Aegis pushed the page down; lists of a page (`<select>`) opened as such a question, far from their
field; blocked ads left gaps; the zoom was lost with the tab.

**Decision:** version 0.10.0.

- **`crypto.subtle`** is switched on by building Servo with its own feature `subtlecrypto`. It adds 45 crates of the
  RustCrypto project, which Servo chose; Aegis writes no cryptography (rule 2). It runs in the sandboxed page process
  with keys of the page only. Pages without encryption do not get it, except those of this computer. The
  `rsa` crate is version 0.10.0 here, whose authors say that it closes the known way to learn a key by measuring time
  (RUSTSEC-2023-0071). The Tor library Arti still brings 0.9.10, as before this decision.
- **Places of ads** are hidden by the rules for hiding in the same two lists. After a page has loaded, and three more
  times within 8 seconds, it is asked for its classes and ids; the lists answer with selectors, and a style sheet hides them. The page
  can lie, but then only hides or keeps a part of itself. Selectors come from the lists, never from the page. Rules that need more
  than CSS are left out. Off where the user allows ads.
- **Questions float** over the top of the page, which is dimmed and keeps its place. Tabs and toolbar stay usable. A click
  beside closes what is not a question. Lists of a page hang from their field, above it when there is no room below.
- **Zoom** is kept for each site in `kept.bin`, which is locked to the Windows account, for at most 1,000 sites. It goes with the
  data of sites, and is never written in Research (Tor) and disposable Cells.
- **A page that stopped working** is covered by a page of Aegis with a button. Servo 0.9.0 reports mistakes in its own code, but not
  a page process that is ended from outside; such a page just stops answering.

**Alternatives:** a user style sheet of the engine for the hiding rules (it is the same for all sites, but the lists have exceptions for
each); `egui::Modal` for questions (it would lock the toolbar).

**Left out:** a mute button for each tab (Servo has no way to reach the sound of one tab); a passkey store.
**Test:** `web_cryptography_works`, `places_of_ads_are_hidden`, `hides_what_the_lists_name`, `zoom_is_kept_for_a_site`,
`no_zoom_is_kept_in_disposable_cells`, `crashed_pages_are_noticed_and_drawn_again` (with a pretended report, and it also takes a
picture), and `no_dead_controls_*`.

## D-055 - 2026-12-26 - Pages learn less about the computer

**Asked by the owner:** remove the honest limits one by one, after a design. The design and the order are in
[SYSTEM_DESIGN.md](SYSTEM_DESIGN.md). This is its step 1.

**Found:** a page could count the processors, find each installed font by measuring words, and read back canvas pictures as they are.
In Research (Tor) it got the real time zone and language. The screen had the size 0, which no other browser says.

**Decision:** the same answer for everybody where sites can live with it, and a picture that differs for each site where they cannot.

- **Patch 16** (`vendor/servo-script`): always 4 processors; the clock moves in steps of 0.1 milliseconds; what a page reads from a canvas
  has its lowest bits replaced wherever the picture is not flat (`dom/canvas/readback.rs`). They depend on a random number of the
  window and the site in the address bar, so reading again, or point by point, brings no news, and two sites get two pictures. Flat areas stay
  exact, because sites test colors there. In Research (Tor), scripts and workers get UTC and English (US), also from `Intl`.
- **Patch 17** (`vendor/servo-fonts`, a new changed copy without its tests): only the fonts that a new Windows 11 has. A font that a site brings itself works as before.
- **The screen** has the size of the page, through Servo's own interface (`screen_geometry`).
- The random number travels in the engine preference `dom_webgpu_wgpu_backend`. Its own feature, WebGPU, is not in Aegis.
- **Patch 15** (`vendor/servo-script`): a list in a page no longer closes when its field gains focus. Aegis repeated the click before, and sometimes that was
  not enough.

**Not done:** pretending to be another browser (sites would send pages that Servo cannot show, and scripts can tell); rounding the size of the page;
hiding the time zone and language outside Tor. The presets that promise a uniform fingerprint (I2) still refuse to start.
**Cost:** pictures that a site edits on a canvas change by at most one step in 255 for each color.
**Test:** `pages_learn_little_about_the_computer`, `tor_pages_do_not_learn_the_place`, `lists_open_with_one_click`.

## D-056 - 2026-12-26 - Screen readers, new block lists, and a cache for each site

Steps 2, 4 and 5 of [SYSTEM_DESIGN.md](SYSTEM_DESIGN.md).

**Screen readers:** the window now describes itself to Windows through `accesskit_winit`, which `egui` supports and whose
other parts were in the engine already. It does so only while a program asks. **Pages are not described.** Servo can
do it in part, but knows no buttons and no form fields yet, and its library ends the program at any mistake in a description.
Many computers have programs that ask, so a mistake would end Aegis for people who use no screen reader at all.

**New block lists:** the design had a file signed by the project. That would need a release every few days, and somebody to sign it.
Instead Aegis asks the authors (`https://easylist.to/easylist/`) when the user says so: once with a button, or every four
days with a switch that is off at first. easylist.to then sees the IP address and the time. A file counts only if it is a list, newer than
the one in use and at least half as long. The rules decide what is blocked and hidden, they are no programs. So the worst that a wrong
list can do is to let ads through or to break pages, and deleting the folder `lists` beside the Cells undoes it.
All Cells use the same lists, from their next start. Disposable Cells never ask by themselves.

**Cache (patch 18, `vendor/servo-net/http_cache.rs`):** the key of a kept file starts with the site in the address bar. Before, a site could
tell from the time a file took whether another site had loaded it. **Cost:** a file that several sites use is loaded once for each.

**Not done:** connections to a server are still shared by the sites of a window.
**Test:** `block_lists_are_renewed`, `sites_do_not_share_the_cache`, `only_whole_and_newer_lists_replace_one`. The names of all
controls are tested as before (D-044). That Windows gets them was checked by hand, with Windows' own interface for screen readers: 57 elements on
the start page, and a button pressed through it. Narrator and NVDA themselves were not tried.

## D-057 - 2026-12-27 - YouTube can work: result of the trial

**Asked by the owner:** a trial before the largest step. Nothing of it is in Aegis. The programs were thrown-away ones.

**Question 1: can Windows play a film that arrives in pieces, picture and sound apart?**

| Way | Result |
|---|---|
| A. Give Windows the pieces as one growing file | Failed at opening (`E_UNEXPECTED`). Not looked into further, because B works |
| B. Take the single pictures out of the pieces and give them to the decoder | Works. 300 of 300 pictures and 431 of 431 parts of sound came out |

Way B also passed a start in the middle, as after a jump, and another picture size on the way, as when the quality changes. A new decoder gave its first
picture after 4 to 130 milliseconds. It holds back up to 35 pictures, so the player must be about a second ahead. **In the page sandbox** the same test passed.

**Question 2: does YouTube send Aegis its videos?** Yes. A script in the page stood in for `MediaSource` and only counted what came.

- YouTube asked for H.264 and AAC in MP4 when VP9, AV1 and Opus were refused, and sent a short film of 19 seconds up to its end.
- Of a film of ten minutes it had sent 170 seconds when the test stopped, always about 50 seconds ahead. It did not stop after the first minute.
- It hands over parts of 16 KB that end anywhere, also in the middle of a picture.

**Decision:** build it, in the way that [SYSTEM_DESIGN.md](SYSTEM_DESIGN.md) describes, in steps that can be tested one by one.

**Not tested:** a picture of YouTube on the screen, live streams, 1080p at 60 pictures in a second, Twitch and other sites, and signing in.
YouTube can change what it sends at any time.

## D-058 - 2026-12-27 - Films in pieces: YouTube up to 4K, and better sound

**Asked by the owner:** films up to 4K instead of 360p, clear sound, and Dolby Atmos.

**The way of a film:** a script hands over pieces. `vendor/aegis-pieces`, our own library without dependencies, takes the single
pictures and parts of sound out and checks every size. `src/decoder.rs` gives them to Windows, `src/media.rs` keeps the time, and
`src/speaker.rs` plays. All but the last run in the sandbox of the page. **Patch 19** (`vendor/servo-script`, and the new changed copy
`vendor/servo-script-bindings`) adds `MediaSource`, `SourceBuffer`, `SourceBufferList` and `getVideoPlaybackQuality`.

**Which kinds:** a page hears yes only if Windows can open the decoder. Always H.264 and AAC. VP9 and AV1 come from Microsoft's store
and are on most computers, but Windows does not list them inside the sandbox. So the starter process looks up their two
files, and the page opens them by path. Sandboxed programs may read these files anyway; the sandbox has no new right.
Refused: more than 4096 x 2304, more than 60 pictures a second, HDR, copy protection, Opus.

**Speed**, on the owner's computer, for one picture of a film in 4K with 60 a second, where 16.7 ms are allowed:

| Kind | First try | Now | What helped |
|---|---|---|---|
| VP9 | 52 ms | 10 ms | The graphics card decodes, and copies two pictures ahead instead of being waited for |
| AV1 | 14 ms | 13 ms | Six threads for the colors |
| H.264, 1080p | 4.6 ms | 5.5 ms | Nothing needed |

A film at least twice as large as the screen is brought to half its size, which a screen cannot show better. If the card fails, the
processor goes on. If it is too slow, pictures are left out and the sound goes on; the page is told how many.
On YouTube, Big Buck Bunny in 1080p60, 1440p60 and 2160p60 showed all of about 370 pictures in six seconds each, in front and
minimized. Before the change for the card, 2160p60 left out 883 of 1,494.

**Sound:** every film is brought to the places of 7.1 speakers, and then to what Windows says it has: 8, 6 or 2. Together too loud
sounds become quieter for a moment instead of being cut off, which crackled. At another speed the pitch stays.

**No Dolby Atmos.** It is a closed format and a protected name, and needs a license. What Aegis does: AC-3 and E-AC-3 go to the decoder
of Windows if it is there, and surround sound goes to Windows, where the user's own spatial sound (Windows Sonic, or an app they
bought) can work on it. The separate objects of Atmos are lost. Windows could hand them out (`ISpatialAudioClient`), but there was
no file to test with, so it is not built.

**Patch 20** (`vendor/servo-script`): the engine keeps an SVG drawing as one picture, and renewed it only when the `<svg>` itself
changed. YouTube's play button stayed a play button while the film ran. Now every change inside renews it. This was wrong on all sites.

**Why it was jerky.** The decoder was fast enough, but the window drew only 31 pictures a second:

- **Patch 22** (`vendor/surfman`, a new changed copy; one word): to ask the driver what it can do, `surfman` opened a window
  that was visible for a moment. NVIDIA's driver then treats every later window of the program as a second one, and lets it
  draw 30 times a second if its setting "Idle Application Max FPS Limit" is on. A trial program showed the same with any
  second visible window, eight times out of eight, but also once in six runs with a hidden one, for a reason that is still
  open. Now the window stays hidden, and Aegis drew 60 of 60 pictures in every run since. Not the cause, each tested: window style, colors, Direct3D, name of the program,
  raw input, timers, waiting for the screen. The driver's settings were only read, never changed.
- **Patch 21** (`vendor/servo-script`): each picture made the engine lay out the page again. Now it goes straight to the screen.
  And the page waits until the window took the picture before. Without that, a window that is too slow keeps them all: with
  undiminished pictures in 4K, 15 GB and a freeze of 13 seconds. Now 1.4 GB, and pictures are left out instead.

**Full screen** had three faults:

- With `backdrop-filter` (on since D-051) the engine did not draw a strip at the edges, where YouTube has its buttons. It is off
  again, so blurred backgrounds are plain.
- From a maximized window, the window library left the height of the taskbar empty. Aegis now ends "maximized" first and
  brings it back after, as Chromium does.
- A window exactly as large as the screen gets the screen for itself from some drivers. Pictures of the screen are black then,
  and so is everything that Windows shows above it. The window is one row higher now, as in Godot.

**Computers without a strong graphics card:** a page hears no to VP9 above 1080p60 if no card decodes it, and to AV1 above
1080p60 with fewer than eight processors. YouTube then offers less. With the card switched off in a trial copy, films in AV1
used 2.1 of 20 processors in 1080p60, 2.6 in 1440p60 and 4.0 in 4K60, and left out no picture.
**Without any driver for the card, Aegis does not start.** It says so now, and where to get the driver. Drawing without
one needs ANGLE in the release, as in the tests on GitHub. That changes how everybody's window is drawn, so the owner decides.

**Tests:** `films_in_pieces_play`, `pages_have_what_sites_expect`, the unit tests of `media`, `decoder`, `sound` and `speaker`, and those of
`aegis-pieces`. By hand in the window: YouTube plays, jumps, goes to full screen and to the next film.

**Not tested:** speakers with more than two channels, Dolby Digital, live streams, Twitch, signing in, a computer that
really has no graphics card or driver, AMD and Intel cards alone, a real 4K screen, computers without the two decoders of the
store. In a trial that never halved the pictures, as on a 4K screen, 4K reached 36 pictures a second: enough for films
with 30, not for 60. For more, they would have to stay in the graphics card on their way to the window.

## D-059 - 2026-12-27 - Everybody's Aegis draws with ANGLE

**Decision (owner):** one Aegis for everybody, which draws with ANGLE. Until 0.12.0 it drew with the OpenGL of the graphics
card's driver, and did not start on computers without one: virtual machines, or Windows' own basic driver.

**What ANGLE is:** a library that translates OpenGL into Windows' Direct3D 11. Firefox draws with it too. Without a graphics card,
Direct3D draws with the processor (WARP). It comes from the ANGLE project, which belongs to Chromium, under the BSD license. It is
no browser engine and brings none, so rule 1 holds. The library `mozangle` 0.7.1 builds it from Mozilla's copy.

**The other way, recommended but not chosen:** the driver's OpenGL as before, and ANGLE only without a driver. A trial showed that one
program can hold both. Nobody whose Aegis works would have seen a change. For the way that was chosen speaks that there is one
way of drawing, that GitHub tests what people get, and that a release can use the engine built for the tests.

**Changes:**

- Servo's feature `no-wgl` is always on. The own feature `angle` is gone.
- **Patch 23** (`vendor/surfman`): to find the fastest card, `surfman` takes the first that is not made by Intel. Windows always lists
  one more card that is only software. So a computer with Intel graphics alone, as most small laptops, would have drawn with
  the processor. Now software is taken only if there is nothing else. Test: `software_is_no_card`.
- Patch 22 is gone, because the code it changed is not used any more.
- A minimized window is drawn, but not brought to the screen (`src/window.rs`). With ANGLE the driver let it wait, and films lost
  pictures: 30 to 37 a second in three runs of three, and 60 in three of three with the change.
- The installer brings `libEGL.dll` and `libGLESv2.dll`: 41.5 MB instead of 39.5. Page processes do not load them, because only the
  browser's own process draws. They would have the right to: the installer lets sandboxed programs read the whole folder.
- `LICENSES.txt` has the licenses of ANGLE and of the code by others inside it, three of which stand only in the source.
- Building needs LLVM (`.cargo/config.toml` says where), and a short path: Windows allows no longer call of the linker.
- `setup/make.ps1` searches for ANGLE's files. Cargo 1.100, which GitHub has, keeps them in another folder than 1.98 on the author's
  computer. The first try to release 0.13.0 stopped there, before anything was published. The installer's job also compiled for
  8 minutes, though it had the engine of the tests. Why is open.

**Measured** on the author's computer (NVIDIA RTX 4050, 20 processors), a film in 4K with 60 pictures a second, H.264, brought in pieces
by a page on this computer, in Aegis' own window:

| | 0.12.0 | With ANGLE |
|---|---|---|
| Normal and maximized window | 60 a second, none left out | 60 a second, none left out |
| Minimized | 60 in 5 runs of 6, once 33 | 60 in 4 runs of 5, once 32 |
| Another window in front | once 33 | 32 and 41 |
| Memory of all processes, maximized | 473 to 494 MB | 350 to 355 MB |
| The same with the film in a tab behind | 481 to 505 MB, none left out | 335 to 366 MB, none left out |
| Until the page is open | 0.8 to 2.0 s | 0.6 to 1.9 s |

Why films sometimes lose pictures behind other windows is open. Both ways of drawing do it.

A small program that only uploads and draws pictures without waiting for the screen reached 945 a second in 1080p and 155 in 4K with
the driver, 1176 and 310 with ANGLE, and 118 and 97 with ANGLE on four processors without a card.

**YouTube** in the same window, Big Buck Bunny: 1080p60, 1440p60, 4K60, 4K60 minimized, and 4K60 in full screen with the settings menu open
showed 60 pictures a second for six seconds each and left out none, as 0.12.0 did (D-058). In 4K60 all processes used 1.3 GB in front,
1.4 GB minimized and 1.1 to 1.2 GB in a tab behind.

**Without the graphics card,** in a trial copy that could see nothing but Windows' software, Aegis started in 0.5 to 1.8 seconds and
drew its own window with the processor. The same film in 4K was drawn 50 to 56 times a second with 20 processors and about 40 times with
four. The film itself was still decoded by the card, so a computer without one is slower than that.

**Tests:** all of them draw with ANGLE and without the graphics card, because Servo's drawing for tests asks for software. The installer test
installs, checks and removes the two new files. By hand: title bar, text, tooltip, resizing, maximizing, full screen from a
maximized window and back, and pictures of the screen in full screen, which are not black. YouTube's own
full screen with its menu, and back with Escape.

**On computers without a driver:** GitHub's have none, and all unit and live tests passed there on 2026-12-27. They draw pages with the
engine, but open no window of Aegis.

**Not tested:** the window on a computer that really has no driver, a computer with Intel or AMD graphics alone, a real 4K screen, and several
screens.

## D-060 - 2026-12-28 - Icons take their colors from the page

**Decision (owner):** of the causes in [AUDIT.md](AUDIT.md), "Websites, 2026-12-27", this one first. Logos and icons were black, and on
black bars not visible: GitHub, Facebook, Twitch, IMDb, Reddit and others.

**Cause:** the engine makes a picture from each `<svg>` in a page and gives it to the library `resvg`, which sees only the drawing. The
page's CSS, `currentColor` and variables did not reach it. The engine also hid everything inside an `<svg>` from its styles
(`svg > * { display: none }`), so it did not even know the colors.

**Changes:**

- A stylesheet of Aegis (`DRAWINGS` in `src/engine.rs`), through Servo's interface for user styles, lets the engine work out these styles.
  It also switches off movements by CSS inside drawings, as before: each step would be a new picture.
- **Patch 24** (`vendor/servo-script`): 15 styles of the page (colors, lines, visibility) are written into the copy that becomes the
  picture. A part that only inherits gets nothing, so a `<style>` in the drawing still counts. After each change of styles the
  drawings are compared, and those with other colors are drawn again, for example under the mouse. The old picture stays until
  the new one is ready.
- Patch 24 also gives each drawing a picture of its own. Equal ones shared one, and when the first changed or left the page, the others
  disappeared. This was so on all sites.
- **Patch 25** (`vendor/servo-net`): a replaced picture is deleted at the next change, not while it is still on the screen.
- These pictures do not appear in the list of requests of the developer tools, or they would push out the real ones.

**Tried and dropped:** drawing small icons at once instead of in another thread. They still blinked, because a picture also has to wait for
a number from the main process, which come ten at a time.

**Measured** on the author's computer, a page with 1000 equal icons, three runs each:

| | Before | Now |
|---|---|---|
| A change of the layout | 0.2 ms | 0.3 to 0.4 ms |
| All 1000 change color | 2 ms, and stayed black | 7 to 9 ms |
| Memory of all processes | 125 to 127 MB | 173 to 176 MB |

**Tests:** `icons_take_the_pages_colors` (nine ways to color, no blinking in three changes, an equal icon stays, an icon in a frame) failed before and passed
ten times of ten. `diagnostics_hide_secrets` covers the list of requests. By hand: the 28 sites again, beside their pictures from
before. Icons are right on GitHub, Facebook, Twitch, IMDb, Reddit, LinkedIn, X, BBC, WhatsApp's start page and others, and no site lost
anything. Where a site looked different, both engines were opened at the same moment, and both showed the same differences.

All others pass too: 114 unit tests, 89 live tests, 27 of the changed libraries and the installer's.

**Limits:** a drawing whose content a script changes still blinks, as before. Colors of gradients (`stop-color`), text and movements
inside drawings do not come from the page. A drawing that a script moves to another window keeps its colors there until
something in it changes.

## D-061 - 2026-12-28 - Long texts end with dots, and stop after some lines

**Decision (owner):** cause 2 in [AUDIT.md](AUDIT.md), "Websites, 2026-12-27", after the icons. Titles and names were cut in the middle of
a letter, and texts that a site limits to some lines were shown whole: GitHub, Reddit, Twitch and others.

**Cause:** the engine reads `text-overflow` and `line-clamp`, but keeps both switched off because its layout does nothing with them.
It does not know `-webkit-line-clamp`, the name that sites use, at all.

**Changes:**

- **Patch 26** (`vendor/servo-layout`, new): `text-overflow`. The end of a line that is too long is hidden after the last whole letter, and
  "…" follows. Pictures and labels are hidden as a whole, letters made of several glyphs (Hindi) too, and lines from right to left
  are cut on the left.
- **Patch 27** (`vendor/servo-layout` and `vendor/stylo`, new): `-webkit-line-clamp` with `display: -webkit-box`. The block becomes as
  high as its allowed lines, and the last one ends with "…". In `stylo` one line is gone: it left this to Firefox.
- The text keeps its places and sizes, and only its end is not drawn. A page still measures all of it, because sites find out that way whether to show "Show more".
  Links work up to the end of the line, under the dots as well.
- The layout switches both on itself, so that a page is never told about something the layout cannot do.

**Not done:** `line-clamp` without `-webkit-`. Edge does not have it switched on either.

**Tests:** `long_texts_end_with_dots` measures 18 kinds of text in the picture, a floating box, sizes, the link under the dots, a change of
the width, and "Show more" by a script. It failed before. A page of my own with links, labels, Hindi, Arabic, a table and paragraphs
looks as in Edge. The 28 sites again, with the engine before and after at the same moment: texts end with dots on GitHub, Twitch,
Reddit, IMDb, DuckDuckGo, Flipkart and Times of India, and no site looked worse. All others pass too: 114 unit tests, 90 live tests, 27 of
the changed libraries and the installer's.

**Measured** on the author's computer, a page with 1000 cut texts, three runs each: laying them out takes 22 instead of 20 ms, a frame while
scrolling 13 to 14 instead of 12 to 13 ms, and the memory is nearly the same.

**Limits:** no dots in blocks that can be scrolled, because the hidden part would stay hidden. If a script moves the text in a block
with dots (a running title), its end stays hidden. The engine puts a long line below a floating box where Edge puts it beside
it; that was so before.

## D-062 - 2026-12-28 - Icons that sites cut out of a color

**Decision (owner):** "Fix the black squares", cause 3 in [AUDIT.md](AUDIT.md), "Websites, 2026-12-27". Wikipedia, MDN and others make an icon
from a colored box and a mask. Aegis drew the box and not the mask.

**Cause:** the engine reads `mask-image` and its relatives, but keeps them switched off, because its layout does nothing with them.

**Change, patch 28** (`vendor/servo-layout`, new file `display_list/mask.rs`): all mask layers of a box become one gray picture of the
box, and WebRender cuts the box and everything inside with it. Pictures, SVG files and all gradients work, with `mask-size`, `-position`,
`-repeat`, `-origin`, `-clip`, `-composite` and `-mode`, also with `-webkit-` in front. Sizes and places are worked out by the code that
does so for backgrounds. A gray picture is kept as long as the page shows it. The layout switches masks on itself, as in D-061.
While a mask loads, or if it is missing, the box is not drawn, as the rules of CSS say.

**Tests:** `masks_cut_out_shapes` measures 20 kinds of masks in the picture, the content of a box, clicks, sizes, and masks that a script
changes. It fails with masks switched off. A page of my own looks as in Edge, with two exceptions that backgrounds have as well: SVG files without
a size of their own are stretched differently. The 28 sites again, before and after at the same moment: Wikipedia and MDN show icons
instead of squares, and no site looked worse.

**Measured** on the author's computer, 500 icons on one page: a frame while scrolling 13.2 to 13.9 instead of 12.5 to 13.0 ms, and 65 to 80 MB more
memory. After 24000 changed masks the memory was the same as at the start.

**Limits:** a box with an SVG `<mask>` of the page itself (`url(#name)`) is shown whole. Masks of boxes larger than 2048 pixels are
less sharp. A mask from another site is used even if that site does not allow it; a page cannot read the result.

## D-063 - 2026-12-28 - Window and pages follow Windows' light and dark mode

**Decision (owner):** "match the theme with windows light and dark theme". Until now the window was dark for everybody and pages were asked for light
colors, unless the user changed the settings.

**Changes:**

- **"As Windows" is the usual choice** for the window, and the switch "Ask pages for dark colors" became the choice "Theme of pages": as Windows, dark or
  light. A change in Windows reaches open tabs at once.
- **Old settings:** a dark window becomes "As Windows", because every window was dark before the user chose, so the file does not show a choice.
  A window that is light stays light, and pages that were asked for dark stay dark.
- **Patch 29** (`vendor/stylo`, `vendor/servo-script`, `vendor/servo-layout`): a page is dark only if it says that it can be. Before, all pages without colors of
  their own got light letters on white in dark mode. A page that can be dark now gets a dark canvas, and a light page
  inside a dark one stays readable. `<meta name="color-scheme">` works as the HTML standard says: with "light dark" too, and it no longer changes what
  `prefers-color-scheme` answers.

**Privacy:** each site can now see whether Windows is dark, as in other browsers. That is one more bit that tells people apart. Whoever does not
want it chooses light. **In Research (Tor)** "As Windows" always means light, so that Windows tells nothing there.

**Tests:** `pages_get_zoom_and_theme`, `only_pages_that_can_are_dark` (ten kinds of pages in light and dark, a page inside, changes by a script),
`tor_pages_do_not_learn_the_place`, and a unit test with old settings files. A page of my own looks as in Edge in dark. Of the 28 sites, 11 became dark, all can be
read, and those that Edge could show without being refused have the same theme, except Google.

**Limits:** Google's front page stays light. Its server chooses dark by a header that only browsers of the Chromium family send. Changing Windows
while Aegis runs was tested in the engine only, not by hand. A dark page inside a dark page gets a dark background of its own, where other browsers let the outer
page show through.

**Found on the way:** the engine waits forever for a picture of a page (`take_screenshot`) if the page removes a frame at that moment. Aegis uses it to save a picture
of a page. Seen in a test only, and not repaired.

## D-064 - 2026-12-28 - Parts of pages in the wrong place

**Decision (owner):** "Fix the layouts": causes 4 and 6 in [AUDIT.md](AUDIT.md), "Websites, 2026-12-27".

**How the causes were found:** each fault was made smaller until a few lines of my own page showed it next to Edge.

| Patch | What was wrong |
|---|---|
| 30, `servo-layout` | One empty item made a row as wide as all its texts in one line. The engine followed the text of the standard, which no other browser does |
| 31, `servo-layout` | The words beside a high text field were at its lower edge |
| 32, `servo-layout` | What follows a box that is wider than its place moved below it |
| 33, `servo-script` | An icon copied from a template was 300 to 150 pixels |
| 34, `stylo` and `servo-script` | `:has()` was switched off. 17 of 27 sites use it. The engine could answer it, but did not notice when the answer changed. It is told now, and only for what the style sheets of the page ask about |
| 35, `servo-script` | Icons that are drawn elsewhere in the page: the older `xlink:href`, parts that use others, parts that come later. In a drawing without a size of its own (`viewBox`) they were far too large, so only a corner was seen |
| 36, `servo-script` and its bindings | The name `SVGScriptElement` was missing, and asking for it ended a script |
| 37, `servo-layout` | `background-clip: text` was a colored bar over the words |
| 42, `servo-layout` | A list in a panel with `max-height` kept its whole height and was cut off, so it could not be scrolled. The engine used the layout from measuring the list again, although the list had got less room, as in the mix on YouTube |

**Tests:** `boxes_lie_as_in_other_browsers`, `shared_icons_are_drawn`, `styles_can_ask_what_is_inside`, `letters_can_have_a_background`. The places they
expect were measured in Edge with the same pages.

**Seen on real sites:** 27 of the 28 sites were opened with 0.15.0 and with the new engine at the same moment, and the first screen of each compared by eye. Better are NDTV (a row
of news lay over the side column, and most icons were missing), Microsoft (the page was 1410 pixels wide in a window of 1200, and showed parts of two pictures), Myntra (the icon of the search
field, and the vertical words), Instagram (the colored bar), Reddit (its highlights were missing) and DuckDuckGo (a distance). IRCTC showed an empty page with 0.15.0 at that
moment and its start page with the new engine. No first screen got worse. YouTube and Bing differ from visit to visit in both engines.

**Limits:** only first screens were compared. A drawing without a `viewBox` whose size is in percent still gets shared parts of the wrong size. Icons from another file (`<use href="file.svg#name">`) are not drawn; none of the 28 sites used one at the top of its page. Lines
under words with a background, and their shadows, are not cut out of it. A `:has()` inside a shadow tree does not notice changed texts directly in that tree. Times of India was not
checked again: it refuses this computer after many visits, and Aegis does not get around that.

## D-065 - 2026-12-28 - Vertical text

**Decision (owner):** "vertical text is a big job add this dont abandon it". Before, `writing-mode` was read and then ignored: a rule in the engine's own style sheet gave every box the direction of its page.

**Change, patch 38** (`vendor/servo-layout`, `vendor/servo-fonts`): `writing-mode: vertical-rl` and `vertical-lr`, also inside of ordinary pages, in lines, floating and
positioned boxes, flexbox, grid and tables. Sizes are exchanged in one place, the new file `turned.rs`. Words lie on their side, and Chinese, Japanese and Korean letters stand upright, with the
brackets and dots that fonts have for it.

**Tests:** `text_can_run_down` measures 11 arrangements, a change by a script, and where the letters are drawn. A page of my own with 36 arrangements lies as in Edge, except for three where a height of
17.5 pixels is rounded the other way.

**Limits:** `text-orientation`, `text-combine-upright` and `sideways-rl` are not there, and pages are told so. A shadow falls to the right as the standard says, where Edge lets
it fall to the left. A whole page in vertical text (`<html>`) was not tested.

## D-066 - 2026-12-28 - Scroll bars

**Decision (owner):** "my youtube mix playlist doesnt give me scroll down or up button". The engine draws no scroll bars at all, for pages or for lists in them. Only the wheel and the keys moved them.

**Change, patch 39** (`vendor/servo-layout`, `vendor/servo-script`): a bar at the edge of everything that a user can scroll, with a button at each end. It can be held and moved, a click beside
the part that is held goes on by most of a page, and a button by 100 pixels, both for as long as the mouse is held down. The page hears nothing of it. `scrollbar-color` and `scrollbar-width: none` work.

**Why over the content:** the bars lie on the edge of the page and take no room from it, as on phones and Macs. With bars that take room, every page would be laid out anew and narrower, and what sites
measure would change. The price: a bar can cover 12 pixels of what a page has at its edge.

**Tests:** `scroll_bars_work`: where the bar is, moving with the page, its buttons, holding and leaving it, what the page hears, where there must be none, and its colors. The mix of YouTube was looked at in the engine.

**Limits:** bars in the size and shape that sites ask for with `::-webkit-scrollbar` look like all others, and sites that hide theirs only that way show one. The middle mouse
button does not scroll.

## D-067 - 2026-12-28 - Pictures in step with the screen

**Decision (owner):** "optmize our browser its sturring and lagginging and do brutal sticrt system design". The rules and limits are in
[SYSTEM_DESIGN.md](SYSTEM_DESIGN.md), "Speed". This is what was wrong, measured in the real window on the author's computer (165 pictures a second), while the wheel turned:

| Page | New pictures of the page in a second | Usual time between two | 95 of 100 come within |
|---|---|---|---|
| Long page, scripts work 45 of 100 ms, before | 34 | 24.4 ms | 57 ms |
| The same, after | 152 | 6.1 ms | 12.1 ms |
| Something always moves on the page, before | 54 | 17.7 ms | 30.7 ms |
| The same, after | 131 to 157 | 6.1 ms | 8.2 to 12.6 ms |
| Videos of a channel on YouTube, before | 57 | 17.9 ms | 30.5 ms |
| The same, after | 112 | 6.4 ms | 12.6 ms |

**Causes and changes:**

- **The engine's clock:** while something on a page moves, a new picture waits for a clock. It asked Windows for 8 ms, and Windows rounds that up to 15.6. Aegis now gives the engine
  the beat of the screen (`src/window/beat.rs`), through the interface that Servo has for it.
- **Patch 41** (`vendor/servo-paint`, new): every step of the wheel waited for the scripts of the page. Now only the first one of a turn does, because a page may want the wheel for itself, as a map does. So does Chromium.
- **Patch 40** (`vendor/servo-layout`): the whole window was painted anew for each picture while a page scrolled, because the engine told WebRender in a way that it takes for "does not
  scroll". What is painted is kept now and only moved. On this computer's graphics card that made no measurable difference; it is for weaker ones, and was not tried on one.
- **Patch 43** (`vendor/servo-script`): timers of pages were rounded up the same way, 16 ms to 31. Windows is asked for a finer clock only while one is due soon, because that costs battery.
- **The mouse:** every movement over a page made Aegis draw its whole window, over 90 times a second on a page where nothing moves. Now the page alone decides whether there is something new.
- **Saving the history** stopped the window every 30 seconds while browsing. With a full history of 20,000 visits that took 147 ms, nearly all of it for locking the
  file with the Windows account. That part has a thread of its own now, and the window stops for 3 ms. Deleting visits and closing Aegis still wait until the file is written.
- **A minimized window** drew a page that moves 165 times a second, for nobody. Its page rests now, like one in another tab.

**Privacy:** a page can now count how fast the screen is, as in other browsers. That is one more trait that tells computers apart. In Research (Tor) pages see 60 pictures a second on every
screen, so scrolling is less smooth there.

**Found on the way:** Windows makes a window that is covered by others wait four pictures of the screen for each of its own. That is why films lose pictures behind
other windows (D-059). It is not a mistake of Aegis.

**Tests:** `tests/smooth.ps1` measures a real window and fails if a limit is broken. `busy_pages_go_on_scrolling` holds patch 41 in the engine, also that a page can still keep the wheel. Unit tests cover the beat and the saving of the history.

**Limits:** what a page does in its own scripts takes as long as before. A page that moves something draws 165 instead of 60 pictures a second on such a screen, as in other browsers, and that needs more of the
processor and battery. A page that begins to want the wheel in the middle of a turn gets it only when the wheel has rested for half a second.

## D-068 - 2026-12-28 - Boxes that adapt to the box around them

**Decision (owner):** "Support CSS container queries in Aegis". 12 of 27 popular sites use them: a card asks how wide its column is, not how wide the window is. Servo 0.9.0
reads them behind a switch that is off, and with the switch on the page process ended at the first one, because the answer was missing.

**The difficulty:** styles decide how big a box is, and now the size of a box decides styles. The standard solves half of it: the size of a container must not depend on what is in it.

**Changes:**

- **Patch 44** (`vendor/stylo`, `vendor/servo-script`, `vendor/servo-script-bindings`): `@container`, the short form `container` and the units `cqw`, `cqh`, `cqi`, `cqb`, `cqmin` and `cqmax`
  are read like the rest. Scripts can read the rules (`CSSContainerRule`).
- **Patch 45** (`vendor/servo-layout`, `vendor/servo-script`): a container is as wide as if it were empty, with `container-type: size` also as high, and nothing in it moves what is around it.
- **Patch 46** (`vendor/servo-layout`, `vendor/servo-script`, `vendor/stylo`): after each layout, the sizes of the containers go back to their elements. What is inside a container with another
  size gets new styles and a new layout, from the outside to the inside. Each container takes part once in a layout, so this ends on every page, also when two containers change the size of each other
  forever. Firefox does it the same way. What was styled before any size was known does not move to its place with a transition.
- **Patch 47** (`vendor/servo-layout`): found on the way. When the text in a cell of a table changed, it jumped from the middle to the top, because the engine forgot that it was a cell. With
  patch 46 the file list of GitHub showed that, and 0.16.0 does it on other pages.

**Why not only a few cases:** a site asks `@supports` or nothing at all, and leaves out what it has for older browsers as soon as the engine reads the rules. The experiment
"Container queries" in the settings is gone, because this is on in every Cell.

**Cost:** a page without containers takes as long as before (3,000 list items: 43 to 47 ms before, 42 to 46 ms now). For 500 cards in containers, a new width of the page takes 33 to 36 ms, the same change
made with a class 24 to 28 ms. Edge takes about 12 ms for both.

**Tests:** `styles_can_ask_how_big_a_box_is` measures 11 arrangements, most of them with several changes, also containers in containers. Edge puts every box in the same place.
`boxes_lie_as_in_other_browsers` holds patch 47. A page of my own with 74 cases lies as in Edge, except for the limits here.

**Seen on real sites:** of 28 first pages, Reddit (98 containers), Microsoft (52), Amazon (25), LinkedIn, GitHub and NDTV have some without signing in. Those pages look as they did in 0.16.0, so what this
improves was seen on test pages only, not on a real site. Microsoft's page had one large picture under the text, for another reason (D-069).

**The measuring script** (`tests/smooth.ps1`): it puts its window under the real mouse now. Beside it, Windows says after each movement that the mouse has left, and Aegis draws for that.

**Limits:**

- `@container style(...)` and `scroll-state(...)` are never true.
- A grid that is a container counts as empty, also if its columns have a fixed width. A picture cannot be a container.
- What only the first guess of a page shows, such as a background picture for narrow boxes, may be loaded and then not used.
- A container with `container-type: size` and only a `min-height` has that height for its content, as the standard says. Edge says 0.
- In a flex container with `container-type: size` and no height, `align-items: end` puts what is inside below the edge and not above it as in Edge.

## D-069 - 2026-12-28 - Reversed rows, pages without a doctype, and styles of hidden elements

**Decision (owner):** "Repair two layout faults and slow style questions", three old faults that were found while testing D-068. All three are in Servo 0.9.0 itself.

**Changes:**

- **Patch 48** (`vendor/servo-layout`): in a flex container with `row-reverse` or `column-reverse`, the engine took `justify-content: flex-start` for `start` and `flex-end` for `end`, and the other way
  round. Without a value it was right. On microsoft.com the text of a banner stood on its picture and not beside it.
- **Patch 49** (`vendor/servo-layout`, `vendor/servo-script`, `vendor/stylo`): pages without a doctype. The body fills the window together with the margins of what is in it, so a short page no longer
  gets a scroll bar with nothing to scroll. The first paragraph in the body or in a cell of a table has no margin above it, and the last one in a cell none below, as the HTML standard asks. The engine
  has these rules in its style sheet for old pages. It kept that sheet when such a page became a modern one, as every frame does that a script fills. Now it goes away then.
- **Patch 50** (`vendor/servo-layout`, `vendor/servo-script`, `vendor/stylo`): `getComputedStyle` for an element inside something hidden worked out the styles of all hidden elements around it, for each
  question. Now they are kept until the next layout or the next change of the page, whichever comes first.

**Why not keep them longer:** only what is certainly unchanged may be answered from memory. The engine already counts every change of a page, for its lists of elements, and this uses the same number.

**Measured:** on nytimes.com, the same script asked every element. Before, 2,621 answers took 1.5 seconds, up to 5 ms for one, because a rule there gives 180 variables to every element. Now all 7,804
take 0.5 seconds, at most 1.3 ms for one.

**Tests:** in `boxes_lie_as_in_other_browsers`, 10 reversed and normal rows and 12 pages, with the places from Edge. `styles_of_hidden_boxes_follow_every_change` asks twice after each of 17 changes.
Four pages of my own (544 rows, 63 pages, 29 changes and 27 states of fields) agree with Edge, except for the limits here.

**Limits:**

- Edge decides by the place of a paragraph, the standard by its parent. So Edge leaves the margin out in `<body><div><p>`, after an element that floats or is empty, and for `<pre>` at the end of a cell.
  Aegis follows the standard and keeps it. The other way round, Edge keeps the margin in a body with `display: flex`. There Aegis did the same before, and no longer does.
- With `overflow: hidden` on the body, its margin and that of the first paragraph add up, where other browsers take the larger one. This is so on modern pages, too, and was not repaired.
- The first question for a hidden element is as slow as before, and every change of the page empties the memory. A page that changes and asks in turn gains nothing.

## D-070 - 2026-12-29 - Newspaper columns

**Decision (owner):** "Start CSS columns, build and test it as an engine patch". Seven of 27 sites that were looked at ask for columns. Servo 0.9.0 has three of the properties behind a switch, but
only pretends: with the switch on, the text stays in one column.

**How it works (patch 51, `vendor/servo-layout` and `vendor/stylo`):** the content is laid out once, as one long strip that is as wide as a column. Then the strip is cut, and the parts are placed beside
each other. Nearly all of it is in one new file, `flow/columns.rs`.

- A cut never goes through a line, a picture, a field, a row of a table or a box that scrolls. Everything else can be cut, as in Edge.
- `break-inside`, `break-before` and `break-after`, with their two older families of names, decide where a cut may or must be. A paragraph never leaves a single line behind.
- Without a height, the columns get the smallest height that is enough, so they end at about the same place. `column-fill: auto` fills one after the other.
- `column-span: all` places a title across all columns, and `column-rule` draws lines between them.
- A box that was cut stays one element for scripts, clicks and `position: absolute`. Only boxes that a cut goes through are copied, and the original is kept, so a later layout can use it again.

The switch is on in every Cell, and the experiment "CSS columns" in the settings is gone.

**Why not lay out column by column, as other browsers do:** every kind of box (rows, grids, tables, floats) would have to be able to stop in the middle and go on later. That is most of the layout, and
a change of that size could not be carried to the next version of Servo. What the strip costs is in the limits below.

**Three older faults, found by the tests for this:**

- **Patch 52** (`vendor/servo-layout`): how far one can scroll was sometimes remembered from before a change. A list could be scrolled beyond its end after something in it became smaller. It could not
  be scrolled far enough after a script moved something in it down. 0.17.0 has both.
- **Patch 53** (`vendor/servo-layout`): **a page stopped answering** when a box with vertical text was in a flex row that is as wide as its content, as in
  `<div style="float: left"><div style="display: flex"><div style="writing-mode: vertical-rl">word`. Servo stops there on purpose, because it does not expect this. It is possible since patch 38
  (D-065), so 0.17.0 has it. Only that page stops, not the browser.
- Not repaired: see the last two limits.

**Tests:** `text_runs_in_columns` compares 32 arrangements with the places from Edge. It also makes 11 changes by script, clicks into a cut box, moves a box from column to column, and looks at the colors
of the lines. `boxes_lie_as_in_other_browsers` still passes, and `text_can_run_down` holds patch 53. Seven unit tests of the cutting run with
`cargo test --release -p servo-layout --lib`. For that, two test libraries
that nothing uses were taken out of its `Cargo.toml`.

By hand: 193 measurements on two pages of my own agree with Edge, except for the limits here. For 2,352 changes by script, the result is the same as on a fresh page. On 2,977 pages made by chance, no page
stopped. On 32 of them a changed page lay differently from a fresh one. Without any columns, that was as frequent (20 of 1,570), so those faults are older.

**Cost:** for 3,000 list items, a new width of the page takes 22 to 23 ms without columns and 23 to 24 ms with three. One small change takes 1.5 to 2.0 ms
without columns, as before, and 2.7 to 3.7 ms with them. `tests/smooth.ps1` keeps every limit.

**Seen on a real site:** Wikipedia's list of programming languages has 26 blocks in columns. They look as in Edge, and the page is about 12,000 pixels high and no longer 21,000.

**Limits:**

- A title with `column-span: all` that is not directly in the box with the columns stays in its column.
- Columns in columns are not cut. Rows of tables stay whole, too. The boxes of a flex row are cut at the same height.
- What hangs out of a box with a fixed height is not carried on in the next column, and neither is what is placed below the end of a cut box.
- The lines between columns do not move when the box is scrolled. The shadow and the picture behind a box start again in each part.
- `orphans` and `widows` cannot be set, and `column-height` and `column-wrap` are missing. Pages are told so.
- Older: after some changes by a script, a box in the cell of a table that the page did not write itself has no place until the next full layout. Seen on pages made by chance only.
- Older: one table at the end of long Wikipedia pages gets twice as wide as the window, so the page can be scrolled sideways. Repaired in D-071.

## D-071 - 2026-12-29 - Rows of links end at the edge

**Decision (owner):** repair the table at the end of long Wikipedia pages, with a test. It was 2,385 pixels wide in a window of 1,200, so the page could be scrolled sideways. In other articles such
rows ran out of their table and were cut off, up to 4,274 pixels to the right.

The table holds long lists of links in one row, and no line may break inside a link. Two faults came together. Both are in Servo 0.9.0:

- **Patch 54** (`vendor/servo-layout`): the engine puts invisible marks for the direction of the text around every list item, `<bdi>` and `dir=`. The place where a line may break lies between such a
  mark and the space before it. The engine only looked inside the texts, so it lost this place, and the whole list stayed in one line. Text from right to left had the same fault.
- **Patch 55** (`vendor/servo-layout`, `vendor/servo-script`): to find how narrow a row can get, the engine asked only the link whether a line may break before it. The standard says that the nearest
  box around both sides decides. The layout did that already, and the measuring now follows the same rule, also beside pictures. A space belongs to the box that it is in, so
  `<a>label </a><a>value</a>` with `nowrap` stays together, as in Edge. When a script switches `nowrap`, the text is prepared again.

**Alternative:** no marks for a list item in a row. Then `<bdi>` and `dir=` would still have the fault, and text in two directions could get into the wrong order.

**Tests:** `boxes_lie_as_in_other_browsers` compares nine rows with the sizes from Edge (seven of them were wrong before), and switches `nowrap` by script. `test_linebreaks_before_marks` is a unit test
of patch 54.

By hand, against Edge: of 2,700 rows made by chance, 2,097 had another size before and 919 have one now; all 1,178 repaired ones were wrong before, and none got worse. Of the 919, 850 have a box with
padding (last limit), and most of the others differ by one pixel. With pictures, `normal` and `break-all` in the rows, 795 of 2,268 were repaired and one got another wrong width. After 2,100 changes by script,
the page is the same as a fresh one. The first version failed that in 5 cases, which is why the switch of `nowrap` is in patch 55. On Wikipedia, three articles are now exactly as wide as the window.

**Limits, all older:**

- `normal` inside of `nowrap`: the last line of such a box can stay too long. `<wbr>` inside of `nowrap` does not break the line, as it does in Edge.
- Between a picture and a space in a `nowrap` box before it, a line can break where Edge does not.
- A box that has padding and begins with a space: its padding goes to the next line together with its text. In Edge, it can stay behind.

## D-072 - 2026-12-29 - Pages that never end

**Decision (owner):** long scrolling must be as smooth as in other browsers, with less memory and work of the processor. YouTube was named, too.

**What was wrong:** mostly what such a page leaves behind. After 42 seconds of Reddit, Aegis took 9.1 GB and 1,200 threads. This computer has 15.6 GB, so Windows had to move
memory to the disk, and everything became slow. Eight causes, each repaired on its own:

| Cause | Repair | Before | Now |
|---|---|---|---|
| Every video kept its decoder, ten or more threads and its file until the page was closed, also when it was paused or gone | A video that stands still for 3 seconds gives them back, and goes on from the same place. Before the first start half a second is enough. Up to 720p a decoder gets 2 threads, up to 1080p 4 (`src/media.rs`, `src/decoder.rs`) | 9GAG: 426 threads, 1,367 MB in the page | 90 threads, 581 MB |
| The page kept the unpacked pixels of each picture that the browser already had | **Patch 56** (`vendor/servo-pixels`, new): it keeps the file, and unpacks it again if a script draws with the picture | 40 test pictures: about 300 MB in the page | 14 MB |
| The browser kept every picture of a page, however far away | **Patch 57** (`vendor/servo-net`, `vendor/servo-layout`, `vendor/servo-script`): 128 MB for each page process. What is more than four windows away becomes a preview of 64 pixels, the farthest first, and is unpacked again three windows before the user is there. Photos get as many pixels as they are shown with | The same test: 399 MB | 232 to 280 MB |
| The network cache counted files, not bytes | **Patch 58** (`vendor/servo-net`): 64 MB in memory. The largest files go first, then the oldest | 9GAG: 129 MB | at most 64 MB |
| YouTube tries to set a cookie of 700,000 bytes for a short film. The engine kept it, sent it with each request, and YouTube refused them all: "You're offline" | **Patch 59** (`vendor/servo-net`): name and value together have at most 4,096 bytes, as the standard says | 3 Shorts, then none | 24 in the same time |
| The thread that draws the window copied each picture of the page, also each one of a video and all of an animation | **Patch 60** (`vendor/servo-paint`): the graphics card gets them from the memory that the page shares. WebRender says when it has read one for the last time | Tumblr: up to 173 ms for one | none over 2 ms |
| The programs of the graphics card were compiled again after each start, when a page first needed them | **Patch 61** (`vendor/servo-paint`): kept in the profile, 0.8 MB, in the file `engine/shaders` | up to 170 ms | up to 23 ms from the second start |
| Each step of the wheel was given to WebRender after the picture that it belonged to. It came one picture late, and every fifth one missed its picture | **Patch 62** (`vendor/servo-paint`): the step is sent right before the picture is drawn, and the picture waits for WebRender, at most 3 ms. It does not wait where steps usually take more than 2 ms, because the page changes much, and never for the page | YouTube: 99 of 100 steps within 14 ms | 7 ms |

On a screen with 165 pictures a second, in the real window, for 5 seconds with a used profile (0.18.0 counted steps in another way, see below, so only the last two columns can be compared exactly):

| Site | Steps a second | 99 of 100 steps within | Longest | Work, of one core | Memory after it |
|---|---|---|---|---|---|
| Reddit | 151, now 160 | 12.7, now 11.9 ms | 73, now 35 ms | 163, now 156 % | 1,644, now 894 MB |
| 9GAG | 144, now 161 | 12.8, now 9.7 ms | 62, now 55 ms | 124, now 113 % | 1,041, now 711 MB |
| YouTube, search | 126, now 135 | 35.6, now 6.6 ms | 140 ms, now only at the end of the list | 150, now 107 % | 1,009, now 706 MB |

At the end of what YouTube has loaded, the page stands still for 0.5 to 0.9 seconds until more arrives.

Together, 42 seconds of Reddit take 1.7 GB instead of 9.1 GB, and 200 threads instead of 1,200. A search on YouTube: 1.1 GB instead of 1.5 GB.

**Safety:** nothing was given up for speed. The size of each picture is checked before the graphics card reads it, because the memory belongs to a page that is not trusted. A damaged file of programs is
not given to the driver. It says nothing about pages, and disposable Cells write none. Large cookies are refused before they are stored.

**Two faults found on the way:**

- The first version of patch 57 stopped pages. The list of pictures names places in the page's tree of scrolled boxes. When a script had made a new tree and somebody scrolled before the page was drawn
  again, the list pointed to places that were gone. Tumblr stopped each time, and Reddit sometimes. All tests had passed, because none scrolled a page while it changed. The list now goes when the tree does.
- With the page, **the whole browser ended**. A page that fails deletes its fonts, but its text stays in the window, and WebRender ends the program when a font is missing. **Patch 63** (`vendor/servo-layout`,
  `vendor/servo-paint`): such a page first sends an empty picture. Fonts of a page that is being closed stay until it is out of the picture; nothing could be made to fail there, so that part is only a
  precaution. And Aegis did not hear that a page had failed, so "This page stopped working" never appeared. Now the page process reports it (`src/sandbox.rs`).

`tests/smooth.ps1` counted a step only when the engine reported it, and the engine holds reports back while something moves on the page. Some gaps that it showed were none. It now counts the steps that were drawn.

**Alternatives:** steps could overtake the changes of the page on their way to WebRender. Then the next change would put the page back by a step. Smaller limits for all pages would unpack pictures again and again. No picture is given up while there is room. Asking the page for a picture only when it is seen, as other browsers do,
shows empty places when somebody scrolls fast. The preview fills them.

**Tests:** `far_pictures_leave_the_memory` (fails without patch 57: 399 MB), `files_do_not_fill_the_memory`, `cookies_have_a_largest_size`, `animated_pictures_move`, `shaders_are_kept`,
`pages_change_while_they_scroll` (fails with the first version of patch 57), `fonts_go_while_pages_scroll`, `waits_only_while_steps_are_quick` (unit test, `cargo test -p servo-paint --lib`), and unit tests of the
player: `a_film_that_stands_still_gives_back_its_decoder`, `a_film_in_pieces_goes_on_after_a_rest`, `small_films_get_few_threads`. `tests/smooth.ps1` has a new page, `feed`.

By hand: with the first fault put back, the page on Tumblr failed and the browser went on. Before patch 63 it ended each time. Eight sites were scrolled for 18 seconds each, and no page failed.

**Limits:**

- The limit of 128 MB is for each page process, so ten large pages in ten tabs can still take a lot. Tabs in the back do not give up more than others.
- Animated pictures are kept whole. All their pictures stay in the memory while the page has them.
- What scripts of a page keep is not limited.
- Whoever scrolls back very fast can see the preview for a moment.
- The first start after an update, or after a new driver, compiles the programs of the graphics card once more.

## D-073 - 2026-12-29 - A Setup Wizard as in MSI packages, icons, and no more "preview"

**Decision (owner):** the installer gets icons in the Start menu and on the desktop and looks like that of an MSI package. Releases are no longer called previews. This changes what D-039 says about them.

- **"Preview" is only a word less.** What it stood for is still true: nobody outside the project has reviewed the security. The installer, the About panel, the README and the release notes go on saying that (rule 8),
  and the last two still advise against real banking. GitHub now shows the newest release as "Latest".
- **A wizard** for installing, updating and removing (`setup/src/window.rs`), in place of the message boxes. A first try, one designed window with a dark header, looked like no installer that people know, and the owner refused it.
  Now it follows the dialogs of the WiX Toolset, with which many MSI packages are made, such as that of Node.js: the same places and sizes (370 x 270 units), the same order of pages (welcome, license, folder, ready, progress,
  completed), a white first and last page, a banner on the others, and Back, Next and Cancel, which never move. Nothing was copied from WiX but these measurements and the usual names of the pages.
- **Where Microsoft's guide for setup programs helps, it was followed:** the license is not accepted at first, one bar runs once from start to end, Cancel works until something is changed, and no page asks what does not matter.
  It also advises against welcome pages and against icons on the desktop. The owner wants both, as MSI packages have them.
- **Windows' own controls and font.** So the keyboard, screen readers, high contrast and every scaling work, and the installer needs no new library. It is light also where Windows is dark, as MSI packages are.
- **Still `aegis-setup.exe`, no `.msi` file:** installed copies download and check this name, and one program installs, updates and removes.
- **Icons:** both boxes are ticked at first. An update asks nothing and keeps what is there, so an icon that the user deleted stays away. Whoever has an older Aegis gets the icon on the desktop by opening the new installer once.
- **Icons of others stay.** More products are called Aegis. The installer replaces and removes only icons that open this Aegis, and uses the name "Aegis Browser" where another one has the first name.
- **An open Aegis:** the wizard waits and goes on by itself. Before, the user had to choose Retry. Cancelling and beginning are decided in one step, and nothing begins while the user is asked about cancelling.
- **Deleting data** needs a tick, which is off at first, and a second yes.
- **Fixed folder:** the user cannot choose another one. The page sandbox gets the right to read this folder, the uninstaller removes from it, and in many other folders any account of the computer could replace the program. The wizard only shows it.
- **"Installed apps" of Windows** gets links to the project and a quiet way to remove Aegis.
- **Starting with Windows** was not built. "Startup menu" was understood as the Start menu.

**Alternatives:** a real MSI package made with WiX: another download, a second way onto the computer beside the signed update, and rules of its own for updates. Inno Setup: another download. A window drawn as the browser's own: it needs
the graphics parts that it is about to install.

**References:** the sources of WiX (`src/ext/UI/wixlib`), pictures of the MSI package of Node.js, and Microsoft's pages "Setup" and "Wizards" (Windows design guide, `uxguide/exper-setup` and `uxguide/win-wizards`).

**Tests:** `setup/src/tests.rs` uses folders and a part of the registry of its own, so it runs where Aegis is installed, and GitHub runs it with every push: `the_wizard_installs_what_is_ticked`, `nothing_happens_without_a_yes`,
`nothing_changes_while_aegis_is_open`, `every_text_fits` (100 to 250 %, long names; fails with a path on the last page), `the_license_is_shown_whole`, `an_update_brings_back_nothing_the_user_removed`,
`icons_of_other_programs_stay`, `everything_is_listed_and_goes_again`. `setup/tests/install.rs` still checks the files of a release, before it is published.

**Limit:** Windows still warns about an unknown publisher, because the project has no code signing certificate.

## D-074 - 2026-12-29 - Pages that were left do not fill the memory

**Decision (owner):** Aegis must need less memory, and stay fast and stable. The number of pages that stay ready was chosen here and can be changed.

**What was wrong:** the engine keeps up to 20 pages that the user left, and 20 to go forward to, for each tab. All of them stay alive, and each other site has a process of its own. The empty page that each tab
begins with (`Engine::open` says why) stayed as well, with two processes.

| Cause | Repair | Before | Now |
|---|---|---|---|
| Pages that were left stay alive | **Patch 64** (`vendor/servo-constellation`, new): the last four stay, over all tabs. Older ones are loaded again when somebody goes back to them | 16 sites one after another in one tab: 17 page processes, 820 MB | 5 page processes, 378 MB |
| The empty first page has processes of its own | **Patch 65** (the same): the first site moves into its process | Ten small pages in ten tabs: 20 page processes, 503 MB | 10 page processes, 354 MB |

**What is not given up so early:** a page in which somebody typed, an answer to a form (it would be sent twice), a page in a sandbox of its site, addresses other than `http` and `https`, and frames. For these the limit of the engine stays: 20.

**Safety:** a process is used again only while nothing but the empty page of Aegis itself was ever in it. As soon as a site had it, also one that never answered, it belongs to this site. A page that is loaded again passes the same checks as any
other: Link Guard, HTTPS only, the ad blocker and Tor.

**A fault of the first version:** three live tests failed. When the first site takes the place of the empty page, there is a moment in which the browser still counts the empty page as the open one. A question of the browser went to that
page then. It may not read the site, so the answer was an error. No page could read another one. **Patch 66** (`vendor/servo-script`): the page process knows which page is shown, and that one
answers. The first form of this patch answered "not ready yet" instead. Then a question that Aegis asks only once got no answer, and `diagnostics_hide_secrets` failed.

**Looked at and not changed**, because it was measured:

- What the browser's own process holds: about 135 MB with an empty window, of which its own data is 27 MB (6.8 MB are the filter lists). The rest belongs mostly to the driver of the graphics card.
- Asking Windows to tidy up the freed memory gives back 3 MB.
- Forbidding the driver its own threads saves 1 MB of 225. Drawing with the Intel chip of this computer instead of the NVIDIA card needs 304 MB instead of 225.

**Alternatives:** the engine's preference `session_history_max_length` needs no patch, but it cannot tell a form or typed words from other pages, and it counts for each tab. Giving up tabs in the back saves more, but such a tab loses what the
user did there. That needs a decision of its own.

**Tests:** `old_pages_are_given_up`, which also asks 20 new tabs as early as possible. `pages_have_what_sites_expect`, `sound_and_video_play` and `places_of_ads_are_hidden` failed before patch 66. The steps back, forward and to a new address were also repeated 218 times by hand, and no address was lost.

**Limits:** a page that is loaded again starts at its top, and what its scripts had changed is gone. Changes by mouse alone, such as a tick, are not noticed as typing.

## D-075 - 2026-12-30 - Films need less memory, an update closes Aegis itself, and pages arrive

**Asked by the owner:** repair the beat of the screen, less memory while YouTube plays, a smoother interface with movements where something opens, an update that does not ask to retry because an old window is open, and a search for more faults.

### Memory while a film plays

Measured on one page of YouTube with the same film. "Window" is the process of the window, "page" that of the page.

| Cause | Repair | Before | Now |
|---|---|---|---|
| WebRender takes surfaces of 2048 x 2048 pixels, 16 MB each, for small pictures, colored letters and shadows. The page had six, mostly empty | **Patch 67** (`vendor/servo-paint`): 1024 x 1024. What does not fit gets a surface of its own size | window 307 MB | 232 MB; an almost empty page 162, now 150 |
| Scripts throw things away faster than the engine cleans up | Five of Servo's own preferences (`src/engine.rs`) | page with Full HD 633 to 643 MB | 492 to 506 MB |
| A film in pieces kept all that was watched, up to 300 MB | `vendor/aegis-pieces`: from 32 MB on it forgets what was over 30 seconds ago, and it holds at most 150 MB of pictures instead of 300 | grew with the length of the film | five minutes of Full HD: 475 to 525 MB, all the time |

- **What it costs:** scripts that make nothing but rubbish do 5 to 9 % less in the same time, and building a page out of many elements is 15 % slower. The pauses for cleaning up are as long as before or shorter, and work with large arrays is faster.
  Stronger settings save about 30 MB more and cost at least twice as much, so they were not taken.
- **Jumping back** further than 30 seconds in a long film loads that part again. Tried on YouTube: from second 319 back to second 5, and it went on.
- **Many sites:** 16 of them one after another in one tab need 351 MB now, and 378 MB in 0.20.0.
- **Not changed:** the decoder of Windows takes about 90 MB more in Full HD than in 480 lines. It is not ours.

### The update

**What was wrong:** the browser started the installer and then told the user to close all windows. Whoever overlooked one, also of another Cell, was asked to retry (up to 0.19.0) or waited for ever.
Aegis itself ends within 0.15 seconds and leaves no process behind. That was measured, also after it was ended by force.

- **The user agrees once.** The button is called "Update and restart", and the panel says that all windows close. Then the installer asks every window of the installed Aegis to close, in the same way as the X does, and goes on.
- **The same windows come back** with their tabs, one for each Cell. Disposable windows and those with Tor keep nothing, as always, so they do not come back.
- **Whoever opens the installer by hand,** or updates from an older Aegis, gets a button "Close Aegis". Nothing is closed without it.
- **A window can still ask,** such as about a download. The installer waits for the answer. A program without any window for 10 seconds hangs, and is ended.
- **Only the installed program counts,** known by the full path of its file. Another Aegis, another product with this name or a test build stays open.
- **How they talk:** through two small files in `%LOCALAPPDATA%\Aegis\update`. `closing` says why the windows close, and counts for an hour at most. `closed` names the Cells. Whoever can write there can already start and close programs of this user.

**Alternatives:** Windows' Restart Manager closes programs, too, but does not say why, so the tabs would be lost, and it can end programs by force.

### The beat of the screen

With `even` (Research, Tor), a page must not learn how fast the screen is. The thread took up new requests after it had told the page about a picture. On a busy computer a fast page could ask again in between, and got its next picture without waiting.
Now the requests are taken before. The fault was there since 0.16.0. A test failed once because of it, and `an_answer_waits_for_the_next_beat` now asks on purpose.

### The interface

- **What still jumped now arrives:** the pages of Aegis, sections of the settings, the developer tools and their parts, the lists of the sidebar, and one panel in the place of another. They fade in and rise by ten points in 0.18 seconds (`motion::arrive`).
  When a panel closes, the light comes back slowly, but nothing waits for it. Lists, menus and hints did this before. All of it follows the setting "Animations".
- **Drawing was measured and is not slow:** each page and panel takes less than 0.5 ms, and at most 4.4 ms the first time.

### The search for more faults

Thirty well known sites were opened in the test engine, without signing in, clicking or scrolling. No page crashed. Seven pictures were missing. All are invisible ones that count visitors. Aegis had blocked six of them.
The seventh, of LinkedIn itself, did not come for another reason, which was not looked into.

- **Repaired: `requestIdleCallback`** (**patch 68**, `vendor/servo-script` and `vendor/servo-script-bindings`). Every other large browser has it, and a film site stopped with an error. It uses the clock of the page, which is less exact in Research (Tor).
- **Not a fault of Aegis:** irctc.co.in answers with a check for robots instead of its page. Aegis does not get around such checks.
- **Open:** on that page one request had a negative duration in `performance`. Eighteen kinds of requests on this computer did not show it, so nothing was changed.

**Tests:** `an_answer_waits_for_the_next_beat`, `windows_know_why_they_close_and_are_listed`, `what_arrives_begins_again_when_it_changes_or_was_away` (unit tests), `a_long_film_does_not_fill_its_room` (`aegis-pieces`),
`aegis_closes_only_when_the_user_agrees` and `only_cells_are_opened_again` (`setup/src/tests.rs`), `pages_can_work_later` and `small_surfaces_hold_everything` (`tests/live.rs`).
By hand: `a_real_update_opens_the_same_windows` updates a real Aegis with two windows in folders of its own. Both were back after 2.8 seconds.

## D-076 - 2026-12-30 - Sites do not reach the user's network, and seven more findings

**Asked by the owner:** an analysis of the whole code, and then the repair of what it found.

### The way into the user's network

**What was wrong:** any site could talk to programs on this computer and to devices beside it, such as the router. Shown with a page of the internet that reached a test server on `127.0.0.1` with a picture and with `fetch`.
Such devices often trust whoever is that near. Chrome asks the user since 2025.

- **The rule** (`Rules::let_go` in `src/engine.rs`): from the internet into the network a request goes only if the user allowed the site. It covers pictures, frames, scripts, workers, WebSockets, redirects and forms.
  The way back is open, and pages of the network may use the network. A link or a typed address may lead there, but not a form: it could give orders.
- **Aegis asks once** for each site and session, and says which site wants to go where. The list of allowed sites is in the settings and does not go into other Cells. In Research (Tor) nothing can be allowed.
- **Where a name leads** says only the DNS server, so a request waits until Aegis knows. The connection then uses the same answer. Measured: the request went on in the same millisecond as the answer came.
- **A name keeps its place** as long as the window is open (DNS rebinding). If it led to the internet before, an answer with an address of the network is refused. The other way round as well: an old connection to the router could still be open under this name.
  If an answer has both, only the addresses of the internet are used.
- **What the engine did not ask about stays closed.** The relay lets no page into the network under a name that nobody has looked up. Downloads and Site X-ray, which the user starts, have a login of their own and may go there.
- **Patch 69** (`vendor/servo-net`): the engine says which page asks. Before, it said what the page lets others know, and a page can hide that.

**Alternatives:** asking for each device is more exact, but the user would see more questions that they cannot judge. A signal from the device itself (Private Network Access) was given up by its authors, because few devices send it.

### Connections

**What was wrong:** the engine's network library opens a connection for every request that finds none that is ready. BBC took 407 connections for 18 names. Each asked the DNS server again, which took 0.17 seconds in the middle.

| Repair | Where |
|---|---|
| **Patch 70:** only the first four requests to a server open connections. The others wait until one is ready, and share it if the server speaks HTTP/2 | `vendor/servo-net/turns.rs` |
| An answer of the DNS server is kept as long as it says, at least one and at most ten minutes. Only in memory, and only in this window | `src/relay.rs` |
| Whoever asks for the same name meanwhile gets the same answer. If the server takes longer than 0.25 seconds, Aegis asks it a second time | the same |
| The relay copies 32 KB at a time and sends small pieces at once. The same data takes a third of the work | the same |

Measured on real sites with an empty cache on a fast line, one after another, old and new in turns. Times are medians of 5 rounds (BBC, GitHub) and of 9 to 10 (NDTV, Wikipedia).

| Site | Connections before | Now | Page built before | Now |
|---|---|---|---|---|
| BBC | 407 | 33 | 0.79 s | 0.82 s |
| GitHub | 104 to 131 | 7 | 1.43 s | 1.41 s |
| NDTV | 170 to 186 | 46 | 1.88 s | 1.79 s |
| Wikipedia | 185 | 16 | 1.41 s | 1.09 s |

So a page needs about a tenth of the connections, and on NDTV a quarter. The time is about the same here, because this line is fast and single loads differ by more than half a second. Each connection that is not opened saves a TLS handshake on both sides.
On a slow line that should count for more, but this was not measured.

Tried first and not taken: a single connection. GitHub's 110 scripts then took 500 ms each instead of 110, because a connection is slow at first. A larger window for receiving helps as well, but limits fast lines.

### Smaller repairs

- **Windows protects the processes of pages more** (`src/sandbox.rs`): libraries and memory lie where nobody can know it beforehand (libraries change their place when the computer starts, not with each process), a damaged heap ends the process, Windows reads no fonts of pages, no library comes from another computer, from a program with few rights or through old doors
  of Windows, and other processes cannot train the processor's guesses. Not possible: "no code made while running" (the script engine makes some) and "only files signed by Microsoft". Left out: strict checks of handles, because a harmless mistake in a decoder of Windows would then end the page.
- **More risky files carry a warning** when they are downloaded, such as `.reg`, `.url`, `.vhdx`, `.docm` and `.xlsm`.
- **No module needs another in a circle.** Fourteen did. What they share is now in `address`, `system`, `ledger` and `decoder`. A test keeps it so.
- **The two longest functions are tables now.** `View::panel` had 690 lines and `Browser::act` 432. Each choice has a method of its own.

### What a second audit found in this work

The owner added two plugins for audits, `finecomb` and the Rust CLI Skills. A session of its own read these changes with them. It found one serious gap, four medium and three small ones. Each gap was first shown in the running browser, except the last two of the table.

| Gap | Repair |
|---|---|
| A frame that a script, a link or a refresh moved counted as the page in the tab, and a visit may lead into the network. Link Guard took such frames for the page as well, and the ad blocker did not look at them. That was so before D-076 | **Patch 71** (`vendor/servo-script`): a frame stays a frame |
| A worker without an origin lives on when its page is left. It could send orders to a device as soon as the user opened that device | Without an origin only a picture of the open page's own host is let through. The engine's error page needs that for the icon |
| When the DNS server failed, the waiting requests went on, and a later answer could lead into the network | They are refused. Only a visit goes on, so that the user sees what is wrong |
| A download that the user agreed to could be sent on to a device | Refused |
| A page with thousands of made-up names could keep the window busy | At most 256 names wait at once, and finding them no longer takes longer with each one |
| With IPv6, devices at home have addresses of the internet | The own addresses, and those with the same first half, count as the network |
| Half an answer of the DNS server was kept for up to ten minutes | Two seconds |

The first test did not see the frames, because it only made new ones. `sites_do_not_reach_the_network` now also moves them, and `no_detour_leads_into_the_network` covers the rest.

Speed, memory and design: nothing that would be noticed. Nothing was changed for that.

### Not repaired: a hole in SQLite

RUSTSEC-2026-0459 is in the SQLite 3.51.1 that comes with Servo and Arti. It needs a database that somebody less trusted has written. Aegis opens only databases that Servo and Arti made in the folder of the Cell, and no site can write there.
The repair is only in versions that Servo 0.9.0 and Arti 0.49 do not accept. It comes with the next Servo.

### A test that failed on GitHub

`link_guard_follows_every_way_in` failed there once. While the engine still finishes with an address that was stopped, it ignores the next one, and nothing says when that is over. The test did not try again, as people do. On two slow processor cores it failed 7 of 8 times. Now it passes 8 of 8.

In the next run on GitHub all tests of the browser passed, but those of the installer, which take 20 seconds, never ended. Which one hung is not known: 98 runs here on two slow cores did not show it. One possible cause is a click on a question, which Windows
can lose when another window comes to the front. The tests now repeat such a click and wait 20 to 60 seconds at most, and the step on GitHub ends after ten minutes and names the test.

**Tests:** `sites_do_not_reach_the_network`, `no_detour_leads_into_the_network` and `one_connection_carries_a_page` (`tests/live.rs`; the last sees 41 connections without patch 70), `names_do_not_move_into_the_network`, `flags_disguised_and_risky_files` and
`no_modules_need_each_other_in_a_circle` (unit tests). Every page process of every live test asks Windows whether its protections are on.

**Limits:** a page can still lead the tab itself to a device with a link, as in other browsers. A site that is allowed may reach every device, not only one. Servers with HTTP/1.1 only still get one connection for each request that runs.
The address that the provider gave to the router counts as the internet, and some routers answer there. If a fault of the engine lets a page take over its process, it can claim to be another site.

## D-077 - 2026-12-30 - GitHub's run is shorter, with the same tests

**Asked by the owner:** less time, without giving anything up.

**What was slow:** a usual run took 37 to 50 minutes, a release 25 more, and the tests themselves 4. GitHub keeps what was built for the next run. Old files of Aegis itself were kept with it, although Aegis is compiled anew each time.
On the author's computer they are 15 of 24 GB. Fetching took 7 to 10 minutes and saving 15 to 19. Once the fetch took so long that it failed, and the whole engine was compiled again.

| Change | What it saves |
|---|---|
| Before saving, the files of Aegis go. So do those of a changed library before it is compiled again (`.github/changed-libraries.ps1`), and all of them when Rust has a new version | The store has 2.2 GB. Fetching it took 3 minutes, saving it 2 |
| Saving comes last | The tests answer sooner |
| The installer of a release is made in the same job, from the very browser that was tested | Fetching everything again and compiling Aegis a second time, about 16 minutes |
| `setup/` has a job of its own beside it | 1 to 2 minutes |
| `src/main.rs` has no tests, so no empty test program is linked for it | A part of the build |

**Nothing is left out:** the same checks and tests run, and a release needs both jobs to pass. The key for signing is still only in a job of its own.

**Not done:** splitting the live tests over several computers. They take 3 minutes, and each computer would have to fetch the store first.

## D-078 - 2026-12-30 - Ads that got through, YouTube's ads, loading in advance, and Dolby Digital

**Asked by the owner:** ads and trackers "not blocking properly", also those of YouTube; Dolby Atmos; lazy loading on YouTube and other pages; faster code; and a look at what is new in Servo.

### Why ads were seen

On ten real pages nearly every request to a server for ads or tracking was stopped already. What people saw was something else:

| Found | Now |
|---|---|
| The places of ads were hidden only when the whole page was complete, which can take many seconds | From the moment the page has a body |
| Nobody asked again after eight seconds, so long pages got new ones | Every two seconds while the page draws something. A page at rest is not woken |
| A page that sets all its styles anew threw ours away | Noticed, and put back |
| 301 rules of EasyList look for a word such as "Sponsored". CSS cannot, so they were left out | `blocker::steps` splits them for a script in the page. At least 95 of 100 are understood |
| Messages such as "turn off your ad blocker" | A third list by the same authors, the Adblock Warning Removal List. It is on another server, so it is renewed only with a release. `weather.com` still shows its message |

**YouTube** sends ads inside its answer about a film, from its own servers. No list can stop that. `src/youtube.js` runs in pages of YouTube before their own scripts and takes `adPlacements`, `adSlots`, `playerAds` and `adBreakHeartbeatParams` out of the answer, and ads out of the row of
Shorts. It has only the rights of the page, and does nothing on other sites. It is off when the user turns the blocker off or allows ads on youtube.com, from the next page on.
**Limit:** YouTube can change its answers at any time, and may slow down or refuse people who block ads.

**Left out:** IndianList. Its file names the license of EasyList, but that license page says that other lists may have other conditions, and its project has no license file. Its author has to say yes first. Also left out: lists for cookie notices and sign-in boxes ("annoyances"), which hide more than ads.

### Loading in advance

- **Patch 73** (`vendor/servo-script`, `vendor/servo-script-bindings`) is Servo's own change 50809, made after 0.9.0: `loading=lazy` on pictures. Aegis did not know it and loaded all of them at once. It goes away with the next Servo.
- **Patch 72** (`vendor/servo-script`): such pictures are fetched 2,500 pixels before they are reached, about three screens. The same distance counts for scripts that ask to be told in advance: no part of the page as root, a margin of at least 50 pixels below, and no more than 1% visible. YouTube asks for only 90 pixels.
  Who asks what is *visible*, such as a film that starts by itself, hears the truth as before. `rootMargin` still says what the page asked for.

| Pictures up to three screens below | Before | Now | Farther ones, before | Now |
|---|---|---|---|---|
| Videos of a channel on YouTube | 0 of 24 | 24 of 24 | | |
| Search on YouTube | 2 of 23 | 21 of 21 | 0 | 0 |
| Reddit | 6 of 6 | 6 of 6 | 17 of 17 | 0 of 18 |

**Not "everything":** these pages never end, and all of it would fill the memory. **Cost:** who does not scroll has loaded up to three screens for nothing.

### Dolby

**Dolby Digital and Dolby Digital Plus work where the maker of the computer has paid for them.** Since Windows 11 24H2, Windows no longer brings a decoder. It comes from Dolby as a package of the store, and the sandbox did not know where. It is now the third entry of `FROM_STORE` in `src/decoder.rs`.
Nothing by Dolby is shipped with Aegis. The test makes its own frames after the open standard ATSC A/52, with noise in one of six channels, and hears it from that speaker only.

**Still no Dolby Atmos in Aegis itself.** It needs a contract with Dolby. A film with Atmos plays as 5.1 or 7.1, without its separate objects. Somebody who has turned on "Dolby Atmos for Headphones" in Windows (the app Dolby Access) hears surround sound of Aegis through it, because Windows does that.
Netflix and other services with copy protection stay impossible.

### Faster films

Turning a picture of 4K into colors took 22 ms of one processor core and takes 5 ms now, with the same result to the byte (measured alone, not in a running film). Processors without AVX2 use the old way. The memory of a picture, 33 MB in 4K, is used again instead of asking Windows for it 60 times in a second, which took 6.6 ms each time. A whole film of YouTube in 1440p, eight seconds each, twice: the process of the page took 10.4 and 10.4 s of processor time before, 7.4 and 9.5 s now. That varies too much for a promise.

### What is new in Servo

0.9.0 is still the newest release. 564 changes came after it. Taken now: 50809. Worth having with the next release: rusqlite 0.44, which ends the open point about SQLite in D-076; the check that a page process does not claim to be another site (50681), which needs other changes first; closing sound and films when a tab closes (49504); `field-sizing`; the Cache interface.
Our 73 patches have to be carried over then. That is a session of its own.

**Tests:** `places_of_ads_are_hidden` (longer), `ads_are_taken_out_of_films`, `pages_load_before_they_are_reached`, `films_in_pieces_play` (asks for Dolby where it is there), and the unit tests `rules_with_words_become_steps`, `dolby_sound_comes_out_of_the_right_speaker`, `both_ways_to_color_agree`, `memory_of_pictures_is_used_again`.
**By hand on YouTube, the same day:** going from film to film inside the page, YouTube sent the old version real ads in its answers (up to 11 places for one film). In the new one all of them were gone on each film, and the films played. Cards made to look like ads vanished from its lists, and the cards beside them stayed.
**Not tested:** YouTube while signed in, and YouTube Music. Also not: a real film with Dolby sound, Dolby Atmos for Headphones, and the speed of a whole film in 4K.

## D-079 - 2026-12-30 - A browser that ran in circles, sign-ins that were lost, and films that wait less

**Asked by the owner:** Aegis stutters, most of all when films change; the network is slow; Gmail asks to sign in on every visit.

### The cause of the stutter and the slow network

Measured in the owner's running browser: two threads of the network used 98 % and 74 % of a processor core each, while only 0.8 MB came in per second. Both stood in `http_fetch`, waiting for something a page wanted to send.

**Patch 74** (`vendor/servo-net/http_loader.rs`). Servo collects what a page sends before it sends it on. If the process of the page ended in between, Servo asked the closed channel again, without a pause, until the browser was closed. YouTube sends something whenever it is left, so
each closed tab could cost one core, and one of the at most six threads that load pages. Now the request ends with an error. What has come so far is not sent, because a server would take it for all of it.
The same patch ends a fetch that was cancelled before the answer began, which waited for ever without work.

### Sign-ins

**Patch 78** (`vendor/servo-net/cookie_storage.rs`, `resource_thread.rs`). Servo writes cookies only when it ends in good order. After a crash, a page that hangs at the end (Aegis then stops after ten seconds), or when Windows shuts down, the cookies of the last time came back. Sites that
change theirs often, such as Google, then ask to sign in again. Now they are written three seconds after a change, to a new file that takes the place of the old one when it is complete. Not with "forget on close", because a crash would leave them on the disk.
**That this is why Gmail asked is likely, not proven:** the owner's cookies were not looked at.

### Network

| Change | Why |
|---|---|
| **Patch 75** (`connector.rs`): small pieces are sent at once | A request could wait for the answer to the last one |
| Patch 75: a connection with open requests is asked every 15 s whether it lives | After the computer slept, requests waited on a dead one |
| `relay.rs`: the next address of a server is tried after 250 ms (RFC 8305) | One address that did not answer used up all 15 s |
| **Patch 76** (`prefetch.rs`): `src` is not fetched in advance if there is a `srcset` or `<picture>` | The page mostly takes another file, and both were fetched |

### Films

**Patch 77** (`media_frame_renderer.rs`, `htmlmediaelement.rs`) and `src/media.rs`:
- Showing a picture waits for the window and copies the picture. The script of the page now does not have to wait for that.
- Up to 8 pictures are ready in advance in Full HD instead of 3; in 4K still 3, for the memory.
- At a change of quality, the old picture stays until the new one is on the page, and no picture is shown twice.
- `ASK_AGAIN` (D-078) went through all 10,000 elements of YouTube every two seconds. The lists have nothing to look for there, so it no longer does. What is hidden stays the same.

### Looked at and left

- **Some films on YouTube start only after 5 seconds, and a few not at all.** It comes and goes, and 0.22.0 did it as often. In 6 slow starts that were looked at, YouTube's own player asked for the film 4.7 to 6.3 s after the click, and before that nothing was on its way.
  So neither the network nor the processor is at fault. YouTube is known to do that to people with ad blockers. That this is the reason here is likely, not proven: films with the blocker off started without it, but too few were tried.
- Loading three screens in advance (D-078) was suspected of slowing down film changes. Five runs with a quarter of the distance were not better.
- **At a film change, YouTube's script still stops the page for a moment**, 0.3 to 1 s in our test, before and after. A part of it is Servo's garbage collection. Doing that in small steps would corrupt memory in Servo 0.9.0 (its own note, issue 7621). Doing it more rarely brought nothing that we could measure.
- A cache on the disk would help most after a restart. It leaves traces, and Servo's has faults (it drops the newest files). That is a decision of its own.
- `preconnect`, and an order of importance for requests: later.

**Tests:** `stopped_uploads_end` (fails with the old code), `cookies_outlive_a_crash`, `an_address_that_does_not_answer_holds_up_nothing`, `another_quality_shows_no_picture_twice`, `large_pictures_wait_in_smaller_numbers`, `pictures_are_fetched_once` (patch 76), `hides_what_the_lists_name` (longer).
**No test of their own:** patch 75, the second part of patch 74, and that script does not wait for the window (patch 77).

## D-080 - 2026-12-30 - Less work for the same page

**Asked by the owner:** Rust is fast, so the browser can be faster.

Measured first: what the thread of the page does while a search on YouTube is scrolled, with exact lines. It was busy 94 % of the time. A quarter went into the tree of layers, 17 % into the list of what to draw, 14 % into the question
which of some hundred elements can be seen, and 10 % into sorting elements that share an `id`. Rust was not the reason, but work that was done again and again.

| Change | Before |
|---|---|
| **Patch 79** (`servo-script`): elements with the same `id` are sorted only when the whole page is searched for an `id` | Each search and each layout walked through the whole page as soon as one had come or gone. YouTube gives the same `id` to thousands. 300 searches in a page of 20,000 elements: 306 ms, now 8 ms |
| **Patch 80** (`intersectionobserver.rs`): the boxes around an element are looked at once in each round | They were looked at again for each observed element |
| **Patch 81** (`stacking_context.rs`): what is in a box with `position: relative` goes directly into the list where it belongs | It was moved up through the list of every box around it |
| **Patch 82** (`servo-layout`) and `vendor/ipc-channel`: the memory for the last picture and the last message is used again. A thread keeps at most 2 MB for it | Both began with nothing, and were copied whenever they were full |
| `branding/aegis.manifest`: Windows' newer memory manager ("segment heap"). It also protects its own data better | The old one. Large pages are built 7 to 14 % faster |

**Result.** The same fixed work on a page of our own that is built like YouTube, processor time of the thread of the page, two runs each: 7.0 and 7.4 s before, 5.3 and 5.3 s now. Only drawing: 5.4 and 5.9 s before, 3.8 and 3.8 s now.
On YouTube itself five runs took 9.2 s before and 8.5 s now on average, but single runs differ by more than that, because YouTube sends something else each time.

**Looked at and left:**
- Rust's strongest settings (`lto = "thin"`, `codegen-units = 1`): no gain above the noise, and 18 minutes for a build.
- A grid lays out its parts on one thread, other layouts use three. That is in `taffy`, a library of others.
- The tree of layers and the list of what to draw are still made anew for the whole page after each change. Doing that only for the part that changed would be the next large step, and it is a large change of the engine.

**Found on the way: the next page was sometimes judged by the rules of the page before** (`src/engine.rs`). The test `ads_are_blocked_in_standard` failed in 1 to 2 of 100 runs under load. The code is older: that of 0.22.1 with the newer memory manager failed once in 110 runs, and as it was released not in 248. After the repair, 400 of 400 runs passed. The engine reports the
address of a page again whenever a frame in it has loaded. While the next page was on its way, Aegis took that for its arrival, and forgot what it knew about it. Two effects: the first requests of the next page could be blocked although
the user allowed ads there, and **what Link Guard had noted about the link was gone from the shown signs**. Coming from a tracker's own site, one request to it could also get through. Now a repeated address is no arrival,
and a request is judged by the page that it names. That can only block more than before, never less. What the page before still asks for is not counted for the next one.

**Tests:** `next_page_has_its_own_rules` (fails with the old code), `same_ids_are_found` (compares each search with a walk through the page, and fails if ids make searches slow), `visible_parts_are_noticed`, `layers_lie_in_order`, `the_newer_memory_manager_is_on`.

## D-081 - 2026-12-31 - A new look: one frame, and the page as a card in it

**Asked by the owner:** a polished interface, with designs on Dribbble as the direction. "Web-browser UI" by Ilya Kolesnikov, "Tacoon" by Nija Works and "Odyssey Browser" by Arifin Rahman Niloy were looked at. Only common
ideas were taken from them: a page that lies in a frame, tabs as pills, light on the start page. No picture, icon, text or color was copied, and no new library was needed.

**Decision:**

- **One frame.** Tabs, toolbar and sidebar have one color and no lines between them. The page lies in it with round corners. In a maximized window it reaches the right and lower edge, so that the scroll bar is still found by pushing the mouse there.
- **The color of a preset or Cell goes around the whole page** instead of standing in one line under the toolbar. It is drawn in the frame, where no page can draw (rule 10), and is easier to see than before.
- **Tabs and the address field are pills.** What stands in the field, and what it says about the connection, is as before (D-053).
- **Night,** a deep blue black with a violet blue accent, is the usual palette. Graphite and the others stay. Whoever still had the usual colors gets the new ones once; every other choice stays, and the look "Classic" brings the old ones back.
- **The start page greets by the clock of the computer,** asks no server and says no name. Its light is drawn once and does not move. It is dimmer for accents that would make text hard to read.
- **Letters of shortcuts have a color of their own,** made from their name. It helps to find them and says nothing about a site.

**This changes D-053,** which had no gradients: the start page has one now, and Settings, "Start page", "Background" switches it off.

**Alternatives:** transparent glass, as many designs have it (what lies behind shows through text, and it costs power in every picture); tabs at the side (a larger change, for which nobody asked); pictures of sites on the shortcuts (Aegis would have to
keep or ask for them).

**Tests:** `no_dead_controls_*` uses every control of the new window. Contrast is measured for every palette and accent, also in the light. `the_page_reaches_the_edge_only_in_a_maximized_window`, `older_files_get_the_new_look_unless_the_user_chose_one`,
`letters_of_places_are_readable`, `every_hour_has_a_greeting`.

**Measured on the way, not repaired yet:** one small thing that moves makes the engine build the list of what to draw for the whole page again. A change of one small box takes 12 to 45 ms on large pages of Wikipedia and YouTube, and under 1 ms if
the rest of the page is hidden. On Wikipedia a pulsing dot beside the bookmark does this all the time: 8.1 seconds of processor time in 6 seconds, and 0.0 without the dot.

## D-082 - 2026-12-31 - Calmer colors, glass for what floats, and shorter texts

**Asked by the owner:** glass effects, no texts that sound written by a machine, design guides from GitHub, and a more professional look, calm as the interface of Claude. Read as advice: `frontend-design` of anthropics/skills, and the guides
`ui-design` and `ghostwriter` that the owner had installed. Nothing of them is in Aegis, and nothing downloaded was run. No color, font file, picture or text of Claude was copied.

**Decision:**

- **Ash takes the place of Night** (D-081, never published): warm grays without a hue that asks for attention. The only color is the blue of the shield, for what is chosen or can be done. The light on the start page and the colored letters of
  shortcuts are gone.
- **One font with serifs,** Constantia of Windows, or Georgia: only for the greeting and the titles of Aegis's own pages. Names of sites never use it, because letters in them have to be easy to tell apart.
- **The start page** has the mark and the greeting in one line, one large field, and the presets as one line of small buttons.
- **What floats is glass:** menus, lists, panels, messages, the find box and hints show a blurred part of what lies below them (`src/window/glass.rs`). The page is on the graphics card already. Only the part behind the surface is made smaller,
  blurred and drawn again, and only in frames that show such a surface.
- **Text on glass stays readable above any page.** A dark menu lets no bright page through beyond a limit, and a light one no dark page. A test measures it for every palette, in dark and light, above black, white and each pure color. So no page
  can hide what a warning says (rule 10). The page learns nothing of the glass.
- **It can be switched off.** "Transparency" in the settings is on, off, or follows "Transparency effects" of Windows. It starts on, because the owner asked for it and the limits above keep text readable. Where the graphics card cannot do it, menus are solid.
- **About 130 texts are shorter and plainer.** Names of commands have one capital letter only, as the settings had. Every statement about protection, its limits and who learns what stayed.

**Alternatives:** Mica or Acrylic of Windows, which shows the desktop through the window (it needs a window with transparency below ANGLE, and shows nothing of the page); glass for the frame and the sidebar (they lie beside the page, so there is
nothing to show, and it would cost power in every picture); Night as it was (violet blue on black is what most generated designs look like).

**Found on the way:** in a small window the list of commands was wider than the window, so that its left part could not be seen. This was so before D-081. Small windows show no descriptions there now, and `no_dead_controls_*` refuses every control that
reaches out of the window.

**Tests:** `text_on_glass_is_readable_above_any_page`, `the_glass_lies_below_the_whole_menu`, `a_closed_menu_leaves_nothing_behind`, contrast for every palette and accent, `older_files_get_the_new_look_unless_the_user_chose_one`, and
`no_dead_controls_*` for every control. The blur itself was looked at in pictures; no test compares them.

## D-083 - 2026-12-31 - A new logo in the colors of the window

**Asked by the owner:** a different, well prepared logo, and colors that match the browser.

**Decision:**

- **The mark is an A of two plates that lean together,** which is a pointed shield, too. Below them is a round core: what is under the aegis, which is where the name comes from. The old mark was a shield with a gem, as many security programs have it.
- **Its colors are those of the window** (D-082): text and quiet text for the plates, the accent for the core. In the window it follows the chosen palette and accent. The program's icon has a tile of the dark warm gray.
- **The word "aegis" is drawn, not written with a font,** so it looks the same everywhere and needs no license of a font.
- **Small icons are drawn on their own:** up to 32 pixels the mark is larger in its tile and has more air around the core. `aegis.ico` has ten sizes instead of six, one for each scale of Windows.
- **One set of numbers.** `branding/icons.ps1` makes every picture. `every_drawing_shows_the_same_mark` compares the numbers and colors of the window, the installer, the script and the three SVG files.

**Alternatives:** nested arches, a folded A, two plates like a helmet, one soft letter (all less clear at 16 pixels, or like many other marks); a round shield with a Greek lambda (extremist groups use that sign); blue plates (did not fit the gray window).

**Not checked:** registers of trademarks. The outline has something in common with other marks that are an arch or an A. Look for them before the logo is registered or used in advertising.

## D-084 - 2026-12-31 - A quieter start page, one kind of movement, and no white areas

**Asked by the owner:** only the last two visited sites and with short names; greeting and search field a little above the middle, and the field works by itself; something more professional than the four boxes with the presets; smooth
movements everywhere; no white screen when the sidebar opens.

**Decision:**

- **The start page** has the greeting, one field, the last two sites with their host names only, and the shortcuts. The field lies a little above the middle at every size of the window. The list of bookmarks there is off, and the user can turn
  it on. Files of settings from before get it off once.
- **The field of the start page is a real one.** Until now a click went to the address bar. The same code draws both fields (`type_in` in `src/window/bar.rs`), so both have the same suggestions and the same rules for what is sent. New tabs begin in it.
- **The four boxes are one small menu in the field,** with the name of this window's preset and one line on what each preset is for. The presets themselves did not change.
  Each has a sign of its own: a globe, a shield with a keyhole, a bank, a flask. They are drawn (`window_sign` in `src/theme.rs`) on one grid and with the lines of the other icons, because the font of Windows has a crowded bank, and Windows 10 has
  neither the shield nor the flask. No sign of the Tor project is used.
- **Everything moves by one rule** (`src/window/motion.rs`): a spring without swinging. If the goal changes on the way, it goes on from where it is, at the speed it has. Lists come in from above to below, one after the other, all within a fraction of
  a second. The surface behind what is chosen glides there, for tabs, lists, settings and the sidebar. What can be clicked has its place from the first frame, so no click misses. With "Animations" off, or if Windows shows none, nothing moves.
- **The page moves with the sidebar** instead of jumping when it is open.

**The white screen, two causes:**

1. While the sidebar moved, the window showed a picture of the page. The page had been given its new size before, and with that its old picture was already deleted. So nothing of the page was there for a moment. The picture is taken after that now.
2. When the page gets larger, it needs some time for its scripts and its layout. The new area was white until then, also beside a dark page and also when the window was made larger. **Patch 83** (`vendor/servo-paint/page_color.rs`) gives it the color
   of the page. It uses only a color that the page paints first, over all of itself, without a clip and without transparency. So a finished page looks the same as before. The color changes in the same picture as the page.

**Alternatives:** wait with the movement until the page is ready (slow pages would make the window slow); stretch the edge of the old picture (shows stripes); send the color with the list of the page (another library to change).

**Tests:** `a_page_that_grows_keeps_its_color` keeps a page busy and makes it larger. `only_a_color_behind_the_whole_page_counts` and `a_color_counts_from_the_picture_that_shows_it` are about the rule for the color.
`greeting_and_field_are_a_little_above_the_middle`, `nothing_jumps_when_the_goal_changes_on_the_way`, `what_comes_in_has_its_place_from_the_first_frame`, and `no_dead_controls_*`, which writes into both fields and refuses one that takes only the first letter.
No test compares the pictures of the moving sidebar. It was filmed: before, the page was gone in one of the pictures; now in none of 99.

## D-085 - 2026-12-31 - A window that opens looks for updates by itself

**Asked by the owner:** Aegis checks for updates in the background when it opens. Until now this was a switch that was off (D-039).

**This is an exception to rule 7** ("off-device data is opt-in"), decided by the owner: the switch starts on, also for those who have Aegis already, because "off" in their files only says that it was never turned on. An old browser has known holes, and most people never look for updates.

**Decision:**

- **The user is told the first time:** "Aegis is checking for updates", with a button to the switch. There it says that GitHub sees the IP address and when Aegis is used. This first request waits 20 seconds, and is not sent if the user turns it off meanwhile. (The first text named GitHub in the message, too. The owner wanted this shorter line.)
- **Later without a word, five seconds after the window opened,** in a thread of its own, so that it does not slow down the start or the first page.
- **Once for all windows:** `updates.json` beside the folder of the profiles holds when Aegis asked last and when there was an answer. For ten minutes no other window asks. Nothing about visited sites is in it.
- **Never in Tor and disposable windows.** Cells take over the choice of their preset.
- **It does not stand in the way.** An update is a message with the button "Update", not a question in front of the page. It is installed only if the user says so, and only if it is signed.
- **No connection is no message,** unless there was no answer for a week. An answer with a wrong signature is always reported.

**Alternatives:** ask at the first start (one more question before the first page, and the owner wants it on); look every few hours, too (more requests, and whoever opens Aegis every day needs none of it).

**Tests:** `windows_look_for_updates` counts the requests of the running browser: one for several windows, none when it is off or turned off in time. `no_answer_about_updates` is about what is said without an answer, and `*_do_not_look_for_updates` about Tor and disposable windows. `the_user_is_told_once_and_one_window_asks_for_all`.

## D-086 - 2026-12-31 - "One light": a black window with the tabs beside the page

**Asked by the owner:** a new look of our own, not copied, and black. Three first drafts (the window as two plates of the mark, sites as rooms, only lines and words) were refused. After that real black
interfaces were looked at: Linear, Raycast, Teenage Engineering, and on Dribbble dashboards by Outcrowd, input fields by Golo, an e-mail program by Robert Licau and a browser frame by Max Burnside. What they
share was taken as advice: several steps of almost black, very thin edges, two grays of text, color only in small signs, one bright button. No picture, icon, text or color was copied, and nothing was downloaded.
The owner chose the look from a drawing that could be clicked.

**Decision:**

- **Everything is black, and there is one light:** the core of the mark. It marks the tab in front, runs from the middle below the toolbar while a page loads, and falls on the field of the start page. It is
  drawn by the program (`glow`, `lamp` and `lit_edge` in `src/theme.rs`) and does not move by itself, so a still window needs no power.
- **Its color says what kind of window this is:** ice white in the ordinary one, blue in Guarded, green in Banking, violet in Research, orange in a disposable one, and the chosen color in a Cell. There it also
  goes around the whole page, and the name stands in words above the tabs and beside the address (rules 8 and 10). The colors of the presets are the old ones, only brighter. A test compares all of them and
  their contrast. The drawn signs of D-084 are gone, because the light says the same and is seen everywhere.
- **The tabs stand beside the page** (`src/window/column.rs`): pinned ones as tiles, all others below each other, with room for their names. The column can be as narrow as its icons. Bookmarks, history and the
  other lists take the place of the tabs, so that opening one does not lay out the page anew.
- **Toolbar and page are one card.** The address stands in the middle, without `https://`, because the lock says it. `http://` is shown.
  If the name of a site is too long for the field, its beginning goes and its end stays, because the end says whose it is. Until now it was the other way round. A shield beside it shows how much was blocked, and what is known about the
  site hangs from it with switches. Copying the address and reading later moved to the menus, and the home button is off at first, because they stood in the way of the address.
- **Tabs above the page stay a choice,** and windows narrower than 760 points always have them there, because the address needs the room.
- **The start page** has the mark, the greeting, one field, and **the last two sites as small pictures**. Suggestions open downwards as a part of the field. The first shortcut is added in the corner; the row of
  shortcuts comes with it.
- **Aegis never writes the pictures to a disk** (`src/window/shots.rs`). The graphics card copies the page while it draws it, at most twice a second (D-087) and never while the window is minimized, into four small pictures in its own memory. They end with the window, or
  when the site is no longer in the history. Banking, Research, disposable windows and those without a history make none; neither does a window where "Last visited" is off.
- **A minimized window rests.** Nothing moves in it, and it is drawn at most once a second. Found with `tests/smooth.ps1`: a message that faded out there drew about 200 pictures that nobody saw. Version 0.24.0
  drew about 300 right after it was minimized.
- **The font is Segoe UI Variable** of Windows 11, with letters drawn for large and small text. Windows 10 shows Segoe UI. The font with serifs of D-082 is gone.
- **Everybody gets the new look once,** also those who have Aegis already, unless they chose other colors: what was usual is in every file and tells no choice. The window is black now even where Windows is light;
  "Theme" in the settings changes that. **The old looks stay:** "Ash" (0.23 and 0.24) and "Classic", both with the tabs above the page.
- **The logo has the colors of the new window,** on a black tile. Its shape did not change.

**This changes** D-081 (calm frame, tabs above), D-082 (warm grays, serifs) and D-084 (names of the last sites, signs of the windows). D-081 had refused pictures of sites, because Aegis would have to keep or ask
for them. It still asks nobody, and keeps them only in memory.

**Alternatives:** pure black everywhere (edges and depth disappear, and white text on it is tiring); the address in the column (too narrow to see where one is); pictures saved in the profile (they show what
somebody read, and would have to be encrypted); a page that shines through the frame (costs power in every picture).

**Tests:** `every_window_has_a_light_of_its_own`, `only_ordinary_windows_with_a_history_keep_pictures`, `a_picture_shows_the_upper_part_without_stretching`, `pinned_tabs_lie_in_the_column_without_touching`,
`the_card_reaches_the_edge_only_in_a_maximized_window`, `the_site_stands_out_in_an_address` (nothing that is not encrypted looks as if it were), `older_files_get_the_new_look_unless_the_user_chose_one`, contrast for every
palette and accent, and `no_dead_controls_*`: it uses every control with the tabs beside the page, above it and with icons only, and opens, drags and closes tabs in both places.

## D-087 - 2026-12-31 - Tabs above the page are the standard again

**Asked by the owner,** who saw "One light" (D-086) with the tabs beside the page: the tabs above the page by default, a small change of the look around them, and the faults of the layout repaired.

**Decision:**

- **The tabs lie above the page** at first. Beside the page stays a choice under Settings, Appearance, with names or with icons only. This changes the third point of D-086. Nobody has to choose anew, because no
  version with the other order was ever published.
- **The light of the front tab lies on the edge of the page,** right below the tab, and glides with it to the next one (`Places::front`, `lit_edge`). The upright light of the column lay on the neighbor in a row. It is
  still the one light of the window, with its color. In a light theme only the line is drawn, because a glow looks like a shadow there.
- **The row has one place for each thing.** The names of tabs have the whole tab, and the cross comes with the pointer or in the front tab. Tabs that do not fit fade out at the ends. The list of all tabs stands at the
  right, away from the button for a new tab. An empty tab shows the mark of Aegis, so there are no two plus signs side by side. In a maximized window, a tab reaches to the edge of the screen.
- **Nothing is there twice.** While the icons of the lists stand beside the page, the toolbar has no button for them. The button for downloads comes with the first download, as in the column. Before, both looked the same.
- **The name of the window** stands before the tabs in every window that is not the ordinary one, in the same letters as in the column, not only in Cells. A page can neither see nor draw it there.
  In windows narrower than 760 points only Cells have it, because the tabs need the room; the address and the light say it there, too.
- **Aegis's own pages stand in the middle** of a wide window, all equally wide. The search field of the settings was far away from them. The wheel turns them from everywhere on the page.
- **The small pictures of the last sites are renewed twice a second** while a page changes, not every two seconds. Who left a page early kept a picture without what had come last.

**Alternatives:** a tab that grows into the page as in other browsers (not ours, and it needs a second color for the page); no icons beside the page (the lists would be one click further away, and the owner uses them).

**Tests:** `no_dead_controls_*` uses every control with the tabs above, beside, with icons only, and with a list in the place of the tabs. It opens, drags and closes tabs in both places. The light, the fading ends and the wheel
were looked at in pictures of the running browser; no test compares pictures.

## D-088 - 2026-12-31 - Settings without boxes

**Asked by the owner:** larger text, more space, and a look of its own for the settings, which were too common.

**Decision:** the settings follow D-086 further than before. Each section has its name as a headline; groups and rows stand on the page itself, between thin lines, without boxes around them. Text is 15.5 points high
instead of 13.5, and a row has 17 points of air above and below, 9 in the long list of keys. The sections at the left are words without icons, in four groups; the one on screen steps aside for the light. **The light of
the window runs along the lines with the pointer** (`thin_line`). It moves only when the pointer does, so a still page needs no power. "Appearance" begins with **a small window drawn from the choices themselves**: its tabs
move to their place, and it shows the font, the colors and both kinds of buttons. Seven icons that nothing uses any more are gone.

**Alternatives:** icons beside each section (what everybody has); only larger text (the boxes made it look common); a search field over the whole page (it is needed seldom).

**Tests:** `no_dead_controls_*` uses every control of every section. Its window is 9000 points high now, because the rows are higher.

## D-089 - 2026-12-31 - Two fingers on a touchpad

**Reported by the owner:** scrolling with the touchpad has problems. Windows tells of a touchpad with the same messages as of a wheel, only with parts of a step. Measured with 60 such parts, which are three steps:

| | 0.25.0 | Now |
|---|---|---|
| Way of the page | 182 pixels | 300, as in other browsers |
| A slightly slanted movement | 26 pixels aside | 0 |
| Two fingers moving apart | the page scrolled | it gets larger, evenly |

- **The way** follows Windows: 100 CSS pixels for the usual three lines, more or less if the user chose so, on every screen. It was 76 pixels of the screen, so less the finer the screen is. In Research (Tor) it is always
  three lines, because a page can measure it.
- **Parts of a step** come from fingers. They glide for 20 ms only, which fills the pictures between them; a wheel glides for 60 ms. A movement that goes mostly down does not move the page aside.
- **Two fingers that move apart** come as a wheel with Control, which `winit` does not tell. Aegis reads it from the message itself and uses the glass of the engine (`adjust_pinch_zoom`): the page is not laid out anew.
  The next page has its usual size again, and so has this one after "Reset zoom". Control with a real wheel still changes the size of the site in steps.
- Lists of Aegis go as far as pages.

**Not done:** pages do not hear of the two fingers, so a map gets larger as a picture, not as a map. Going back with two fingers to the side.

**Tests:** `two_fingers_enlarge_a_page` in the running engine; `a_touchpad_is_told_from_a_wheel`, `slanted_fingers_move_a_page_straight`, `two_fingers_enlarge_a_page_evenly`, `the_choice_in_windows_counts`. The table was
measured in the real window with messages as Windows sends them; no real touchpad was used.

## D-090 - 2026-12-31 - Tabs that nobody uses rest

**Asked by the owner:** less memory. Each tab that is opened by hand has a process of its own, about 155 MB for a heavy page, and kept it for ever. An empty tab costs 12 MB.

**Decision:** a tab that was not in front for an hour gives its page back. Its name and picture stay, and it loads when it is opened. "Rest tabs that you do not use" in the settings changes the time or turns it off.
A page is asked first (`LOSES` in `src/diagnostics.rs`) and stays if something would be lost: typed text, changed boxes, a running film, text that can be written into the page, the keyboard in a frame of another site,
or a page that wants to ask before it is left. The answer to a form that was sent stays, too, because asking for it again would show something else. Pinned tabs never rest. A page can only keep itself awake by a false answer.

**The price:** the pages before it are forgotten, so "Back" has nothing to go to, and the page begins at its top.

**Alternatives:** freezing pages without ending them (saves processor time, which hidden tabs hardly need, and no memory); only when memory is short (Windows then has moved it to the disk already).

**Tests:** `tabs_rest_only_if_nothing_is_lost`. By hand in the real window, with five heavy tabs.

## D-091 - 2026-12-31 - The presets tell what is new

**Asked by the owner:** check the presets, because much was added since. The rules of Part 5.2 for S1 and S2 are still kept, and every feature that is on in the engine by default was looked at again. Three things were
missing in "What this preset protects", and two in what Research does:

- It now says **whom Aegis asks by itself** (GitHub for updates, and easylist.to if the user turned that on; they see the IP address), **that words from the address bar go to the search engine**, and **whether small pictures
  of the last sites are made**. Each line follows the settings.
- **Research (Tor) never uses experiments of the engine,** like Banking. A page could tell one visitor from another by them.
- **Research turns every page by the usual three lines,** whatever Windows is set to (D-089).

**Tests:** `the_posture_tells_what_aegis_does_by_itself`, `experiments_are_for_everyday_windows_only`.

## D-092 - 2026-12-31 - The camera, for photos and QR codes

**Asked by the owner:** camera and microphone with proper privacy. Of the ways proposed, the owner chose photos and QR codes first: off by default, asked for each site, no sound and no video calls yet.

**How it works:** the process of a page never opens the camera, and its sandbox still cannot. The engine (patch 84) asks for each single picture with a request to `https://camera.invalid/`, which never leaves the
computer. The process of the window takes it out before anything else sees it, asks the user, and answers with a picture or a refusal (`src/camera.rs`). So the camera ends by itself as soon as nobody asks.

**The rules** (Part 5.2; S1 asks, S2 asks with "no" as the first answer, S3 and S4 refuse):

- **Nothing is opened before a yes.** Whether there is a camera at all, a page learns only then. The list of devices is the same on every computer.
- **Who asks is the site in the address bar.** Pages inside it from other sites are refused, because the user would answer for somebody else. Only encrypted pages and pages of this computer can ask.
- **A yes counts for one page.** Each question names the page that it comes from, so the answer cannot go over to the next one, also not to the same page loaded again. Standard can also remember it for the site. A no
  or a stop counts for the page as well, so it cannot ask again and again.
- **"Do not allow" is the button that is offered.** The other two work only after 0.7 seconds, so a page cannot have the user click where they will be a moment later.
- **The camera is on only while the user sees the page and the sign "Camera is on" in the toolbar.** It goes off in another tab, in a minimized window and while a page fills the screen, and on again when the user
  comes back. A page that hangs loses it after three seconds. The sign is also the button that turns it off.
- **Banking and Research (Tor) have none,** and pages see no `mediaDevices` there: a face tells who somebody is, which Tor cannot hide.
- Yes, no and stop are in the audit log. Without the entry, a yes counts as a no.
- **No sound.** A page that asks for a microphone hears that there is none, also when it asks for both.
- `RTCPeerConnection` stays off. It would connect to others past the relay of Aegis and tell them the IP address.

**Found while looking at the real window:** pages often ask while they are still loading. That question arrives before the engine says that the page is there, and in no fixed order. It waits until then; at first it was
refused.

**What this does not do:** Aegis cannot know what a site does with a picture after a yes, and the question says so.

**Alternatives:** opening the camera in the page's process, as the engine has it for Linux (the sandbox would need a hole, and a mistake in the engine would be enough to look); GStreamer (large, and not on Windows here);
the camera window of Windows, which takes one photo (no QR codes); microphone and calls now (a large project of its own, see above).

**Tests:** `the_camera_needs_a_yes`, `the_camera_is_only_for_the_page_in_sight`, `no_page_gets_the_camera_by_a_trick`, `guarded_asks_for_the_camera_each_time`, `no_permission_features_*` in the running engine with a made-up
camera; unit tests in `src/camera.rs` and `vendor/aegis-pieces/tests.rs`. The part that reads from Windows is tested with a film in place of the camera. One real camera was tried on
2026-12-31, with its owner's yes (`a_real_camera_gives_pictures`, which runs only when named; it counts pictures and keeps none):

| Wish | Size | First picture after | Pictures a second | Off after |
|---|---|---|---|---|
| 640 x 480 | 640 x 480 | 0.45 s | 17.6 | 0.28 s |
| 1280 x 720 | 1280 x 720 | 0.41 s | 10 to 15 | 0.27 s |

The camera promises 30. In a third run its pictures came every 100 ms at first and every 65 ms later, without a change in Aegis. This fits a camera that exposes longer in a dark room, but it was not measured in daylight.

## D-093 - 2027-01-01 - A film no longer keeps the page busy

**Asked by the owner:** less memory and no lag on YouTube, and as little energy as other browsers.

**Measured first,** with one film (AV1, 1080p, 60 pictures a second) on a screen with 165 pictures a second. Nobody scrolled, and still the thread of the page was busy or stood still 98 % of the time. YouTube draws a light
around the film and changes its opacity with every picture of the screen. For this one number, Aegis made the list of what to draw for the whole page, sent it, and built a scene of it, 165 times a second.

| Cause | Repair |
|---|---|
| Another opacity made a new list of the whole page | **Patch 85** (`stylo`, `servo-layout`, `servo-paint`, and `servo-paint-api`, new in `vendor/`): each translucent box has a key in the list. If only its opacity changes, the painter gets the key and the number. What can be seen for the first time, or not any more, still makes a new list |
| After each picture of the screen, the page was asked what lies under the mouse, and looked through all its boxes | **Patch 86** (`servo-paint`, `servo-script`): only if something has moved, and at most ten times a second |
| Large messages between two processes went through a pipe, and the sender stood still until the other side had read them | `vendor/ipc-channel`: they go through shared memory. The receiver copies it once before it reads, because a page could still write to it |

The thread of the page is now busy 14 % of the time.

**Tests:** `opacity_changes_alone` (also on `::before`, and that it takes less than half of the work of another color), and those of `ipc-channel`.

## D-094 - 2027-01-01 - Films and hidden pages need less energy

**Asked by the owner:** other browsers show little energy use in the Task Manager when a film plays.

- **The graphics card decodes** AV1, H.264 and VP9 from 640 x 360 points on, if it can (`src/decoder.rs`). Before, it did only VP9 above Full HD. Of several cards, Aegis takes the one that needs the least power, in a laptop that in
  the processor. Its start takes about 0.1 seconds instead of 0.3. If a card fails, the processor takes over, as before.
- **The graphics card makes the colors** (**patch 88**, `vendor/aegis-pieces/planes.rs`, `servo-script`, `servo-layout`): a decoder gives how bright each point is, and a color for each four. The processor made red, green and blue of it,
  which was 2.7 times as large on its way to the window. Scripts that draw with a film still get colors. Only pictures of 1,025 to 4,096 points in the longer direction come this way: WebRender has no place for
  the tints of others and would end the whole browser. This happened with the first version, with a small film. The painter now accepts only forms that WebRender has a place for, whoever sends them, so a page that
  somebody has taken over cannot do it on purpose either.
- **Pages that nobody sees or hears** run in the "Efficiency mode" of Windows (**patch 87**, `src/system.rs`): on the cool cores, after all others, and their memory is the first that Windows takes. A page with sound is left out.
  Only what nobody has seen for two seconds is slowed. The first version did it at once, and the engine counts a page as not shown while it loads, so each new page ran after all other programs for a moment. It was found because
  two tests that never failed before failed once each on a busy computer.
- **Pictures of a page for Aegis itself** (**patch 92**, `servo-paint`) were sometimes taken after the new content had come and before it was drawn.

The same film (AV1, 1080p, 60 pictures a second) in percent of one processor core, all processes together, on the author's computer:

| | Percent |
|---|---|
| Aegis 0.26.0 | 200 |
| After D-093 | 164 |
| And with this decision | 95 to 98 |
| Edge | 26 |

So Edge still needs much less. It leaves a film to the graphics card from the beginning to the screen, and Aegis brings each picture through the memory once. The Task Manager now shows work of the card under "Video Decode", as with Edge.

**Tests:** `large_films_get_their_colors_while_they_are_drawn`, `hidden_pages_take_less_power`, `only_large_pictures_come_in_two_parts`, and those of films, which use the graphics card where there is one.

## D-095 - 2027-01-01 - Long pages: what is far away, and the place of one element

**Asked by the owner:** no lag while scrolling for a long time.

**Measured first:** while a film page on YouTube with its comments is scrolled, 30 % of the work of the page's thread was ours: the list of what to draw, and the tree of layers that it is made of. Each change made both for the whole
page, which grows from 10,000 to more than 50,000 elements, so the longer somebody scrolled, the slower it got. 461 of the 765 trees were only made because a script asked for the place of one element.

| Part | Change |
|---|---|
| The list of what to draw | **Patch 89** (`vendor/servo-layout/display_list/near.rs`): it has eight windows above and below the one that is seen. When only five are left, a new one is made. Boxes that scroll and are far away are left out with all that is in them. Pictures that are left out count as far away (D-072). What is turned stays in, and so do pages in the page. The search for what lies under the mouse looks only into boxes that can have that place |
| Questions for a place (`getBoundingClientRect`, `offsetTop`, `scrollHeight`, `scrollY` and others) | **Patch 90** (`servo-layout`, `servo-script`): the same code makes a tree of only what the element is in. When a script asks for so many that the whole tree is less work, that one is made, as before. With an accessibility tree, nothing changes |
| A new element of a page went through all kinds of elements that the page has defined, and YouTube has hundreds | **Patch 91** (`servo-script`): it is found by its name |

**Measured after it**, twice each in turns with 0.26.0, 8 seconds of scrolling by a script:

| | 0.26.0 | Now |
|---|---|---|
| Share of the tree of layers | 11 to 13 % | 5 % |
| So far the page came | 16,000 to 16,400 points | 20,160 points |
| Elements that it had then | 38,500 | 45,300 to 46,100 |
| Longest pause of the scripts | 1.4 to 1.6 s | 1.2 s |

And four times each in turns in a real window, 8 seconds of turning the wheel (`tests/smooth.ps1 -Address`), with the film playing:

| | 0.26.0 | Now |
|---|---|---|
| Pictures a second in which the page moved, of 165 | 74 to 78 | 89 to 97 |
| Longest time without one | 1.30 to 1.41 s | 0.90 to 0.94 s |
| Drawing a picture, 95 of 100 | 2.0 to 2.1 ms | 2.4 to 4.2 ms |
| Memory of all processes after it | 1,094 to 1,172 MB | 1,192 to 1,223 MB |

**Memory is not less.** The page gets further in the same time and has more elements then, which may explain the 7 % more; it was not measured per element. Another run, with fewer steps, gave 826 MB instead of 913 MB.

**What it costs:** whoever pulls the scroll bar far down at once sees the color of the page until the list is there.

**What stays:** the pauses. More than half of the time is now YouTube's own scripts. After a full cleaning their objects took 356 MB on the page after long scrolling, and 205 MB in Edge, whose engine stores each pointer in half the room. Aegis
cannot make them fewer. Scrolling itself does not wait for them (D-067).

**Next:** the tree of layers only for what has changed; the memory of layout and styles, about 200 MB on such a page; `transform` in the painter alone, as `opacity` now.

**Tests:** `nothing_is_far_while_the_size_is_not_known` (a page in a page is laid out once before it has a size), `far_parts_of_a_page_are_left_out` (after jumps, with boxes that scroll, pages in the page, changes while far away, and that 8,000 rows take about the work of 400), `questions_about_one_place_are_quick` (for some 70 elements in all kinds
of boxes, the same answers as with the whole tree).

## D-096 - 2027-01-01 - Styles and layout need less memory

**Asked by the owner:** less memory for layout and styles on long pages, as the next step after D-095.

**Measured first,** by recording who asks for memory in the page's process, on a YouTube film page after scrolling to 53,000 elements: 1,025 MB (44 MB of it are the tool). Styles took 108 MB, layout and pictures 94 MB, the objects of the page 72 MB.

| Cause | Repair |
|---|---|
| The engine copies a group of values, such as all about the background, as soon as a rule names one of them, also if the result is the same as before. Nearly every element had its own copies: 43 MB | **Patch 93** (`vendor/stylo/servo/same_values.rs`): a finished group is compared with the usual one and with the last 24 that the thread has made. If one is equal, it is shared. If then all is equal, also the rules, the whole style is shared. Now 2 MB |
| Pictures below 256 x 256 points stayed unpacked in the page, although the window had them (patch 56 left them out): 39 MB, mostly faces beside comments | `vendor/servo-net/pictures.rs`: from 16 KB on, if the file is less than half as large |
| A list of children was made from the list of jobs to build them, and Rust keeps the memory of the first list for the second. Each box with two children kept 800 bytes that nobody used | **Patch 94** (`vendor/servo-layout`): lists get exactly the room that they need |
| Each box had room for the largest thing that it could be, such as a table or a picture, and each line for what only few have | The same patch: these get memory of their own. A block takes 248 bytes instead of 408, with its counters |
| Each element had a block of "rare data" only to remember the registry of custom elements | The same patch (`vendor/servo-script`): one pointer in the element |

**Measured after it**

| | Before | Now |
|---|---|---|
| A page of our own with 60,007 elements: memory of its process without the tool | 246 MB | 198 MB |
| YouTube, in the recording, with 52,500 to 53,700 elements | 1,025 MB | 916 MB |
| YouTube in the real window, ten seconds after scrolling, three times side by side: the page | 609, 876, 887 MB | 662, 715, 715 MB |
| The same, all processes | 936, 1,218, 1,223 MB | 988, 1,043, 1,052 MB |

Lists of declarations in rules give back what they do not use, too. This was not measured on its own.

The smallest value of before is from a run in which YouTube had loaded less. What a run takes differs by 100 MB and more, because the engine for scripts cleans up when it likes.

**What stays** on that page: about 365 MB are objects of YouTube's scripts, 87 MB translated scripts. They cannot be made fewer from outside (D-095). The process of the window takes 320 to 350 MB, which was not looked at yet.

**Found on the way:** two addresses that are no addresses counted as equal. With shared styles, a script could have read the wrong one of them, so they are compared as they were written.

**Tests:** `equal_elements_share_their_values` (each of them can still change alone, by its own style, a class, a variable, an animation and a picture; 30,000 elements stay below 100 MB), `small_pictures_leave_the_page` (600 of them take less than half of their pixels, scripts can still
draw with them), `equal_ones_are_shared_and_the_oldest_go` (`cargo test -p stylo --lib`), `lists_of_children_keep_no_room` (`-p servo-layout`).

## D-097 - 2027-01-02 - The process of the window needs less memory

**Asked by the owner:** to look at its 320 to 350 MB on a long YouTube page, as the next step after D-096.

**Measured first,** by recording who asks for memory there, and each texture of the graphics card with its owner. About 120 MB were ordinary memory, and about 200 MB belonged to the graphics card's driver: it keeps normal memory of the same
size for each large texture, and there were 158 MB of them. An empty window has 135 MB, mostly for the same reason.

| Cause | Repair |
|---|---|
| WebRender keeps up to 64 MB of surfaces for shadows, blurs and groups, for as long as the window is open. Each place of a page needs others, so they were soon that many | **Patch 95** (`vendor/servo-paint/spare_surfaces.rs`): they go two seconds after the last picture, and every ten seconds where pictures never stop. The next picture makes what it needs |
| The network cache kept scripts and styles unpacked: 33 of its 36 MB | **Patch 96** (`vendor/servo-net/cached_body.rs`): it packs what gets at least a quarter smaller, with zstd, which was in Aegis for downloads already. YouTube's files take about 11 MB. The limit of 64 MB (D-072) counts what they take, so more of them have room |
| The window had a depth buffer of its own size, which only pages use, and those have one of their own. The surface of the page also had all smaller copies of itself | **Patch 95** (`vendor/servo-paint-api`): neither is made. 8 MB |
| The fonts of the window were in the memory twice, and a file with three weights was read three times | `src/theme.rs`: each file once, 6 MB less |
| The surface between a page and its small picture for the start page stayed | `src/window/shots.rs`: it is made for each picture. 3 MB |

**Measured after it**

| | Before | Now |
|---|---|---|
| Process of the window on YouTube, ten seconds after scrolling, three times side by side | 329, 326, 319 MB | 266, 247, 244 MB |
| The same, all processes | 991, 1,100, 1,047 MB | 857, 962, 980 MB |
| Textures in the recording | 158 MB | 85 MB |

On the page of `tests/smooth.ps1` that never ends, nothing changed: 312 to 386 MB in both versions. One run of each had shown 325 and 275 MB at first, which was chance (corrected on 2027-01-02).

Scrolling is as smooth as before: 90 to 101 pictures a second on YouTube in two runs each, 90 to 99 before. The longest pause was 0.87 and 0.95 seconds, 0.80 before, which two runs cannot tell apart from chance.

**What stays:** tiles of the page (25 MB), small pictures and letters on shared surfaces (25 MB), the surface of the window and that of the page (15 MB), the rules of the ad blocker (7 MB), and what the driver needs itself.

**Alternatives:** a smaller limit inside WebRender, which would need a changed copy of it for one number; clearing all its caches, after which everything in sight is made again.

**Tests:** `spare_surfaces_go` (they go once, and not again while the page rests; a first version that compared the memory of the process could not tell the change from its absence, so it was replaced), `cached_text_is_packed` (60 MB of scripts take less than 30 MB, come back the
same, also as a script and in parts, and do not come from the server again), three tests in `cached_body.rs` (`cargo test -p servo-net --lib`: also that a damaged file is loaded again). `files_do_not_fill_the_memory` now uses files that cannot be packed.

**Found on the way: a program can open the sandbox of pages a little.** From one day to the next, no live test started. A page process could reach the ports of this computer (127.0.0.1), which Windows forbids it. The cause was OpenNetLimit, a program that limits
the network, with its driver WinDivert, installed the evening before. Without it, the ports were closed again at once. Pages could still not reach the internet on their own, and ordinary requests of a page for this computer are refused by Aegis itself (D-076). What was missing
is the second wall, for a page that has taken over its process. The tests noticed, but Aegis itself does not. See `VERIFY.md`.

## D-098 - 2027-01-02 - The film reader and the ad blocker, measured with Fast Anything

**Asked by the owner:** to use <https://github.com/EL4CTEO/fast-anything>. It runs a command, names the lines that take the time, and after a change compares speed and result. It fits commands that end, so it cannot measure the browser as a whole, but it can measure parts of it.
Version 4.5.1 was downloaded with the owner's yes, compared with the published checksum, and run from a folder for tests. Nothing was installed, and Aegis does not contain anything of it.

**What was measured,** in a small project apart from Aegis with the same lists and films:

| Part | Result |
|---|---|
| Ad blocker, 300,000 requests | 4 millionths of a second for each. The time is spread over the matching itself. Nothing to repair |
| Ad blocker, reading the lists | 120 ms at each start, in the background |
| Film reader (`vendor/aegis-pieces`), 20 minutes each of four kinds of film | 74 % of the time in one place, `Track::look`: for each new part of a film it sorted all its pictures again. A film of twice the length took four times as long |

**Repair:** the list of what is there is kept up to date with each picture. All are counted again only after something was removed.

| Length of each film | Before | Now |
|---|---|---|
| 20 minutes | 945 ms | 205 ms |
| 40 minutes | 3,867 ms | 383 ms |

**What a user notices: hardly anything.** Aegis keeps only some minutes of a film, and there it was about 0.04 ms for each part that arrives. The repair matters where much is kept, such as long sound.

**Not done:** storing the finished rules of the ad blocker, to save the 120 ms. The library does not check such a file against changes, and says so, and nobody waits for it in the usual case.

**Tests:** `the_parts_are_right_without_counting_all` (`cargo test -p aegis-pieces --lib`): 12,000 random steps, each compared with counting everything.

## D-099 - 2027-01-02 - Icons keep their shape, emojis have colors, and pages that rest give memory back

**Asked by the owner:** the sign "verified" on YouTube looks wrong, check other icons and emojis too, and save more memory.

**1. Icons (patch 97).** The sign was an oval. Its box is 12 to 24 pixels, the same as in other browsers, but Servo stretched the drawing into it. The standard says: a drawing (SVG) with a `viewBox` keeps its shape and stands in the middle, unless `preserveAspectRatio` says something else.
This was wrong for every such drawing in a box of another shape: in the page, as `<img>` and as a background. The library that draws does not tell how it placed a drawing, so `vendor/servo-net/drawing_fit.rs` reads the two attributes again and moves it.

**2. Emojis (patch 98).** All of them were black and white, on every site and since the first version. The right font of Windows was chosen, but WebRender has no code for letters with several colors on Windows: Firefox does that elsewhere.
Now `vendor/wr-glyph-rasterizer` draws them with `vello_cpu`, the library that also draws `<canvas>`, so nothing new comes into Aegis. The font of Windows lies in memory once for all programs.
Also, a plain sign such as a heart is an emoji if the page names a font of emojis first, as GitHub does.

- **Only fonts that are installed in Windows have colors.** A font that a page brings is drawn in the process of the window, and one made for it could keep that busy for ever. Such fonts stay as before.
- Alternatives: DirectWrite can draw them only in newer versions of Windows 11. One text for each color, as Firefox does for older fonts, would be up to dozens of texts for each emoji.
- Flags of countries are two letters, as in other browsers on Windows: its font has none.

**3. Memory (patch 99).** Scripts are cleaned up only when they make more. So what they threw away last stayed for as long as the page was open. Windows also keeps empty pieces between the others. Now a page looks every 5 seconds, if it did something, and cleans up (`vendor/servo-script/event_loop/tidy.rs`, `vendor/aegis-pieces/quiet.rs`):

- when the user did nothing for 5 seconds and it has grown by 32 MB since the last time, at most once a minute if the user only looks at it,
- or when nobody sees it and it has grown by 8 MB.

Measured on a page of results on YouTube after scrolling: 53 and 60 MB less at once (522 to 469 MB, and 735 to 675 MB). Before, it stayed at about 620 MB for as long as was measured. How much a page needs differs more than that from run to run, because YouTube loads different things.
It takes about 0.2 s once, in which the scripts of the page wait. Scrolling does not wait for them. The same in the process of the window had no clear gain, so it is not done there.

**Tests:** `drawings_keep_their_shape`, `emojis_have_colors` and `resting_pages_give_memory_back` (live; the last one was seen to fail without the patch), `a_drawing_keeps_its_shape` (`cargo test -p servo-net --lib`), `emojis_have_colors` and `other_letters_are_drawn_as_before` (`cargo test -p wr_glyph_rasterizer --lib`), `empty_pieces_go_back_to_windows` (`cargo test -p aegis-pieces --lib`).
By hand, compared with a browser on Chromium: about 150 emojis with shadows, mirrored, transparent, rotated, in fields, in vertical text and in `<canvas>`; and YouTube, GitHub and Wikipedia.

**Seen and not repaired:**

- An inline element around a box has the size 0 for `getBoundingClientRect`; other browsers count the box.
- With space between letters, an emoji of several people is drawn in another way.
- The names of pages in Aegis's own tabs still show emojis in one color.

## D-100 - 2027-01-02 - Known holes in libraries, and a sidebar that the page follows

**Asked by the owner:** to repair the vulnerabilities that GitHub reports, smoother movement of the sidebar at the right side, and other small errors.

**1. Libraries.** GitHub shows its list only to the owner, so all 1,176 versions in `Cargo.lock` were compared with the public database OSV, which has the same reports. `setup/Cargo.lock` has none. What is not only "nobody looks after this any more":

| Library | Problem | Aegis | Now |
|---|---|---|---|
| `libsqlite3-sys` 0.36.0 | SQLite can hand out parts of the memory if somebody prepared its files (CVE-2026-119375) | Is inside. Somebody would need to write into the profile of the user first | SQLite 3.54.1 in `vendor/libsqlite3-sys`, because Servo and `sea-query-rusqlite` cannot use the newer package |
| `zbus`, `zvariant` | A program can be cut off from D-Bus | Only Linux. Not in Aegis | Newer versions in the list |
| `rsa` 0.9.10 | The time that a private key needs can tell it (Marvin) | Comes with Arti 0.49.0, the newest. Arti has private RSA keys only as a relay or a directory of Tor. Aegis is neither | Stays until Arti changes it |
| `crypto-bigint` 0.5.5 | The same kind | Not in Aegis for Windows | Stays |
| `cookie` 0.16.2 | Secret cookies after `fork` | Windows has no `fork`. Comes with `webdriver`, which Aegis does not use | Stays |

Alternative for SQLite: changed copies of three packages that ask for the old one. That is more to look after than one file by SQLite itself.

**2. The sidebar (patch 100).** While it opened, the page slid away as it was and got its new width only when everything stood still. Then it was laid out anew, and its right side jumped. Now the page is laid out at once for the width that it will have, and its surface stays wide until the end. So it is laid out once, on the way, and what is at the right slides to its place. The way is also a little shorter.
Filmed on the author's computer: on a small page the right side had its new layout after 98 ms and everything stood still after 389 ms, before after 465 ms, with the jump at the end. On YouTube the layout came after about 200 ms and the end after 383 ms. No picture was late in eight clicks, but for one of 34 ms the first time in each window, as before.
Alternative: a new width in each picture, as some browsers do. A large page needs longer for that than one picture takes.

**3. Inline elements with a block inside (patch 101)** have the size of the block for `getBoundingClientRect` and `getClientRects`, as the standard says. They had the size 0, so menus that hang on such an element could open at a wrong place.

**4. Shapes with corners (patch 102).** `clip-path: polygon()` did nothing, so the arrow of a small window on IMDb was a yellow square. The shape becomes a gray picture, as a mask does (`vendor/servo-layout/display_list/polygon.rs`). `path()` and `shape()` still do nothing, and a click beside the shape still counts as one on the box.

**5. `getAnimations`** is there for documents and elements and names none. X asks for it again and again, and each time stopped with an error: 332 times in 9 seconds.

**Tests:** `pages_get_their_next_width_early`, `inline_elements_are_as_large_as_their_blocks` and `polygons_cut_boxes` (live), `a_shape_is_cut_out` and `two_rules_say_what_is_inside` (`cargo test -p servo-layout --lib`). By hand: 18 popular sites.

**Seen and not repaired:**

- Icons that come from a file of their own (`<use href="icons.svg#name">`) stay empty. This was a known limit of patch 35, and a popular site has its logo that way.
- `Element.animate` is missing. Some sites move their rows of pictures with it, and these stand still.

## D-101 - 2027-01-02 - Icons from a file of their own

**Asked by the owner:** to draw icons such as `<use href="/images/icons.svg#name">`. They stayed empty (a limit of patch 35, seen again in D-100).

**What happens now (patch 103, `vendor/servo-script/dom/svg/icon_file.rs`):** the first drawing of a page that names such a file loads it, once for the whole page. Until it is there, the icon is empty and the page goes on. Then the waiting icons are drawn.

- **Loading:** as a picture of the page, so the ad blocker, the rules of the page (`img-src`), the relay and the sandbox hold as for every other picture. Only from the same origin as the page, also after a redirect, as in other browsers. The answer has to be a success and of the kind SVG or XML.
- **Nothing in the file runs or loads.** It never becomes a page or a part of one. It is read with the two libraries that read each SVG picture already (`roxmltree`, `simplecss`), so no new code comes into Aegis. What is kept is one text with only what can be drawn: no scripts, no events, no addresses of other files. Pictures that are inside the file itself (`data:`) stay.
- **Styles:** the style sheet of the file is written into its parts, so it does not change drawings of the page, and the classes of the page do not change the icons. `currentColor`, `fill` and the like come from where the icon is used, and follow the page.
- **Names:** the ids of the file get a prefix. So a part of the page with the same id is not mixed up with it, and colors, masks and further parts come from the file.
- **Memory:** one text for each file and page. A drawing gets only the parts that it needs.

If the file is missing, is broken, has another kind or origin, or has no part with that name, the icon stays empty, without an error for the page.

**Alternatives:** a hidden page for the file, as browsers with a full tree for it do. It would need more memory, and each kind of element would have to be kept from loading something. Putting the parts into the page would have mixed up the names and the styles.

**Limits:** styles in the file that use variables (`var(--color)`), `@media` or newer selectors do not count, as in every SVG picture in Aegis. A file that failed is not asked for again until the page is loaded anew. An address without a name (`icons.svg`) draws nothing. Parts that the file takes from a third file stay empty.

**Tests:** `icons_come_from_files` (live). By hand: Cricbuzz, whose logo, arrows and icons come from one such file.

## D-102 - 2027-01-02 - Animations by scripts

**Asked by the owner:** a working `Element.animate()`. Some sites move rows of pictures and menus with it, and these stood still.

**The way.** Libraries use their own way as long as `animate` is missing, and the browser's as soon as it exists. So half of it would break pages that work today. Three ways were possible:

| Way | For it | Against it |
|---|---|---|
| A script in each page that imitates it with `requestAnimationFrame` and the `style` attribute | No change of the engine | Pages see and overwrite its values. `!important`, pseudo-elements, several animations over each other, and everything that reads the `style` attribute go wrong. Runs in the page's own space |
| One `Animation` of Servo's CSS animations for each call | Little new code | They know only forward time, whole states and one name for each. No seeking, no other speed, nothing added to what is below, and they end when the style no longer names them |
| **Chosen: the standard's own model beside the CSS animations** | Everything that the standard has in its first level. CSS animations stay as they are | The most code |

**How it works (patch 104).** When something is where is decided in the page's script thread (`dom/animations/animation.rs` and `timing.rs`), in the order of the standard's procedures. It hands over one number for each animation and picture, and `vendor/stylo/servo/scripted.rs` turns that into values, over those of CSS animations and transitions. So the style system needs no time, and the script thread no styles. An element is only styled again when its number changed: an animation with ten steps costs ten styles, and a paused one nothing.

- **What is there:** keyframes as a list and as an object, with places, curves, and ways to add; duration, delay, end, curve, repetition, direction, fill; `play`, `pause`, `cancel`, `finish`, `reverse`, `updatePlaybackRate`, `persist`, `commitStyles`; `currentTime`, `startTime`, `playbackRate`, `playState`, `replaceState`, `pending`, `ready`, `finished`, `id`; the events `finish`, `cancel` and `remove`; `new Animation`, `new KeyframeEffect` with everything they have; `::before` and `::after`; variables. `getAnimations` of elements, documents and shadow roots replaces the stand-in of D-100.
- **Transitions start from what the page's styles say**, and not from what an animation by a script shows, as in Chrome. Otherwise an element with `transition: all` would glide back after each animation.
- **Ends that stay** (`fill: forwards`) are removed when later ones cover them, as the standard asks, so that pages do not collect them without limit.
- **Hidden pages rest.** Time stands still there, as for CSS animations, and so `finished` comes when the page is shown again. Other browsers let it come about once a second.

**Less motion (patch 105).** The engine told every page that the user has no wish. Now pages hear the setting "Animations", and "As Windows" passes on what Windows says, at once in open pages (`prefers-reduced-motion`). As in every other browser, `animate` itself goes on, because many pages wait for its end: the page decides what to leave out. In Research (Tor) pages always hear "no wish", because the answer tells people apart.
Alternative: end every animation at once. Then endless rows of pictures would flicker.

**The switch "Animations by scripts"** in the experiments is gone. It is on for everybody, also in Banking and Research: it gives a page nothing that it could not do with its scripts before.

**Tests:** `scripts_move_elements`, `animations_keep_to_their_times`, `animations_can_be_played`, `animations_can_be_found_and_kept`, `hidden_pages_do_not_animate`, `pages_hear_of_less_motion`.

**Speed:** 200 boxes that move and fade came to about 60 pictures a second in two runs, the same as with CSS animations, on the author's computer without the window.

**Known limits:**

- `getAnimations` does not name CSS animations and transitions. Whoever waits for these with it goes on at once, as before.
- No animation follows scrolling (`ScrollTimeline`).
- Parts inside an icon (`<svg>`) do not move, and only show the end, as with CSS animations (D-060): each step would be a new picture. The icon as a whole moves.
- Other pseudo-elements than `::before` and `::after` are accepted, but nothing moves.

## D-103 - 2027-01-02 - Animations rest when their element has left the page

**Found** while the changes of D-101 and D-102 were tested and read together. An animation that never ends went on after its element had left the page: the page asked for picture after picture for ever, and neither the element nor what is in it could leave the memory. Sites that add and remove pictures all the time would have collected them.

**Now** such an animation moves from the list of the page to the element itself, with the next picture. Then it costs nothing, and goes when the element goes. If the element comes into a page again, the animation is where it would be by then. The same holds for paused ones and for ends that stay. One that ends by itself still goes on until then, because scripts wait for that. Part of patch 104.

**Alternative:** to cancel them. Pages take elements out and put them in again, and would find them standing still.

**Known:** `getAnimations` of an element that is in no page names none.

**Test:** `animations_rest_without_a_page` (live; seen to fail without the change).

**Together,** D-101 and D-102 pass all tests, and 18 popular sites look as before or better.
