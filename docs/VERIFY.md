# VERIFY log

Engine behavior Aegis relies on, checked against the pinned version, **Servo 0.9.0**.
Run every check again before changing the version. The log for the removed Firefox
version was removed (D-029).

## Verified in the running engine

| Item | Check (`tests/live.rs`) |
|---|---|
| `network_enforce_tls_enabled` refuses unencrypted pages; `network_enforce_tls_localhost = false` exempts this computer | `http_refused_*`, `http_allowed_in_standard` |
| The certificate error page cannot be passed | `certificate_override_refused_*` |
| Preferences for location, permissions, notifications and storage requests remove those features | `nothing_can_ask_for_permission_*` |
| `config_dir` keeps cookies apart for each preset | `cookies_stay_in_their_preset` |
| `load_web_resource` sees pages and frames before they are requested | `link_cleaner_*` |
| `clear_site_data` clears one site's cookies | `session_sweeper` |
| Pages, images, scripts, frames and workers connect only through the proxy preferences | `no_name_leaks_*`; fails when the proxy is removed |
| WebSockets ignore the proxy, but reach `load_web_resource` first with an `Upgrade` header | `no_name_leaks_*`; fails when the rule is removed |
| A DNS failure stops the page | `dns_failure_stops_the_page` |
| While Tor cannot be reached, pages, scripts, WebSockets, downloads and Site X-ray reach nothing, and no DNS server is asked | `tor_fails_closed` |
| With no `config_dir`, no profile file names a visited site | `tor_fails_closed`, `real_tor` |
| Pages by name and onion services load through the real Tor network | `real_tor`; run by hand, because it needs that network |
| A new address is ignored while a tab loads; Aegis repeats it | `new_address_while_loading` |

## Read in the source, not tested

- `rustls-platform-verifier` 0.7.1 lets Windows fetch revocation data while checking a
  certificate. `network_use_webpki_roots` avoids it.
- `hyper-util` 0.1.22 ignores every proxy when the variable `REQUEST_METHOD` exists.
  `main.rs` removes it, and `HOST_FILE`.
- Quad9 refuses HTTP/1.1 (error 505, seen 2026-12-23), so the relay uses HTTP/2.
- `arti-client` 0.49.0 contains no local name lookup, and by default refuses addresses on
  this computer and private networks. Its folder permission checks do nothing on Windows.
- Without `config_dir`, Servo keeps cookies and local storage in memory, but its client
  storage in a temporary folder that it deletes on closing.
- Servo's default Windows graphics needs `WGL_NV_DX_interop`, which only real graphics
  drivers offer (`surfman` 0.14.0). GitHub's build uses the `angle` feature instead, so
  it does not test the graphics path users get.

## Open

| Item | Why it matters | Phase |
|---|---|---|
| Servo contacts nothing by itself when idle | Project rule: no telemetry. Not measured yet | 4 |
| WebSockets from shared workers are refused | They belong to no tab. The rule covers them, but no test opens one | 4 |
| Tor lost while a page is open | The relay has no other route, and starting without Tor is tested, but not losing it midway | 4 |
| GitHub's build with software graphics | It has not compiled there yet, so the engine tests have only passed on the developer's PC | 4 |
| No unencrypted DNS on the wire | Read from Servo's source and tested with a trap name; not measured with a network capture, which needs administrator rights | 4 |
| Page code can run in a separate, restricted process on Windows | Needed for the sandbox | 5 |
| Clearing one site's IndexedDB | Servo 0.9.0 offers no way | 5 |
| Everyday sites work well enough | Only simple pages were tried | 7 |
| All keyboard shortcuts, by hand | Not covered by the tests | 7 |
