# Aegis for Windows, in Rust

Aegis is its own browser: a Rust program with its own window, tabs, storage and
protection rules. It no longer starts or configures Firefox (decision D-025).
Work goes one phase at a time, and a phase is done when its checks pass on Windows.

## What is ours and what is not

- **Ours:** everything in `src/`: the window, presets, Link Cleaner, Download
  Inspector, Site X-ray, Session Sweeper, Command Palette, downloads, hand-off between
  windows, the audit log, Link Guard and the Trust Ledger.
- **The engine is [Servo](https://servo.org) 0.9.0**, an independent engine written
  in Rust. It is used as a library, with our own numbered patches in `vendor/` (search for `Aegis patch`;
  68 is the newest, D-075). It draws pages and runs their code.
- **Tor connections are made by Arti 0.49.0**, the Tor Project's own Rust version,
  used unmodified. Four helper libraries are changed copies: one so that Servo and Arti
  compile together (D-031), one so that pages can run in a sandbox (D-032), the blocker's without
  a feature that nothing needs (D-050), and one that chooses the graphics card (D-059).
- **Servo runs JavaScript with SpiderMonkey**, a C++ component made by Mozilla. No
  mature JavaScript engine for browsers exists in Rust. This is the one large part
  Aegis shares with Firefox.

The earlier Python and shell version, which only worked with Firefox on Linux, was
removed in phase 3 (decision D-026) and from the Git history in phase 4 (D-029).

## Phases

| Phase | Result | Done when |
|---|---|---|
| **1. Launcher** | Replaced by phase 2; it configured Firefox | Closed by D-025 |
| **2. Browser, extensions and Banking** (done) | Standard, Guarded and Banking open in our own window; the five extensions are built in | Every rule has a test against the running engine |
| **3. Several presets at once** (done) | Link hand-off between windows, with Banking receiving none; audit log | The Python launcher's tests have passing Rust versions |
| **4. Network** (done) | Encrypted DNS; Tor with fail-closed start and stop | Leak tests pass with real Tor |
| **5. Isolation** (done) | Page code in a Windows sandbox; Cells; disposable profiles | A page process cannot read the user's files; no data crosses Cells |
| **6. Link Guard and Trust Ledger** (done) | Phishing checks and explained decisions | Each rule is tested; false positives are measured |
| **7. Release** (started) | Installer, signed updates, license file | Clean-machine install works; outside security review is done |

## What phase 2 enforces

| Rule | Standard | Guarded | Banking |
|---|---|---|---|
| Unencrypted pages and downloads | Allowed | Refused, except on this computer | Refused, except on this computer |
| Continuing past a certificate error | Refused | Refused | Refused |
| Link Cleaner, Site X-ray, Session Sweeper | On | On | Off |
| Location, microphone, notifications | Off | Off | Off |
| Camera (D-092) | Asks; can remember a yes | Asks each time, "no" is the first answer | Off |
| Words typed in the address bar | Go to your search engine, DuckDuckGo at first | The same | Refused |
| Own cookies and storage | Yes | Yes | Yes |

In every preset, downloads need the user's agreement before anything is requested,
suspicious files are held back, and saved files carry the Windows internet mark.
Strict, Research strict and both Detonation presets refuse to start, because
the engine cannot keep their promises yet.

## What phase 3 enforces

| Rule | Standard | Guarded | Banking |
|---|---|---|---|
| Can hand a page to | Its other Cells; Guarded | Its other Cells (Strict cannot start yet) | Nothing |
| Can receive a page from | Its other Cells | Its other Cells; Standard | Nothing; it does not listen |
| Keeps an audit log, or does not open | Yes | Yes | Yes |

- Addresses on this computer or a private network, onion addresses and addresses with a
  password are never handed over. [The protocol](protocols/handoff-v2.md) has every rule.
- Only the same Windows user, running the same Aegis program, can hand over a page.
- A hand-off is on record in both windows before the page opens, or it does not open.
- The log records blocked links, refused certificate overrides, held downloads, files
  kept anyway, hand-offs, cleared site data and Link Cleaner changes. It holds site
  names, never full addresses.

The Python launcher tests for message framing, address rules, the log and hand-offs have
Rust versions. Its tests for Firefox start-up, Marionette and Linux file descriptors have
none, because those parts no longer exist.

## What phase 4 enforces: encrypted DNS

In Standard, Guarded and Banking, a relay inside Aegis looks up all names over HTTPS and makes the
connections (`src/relay.rs`). Pages, frames, scripts, workers, downloads and Site X-ray use it.

- **No fallback.** If the DNS server does not answer, the page does not load and Aegis says so.
- The server is Quad9 (`https://9.9.9.9/dns-query`). The settings
  change it; the address must be a number, because looking up a name
  would need unencrypted DNS. Aegis refuses to start with any other kind.
- Only Aegis can use the relay: it needs a password made at each start.
- **Sites of the internet do not reach this computer or its network** (D-076), such as a router, a printer or a program that
  listens here. Aegis stops the request and asks once for each site. The settings list the sites that you allowed.
- A name that led to the internet does not lead into the network later, or the other way round (DNS rebinding). A device that
  really moved needs a new window.
- Answers are kept in memory for one to ten minutes, in this window only.
- WebSockets to named sites are refused, because Servo connects them around the relay.
  Live chats and some live updates therefore do not work.
- Certificates are checked against Mozilla's list, not Windows' own check, which looks
  up revocation servers over unencrypted DNS.

## What phase 4 enforces: Research (Tor)

The same relay passes every name to Tor, which looks it up and connects (D-030).

- **No other route.** Until Tor is connected, and whenever it is not, nothing loads and
  Aegis says so. This window's relay cannot connect directly.
- Each site gets its own path through Tor. Onion addresses work.
- Unencrypted pages are refused, except onion addresses. All WebSockets are refused, and
  so are addresses on this computer or a private network.
- Cookies, site data and visits are kept in memory. The audit log leaves out site names.
  Settings, Tor's own state and downloads do stay on disk.
- No page can be handed out of this window or into it.
- A warning must be accepted at each start, because sites may recognise this browser.

## What phase 5 enforces: the sandbox

In every preset, page code runs in processes of its own (D-032).

- A page process cannot open the user's files, use the network, start programs or open the
  browser's process. It asks the browser, which applies the rules above.
- Windows makes faults of the engine harder to use there: libraries and memory lie where nobody can know it beforehand, a
  damaged heap ends the process, and no library of another computer is loaded (D-076).
- A page process that dies does not end the browser. When the browser ends, so do its pages.
- Web pages cannot open or show `file:` addresses.

**What the sandbox does not stop**, if a page takes over its process through an engine bug:

- It can ask the browser for what any page may use, including cookies of other sites in the
  same window, and text on the clipboard. Cells limit this to the sites of one Cell.
- It can claim to be another site, also one that you allowed to reach your network.
- It can read what Windows shows to every app: system files, installed programs, fonts.
- It can make the browser stop responding or crash.
- One process can hold several pages of the same site, and Windows itself can have bugs.

## What phase 5 enforces: Cells

A Cell is a window of its own process with a folder of its own (D-034). Standard, Guarded and
Banking can have any number; Research (Tor) has none, because it already forgets everything.

- **Nothing is shared:** cookies, storage, settings, visit times, audit log, connections and
  page processes. A Cell's downloads go to a folder such as `Downloads\Aegis Work (Standard)`.
- The name and color are beside the tabs, beside the address and around the page, where no page can see or
  draw them. Links and new tabs stay in the Cell.
- Moving a page to another Cell takes a command and a choice. The address goes; cookies do
  not. Banking takes no page, also not from its own Cells.
- **A disposable Cell** keeps cookies, storage and visits in memory, and its log leaves out
  site names. Its folder is deleted on closing, or at the next start after a crash.
- A new Cell starts with the settings of its preset, but without the lists that name sites.
- A name has 1 to 24 letters, digits, spaces, `-` or `_`, because it is also a folder name.

**What Cells do not do:** sites see the same IP address in every Cell outside Tor, and can
recognise the browser. Memory that Windows moves to disk, and files you save, are not cleaned.
A Cell can be deleted in the settings. Its name cannot be changed.

## What phase 6 enforces: Link Guard

In every preset, Aegis looks for signs of phishing on this computer only (`src/linkguard.rs`).
It asks no service about the sites you open. Pages on this computer or a private network
are left alone.

**Before a page is requested**, its address is checked, whether it was typed, clicked, opened
by a script or a new tab, handed over, or reached through a redirect. Not even its name is
looked up before the check.

| Points together | What happens |
|---|---|
| 0 to 1 | Nothing. That does not mean the site is safe |
| 2 to 4 | "Warning signs" beside the address, with the reasons |
| 5 to 9 | The page is not requested. You can go on, use a disposable Cell, or turn off cautions for the site |
| 10 or more | The same, but going on takes an extra step, and cautions cannot be turned off there |

| Sign in the address | Points |
|---|---|
| Not encrypted; and it was on an earlier visit | 2; 5 more |
| Text before `@` that looks like the site | 5 |
| Only a number instead of a name; an unusual port | 3; 1 |
| A link shortener; a link that can send you on; very long; many parts | 2; 1; 1; 1 |
| Letters of different alphabets, or another alphabet that looks Latin | 6 |
| A famous address inside another one (`paypal.com.login.example`, `paypal-com.example`) | 8 |
| Written to look like a famous name (`paypa1`, `rnicrosoft`) | 8 |
| A famous name with words such as "login" (`paypal-login.example`) | 6 |
| One letter away from a famous name of 8 or more letters | 5 |
| A famous name on another site | 3 |
| Words such as "login" in a name on free hosting (`login-1.web.app`) | 5 |
| Looks like a site you have visited | 5 |
| The text of the link names another site | 4 |

**On an open page**, more signs can be added:

| Sign | Points |
|---|---|
| A password field gets the keyboard on an unencrypted page | 10 |
| The same after wording that is typical of scams | 3 |
| The first password on a site. Aegis always asks, until you agree once | 5 |
| The same on free hosting. A yes there covers only that one address | 3 more |
| The wording itself (prizes, threats, KYC, "press Windows + R") | 1 to 4, so it never stops a page alone |
| A form sends a password to another site. It is stopped before it leaves | 6 |

- **The first password on every site needs a yes**, also after earlier visits, and also in Tor
  and disposable windows, which forget the answer when they close. The question alone does not
  raise a site in the Trust Ledger. "Never raise or caution here" turns it off for that site.
- While a warning about the open page is on screen, nothing you type reaches the page.
- **Commands for the clipboard** (PowerShell, `mshta`, `curl ... | sh` and similar) are held
  back until you have seen them. This also asks when you copy such a command yourself.
- A page that is written into the link itself (`data:`) does not open.

**Measured false alarms:** of 166,958 names of real sites (the encryption list that Servo
ships), 6 are stopped, and some of those may not be harmless. More than 10 fail a test.

**Measured on real phishing** (2026-12-23, addresses only, no site was opened). The rules were
improved with one half of the lists. These are the results on the other half:

| List | Addresses | Stopped before opening | Stopped or marked | Stopped if a password field is clicked |
|---|---|---|---|---|
| JPCERT/CC, July to September 2026 | 8,124 | 8 (0.1%) | 306 (3.8%) | 544 (6.7%) |
| PhiUSIIL, older | 44,589 | 928 (2.1%) | 25,972 (58%) | 28,560 (64%) |
| PhiUSIIL, ordinary sites | 64,990 | 1 | 11 | 10 |

- **Link Guard misses most phishing.** Most of these addresses show nothing: random names, or
  ordinary sites that were broken into. Two free lists of known fraud did not find them either
  (D-037).
- The older list looks better mainly because half of it is unencrypted, which is now rare.
- The last column is calculated. It assumes a first visit and an ordinary password field. It was
  measured before D-038; since then, Aegis asks at every such field, on honest sites too.
- The ordinary addresses are encrypted front pages. False alarms on other pages, on free
  hosting and from page texts are not measured. The first list is mostly about Japan.
- To repeat it: put lists with one address per line into a folder as .txt files, name the
  folder in `AEGIS_LISTS`, and run `cargo test --release --lib measure_lists -- --ignored --nocapture`.

## What phase 6 enforces: Trust Ledger

- When an open page reaches 5 points, or you go on to a blocked page, Aegis raises the site.
  From the next page on, any sign of 2 points or more stops there and asks.
- Only you can lower it, under "View Warning Signs and Trust Ledger" in the Command Palette.
  Every raised site is listed with its reasons. A lowered site is raised again in the same
  session only by a warning of 10 points or more.
- "Never raise or caution here" does what it says, but blocks still show.
- Each decision is in the audit log with the names of the rules, never the address.
- The ledger is kept for each Cell (`ledger.json`). Research (Tor) and disposable Cells keep
  it in memory only.

**What Link Guard does not do:**

- It does not know which sites are fraudulent. A new name without any of these signs shows
  nothing, and that is most phishing (see the measurement above).
- The list of famous names is short (51), and the wording is English only.
- Some free hosting services count as one site. Turning off cautions there covers all its pages.
- The question about the first password helps only if you look at the address. Pages that ask for
  card numbers or codes instead of a password do not cause it.
- A page can hide its text and links from the check, or draw a password field that is not one.
- Frames inside a page are not checked, and scripts can send away what you typed.
- Fake windows, OAuth and device-code tricks, passkeys and full-screen tricks are not looked
  for. There is no online list of known fraud.

## What phase 7 adds

The review from outside the project is still missing. Releases are no longer called previews (D-073), but the
installer, the About panel and the README say so.

- **The installer** (`setup/`) works for one Windows account and needs no administrator rights. It
  brings Microsoft's C++ runtime, which a clean Windows does not have, and the two files of ANGLE that Aegis
  draws with (D-059). It lets sandboxed programs read Aegis' own files, or no page could load the runtime. It
  closes Aegis only if the user agrees, in the browser or with a button, and opens the same windows again with their tabs (D-075).
  Its wizard has the pages of an MSI package and offers an icon in the Start menu and one on the desktop. An update asks
  nothing more and brings back no icon that the user removed (D-073).
- **Removing Aegis** deletes only the files the installer wrote. Your Cells, cookies and logs are
  deleted only if you say so twice. The uninstaller itself stays in Windows' temporary files.
- **Updates** are looked for when you choose "Check for updates", and shortly after a window opens unless
  you turn that off (D-085). Then GitHub sees your IP address and the time. A message says so the first
  time. Research (Tor) and disposable windows look only when you ask, and in Tor the request goes through Tor.
- **An update is used only if** its version is newer, that version and the installer's SHA-256 are
  signed with the project's key, and the installer matches. Whoever controls the download page can
  hold an update back, but not change it or pass off an old release as new.
- The signing key is in GitHub's secrets (D-039). Whoever takes over the GitHub account can use it.

| Checked by | What |
|---|---|
| `setup/src/tests.rs` | The wizard, icons, updates, closing Aegis, cancelling and removing, on small files in a place of their own |
| `setup/tests/install.rs` | Installing, refusing while Aegis runs, updating, removing, on the files of the release |
| `updates_must_be_signed` | Other key, changed fingerprint, old version, changed installer, nothing asked without the user |
| `windows_look_for_updates`, `no_answer_about_updates`, `tor_windows_do_not_look_for_updates`, `disposable_windows_do_not_look_for_updates` | One request for all windows, none when it is off or in these windows; what is said without an answer |
| By hand, 2026-12-24, Windows 11, published files | 0.3.0 updated itself to 0.4.0. A setting, a Cell and the cookies of both profiles stayed. Removing left nothing but the uninstaller |

## What 0.4.0 adds: a complete browser

[AUDIT.md](AUDIT.md) has the full list. The rules (D-041 to D-044):

- **Pages of Aegis** for settings, history, bookmarks and downloads. No site can open or read them.
- **Kept on this computer only**, for each window and Cell, locked to your Windows account: history,
  bookmarks, the list of downloads and open tabs.

| | Standard, Guarded | Banking | Research (Tor), disposable |
|---|---|---|---|
| History | Kept, can be turned off | Off, can be turned on | Never |
| Bookmarks, list of downloads, open tabs, zoom of sites | Kept | Kept | Never |
| Developer tools | Off, can be turned on | Never | Off, can be turned on |

- **Settings that protect more:** HTTPS only, plain scripts (no WebAssembly or script speed-ups),
  forgetting history after a time, and forgetting everything when the window closes.
- **A site can ask for a sign-in.** Aegis asks in its own panel, warns if the connection is not
  encrypted, and keeps the password in memory until the window closes. No page sees it.
- **Suggestions** in the address bar come from your history and bookmarks. Nothing is sent before
  you press Enter.
- **The developer tools** leave out the values of cookies and storage, and sign-in headers.

## What 0.5.0 adds: cookies stay with their site

- **A site inside another site** (a frame, image, script or request) gets no cookies and cannot leave
  any. It also gets no local or session storage, shared workers or broadcast channels. This holds in
  every preset (D-046).
- **`SameSite` is applied.** After a link from another site, a site gets no `Strict` cookies; after a form
  from another site, only those marked `None`. A cookie without the mark counts as `Lax`.
- **You can allow it** for the site in the address bar, under Settings, "Sites where other sites may
  use cookies". It counts for this Cell only, works at once, and is in the audit log.

## Version 0.6.0: a browser for every day

- **Motion.** Tabs grow, glide and follow the pointer; buttons, menus and boxes fade or slide (D-047).
- **Five palettes**, each dark and light, with a small picture of each in the settings (D-048).
- **Pinned tabs** stay on the left, small, without a button to close them. They open again after every
  start, and load when they are shown. "Forget everything" forgets them too.
- **The address bar finds open tabs** and switches to them instead of opening a page twice.
- **About This Site**, behind "Encrypted to ...", shows the connection in words, lets other sites use
  cookies there, and clears what the site stored.
- **Default browser.** Links of other programs open in Standard, if you choose Aegis in Windows (D-049).

## Version 0.7.0: ads and trackers

- **Requests for known ads and trackers are blocked** in every preset, by EasyList and EasyPrivacy (D-050).
  Their names are not even looked up. This also covers redirects, workers and frames inside frames.
- **The address bar shows how many** were blocked on the page. About This Site says where they would have gone.
- **You can allow them** for one site in About This Site, or turn the blocker off in the settings.

## Version 0.7.1: sites that stayed empty

- **YouTube, GitHub, Reddit and others show their content**, YouTube its search results and icons too (D-051).
- **Newer layout features** work: aspect ratios, variable fonts and others. Blurred backgrounds are off since 0.12.0 (D-058).
- What is still missing on real sites, and the order of work: [AUDIT.md](AUDIT.md), "Websites".

## Version 0.8.0: sound and video

- **Ordinary files play:** MP4 (H.264), MP3, AAC, WAV and FLAC, with the decoders of Windows (D-052). Pause,
  jumps, volume, speed and full files of any size work.
- **The video controls work:** play, place, volume and full screen. Sliders in web components work now too.
- Measured on the author's computer: a film of 2560x692 pixels plays at full speed.
- **Hostile files stay in the sandbox.** Only finished sound leaves it.
- A page such as apple.com no longer ends when it writes certain objects to the console.
- **No page makes a sound before you click or type in it.** Muted films may start by themselves.

## Version 0.9.0: a new interface

The window was drawn anew (D-053): matte colors, a sidebar, a start page of your own, bookmark folders, a reading
list, 16 groups of settings, and developer tools that show answers, elements and source. The rules of protection are
the same. New ones: the developer tools hear answers only while they are on and never in Banking, and hide what
could sign somebody in; experiments of the engine are off, and never on in Banking.

## Version 0.10.0: fewer gaps, more sites

- **The places of blocked ads are hidden** by the rules of the same lists, except where you allow ads (D-054), from the start of the page and as long as it is read (D-078).
- **Ads in YouTube's films are taken out** of its answers before the player sees them (D-078).
- **Pages have `crypto.subtle`,** which many sign-ins need. It runs in the page's sandbox.
- **Questions float** over the page, and lists of a page open at their field.
- **The zoom of each site is kept,** a picture of the page can be saved, and the address bar has a right-click menu.
- A page that stopped working says so. Servo does not notice if the process of a page is ended from outside.

## The window since D-086

Black, with one light that has the color of the kind of window. The tabs lie above the page (D-087), or beside it if the user wants that. The start page shows the last two sites as small pictures. They are only in the memory of the graphics card,
and Banking, Research and disposable windows make none. The older looks are in the settings.

What later versions added is in the [release notes](RELEASE_NOTES.md), and why in [DECISIONS.md](DECISIONS.md), from D-055 on.

## Compared with the design

Checked on 2026-12-23 against `docs/spec` (Parts 5 to 9 and 13; Part 7 again in phase 6). The phases here are the
Windows ones; the roadmap in Part 13 numbers them differently.

| Design | State |
|---|---|
| Presets and their order of strictness | Four of eight run; the others refuse to start |
| S1 and S2 | Done for cookies in 0.5.0, and for sound that starts by itself in 0.8.0 |
| S3 and S4 | Not offered. Script engine speed-ups and WebAssembly can be turned off; the rest is not built |
| Tracker blocking, level "standard" | Done in 0.7.0. New lists on request since 0.11.0 |
| Fingerprint levels I2 to I4 | I3 in part since 0.11.0 (D-055). I2 and I4 not built |
| N1 encrypted DNS, N2 Tor | Done, except WebSockets |
| N3 bridges, a check of the real route | Not built |
| Tier 1 modules | Done |
| Audit log (Flight Recorder) | Done, with fewer events than designed |
| Cells: storage, settings, log, downloads, name and color | Done, as windows instead of tabs side by side |
| Rules that send a site to its Cell, Anchored Cells, Scope Guard, Detonation Cell | Not built |
| Link Guard: address, link, wording, password and clipboard checks | Done |
| Link Guard: known-fraud lists, sign-in and window tricks, other languages | Not built |
| Trust Ledger | Done, with one effect: a raised site is asked about at any sign. Raising a whole site to S2 or S3 is not possible, because the engine has these settings for the whole window |
| Watching what scripts do (tripwires) | Not built |
| Signed updates | Done |
| Published hashes, list of every library with its version and license | Done: `update.json` and `LICENSES.txt` |
| Outside review, builds that others can reproduce exactly | Not done |

## Known limits

- **Not ready for real banking or for hostile pages.** The sandbox is new and nobody outside
  the project has reviewed it.
- **Some ads and trackers get through.** The lists are as old as the installed version until you ask for new ones, and miss trackers
  behind a name of the site itself. Some sites refuse to work
  with a blocker, or need one of the blocked parts. YouTube can bring its ads back at any time by changing its answers (D-078).
- **Trackers have other ways than cookies.** The sites of a window share connections, and a
  sign-in that the browser itself asked for goes along with requests from other sites. In Banking, open
  only the bank.
- Sign-in or payment fields inside another site may not work until you allow that site's cookies. Then
  scripts there also see cookies that `SameSite` would keep from them.
- A form that another site submits carries only `SameSite=None` cookies. A few sign-in pages rely on more.
- After a page process has died, Aegis closes about ten seconds after its window does, and
  cookies from that session are not kept.
- **The audit log shows edits, not every attack.** Its key is locked to the Windows
  account, so a program running as the same user could forge entries or put back an old
  copy of the whole folder. When the log passes 2 MB it continues in a new file at the
  next start, and only one older file is kept.
- The log does not show refused unencrypted pages, because Servo does not report them.
- A stopped page leaves the tab on the page it showed. Tabs therefore start with an empty page,
  which "Back" can reach.
- "Encrypted to" names the site of the address, also on an error page that connected to nothing.
- Continuing past a caution on a stopped form keeps what you typed, but you must send it again.
- **The installer has no code signing certificate**, so Windows warns about an unknown publisher.
- As the default browser, Aegis opens web addresses only, not `.html` files. Aegis cannot see whether it
  is the default, so its settings do not say.
- Aegis has no add-ons. They would run other people's code on every page, which the design keeps out of
  Banking altogether. Whether to have them is not decided.
- Aegis draws its own title bar, so the layout menu of Windows 11 does not appear over the maximize
  button.
- Pages can cause at most 20 log entries a minute; the log says when some were skipped.
- **Research (Tor) is not Tor Browser.** It hides the IP address, but sites can tell this
  browser from others and may recognise it again. A tracker used by two sites sees the
  same Tor exit for both. There are no bridges for networks that block Tor.
- In Research (Tor) and disposable Cells, Servo makes an empty database in Windows' temporary
  files. It holds no site names, but can remain after a crash.
- **Fingerprinting protection is partial.** Pages get the same answers about processors, screen and fonts, and changed canvas
  pictures (D-055). Sites still see that this is Aegis, the size and zoom of the page and, outside Tor, the time zone, the language and
  how many pictures a second the screen shows (D-067).
- **Encrypted DNS hides names from the local network's DNS, not from everyone.** The DNS
  server sees every name, and the network still sees each site's address and, in most
  cases, its name when the encrypted connection starts.
- Revoked certificates are not noticed. Certificates that a company or antivirus program
  installed in Windows are not accepted.
- A link can still lead the tab itself to a device in your network, as in other browsers. A site that you allow can reach every
  device there, not only one. The address that your provider gave to your router counts as the internet (D-076).
- Names that only a home or office network knows (`printer.local`, `intranet`) do not work.
- Servo is young. Some sites look wrong or do not work.
- **Films** (D-058): YouTube plays up to 4K. Above 1080p it needs the VP9 or AV1 decoder that Windows gets from its store. Not
  there: HDR, Opus, Dolby Atmos, films with copy protection, whole WebM and Ogg files, for example on Wikipedia, and sound
  that a page makes itself (Web Audio). A film twice as wide as the screen is drawn at half its size, which looks the same.
- 4K with 60 pictures a second is smooth on screens up to 1920x1200. On a 4K screen expect about 36, but 4K with 30 and 1440p
  with 60 are smooth there too. Measured on the author's computer, without a real 4K screen.
- Without a graphics card that decodes VP9, or with fewer than eight processors for AV1, sites offer films up to 1080p.
- **Without the driver of the graphics card**, as in some virtual machines, Aegis draws with the processor (D-059), which is
  slower. The tests pass on computers without one, but the window was only tried on a computer with a card that it could not use.
- While other windows cover Aegis, films sometimes lose about half of their pictures. Windows lets a covered window draw only
  at every fourth picture of the screen (D-067).
- Surround sound was tested with six channels up to the place of each speaker, but this project has no computer with more
  than two speakers. Dolby Digital works only where the maker of the computer brought the decoder
  of Dolby. It was tested with sound that the test makes itself, not with a real film (D-078).
- Pages load pictures about three screens in advance (D-078). Who does not scroll has loaded them for nothing.
- Tabs have no mute button.
- Icons drawn inside a page do not move, and blink when a script changes their shape (D-060).
- **Animations by scripts** (D-102): `getAnimations` does not name CSS animations and transitions, none follows scrolling, and of the pseudo-elements only
  `::before` and `::after` move. In a hidden page they stand still, so what waits for their end waits until the page is shown.
- Texts in blocks that can be scrolled are cut without "…" (D-061).
- Boxes that a page cuts out with an SVG `<mask>` of its own are shown whole (D-062).
- **Columns** (D-070): a title across all columns must be directly in the box with the columns, columns in columns are not cut, and
  the lines between columns do not move when the box is scrolled.
- In 0.18.0, some pages can be scrolled sideways although nothing is there, such as long ones of Wikipedia: a table at their end gets
  too wide. Repaired in 0.19.0 (D-071).
- **Pages that never end** (D-072): animated pictures stay in the memory as long as the page has them, and what the scripts of a page keep has no limit.
  Whoever scrolls back very fast can see blurred pictures for a moment. In 0.18.0, such pages fill the memory of the computer, and YouTube Shorts
  stop after a few. When a page fails there, the whole browser can end. Repaired in 0.19.0.
- **Going back** (D-074): only the last four pages that were left, over all tabs, are still there at once. An older one is loaded again and starts at its top, and what its
  scripts had changed is gone. Pages in which somebody typed, and answers to forms, stay longer: up to 20 for each tab.
- **Vertical text** (D-065): `text-orientation`, `text-combine-upright` and `sideways-rl` are missing.
- **Scroll bars** lie on the edge of the page and can cover 12 pixels of it. Sites cannot change their size and shape, and the middle
  mouse button does not scroll (D-066).
- **Container queries** (D-068): `@container style(...)` and `scroll-state(...)` are never true, and a grid that is a container counts as empty.
- Pages with much script open more slowly than in other browsers. On a fast screen a page that moves something draws more pictures than
  before 0.16.0, which needs more battery (D-067).
- With `overflow: hidden` on the body, a page can begin a little too low (D-069).
- Pages see whether you want less motion ("Animations" in the settings, which follows Windows at first), except in Research (D-102).
- Pages see whether Windows is dark, except in Research, unless you choose dark or light for pages in the settings (D-063).
  Google's front page stays light, because its server knows only browsers of the Chromium family as dark.
- A download is recognized by its address (`.zip`, `.pdf` and so on). Files served
  from other addresses need "Download Current Address" in the Command Palette.
- A form that sends data to such an address is requested again without that data.
- When Link Cleaner changes a link, the destination does not learn which page it
  came from.
- Site X-ray sends one extra request, without cookies. The answer can differ from
  what a signed-in visitor receives.
- Session Sweeper clears cookies, local storage and session storage. IndexedDB, service
  workers and the cache store are off in this version of Servo, so some sites do not work.
- **Screen readers can read Aegis's own interface, but not the pages** (D-056). Narrator and NVDA were not tried.
- Servo reports only the `alt` text of images as a tooltip, not `title`.
- Site icons in SVG do not appear.
- Every text is English.
