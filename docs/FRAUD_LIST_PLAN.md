# Plan: a list of known fraud, checked on this computer

State: **stopped on 2026-12-23 after step 1 (D-037). Nothing is built.** It covers stage 3 of Part 7 ("Local
reputation"). Reason: Link Guard's own rules stop 0.1% of recent phishing (D-036).

**Goal:** a page on the list is stopped before it is requested, and nobody learns which pages
you open.

## Sources

| Source | Terms | Size, updates | Use |
|---|---|---|---|
| Phishing.Database, active domains | MIT for the repository | 10.8 MB (about 3.5 MB compressed), worldwide | Candidate |
| CERT Polska warning list | Any use, also commercial; no attribution needed. Passing it on is not mentioned | 2.8 MB, every few minutes, names stay 6 months, aimed at Poland | Candidate |
| PhishTank | Commercial use allowed; own key recommended; passing on not stated | Hourly | Only if the first two are too weak |
| Google Safe Browsing | Not for commercial use without an agreement; prescribed notices | Asks Google about each possible match | Plan B, see below |
| OpenPhish | Personal use only, no passing on | | No |
| JPCERT/CC | No license stated | Monthly | For measuring only |

**Warning sign:** the active list of Phishing.Database was 10,755 KB on 30 June, 10,757 KB on
23 August and 10,790 KB on 23 December. It may contain few new cases. So step 1 comes first.

## Step 1: measure before building

A list always knows the cases it was made from. A fair test uses an old copy and later cases:

1. Phishing.Database as it was on 23 August 2026 (its Git history has it), against the JPCERT/CC
   addresses reported after that day.
2. The same for CERT Polska, if its data says when each name was added. Otherwise only its
   overlap can be shown, which looks better than it is.
3. False alarms: both of today's lists against the 166,958 real site names, the famous names and
   the free hosting services.

**Build only if** the lists together stop at least 10% of the later cases, and at most 10 real
sites after the exceptions below. Otherwise stop here and decide about plan B.

Limit: JPCERT/CC is mostly about Japan, so the result can be too low for other countries.

**Result (2026-12-23): both limits were missed by far, so steps 2 to 4 are not built.**

| List | Names | Of 4,894 addresses reported after 23 August | Of 166,958 real sites, blocked |
|---|---|---|---|
| Phishing.Database, 23 August | 391,576 | 19 (0.4%), none of them useful | 49 |
| Phishing.Database, today | 393,238 | the same 19 | 48 |
| CERT Polska, today | 130,240 | 0 | 2 |

- All 19 hits come from entries for Amazon's storage service as a whole, which honest sites use
  too. Without them, nothing was found.
- Phishing.Database got only 1,696 new names in four months. Its false alarms include
  `gravatar.com`, `sites.google.com` and `mercadolibre.com.ar`.
- CERT Polska's list looks fresh and careful, but it is made for Poland. It was not tested on
  Polish cases.
- The cases are mostly about Japan. A test with cases from other countries could look better.

## Step 2: the list in Link Guard

- New file `src/fraudlist.rs`. Each name is kept as the first 8 bytes of its SHA-256 in one
  sorted list. Half a million names need about 4 MB. No new library.
- `check_address` gets the list. It looks up the host and each parent down to the site. A match
  is the new rule `list.known-fraud` with 10 points, so it blocks and names the source.
- It then works everywhere Link Guard already does: typed, clicked, redirected, new tabs and
  hand-overs, before the name is looked up.
- **Never listed, whatever a source says:** public endings (`co.uk`), the free hosting services
  themselves, and the official sites of famous names. Pages below a hosting service can be.
- "Never raise or caution here" does not cover it. Going on takes the extra step, as for any block.

## Step 3: getting updates

- Aegis fetches the lists itself, straight from the publishers, over HTTPS and encrypted DNS
  (the existing `Fetch` and relay). No server of ours, and no list is passed on by us.
- Once a day, and only if the file changed (`ETag`). Standard, Guarded and Banking share one copy.
- **Tor windows never fetch.** They read the copy that is there.
- A new file replaces the old one only when it is complete, below 64 MB, readable, and not less
  than half the size of the last one. Otherwise the old one stays.
- Without a list, or with one older than 7 days, pages still open and Link Guard's rules still
  apply. "Warning Signs and Trust Ledger" shows the age of the list and any problem.

**What leaves the computer:** the publishers see your internet address and that Aegis fetched the
list, never which sites you open.

**Difference from the design:** Part 15 asks for signed lists. These sources do not sign, so this
relies on HTTPS. A forged list could block honest sites or leave out bad ones; it cannot open or
run anything. A signed copy made by the project is possible in phase 7, when there is a signing key.

## Step 4: proof

- Unit tests: matching, parents, the exceptions, broken and shrunken files, age.
- Running engine, with a list server on this computer: a listed page is never requested, also
  after a redirect; a Tor window does not fetch; a bad update keeps the old list.
- The measurement again, and the false alarm limit (10) as a test.
- Documents: WINDOWS_PORT.md, VERIFY.md, LICENSES_AND_TRADEMARKS.md, and a decision.

## Plan B: Google Safe Browsing

Probably finds more, but this was not measured. It needs a key from Google, prescribed notices,
and is not free for commercial use. On a possible match it sends part of a hash to Google. The
design allows that only as an opt-in, with a clear text about what is sent.

## Decisions for the owner

1. The downloads for step 1.
2. Fetching: ask once at first start (recommended, because CLAUDE.md rule 7 wants it opt-in), or
   on from the start with a switch.
3. Whether Aegis may ever be sold. That rules plan B in or out.

## Not planned

Whole addresses instead of names (a listed page on an honest, hacked site is missed), malware
lists, updates every few minutes, own lists added by the user, and reporting pages to anyone.
