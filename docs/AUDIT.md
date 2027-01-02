# Product audit, 2026-12-24

What Aegis 0.4.0 could and could not do before the overhaul, what was decided about each gap, and
what was built. Found by reading all of `src/` and by using the running browser.

Aegis is a program for one person on one computer. It has no server, database, accounts, e-mail or
payments, so nothing here pretends to have them (see "Does not apply").

## What was found

Broken, or silently ignored. The engine reports each of these, and Aegis threw it away:

| Finding | Effect on the user |
|---|---|
| Right-click menus were dropped | Nothing happened on a right click |
| Color fields of pages were dropped | The field could not be used |
| Browser sign-ins were refused with a notice | Such pages could not be opened |
| Hovering a link showed no address | Nobody could check a link before opening it |
| Page tooltips and site icons were dropped | Tabs could be told apart by title only |
| Shortcuts went by the place of a key | Ctrl+W closed nothing on a French keyboard |
| Downloads had no progress, cancel or list | A large download looked stuck, and was forgotten on closing |
| A closing window stayed on screen until the engine had stopped | Closing felt slow |

Missing, although people expect it from a browser: history, bookmarks, a settings page (four of the
settings could be changed only in a file), reopening a closed tab, going on with the last tabs,
finding text, stopping a page, a choice of search engine, light colors, text size, deleting a Cell.

## Feature matrix

| Feature | Before | Missing | Priority | Built |
|---|---|---|---|---|
| Start page | Partly | Recent pages, bookmarks, a choice of what it shows | 2 | Yes |
| Settings | Broken up over panels | One page, search, checks, reset, import and export | 1 | Yes |
| History | None | Everything | 1 | Yes |
| Bookmarks | None | Everything, with import from other browsers | 1 | Yes |
| Downloads | Partly | Progress, cancel, a kept list, open the folder | 1 | Yes |
| Developer tools | None | Console, requests, cookies, timing, state | 2 | Yes, off until turned on |
| Appearance | One fixed look | Light, five palettes, accent color, size, density, motion | 1 | Yes |
| Search and addresses | One search engine | Choice of engine, suggestions from this computer | 1 | Yes |
| Tabs | Open, close, switch | Reopen, duplicate, move, icons, go on with last tabs; since 0.6.0 pin and switch to an open one | 1 | Yes |
| Shortcuts | Fixed | A list, and changing them | 2 | Yes |
| Notices | One line until closed | Hiding by itself | 3 | Yes |
| Site data | Old sites only | A list of all sites, clear one or all | 1 | Yes |
| Cells | Open, create, color | Delete | 2 | Yes |
| Security rules | Work, and are tested | A way to make Standard stricter | 1 | HTTPS only, plain script engine |
| Session, devices, accounts, e-mail | None | Nothing | - | Does not apply |

## Does not apply

| Asked for | Why it is not there |
|---|---|
| Accounts, active devices, connected services, e-mail notices, webhooks, API explorer | Aegis has no account and no server. Building them would send data off this computer |
| Notifications of websites | Off in every preset, because the feature helps sites to recognise the browser |
| Password store | Project rule 2 forbids building one |
| Languages | Every text is English. A menu with one entry would be a fake control. Dates can follow Windows or be written as 2026-12-24 |
| Tablet and phone layouts | Aegis runs on Windows only. Windows from 480 by 360 points up are supported |
| Animation library | The drawing library has what is needed (D-047) |

## Mistakes found while testing it

The last step used every control, first by a program (`no_dead_controls_*` in `tests/live.rs`) and
then in the real window. Each of these was fixed, and has a test where a program can see it.

| Mistake | Found by |
|---|---|
| The password of a browser sign-in appeared in the address bar and was kept with bookmarks and tabs | Real window |
| Servo would have written such passwords to a readable file | Reading the engine |
| "Forget everything when this window closes" left cookies behind | Live test |
| Values of cleared cookies stayed on the disk | Live test |
| Open tabs were not saved when the window closed | Real window |
| The main menu was cut off before "Settings"; the downloads bar showed one line of three | Real window, program |
| Buttons outside a small window in History, Downloads and the console | Program |
| A panel jumped between two layouts at some widths | Program |
| "Run" could be pressed with nothing to run; fields had no name for screen readers | Program |
| Aegis's own pages kept one processor core busy while nothing happened. Now about 2% of a core | Measuring |
| After a start with many tabs, the tab in front was out of sight | Real window |
| 0.6.0: a second page that arrived before the first had loaded took its tab, and the first was lost | Real window |
| 0.6.0: starting Standard while it was open showed an error instead of its window | Real window |
| 0.6.0: buttons of the toolbar did not react to the pointer | Real window |
| 0.6.0: the scroll bar covered the right edge of controls | Real window |

## Order of work

1. Files: settings, history, bookmarks, tabs and downloads, kept per Cell and locked to the
   Windows account where they name addresses.
2. Look: light and dark colors, accent, size, density and motion from one place (`theme.rs`).
3. Pages: settings, history, bookmarks, downloads, developer tools, as tabs that no website can open.
4. Everyday use: menus, suggestions, finding text, tabs, shortcuts, sign-ins.
5. Checks: unit tests, tests against the running engine, every control used by hand or by script.

## Websites, 2026-12-25

After 0.7.0 was published, YouTube opened as an empty page and nothing played. Pages of 21 sites were
opened in Aegis's engine for 10 to 25 seconds, with the blocker on, and YouTube also with it off. Nobody
signed in, and only the top of each page was looked at.

| # | Finding | Sites | Cause | State |
|---|---|---|---|---|
| 1 | Page stays empty or half empty | YouTube, GitHub, Reddit, BBC | `IntersectionObserver` was off | Fixed in 0.7.1 |
| 2 | Search results hidden | YouTube | `document.all` is missing | Fixed in 0.7.1 |
| 3 | Icons not drawn | YouTube | `xmlns` written twice (patch 7) | Fixed in 0.7.1 |
| 4 | Wrong layout, thin titles | Flipkart, Times of India, YouTube | CSS features were off | Fixed in 0.7.1 |
| 5 | **No sound and no video anywhere** | All | The engine is built with a player that does nothing | Fixed in 0.8.0 for ordinary files (D-052) |
| 6 | YouTube and Twitch cannot play even with a player | YouTube, probably Twitch | YouTube only sends streams for `MediaSource`, which Servo lacks | YouTube fixed in 0.12.0. Twitch not tried |
| 7 | Black squares instead of icons | Wikipedia, MDN | `mask-image` is missing in the engine's layout | Repaired in 0.15.0 (D-062) |
| 8 | "Performing security verification" was still there after 16 seconds | Stack Overflow | A check against automated programs. Aegis does not get around such checks | Open |
| 9 | Empty gray places where ads were | The Guardian, BBC | The blocker stops requests, not places | Fixed in 0.10.0 |
| 10 | Page still empty after 16 seconds, once in 18 loads with the final build | YouTube search | Unknown. It did not happen again, with or without resizing the window | Open, watch |
| 11 | Some small animations missing, 31 script errors | Reddit | `element.animate` is off: the engine cannot play, stop or wait for one | Built on 2027-01-02 (D-102). Not tried on Reddit yet |

### Order of work

1. **Done in 0.8.0: sound and video of ordinary files** (MP4, MP3, AAC, WAV, FLAC). Windows' own decoders, called from Rust; no new
   program to install and no change of the engine. Tried in the page sandbox on 2026-12-25: the H.264 and AAC
   decoders work there, the speaker does not (0x80070490). So a page decodes, which keeps hostile files inside
   the sandbox, and hands finished sound to its starter process, which plays it.
2. **`MediaSource`**, a web feature Servo does not have, on top of step 1. YouTube needs it: on 2026-12-25 it
   offered this browser no ordinary file. The largest step. The trial of 2026-12-27 passed (D-057). **Done in 0.12.0** (D-058).
3. **`mask-image`** for plain icons, as a patch of the engine's layout. **Done in 0.15.0** (D-062).
4. Empty ad places, by the hiding rules of the lists already in the program.

Films behind copy protection (Netflix, Prime Video) are not planned: that needs a licensed, closed module.

## Interface, 2026-12-25

What 0.8.0 lacked before the new interface (D-053), found by reading `src/window/` and using the window.

| Part | Before | Built in 0.9.0 |
|---|---|---|
| Colors | Navy, loud mark on each window | Five matte palettes, dark and light |
| Tabs | No list of all tabs, vanished at once when closed | Searchable list, closing movement, menu with "close others" and more |
| Toolbar | No home button, no way to copy an address | Both, reading list, list of downloads, lock with plain words |
| Sidebar | None | Bookmarks, reading list, history, downloads, closed tabs, Cells, site protection |
| Start page | Fixed | Own shortcuts, picture, lines, clock, and a switch for each part |
| Settings | One long page | 16 groups with search, each with a description |
| History | By day only | Also by site, by time span, details of a visit |
| Bookmarks | A flat list, moved upwards only | Folders, moving both ways, editing name and address |
| Downloads | List and cancel | Open the file, try again, search, filter by state, ask for the folder |
| Developer tools | Requests without answers | Answers, elements with style, source, storage, timing, report |
| Notices | Pushed the page down | Float over it, some with a button |
| Code | Two very large files, copies of buttons and movements | One file for each part of the window |

Mistakes found while testing it, all fixed:

| Mistake | Found by |
|---|---|
| The toolbar was 4 points higher on websites, so everything below jumped | Real window |
| In a small window, the star, "Remove" and "Export" were outside, and a notice covered the suggestions | Program |
| In a small window, `https://` left no room for the site | Real window |
| White text on two colors had too little contrast (4.37 instead of 4.5) | Unit test |
| A page reached through a redirect never showed its answer in the developer tools | Live test |

## Check of 0.9.0 on 2026-12-26

12 everyday sites were opened, and the window was used by hand. All 12 showed their content within 3 seconds and none
ended. Fixed in 0.10.0 (D-054):

| Mistake | Found by |
|---|---|
| LinkedIn's scripts failed, because `crypto.subtle` was missing | Real sites |
| Every question of Aegis pushed the page down and drew it anew | Real window |
| Lists of a page opened at the top of the window instead of at their field | Reading the code |
| Zoom was forgotten with the tab | Real window |
| A page that ended left only a short notice and the engine's bare page | Reading the code |
| Gaps where ads were | Real sites |

Open: Reddit animates with `Element.animate`, which Servo 0.9.0 does not have in full. YouTube plays since 0.12.0 (D-058).

## Websites, 2026-12-27

28 popular sites were opened for 14 seconds in the engine of 0.12.0, which reads, lays out and scripts pages as 0.13.0 does. Blocker on,
nobody signed in, only the top of each page was looked at, and nothing was clicked. Pictures from Edge were the comparison, but Edge without a window was
refused as a robot by several sites. Each cause marked "own page" was seen again on a small page on this computer, next to Edge.

**Right at the top of the page (12):** DuckDuckGo, Google, Bing, YouTube, Amazon, Flipkart, X, Gmail's sign-in, Google Maps, OpenStreetMap,
BBC, New York Times.

| # | Fault | Seen on | Cause | State |
|---|---|---|---|---|
| 1 | Icons and logos black, or not visible on black | GitHub, Facebook, Twitch, probably LinkedIn and IMDb | The engine makes a picture of its own from an `<svg>` in a page (`svgsvgelement.rs`). Colors from the page's CSS, `currentColor` and variables do not reach it (own page) | Repaired in 0.14.0 (D-060) |
| 2 | Cut text without "…", and too many lines | GitHub, Reddit, Twitch | `text-overflow: ellipsis` and `-webkit-line-clamp` are missing (own page) | Repaired in 0.14.0 (D-061) |
| 3 | Squares instead of icons | Wikipedia, MDN | `mask-image` is missing (own page), as in the first list | Repaired in 0.15.0 (D-062) |
| 4 | A colored bar over words | Instagram | `background-clip: text` is missing (own page) | Repaired in 0.16.0 (D-064) |
| 5 | Asks for a newer browser | WhatsApp | Not proven. Aegis says it is current, but `IndexedDB` and service workers are off or missing | Needs a decision |
| 6 | Parts in the wrong place or over each other | Myntra, NDTV, Times of India, IRCTC, IMDb, Microsoft | Myntra: vertical text was missing. The others: several faults of the layout, and `:has()` was off | Repaired in 0.16.0 for Myntra, NDTV and Microsoft (D-064, D-065), and a banner of Microsoft in 0.17.0 (D-069). IRCTC opens. IMDb looked almost the same before and after. Times of India was not checked again: it refuses this computer |
| 7 | Empty for more than 14 seconds, complete after 24 | Outlook's start page | Unknown. Ten pages were loading at once | Open |
| 8 | Square code for signing in is empty | Facebook | Unknown | Open |

Also missing on the own page: `:has()`, repaired in 0.16.0 (D-064), and `columns`, built on 2026-12-29 (D-070). Reddit still fails 31 times at `Element.animate`.
