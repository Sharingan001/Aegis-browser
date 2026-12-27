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
| 10 | Some sites look wrong or do not work | Case by case, with patches as before. `mask-image`, columns and `:has()` need work on Servo's layout | Goes on |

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
| 3. The web feature | `MediaSource`, `SourceBuffer`, `SourceBufferList`: open, append, remove, `buffered`, end. Says yes only to what Windows has a decoder for: H.264, AV1, AAC and Dolby Digital in MP4, VP9 in both | A page on this computer plays a film with it |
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
| Time zone | Real, because calendars and shops need it | UTC |
| Language | Real | English (US) |
| Graphics card, sound hardware, battery, sensors, cameras | No such feature | No such feature |
| Browser and system | Real: Servo is rare | Real |

**What stays visible:** that it is Aegis, the size and zoom of the page, and small differences in how text is measured. Aegis has few users,
so it cannot hide in a crowd. The aim is that two sites cannot easily agree that they saw the same person, not that nobody can.
