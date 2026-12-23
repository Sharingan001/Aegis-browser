# Aegis Browser: project rules (read first, every session)

Project: "Aegis Browser", our own desktop browser for Windows, written in Rust on the
Servo engine (decision D-025), with multi-level security, isolated Cells, phishing
protection, and modules. It is not based on Firefox.
Phases, what is enforced, and known limits: docs/WINDOWS_PORT.md.
The older Linux version that configured Firefox was removed, also from the Git history
(D-026, D-029). Only the owner's backup file has it, including
`prototypes/linkguard_prototype.py` for phase 6; docs/spec/part-17 describes that prototype.
Where the spec describes Firefox or Gecko, D-025 wins.
Spec: docs/spec/INDEX.md lists one file per Part of the master blueprint. Read only the
Parts the current phase needs. Full text: Aegis_Browser_MASTER_Blueprint_A-to-Z.md.

## Hard constraints
1. No Chromium, Blink, Electron, CEF, or Chromium WebView.
2. No custom browser engine, TLS, cryptography, or password vault.
3. Order of preference: Servo preferences -> Servo's embedding API -> built-in Rust
   modules and Aegis UI -> engine patches (numbered, each with reason + test). Servo is
   used unmodified today.
4. Web content is untrusted; never expose privileged APIs to it. Services consume
   structured events only.
5. Fail closed. Never silently fall back (especially in Tor mode).
6. Every control needs an enforcement test that runs against the running browser.
7. Local-first, no telemetry. Off-device data is opt-in and disclosed.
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
- Code: `src/`. Tests against the running engine: `tests/live.rs`.
- Set `CARGO_TARGET_DIR` to a short path first, or linking can fail with LNK1104.
- Build: `cargo build --release`. Run: `aegis.exe [standard|guarded|banking|research_tor] [address]`.
  A Cell is `"standard+Name"`, a disposable one `standard~` (D-034).
- Checks: `cargo fmt --check`, `cargo clippy --release --all-targets -- -D warnings`,
  `cargo test --release`.
- Tests use servers on this computer only, except `real_tor`, which runs only when named.
- `vendor/derive_more` (D-031) and `vendor/ipc-channel` (D-032) are changed copies. Check
  them when updating Servo or Arti. Test the second with `cargo test -p ipc-channel --lib`.
- `main` is the main branch and must stay green in `.github/workflows/windows.yml`.

## Output format (every step)
1. What you did (short).
2. Files created/changed.
3. Tests run and exact results.
4. What you did NOT test or could not verify.
5. Decisions needed from me.
6. Next step.
