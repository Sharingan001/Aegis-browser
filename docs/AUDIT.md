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
