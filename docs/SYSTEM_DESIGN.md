# System design

How Aegis is built, where each protection sits, and how its honest limits are removed one by one. Rules and
measurements are in [WINDOWS_PORT.md](WINDOWS_PORT.md), reasons in [DECISIONS.md](DECISIONS.md).

## The parts

```mermaid
flowchart TB
  subgraph W["One window = one Cell = one browser process, with a folder of its own"]
    UI["Window<br/>src/window, theme.rs"]
    E["Rules<br/>engine.rs"]
    S["Services<br/>blocker, linkguard, links, ledger, audit, downloads"]
    R["Relay<br/>relay.rs: encrypted DNS or Tor"]
    F[("Folder of the Cell<br/>profile.rs, store.rs")]
    N["Servo: network, fonts, drawing"]
  end
  subgraph P["For each group of pages"]
    ST["Starter<br/>sandbox.rs, speaker.rs"]
    PG["Page process in the sandbox<br/>scripts, layout, media.rs"]
  end
  UI -- "what the user does" --> E
  E -- "events" --> UI
  E <--> S
  S --> F
  E <-- "every request is asked about here" --> N
  N --> R
  R --> I(("Internet"))
  N <-- "ipc-channel" --> PG
  ST -- "starts, plays its sound" --> PG
```

| Border | What may cross it | Who checks |
|---|---|---|
| Internet to page | Everything, all of it hostile | The sandbox: no files, no network, no programs |
| Page to browser process | Messages of the engine, never handles | `vendor/ipc-channel`, then the rules in `engine.rs` |
| Page to network | Requests only | `engine.rs`: Link Guard, blocker, cookies, HTTPS. Then the relay, which is the only way out |
| Internet to the user's own network | Nothing, unless the user allowed the site | `Rules::let_go` in `engine.rs`, with what `relay.rs` knows about names (D-076) |
| Page to window | Events with plain data | `src/window` draws it and says who asks. A page never draws there |
| Cell to Cell | One address, if both windows agree | `handoff.rs`, over a pipe that only this Windows account may use |
| Disk | Files with addresses are locked to the Windows account | `store.rs`; the log is sealed in `audit.rs` |

**The way of a page:** address -> Link Cleaner -> Link Guard -> request -> relay -> sandboxed process -> picture. A step that
fails stops the page. Nothing falls back to a weaker way.

## The honest limits, and what becomes of each

First what no browser can remove. These lines stay, whatever is built:

- Outside Tor, sites see your IP address, and your network sees which sites you connect to.
- A site you sign in to knows who you are. Encrypted is not the same as trustworthy.
- No list knows every fraud and every tracker.

The others, in the order of how much they help and how sure they are:

| # | Limit | Design | State |
|---|---|---|---|
| 1 | Sites recognise the browser (fingerprinting) | Give all users the same answers where possible, and pictures that differ for each site where not. See below | 0.11.0 |
| 2 | Screen readers cannot read the window | The names exist already, and `controls.rs` tests them. Pass them to Windows with `accesskit_winit`, the library made for this | 0.11.0. Pages wait for Servo (D-056) |
| 3 | YouTube and large video sites | `MediaSource`, a web feature that Servo lacks (D-058). See below | 0.12.0. Copy protection stays out |
| 4 | Block lists are as old as the release | From their authors, when the user agrees. Whole and newer lists only (D-056) | 0.11.0 |
| 5 | The cache is shared by all sites | Put the site in the address bar into the key of the cache in `vendor/servo-net`, as cookies already have it | 0.11.0 |
| 6 | Link Guard misses most phishing | The free lists were measured and found 19 of 4,894 later cases, none of them useful, so they are not built in (D-037, `FRAUD_LIST_PLAN.md`). What is left is Google Safe Browsing: a key, its terms, and Google sees part of a hash at a possible match | The owner decides |
| 7 | Revoked certificates are not noticed | Lists of revoked certificates, fetched like the block lists and checked in `vendor/servo-net`. Mozilla publishes compact ones. To check first: their terms, size, and how to read them without new cryptography | Planned |
| 8 | Every text is English | All texts in one table, then translations by people who speak the language | Open: which languages |
| 9 | No add-ons | They would run other people's code on every page | The owner decides |
| 10 | Some sites look wrong or do not work | Case by case, with patches as before. Container queries (12 of 27 sites ask for them) are built, in 0.17.0 (D-068). Columns (7 of them) are built, in 0.18.0 (D-070). Rows of links that ran out of their table, as on Wikipedia, are repaired in 0.19.0 (D-071) | Goes on |
| 11 | Scrolling stutters | Pictures in step with the screen, with limits that are measured. See "Speed" | 0.16.0 |

## Speed

Decided in D-067. A browser feels slow when a picture comes late, so the unit here is one picture of the screen: 16.7 ms at 60 a second, 6.1 ms at 165.

```mermaid
flowchart LR
  W[Wheel, keys, mouse] --> B[Window<br/>src/window]
  B -- "first step of a turn" --> P[Page process<br/>scripts and layout]
  P -- "the page leaves it to the browser" --> R
  B -- "all other steps" --> R[Painter<br/>vendor/servo-paint]
  P -- "what to draw, when it is ready" --> R
  R -- "moves what is painted already" --> G[Graphics card]
  S[Screen<br/>src/window/beat.rs] -- "the next picture begins" --> R
  G --> S
```

**The rules.** They have no exceptions. A change that needs one changes this list first, with a decision of its own.

1. **The screen sets the beat.** Nothing that is seen waits for a clock of its own.
2. **The hand comes first.** Turning the wheel moves the page even while its scripts are busy. Only the first step of a turn may ask the page.
3. **The window never waits for a page.** Scripts and layout run in the process of the page. What the window needs from it arrives as a message, and until then the window shows what it has. For its own renderer it waits 3 ms at most, and only where that is usually enough (D-072).
4. **What is painted is kept.** Scrolling moves it. Only what is new is painted.
5. **Nothing changes, nothing is done.** No picture and no work for a page that rests, for a mouse that only passes over it, for a tab in the back, or for a minimized window. What changes costs as much as it is, not as much as the page (D-093, D-095).
6. **The window's thread does no slow work.** Lists, downloads, updates and the network have threads of their own. The disk is touched there only for small files that must be safe before it goes on, such as the sealed log and the settings.
7. **Exact time only while it is needed.** Windows is asked for a finer clock only while a timer of a page is due soon.
8. **What nobody sees goes.** Pictures that are far away, videos that stand still and old files leave the memory before it is full. They come back before the user is there (D-072). Of the pages that the user left, the last four stay ready (D-074). Of a long film, what was over 30 seconds ago goes (D-075). What is equal is kept once (D-096). Text in the network cache is packed, and surfaces of the graphics card go when it is quiet (D-097). A page that rests cleans up after its scripts (D-099).
9. **No speed for less protection.** The sandbox, the relay and the checks of each request stay as they are, also where they cost time.

**The limits.** `tests/smooth.ps1 -Browser <aegis.exe>` opens a real window on this computer, turns the wheel, and fails if one is broken. "Now" was measured on the author's computer: 165 pictures a second, NVIDIA RTX 4050.

| What | Limit | Now | Before D-067 |
|---|---|---|---|
| Scrolling a page that never ends, with photos and videos: 95 of 100 pictures come within | 2.5 pictures of the screen (15.2 ms) | 6 ms | - |
| The same: 99 of 100 | 4 pictures (24.2 ms) | 7 to 10 ms | - |
| Memory of all processes after it | 500 MB | 283 MB since D-075, 331 to 358 MB before | 601 MB in 0.18.0 |
| Scrolling while something moves on the page: 95 of 100 pictures come within | 2.5 pictures of the screen (15.2 ms) | 6 ms | 31 ms |
| The same: 99 of 100 | 4 pictures (24.2 ms) | 7 to 12 ms | 49 ms |
| Scrolling while scripts work 45 of every 100 ms: 95 of 100 | 2.5 pictures (15.2 ms) | 6 ms | 57 ms |
| The window's own work for a picture, 95 of 100 | 5 ms | 1 to 3 ms | 3 to 4 ms |
| Work of all processes for a page that rests | 1 % of one core | 0 % | 0 % |
| Pictures a second while the mouse passes over such a page | 5 | 1 | over 90 |
| Pictures a second in a minimized window whose page always moves | 1 | 0 to 1 | 165 |
| Work of all processes for such a window | 2 % of one core | 1 % | 66 % |
| Pause of the window when 20,000 visits are saved (unit test, not `smooth.ps1`) | a third of the time that saving takes | 3 ms of 146 | 147 ms |

It needs a screen and a window that nothing covers, so it cannot run on GitHub. **Run it before every release, and after every change to `src/window`, `vendor/servo-paint` or `vendor/servo-layout/display_list`.**
What GitHub can check is in the live tests: `busy_pages_go_on_scrolling`, `far_pictures_leave_the_memory`, `pages_change_while_they_scroll`, `opacity_changes_alone`, `far_parts_of_a_page_are_left_out`, `questions_about_one_place_are_quick`.

**What is slow and known**, in the order of what a user would notice most:

| Part | Why | Way out |
|---|---|---|
| Pages with much script take longer to open than in other browsers | One thread lays out the page and runs its scripts | Measure the popular sites one by one. Not begun |
| Each change of a page makes the tree of layers of the whole page again, 10 to 17 ms on a long YouTube page | Servo keeps nothing of the last one (D-095) | Only the part that has changed. Work on the engine, large |
| A page that moves something is laid out and painted again for each step | Servo has no movements that run in the painter alone. For `opacity` Aegis has them now (D-093), for `transform` not | The same way as for `opacity` |
| Films need about four times the processor time that Edge needs, and more in 4K | The graphics card decodes them (D-094), but pictures go through the memory of the processor (see "Step 3") | Keep them in the graphics card |

## Step 3: video that arrives in pieces
```mermaid
flowchart LR
  P[Script of the page] -- pieces of MP4 or WebM --> M[MediaSource and SourceBuffer<br>vendor/servo-script]
  M -- checked by the reader<br>vendor/aegis-pieces --> D[Decoders of Windows<br>src/decoder.rs, src/media.rs]
  D -- pictures, the next one<br>when the window took the last --> E[Video element]
  D -- finished sound --> S[src/speaker.rs<br>starter process]
```

Everything left of the speaker stays in the sandbox of the page, because the pieces come from the web.

| Part | What it does | Test |
|---|---|---|
| 1. Reader of pieces | Takes parts that end anywhere. Finds the settings of the decoder, and each picture with its time, length and whether it stands alone. Checks every size, and refuses instead of guessing | Unit tests with good, cut and wrong pieces |
| 2. Second kind of source in `src/media.rs` | Gives them to the decoder. Waits when the next one is not there yet. After a jump it starts at the last picture that stands alone. The clock, the sound and the drawing stay as they are | A film in pieces plays, jumps, waits and changes its size |
| 3. The web feature | `MediaSource`, `SourceBuffer`, `SourceBufferList`: open, append, remove, `buffered`, end. Says yes only to what Windows has a decoder for: H.264, AV1, AAC and, with the decoder of the computer's maker, Dolby Digital in MP4, VP9 in both | A page on this computer plays a film with it |
| 4. Limits | At most 150 MB for pictures and 12 MB for sound in each element. A full buffer is reported as the standard says, so that the page removes what is over | A page that never stops appending |
| 5. Real sites | YouTube: play, jump, quality, full screen, the next video. Then Twitch and news sites | By hand |

The names of web features are declared in `servo-script-bindings`, so that library (2.8 MB) is a changed copy in `vendor/`.
Not planned: films behind copy protection, which need a closed module. Not there yet: Opus, HDR, Dolby Atmos, and pictures that stay in the
graphics card on their way to the window, which 4K screens need for 60 a second.

## Step 1: what a page can learn about the computer

A site that asks enough questions can tell one computer from all others without cookies. The answer to each question is now
one of three kinds:

| Question | Standard, Guarded, Banking | Research (Tor) |
|---|---|---|
| Number of processors | Always 4 | Always 4 |
| Screen and window size | Size of the page | Size of the page |
| Installed fonts | Those that every Windows 11 has | The same |
| Picture drawn on a canvas | Lowest bits replaced where it is not flat, differently for each site and each window | The same |
| Clock | Steps of 0.1 milliseconds | The same |
| Pictures a second of the screen | Real, so that pages move smoothly (D-067) | Always 60 |
| Time zone | Real, because calendars and shops need it | UTC |
| Language | Real | English (US) |
| Graphics card, sound hardware, battery, sensors | No such feature | No such feature |
| Cameras | One without a name, whether there is one or not, until the user says yes (D-092) | No such feature |
| Browser and system | Real: Servo is rare | Real |

**What stays visible:** that it is Aegis, the size and zoom of the page, and small differences in how text is measured. Aegis has few users,
so it cannot hide in a crowd. The aim is that two sites cannot easily agree that they saw the same person, not that nobody can.
