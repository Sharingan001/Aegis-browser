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
| `config_dir` keeps cookies and storage apart for each preset and Cell | `nothing_crosses_cells`; fails when Cells share a folder |
| Without `config_dir`, no file names a visited site, also after a crash | `disposable_cells_leave_nothing`; fails when `config_dir` is set |
| `load_web_resource` sees pages and frames before they are requested | `link_cleaner_*` |
| `clear_site_data` clears one site's cookies | `session_sweeper` |
| Pages, images, scripts, frames and workers connect only through the proxy preferences | `no_name_leaks_*`; fails when the proxy is removed |
| WebSockets ignore the proxy, but reach `load_web_resource` first with an `Upgrade` header | `no_name_leaks_*`; fails when the rule is removed |
| A DNS failure stops the page | `dns_failure_stops_the_page` |
| While Tor cannot be reached, pages, scripts, WebSockets, downloads and Site X-ray reach nothing, and no DNS server is asked | `tor_fails_closed` |
| With no `config_dir`, no profile file names a visited site | `tor_fails_closed`, `real_tor` |
| Pages by name and onion services load through the real Tor network | `real_tor`; run by hand, because it needs that network |
| A new address is ignored while a tab loads; Aegis repeats it | `new_address_while_loading` |
| Page code runs in an AppContainer that cannot open files, connect or start programs; the same attempts work outside it | `pages_run_in_the_sandbox`; fails without the sandbox |
| `load_web_resource` sees `file:` addresses before Servo opens them | `pages_cannot_open_local_files`; fails when the rule is removed |
| Our `ipc-channel` refuses handles a page does not have, and too long shared memory | `cargo test -p ipc-channel --lib` |
| `load_web_resource` sees every page, redirects and new tabs included, before its name is looked up, and status 204 keeps the page that is open and lets the tab go on | `link_guard_stops_*`, `link_guard_follows_every_way_in`, `link_guard_lets_the_user_go_on`; redirects need our changed `servo-net` |
| `EmbedderControl::InputMethod` reports a password field that gets the keyboard | `passwords_are_watched` |
| The sandboxed page process loads the C++ runtime from Aegis' folder only with the right the installer sets; otherwise it takes the copy in System32, if there is one | By hand, by listing the files of the process; `setup/tests/install.rs` checks the right |
| Sites inside other sites get no cookies and no storage, `SameSite` is applied, and an exception works at once in open page processes | `other_sites_get_no_cookies`, `links_from_other_sites_carry_fewer_cookies`; need our changed `servo-net` and `servo-script` |
| Everything a page copies passes `ClipboardDelegate::set_text` | `clipboard_commands_are_held` tests the copy event; the other ways were read in the source |
| `IntersectionObserver`, `adoptedStyleSheets` and `aspect-ratio` work when their preferences are on; a user script defines `document.all` before the first script of pages, frames and new tabs; an icon with `xmlns` is drawn | `pages_have_what_sites_expect`; the icon and frames need our changed `servo-script` |
| Our layout cuts long texts and limits their lines, while pages still measure the whole text | `long_texts_end_with_dots`; needs our changed `servo-layout` and `stylo` |
| A user stylesheet wins over the engine's own rule that hides the inside of `<svg>`, also in frames; icons take the colors of the page | `icons_take_the_pages_colors` for pages and frames; needs our changed `servo-script` and `servo-net` |
| `ServoMedia` keeps the first player it gets, so Aegis can bring its own; the H.264, AAC and MP3 decoders of Windows work in the sandbox; the starter process can play what the page sends; no sound starts before a click | `sound_and_video_play`; the last part needs our changed `servo-script`. That the speakers really sound was measured by hand on 2026-12-25 |
| Boxes lie where Edge puts them: rows, fields, floating boxes, reversed rows, cells of tables and pages without a doctype | `boxes_lie_as_in_other_browsers`; needs our changed `servo-layout`, `servo-script` and `stylo` (D-064, D-068, D-069) |
| `:has()` notices changes; icons that are drawn elsewhere in the page appear; a background can fill only the letters | `styles_can_ask_what_is_inside`, `shared_icons_are_drawn`, `letters_can_have_a_background` (D-064) |
| Rows of links, in which no line may break inside a link, end where they end in Edge | `boxes_lie_as_in_other_browsers`; needs our changed `servo-layout` and `servo-script` (D-071) |
| Pictures that are far away leave the memory and come back in time; the network cache has a size; cookies have at most 4,096 bytes | `far_pictures_leave_the_memory`, `files_do_not_fill_the_memory`, `cookies_have_a_largest_size`; needs our changed `servo-net`, `servo-layout` and `servo-pixels` (D-072) |
| Pages that the user left are given up, in the order in which they were left, and loaded again when somebody goes back; forms are not sent twice; the first site of a tab gets the process of its empty page | `old_pages_are_given_up`; needs our changed `servo-constellation` and `servo-script` (D-074) |
| WebRender 0.70.1 reads pictures from shared memory, tells when it has read one for the last time, and takes programs of the graphics card from a file | `animated_pictures_move`, `shaders_are_kept`; needs our changed `servo-paint` (D-072) |
| WebRender says when it has built the picture for a step of the wheel, in the order in which it got them; it ends the program when a font is missing | `fonts_go_while_pages_scroll`, `tests/smooth.ps1`; needs our changed `servo-paint` and `servo-layout` (D-072) |
| The engine hears of a failed page through the log of its process | By hand on 2026-12-29, with a fault put into a test build (D-072) |
| Vertical text is laid out and drawn | `text_can_run_down`; needs our changed `servo-layout` and `servo-fonts` (D-065) |
| Everything that can be scrolled has a bar, and the page hears nothing of it | `scroll_bars_work` (D-066) |
| Scrolling goes on while the scripts of a page work, and a page can still keep the wheel | `busy_pages_go_on_scrolling`; needs our changed `servo-paint` (D-067). `tests/smooth.ps1` measures the real window, by hand: on 2026-12-29, 0.17.0, 0.18.0 and the last build before 0.19.0 (other lists, same code) kept every limit, and on 2026-12-30, after it was published, 0.20.0 |
| Container queries: a box gets new styles when the box around it changes its size | `styles_can_ask_how_big_a_box_is` (D-068) |
| Text runs in columns, is cut where Edge cuts it, and a box that was cut stays one element | `text_runs_in_columns`; needs our changed `servo-layout` and `stylo` (D-070) |
| Styles that are kept for hidden elements are never old ones | `styles_of_hidden_boxes_follow_every_change` (D-069) |
| WebRender 0.70.1 draws everything when its surfaces have 1024 x 1024 pixels, also what is larger and what does not fit into one | `small_surfaces_hold_everything`; needs our changed `servo-paint` (D-075) |
| `requestIdleCallback` calls back in order, with at most 50 ms, and never what was cancelled | `pages_can_work_later`; needs our changed `servo-script` and `servo-script-bindings` (D-075) |
| Servo's five preferences `js_mem_gc_*` that `src/engine.rs` sets reach SpiderMonkey and save memory | By hand on 2026-12-30, on YouTube, twice for each setting (D-075) |
| An update closes the windows of the installed Aegis only, and opens the same Cells again | `setup/src/tests.rs`; by hand with a real Aegis in a test folder on 2026-12-30 (D-075) |
| Every request of a page, a frame, a worker and a WebSocket to an address comes past `load_web_resource`, and `Request::origin` names the page that asks | `sites_do_not_reach_the_network`; needs our changed `servo-net` (D-076) |
| A frame that is moved later is marked as a frame, not as the page in the tab | `sites_do_not_reach_the_network`; needs our changed `servo-script` (D-076) |
| hyper-util 0.1.22 finishes a connection that a request no longer needs in a task of its own, and patch 70 sees that | `one_connection_carries_a_page` (D-076) |
| Windows turns on the protections that `src/sandbox.rs` asks for | Every page process of every live test asks Windows (D-076) |
| `LoadStatus::HeadParsed` comes for the page in the tab when it has a body; a user script can be added and taken away between pages, and runs before the scripts of the page | `places_of_ads_are_hidden`, `ads_are_taken_out_of_films` (D-078) |
| `scrollMargin` of an observer counts only for lists inside the page, `rootMargin` for the page itself | `pages_load_before_they_are_reached`; needs our changed `servo-script` (D-078) |
| The decoder of Dolby from the store of Windows opens in the sandbox by its file | `dolby_sound_comes_out_of_the_right_speaker`, `films_in_pieces_play`, where it is installed (D-078) |
| The body of a request ends in an error when the page process is gone, and nobody asks its channel again | `stopped_uploads_end`; needs our changed `servo-net` (D-079) |
| Only the shortcut of searches for an `id` asks for the sorted elements with the same `id`, and it can do without | `same_ids_are_found`; needs our changed `servo-script` (D-080) |
| The engine reports the address of a page again when a frame in it has loaded, and most requests name their page in `referrer_url` | `next_page_has_its_own_rules` (D-080) |
| Windows uses its newer memory manager when the manifest asks for it (Windows 10 of 2020 and later) | The unit test `the_newer_memory_manager_is_on` (D-080) |
| Cookies and the list of HTTPS sites are on the disk a few seconds after a change | `cookies_outlive_a_crash`; needs our changed `servo-net` (D-079) |

## Read in the source, not tested

- `rustls-platform-verifier` 0.7.1 lets Windows fetch revocation data while checking a
  certificate. `network_use_webpki_roots` avoids it.
- `hyper-util` 0.1.22 ignores every proxy when the variable `REQUEST_METHOD` exists.
  `main.rs` removes it, and `HOST_FILE`.
- Quad9 refuses HTTP/1.1 (error 505, seen 2026-12-23), so the relay uses HTTP/2.
- `arti-client` 0.49.0 contains no local name lookup, and by default refuses addresses on
  this computer and private networks. Its folder permission checks do nothing on Windows.
- Without `config_dir`, Servo keeps cookies and local storage in memory. Its client storage
  makes a database in a temporary folder, but only IndexedDB and the cache store write in it,
  and both are off by default. Turning one on needs a place that is cleaned after a crash;
  `nothing_crosses_cells` fails as a reminder.
- Without a graphics driver, `surfman` 0.14.0 finds only Windows' own software card and draws with that (D-059).
  GitHub's computers have no driver, so every test there draws this way.
- Shutting down waits for every page, also for one whose process has died
  (`constellation.rs`, `handle_exit`). `Engine::close` ends the program after ten seconds.
- Servo's memory counter thread stops with an error when a page process ends, because it
  knows the starter's number and not the page's. Only `about:memory` uses it.

## Open

| Item | Why it matters | Phase |
|---|---|---|
| The window on a computer that really has no graphics driver, and on one with Intel or AMD graphics alone | Everybody's Aegis draws with ANGLE since D-059. Only a computer with NVIDIA and Intel graphics was tried | 7 |
| Smooth scrolling on other screens and on weaker graphics cards, and what it costs in battery | Measured on one computer only, with 165 pictures a second (D-067) | 7 |
| Scroll bars by hand on everyday sites | Tested in the engine. Only the mix of YouTube was looked at (D-066) | 7 |
| A whole page in vertical text (`<html>`) | Only parts of pages were tried (D-065) | 7 |
| Servo contacts nothing by itself when idle | Project rule: no telemetry. Not measured yet | 4 |
| WebSockets from shared workers are refused | They belong to no tab. The rule covers them, but no test opens one | 4 |
| Tor lost while a page is open | The relay has no other route, and starting without Tor is tested, but not losing it midway | 4 |
| No unencrypted DNS on the wire | Read from Servo's source and tested with a trap name; not measured with a network capture, which needs administrator rights | 4 |
| A message the browser sends itself, on a channel that then moves to a page | The page could not fetch handles in it and would stop loading. Not seen in any test | 5 |
| Installing on a Windows that never had the C++ runtime | Only shown by the files that are loaded. This computer and GitHub's both have the runtime | 7 |
| The sandbox on Windows 10 | Only Windows 11 was tried | 7 |
| Clearing one site's IndexedDB | Servo 0.9.0 offers no way. It is off now | 5 |
| False alarms of Link Guard on whole addresses, free hosting and page texts | The measured ordinary addresses are front pages only (D-036) | 7 |
| Everyday sites work well enough | Of 28 popular sites only the first screen was looked at. Nobody signed in, clicked or scrolled (D-064) | 7 |
| The window on Windows 10, on several screens with different scaling, and with Narrator or NVDA | Aegis draws its own title bar since D-040. One screen at 125% was tried | 7 |
| How many everyday sites need an exception for cookies | Only test pages were tried (D-046) | 7 |
| All keyboard shortcuts, by hand | Not covered by the tests. Changing one was tried | 7 |
| Typing through an input method, such as for Japanese | Built, but tried with a Latin keyboard only | 7 |
| The file dialogs of backups, bookmarks and history | Reading and writing the files is tested, the dialogs of Windows are not | 7 |
| Moving tabs with the pointer | Not covered by the tests | 7 |
| The interface at other scalings than 125%, and with the high contrast mode of Windows | 0.9.0 was looked at in 500, 1400 and 1900 pixels, dark and light, on one screen | 7 |
| Fonts of other programs stay hidden | The computer of the author has only those of Windows. The test asks for six others, which may be missing anyway | 7 |
| What a page looks like after a real mistake in the engine | The report is pretended in the test. Nothing in a page causes one on demand | 7 |
| Saving a picture of a page through the dialog of Windows | Taking the picture is tested, the dialog is not | 7 |
| Saving a picture of a page that changes its frames all the time | The engine can wait forever for it (D-063). Seen in a test only | 7 |
| Switching Windows between dark and light while Aegis runs, by hand | The engine's part is tested (D-063) | 7 |
| Choosing a picture for the start page through the dialog of Windows | Copying and reading the picture is tested, the dialog is not | 7 |
| Updating a published 0.20.0 to the next version | It cannot close itself, so the wizard offers "Close Aegis". This was tried with small stand-in programs, not with 0.20.0 (D-075) | 7 |
| Memory of films on other sites, live streams and longer films | Measured with YouTube, at most five minutes of one film (D-075) | 7 |
| Sites that really need a way into the network, such as those for signing with a USB key | The rule is tested with pages of our own only (D-076) | 7 |
| Devices at home with an IPv6 address of the internet | The rule is a unit test. The author's computer has no such address (D-076) | 7 |
| Many servers that speak only HTTP/1.1 | They get one connection for each request that runs, as before. Other browsers stop at six (D-076) | 7 |
| A negative `duration` of a request in `performance` | Seen once, on irctc.co.in. No test page shows it (D-075) | 7 |
| Ads on YouTube while signed in, and on YouTube Music | Looked at by hand without signing in, on 2026-12-30: all ads were gone from the answers (D-078) | 7 |
| Decoding of films on graphics cards other than the one of this computer (Intel UHD), and with Windows 10 | If a card fails, the processor takes over (D-094). Seen only here | 7 |
| Films with H.264 and VP9 on YouTube, decoded by the card | The tests make their own films. By hand, only AV1 was looked at (D-094) | 7 |
| The report of memory of Servo itself ends the process of a page on large sites | Seen on 2027-01-01 with `AEGIS_MEMORY`, which only tests use. Not repaired | 7 |
| A picture that Aegis takes of a page can lack a drawing (SVG) that came just before | Seen in 3 of 600 runs with 0.26.0 and 2 of 600 after it. The next picture has it. The window itself is not concerned | 7 |
| The list of vulnerabilities on GitHub itself | Only the owner sees it. Compared with OSV, which has the same reports (D-100) | 7 |
| Emojis with Windows 10, whose font is older, and with fonts of emojis that the user installed | The library draws both kinds of such fonts. Seen only with Windows 11 (D-099) | 7 |
| Programs that change the network of Windows, such as OpenNetLimit with the driver WinDivert, can open 127.0.0.1 to page processes | Seen on 2027-01-02 (D-097). The tests stop then, and Aegis says nothing. Whether others with that driver do the same is not known. Proposed: Aegis looks when it starts | 2 |
| One small endless animation keeps more than one processor core busy on large pages, such as the dot beside the bookmark on Wikipedia | Measured in D-081. The engine builds the whole list of what to draw again for each picture. Not repaired | 7 |
| The glass of menus on graphics cards other than the one of this computer | Menus are solid if it cannot be set up (D-082). Seen only here | 7 |
| A window that is not in front shows 30 pictures a second, not those of the screen | Explained on 2026-12-31, nothing to repair: the NVIDIA driver of this computer has "Idle Application Max FPS Limit" at 30 (read with NVAPI, not changed), which was already the cause in patch 22. Measured with `tests/smooth.html`: 177 in front, then three times minimized and brought back: 30, 31 and 32 behind another window, 173, 172 and 177 as soon as it was in front. A note here blamed minimizing at first, which was wrong. Not tried with Intel or AMD graphics | 7 |
| Scrolling and two fingers with a real touchpad (D-089) | Tested with messages as Windows sends them, and in the engine. Whether Windows sends exactly these for every touchpad is not known | 7 |
| The new window with Windows 10, which lacks its font, and on graphics cards other than the one of this computer | Without the font it shows Segoe UI. Pictures of sites are left out if the card cannot make them (D-086). Seen only here | 7 |
| Whether the new mark is too close to a registered one | Registers were not searched (D-083) | 7 |
| Cameras other than the one of this computer, colors of a real one, and its speed in daylight (D-092) | One was tried on 2026-12-31: size and speed only, nobody looked at a picture. It gave 10 to 18 pictures a second at night | 7 |
| Sites that scan QR codes or take photos, such as banks and WhatsApp Web | Only pages of our own were tried (D-092) | 7 |
| Whether Gmail still asks to sign in on every visit | Only its user can see that (D-079) | 7 |
| A real film with Dolby Digital sound, and Dolby Atmos for Headphones in Windows | The tests make their own sound (D-078) | 7 |
| Animations by scripts on real sites, and libraries such as Motion, GSAP and anime.js with their own files | Pages of our own use what these libraries use (D-102) | 7 |
