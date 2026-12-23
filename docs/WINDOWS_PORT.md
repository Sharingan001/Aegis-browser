# Windows port in Rust

Aegis is moving from Linux and Python to Windows and Rust, one phase at a time.
A phase is done when its checks pass on Windows. The Python and shell version of
a part stays as the reference until its Rust version passes the same checks, and
is then deleted.

## What stays outside Rust

- **The browser engine** is Firefox ESR. It sets page speed, so the Rust port
  makes Aegis's own programs faster, not web pages.
- **Extensions** (`modules/`, `ui/`) are JavaScript, the language Firefox runs
  extensions in. Checks that need more access move to a Rust helper program.
- **`aegis.cfg`** is JavaScript because Firefox reads it that way. Rust generates it.

## Linux features and their Windows replacements

| Linux | Windows | Phase |
|---|---|---|
| `prctl(PR_SET_PDEATHSIG)` | Job object that ends the browser with the launcher | 1, done |
| `ip_unprivileged_port_start` | The launcher holds dead-proxy port 9 itself | 1, done |
| Unix socket pair | Named pipe limited to the current user | 3 |
| `SO_PEERPIDFD` | `GetNamedPipeClientProcessId` and a held process handle | 3 |
| Native messaging folder | Per-user registry key | 3 |
| `unshare --net` leak tests | Windows Filtering Platform rules or packet capture (to be decided) | 4 |
| RAM-backed profile | Disposable profile, deleted on exit; this is on disk, not in RAM | 5 |

## Phases

| Phase | Result | Done when |
|---|---|---|
| **1. Base** | `aegis.exe` generates the configuration, installs it and starts Standard, Guarded and Strict | Live tests pass on the pinned ESR in Windows CI |
| **2. Extensions and Banking** | The five extensions and Cell Indicator load on Windows; Banking loads none; signature checks are back on | Extension tests pass live; both signature release blockers are closed |
| **3. Launcher service** | Several presets at once, link hand-off between them, audit log | The Python launcher's tests have passing Rust versions; `services/` is deleted |
| **4. Tor** | Real Tor with fail-closed start and stop | The leak tests pass with real Tor |
| **5. Cells and Detonation** | Separate storage per Cell; disposable profiles | No data crosses Cells; cleanup is verified |
| **6. Link Guard and Trust Ledger** | Phishing checks and explained decisions, in Rust | Each rule is tested; false positives are measured |
| **7. Release** | Installer, signed updates, license file | Clean-machine install works; outside security review is done |

## Known limits of phase 1

- Only one preset can run at a time, because each launcher holds port 9.
- `aegis launch` checks the installed files, but does not yet ask the running
  browser whether they took effect. The live tests do.
- Strict does not clear its profile on exit yet.
- The browser still uses Firefox's name and look.
