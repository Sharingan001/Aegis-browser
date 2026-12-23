# VERIFY log

Engine behavior Aegis relies on, checked against the pinned version, **Servo 0.9.0**.
Run every check again before changing the version. The log for the removed Firefox
version is in the Git history.

## Verified in the running engine

| Item | Check (`tests/live.rs`) |
|---|---|
| `network_enforce_tls_enabled` refuses unencrypted pages; `network_enforce_tls_localhost = false` exempts this computer | `http_refused_*`, `http_allowed_in_standard` |
| The certificate error page cannot be passed | `certificate_override_refused_*` |
| Preferences for location, permissions, notifications and storage requests remove those features | `nothing_can_ask_for_permission_*` |
| `config_dir` keeps cookies apart for each preset | `cookies_stay_in_their_preset` |
| `load_web_resource` sees pages and frames before they are requested | `link_cleaner_*` |
| `clear_site_data` clears one site's cookies | `session_sweeper` |
| A new address is ignored while a tab loads; Aegis repeats it | `new_address_while_loading` |

## Open

| Item | Why it matters | Phase |
|---|---|---|
| Servo contacts nothing by itself when idle | Project rule: no telemetry. Not measured yet | 4 |
| Names are resolved only through the path Aegis chooses | Needed for encrypted DNS and Tor | 4 |
| Page code can run in a separate, restricted process on Windows | Needed for the sandbox | 5 |
| Clearing one site's IndexedDB | Servo 0.9.0 offers no way | 5 |
| Everyday sites work well enough | Only simple pages were tried | 7 |
| All keyboard shortcuts, by hand | Not covered by the tests | 7 |
