**Nobody outside the project has reviewed its security yet.** Do not use it for real banking or
hostile pages until then.

**New in 0.27.2:**

- **Logos and icons from files of their own appear.** Many sites keep all their icons in one file. Aegis left them empty.
- **Scripts can move parts of a page** with the browser's own animations (`Element.animate`). Rows of pictures and menus that need them stood still. In a tab that you do not see they rest, and when their part has left the page.
- **Sites hear if you want less motion.** If you turn off "Animations" in the settings, or in Windows, pages can leave theirs out. Research (Tor) never tells them.
- **New lists** against ads and trackers.

**New in 0.27.1:**

- **The sidebar opens smoothly.** The page gets its new width while everything moves. Before, its right side jumped when the sidebar was open already.
- **A newer SQLite,** the small database inside Aegis. Older ones could hand out parts of the memory if somebody had prepared their files (CVE-2026-119375). For that, somebody would have needed to write into your Aegis folder first.
- **Arrows and slanted shapes are drawn.** Sites cut them out of a box, and Aegis showed the whole box, as on IMDb.
- **Small repairs for scripts of sites.** X no longer runs into the same error again and again, and some elements no longer say that their size is 0.
- **New lists** against ads and trackers.

**New in 0.27.0:**

- **Long pages scroll better.** What is far away costs nothing any more. On a film page of YouTube, more pictures arrive while you scroll (about 86 a second instead of 74 on our computer), and the longest pauses are mostly shorter.
- **Films need less of the processor.** The graphics card decodes them if it can, and Aegis no longer draws the whole page again for each picture. A film in Full HD with 60 pictures a second took half of what it took before. Other browsers still need less.
- **Pages that you neither see nor hear save energy.** After two seconds, Windows runs them in its "Efficiency mode".
- **Less memory on large pages.** About a tenth less for all of Aegis on a long YouTube page. Much of the rest is what the page itself keeps.
- **Emojis have their colors.** They were black and white everywhere. Fonts of emojis that a page brings itself still are.
- **Icons keep their shape.** The sign "verified" on YouTube was an oval, and so was every drawing in a box of another shape.
- **A page that you leave alone tidies up.** After some seconds it gives back what it no longer needs, about 55 MB on a page of YouTube after scrolling.
- **The camera was tried with a real one,** and it works. Only one so far, so please tell us if yours does not.
- **New lists** against ads and trackers.

**New in 0.26.0:**

- **The camera, for photos and QR codes.** A page has to ask, and then Aegis asks you. The camera is on only while you see that page, and the sign "Camera is on" in the toolbar shows it and turns it off. It goes off by itself in another tab
  and in a minimized window. Standard can remember your yes for a site, Guarded asks each time, and Banking and Research (Tor) never allow it. There is no microphone and there are no video calls yet.
  It was tested with a made-up camera and with a film, not yet with a real one. Please tell us if yours does not work.
- **A new settings page.** Larger letters, more room, and thin lines instead of boxes.
- **Touchpads work as they should.** A page moves as far as in other browsers, does not slip to the side, and gets larger when two fingers move apart.
- **Tabs that you do not use rest.** After an hour they give their memory back, and load again when you open them. A tab stays awake if something would be lost, such as typed text or a playing film, and if it is pinned.
  "Rest tabs that you do not use" in the settings changes the time or turns it off.
- **"What this preset protects" tells more:** whom Aegis contacts by itself, where words from the address bar go, and who can use the camera. Research (Tor) no longer uses experiments of the engine.
- **New lists** against ads and trackers.

**New in 0.25.0:**

- **A new look, "One light".** The window is black, and one light marks what is in front: it lies on the edge of the page below the front tab, on the field of the start page, and runs below the toolbar while a page loads.
  Its color says what kind of window this is: blue in Guarded, green in Banking, violet in Research, and there it goes around the whole page. Everybody gets this look once, unless you chose other colors before. It is black even
  if Windows is light. "Theme" and "Look" in the settings change that, and the looks of before are there as "Ash" and "Classic".
- **Tabs above or beside the page.** They lie above it as before. In the settings, under "Appearance", you can put them beside it, with names or with icons only.
- **Small pictures of your last two sites** on the start page. They stay in the memory of the graphics card and are never saved. Banking, Research (Tor) and disposable windows make none, and none are made if you turn off "Last visited".
- **The shield in the toolbar** shows how much was blocked on a page. Its panel has switches for ads and for cookies of other sites.
- **A calmer toolbar.** The address stands in the middle, without `https://`, because the lock says it. If the name of a site is too long, you see its end, which tells whose it is. Copying the address and "read later" are in the menus,
  the home button is off at first, and the button for downloads comes with the first download.
- **A minimized window rests.** It hardly needs the processor now.
- **New lists** against ads and trackers.

**New in 0.24.0:**

- **Aegis looks for updates by itself, shortly after it opens.** GitHub then sees your IP address and when you use Aegis. This is new and starts on, also if you had Aegis before. A message says so the first time.
  You can turn it off in the settings, under "About". Tor and disposable windows never do it by themselves. Nothing is installed unless you say so.
- **A quieter start page.** The greeting and the search field are a little above the middle. Below them are the last two sites, with their short names. You can turn the list of bookmarks on again in the settings.
- **You type in the large field itself,** with suggestions right below it. Before, a click there led to the address bar.
- **One small menu instead of four buttons** opens a Guarded, Banking or Research (Tor) window. Each has a sign of its own.
- **Smoother movements** in the sidebar, settings, menus and tabs. The page moves together with the sidebar. "Animations" in the settings turns them off.
- **No white screen when the sidebar opens or closes,** and no white area beside a dark page when you make the window larger.

**New in 0.23.1:**

- **A new logo.** Two plates lean together to an A, which is a shield, too, and protect what is below them. In the window it has the colors of the theme and accent that you chose.
- **Clearer small icons** in the taskbar and the Start menu, drawn for each size of Windows.

**New in 0.23.0:**

- **A new, calmer look.** Tabs, toolbar and sidebar are one frame in warm grays, and the page lies in it as a card. The start page has a greeting, one large search field, and small buttons for the presets.
  In Banking, Research and named Cells the color of the window goes around the whole page. Whoever chose colors keeps them; the look "Classic" in the settings brings the old ones back.
- **Glass.** Menus, lists, panels and messages show a blurred part of the page behind them. Text on them stays readable above any page. Settings, Appearance, "Transparency" switches it off.
- **Shorter, plainer texts** in menus, settings and messages.
- **The list of commands fits into small windows.** Its left part was cut off there.

**New in 0.22.2:**

- **Large pages need less of your processor.** Aegis did some work again and again that is needed only once. On a test page of our own that is built like YouTube, the page needs about a quarter less processor time.
  On YouTube itself the gain is smaller and differs from visit to visit.
- **Aegis uses the newer memory manager of Windows.** Large pages are built about 10 % faster, and it is harder to attack.

- **Signs of Link Guard stay.** If a frame of the old page loaded while the next page was on its way, what Aegis had noted about the link was lost. In rare cases the ad blocker also used the rules of the old page for the first part of the next one.

**New in 0.22.1:**

- **Aegis no longer slows down the longer you use it.** When a page was closed while it was still sending something, as YouTube often does, Aegis kept one processor core busy until you closed it. After a few such pages, films stuttered and pages loaded slowly.
- **You stay signed in after a crash.** Cookies are saved a few seconds after they change. Before, Aegis saved them only when it closed in good order. With "forget on close" nothing is saved this way.
- **Films have more pictures ready in advance,** and the page no longer waits while one is shown.
- **Less waiting for the network:** if one address of a server does not answer, Aegis tries the next one after a quarter of a second, and notices connections that died while the computer slept.
- **Some pictures are no longer loaded twice.**
- **Known:** some films on YouTube start only after about five seconds. YouTube itself waits then, probably because of the ad blocker.

**New in 0.22.0:**

- **Fewer ads that you can see.** The places of ads are hidden as soon as a page starts, and as long as you read it. Before, Aegis waited for the whole page and stopped after eight seconds. It also follows about 300 more rules,
  such as "hide this box if it says Sponsored", and hides some messages that ask you to turn off the ad blocker.
- **Ads inside YouTube's films are taken out** before the player sees them. YouTube can change how it sends them at any time, and then they can come back. If you allow ads on youtube.com, nothing is taken out.
- **Pictures are there before you reach them,** about three screens in advance. On a YouTube channel, 24 of the next 24 were loaded in our test, and none before.
- **Pictures far below wait until you come near,** if the site allows it. On Reddit, Aegis loaded all of them at once before.
- **Dolby Digital and Dolby Digital Plus sound plays** if the maker of your computer has added the decoder of Dolby. This is not Dolby Atmos.
- **Less work for the processor when films play:** a picture in 4K gets its colors about four times faster on processors since about 2013.
- Newer lists of ads and trackers.

**New in 0.21.0:**

- **Sites cannot reach your router, your printer or programs on your computer** until you allow it. Aegis asks once for each site, and the settings list the sites you allowed. A link can still open such a
  device in the tab, as in other browsers.
- **Less memory while films play.** YouTube in Full HD took about 640 MB for its page in our test, and takes about 500 MB now. A long film no longer takes more the longer it plays.
  If you jump back more than 30 seconds, that part is loaded again.
- **Updates close Aegis for you.** You agree once, all windows close, and the same windows come back with their tabs. This works from this version on: when you update to 0.21.0 itself, the Setup Wizard
  may ask you to click "Close Aegis".
- **Far fewer connections.** The front page of BBC needed 407 in our test, and needs 33 now. Aegis also remembers for up to ten minutes where a name leads.
- **More risky downloads carry a warning,** such as Office files with macros, `.reg` and `.vhdx`.
- **Windows protects the processes of pages more** against faults in the engine.
- **Pages, panels and lists arrive softly** instead of jumping. "Animations" in the settings turns that off.
- **Some sites that stopped with an error work now,** because Aegis knows `requestIdleCallback`.
- Newer lists of ads and trackers.

**New in 0.20.0:**

- **Less memory when you go from site to site.** Aegis kept up to 20 pages that you had left alive in each tab. Now it keeps the last four of all tabs, so going back to them is still instant.
  An older page is loaded again when you go back to it, and starts at its top. Pages in which you typed something, and answers to forms, are not given up so early.
  In our test, 16 sites one after another in one tab took 820 MB before, and 380 MB now.
- **Less memory for each tab:** a new tab no longer keeps an empty page behind it. Ten small pages in ten tabs took 500 MB before, and 350 MB now.
- **A new Setup Wizard** for installing, updating and removing Aegis. It can make icons in the Start menu and on the desktop. If you already have Aegis and want the icon on the desktop,
  open the new `aegis-setup.exe` once.
- **Releases are no longer called "preview".** What it stood for is still true: nobody outside the project has reviewed the security yet.
- Newer lists of ads and trackers.

**New in 0.19.0:**

- **Long scrolling is smoother and needs much less memory.** After 42 seconds of Reddit, 0.18.0 took 9.1 GB in our test, and 0.19.0 takes 1.7 GB. Pictures that are far away leave the
  memory, and videos that stand still give back what they took. Whoever scrolls back very fast can see a blurred picture for a moment.
- **The page follows the wheel at once.** Each movement came one picture late before, and some were left out. On YouTube, 99 of 100 now come within 7 ms in our test.
- **YouTube Shorts go on.** They stopped after a few with "You're offline".
- **A page that fails no longer takes the whole browser with it.** Aegis now tells you that the page stopped working.
- **Fewer short stops after the start,** from the second start on. For this, Aegis keeps small programs for your graphics card in its folder. They say nothing about the pages you visit.
- **Long pages of Wikipedia** can no longer be moved sideways without reason.
- Newer lists of ads and trackers.

**New in 0.18.0:**

- **Text and cards in columns,** as in a newspaper. 7 of 27 sites we looked at ask for this. Long lists on Wikipedia now stand side by side.
- **A page no longer freezes** when it has vertical text in some kinds of rows. 0.16.0 and 0.17.0 had this fault. It stopped the page, not the browser.
- **Lists can be scrolled exactly to their end** after a page has changed them.
- The experiment "CSS columns" in the settings is gone, because columns are always on.
- Still open: some long pages of Wikipedia can be moved sideways although nothing is there.
- Newer lists of ads and trackers.

**New in 0.17.0:**

- **Sites can fit a part of a page to the space it has** ("container queries"). 12 of 27 sites we looked at ask for this, for example Reddit, Microsoft and Amazon.
- **Text no longer stands on a picture on microsoft.com.** Other sites that turn the order of a row around gain from this, too.
- **Old pages:** short ones no longer get a scroll bar with nothing to scroll, and their tables no longer have extra space above and below the text.
- **Large pages with many hidden parts answer their own scripts faster,** for example the New York Times.
- Text in a table stays in its place when the page changes it.
- Newer lists of ads and trackers.

**New in 0.16.0:**

- **Scroll bars,** for pages and for lists in them, such as a mix on YouTube. With up and down buttons, and a part that you can hold and move. They lie on the
  edge of the page and can cover a little of it.
- **Smoother:** pages move in step with your screen, and scrolling no longer waits for the scripts of a page. In our test, a busy page showed about 150 new
  pictures a second instead of 34, on a screen that can show 165. Moving pages need more battery on such screens. Pages with much script still open slowly.
- **Fewer parts in the wrong place,** for example on NDTV, Microsoft, Myntra, Instagram and Reddit, and icons that were missing.
- **Vertical text.** Some of its finer rules are not there yet.
- **A minimized window rests,** and saving a long history no longer stops the window for a moment.
- Sites can now count how many pictures a second your screen shows, as in other browsers. In Research (Tor) they always see 60.
- Newer lists of ads and trackers.

**New in 0.15.0:**

- **Light or dark as Windows:** the window and the pages now follow the app mode of Windows. A window that was dark becomes light if your
  Windows is light. Settings, Appearance has a choice for each: "Theme" and "Theme of pages".
- Only pages that offer dark colors change. Google's front page stays light. Sites can see whether you use dark, except in Research (Tor), where pages stay
  light unless you choose dark.
- **No more black squares instead of icons,** for example on Wikipedia and MDN.
- Newer lists of ads and trackers.

**New in 0.14.0:**

- **Icons have their right colors,** for example on GitHub, Facebook and Twitch. Many were black, or not visible at all.
- **Long titles and names end with "…"** instead of in the middle of a letter, and texts stop after as many lines as the site
  wants, for example on GitHub, Reddit and DuckDuckGo.
- Some icons are still black squares, for example on Wikipedia.
- Newer lists of ads and trackers.

**New in 0.13.0:**

- **Aegis also starts without a driver for the graphics card,** for example in virtual machines. It then draws with the
  processor, which is slower. Its window was not tried on such a computer yet, only on one whose card it was not allowed to use.
- **One Aegis for everybody:** it now draws with Windows' own Direct3D on every computer, through ANGLE, which Firefox uses too.
- **Films need less memory:** in our test, a film in 4K took about 350 MB instead of 480.
- While another window is in front, films sometimes still lose some of their pictures.

**New in 0.12.0:**

- **YouTube plays, up to 4K at 60 pictures a second.** Choose the quality in YouTube's own menu. Above 1080p Windows needs its
  VP9 or AV1 decoder from the Microsoft Store, which most computers already have.
- **Clearer sound:** several sounds together no longer crackle, and voices keep their pitch at another speed.
- **Surround sound** goes to 5.1 and 7.1 speakers, if Windows is set up for them. Dolby Digital sound plays where Windows has
  the decoder. This is not Dolby Atmos.
- **Films run smoothly:** 60 pictures a second instead of 30. If a computer is too slow for a size, sites offer a smaller one.
- **Full screen works from every window:** all buttons and menus of a page are there, and pictures of the screen are no longer black.
- **Icons that a page changes are drawn again,** for example play and pause.
- Without a driver for the graphics card, Aegis cannot start. It now says so, and where to get one.
- Films with copy protection, such as Netflix, still do not play.

**New in 0.11.0:**

- **Pages learn less about your computer:** always the same number of processors, screen and fonts, and canvas pictures that
  differ for each site. Research (Tor) no longer shows your time zone and language.
- **New block lists without a new Aegis:** Settings, Privacy, "Get new ones". They come from easylist.to, which then sees your IP
  address. A switch asks every four days. It is off at first.
- **Each site has its own cache,** so no site can find out which others you visited.
- **Screen readers can read the window of Aegis.** They cannot read the pages in it yet.
- **Lists in pages open with one click,** every time.

**New in 0.10.0:**

- **The gaps that blocked ads leave are hidden.** They stay on sites where you allow ads.
- **Lists in pages open at their field,** and questions of Aegis float over the page instead of pushing it down.
- **Aegis remembers the zoom of each site,** and forgets it when you clear the data of sites.
- **Save a picture of the page** with Ctrl+Shift+S or a right click.
- **Right-click the address bar** to copy the address, paste, or paste and go.
- **Sites that need cryptography work better,** for example LinkedIn's sign-in page.
- A page that stops working says so, with a button to load it again.

**New in 0.9.0:**

- **A new look:** calm, matte colors in five palettes, dark and light, with short movements that you can turn off.
- **A sidebar** with bookmarks, reading list, history, downloads and closed tabs, and a searchable list of all tabs.
- **Your own start page:** shortcuts, a picture, a clock, and a switch for each part.
- **Bookmark folders**, history by site, and downloads that can be opened, tried again and filtered.
- **Settings in 16 groups** with search, among them fonts, text size, cache and what happens when a window closes.
- **Developer tools** show answers, elements and the source of a page.

**New in 0.8.0:**

- **Sound and video play** on sites that use ordinary files: MP4, MP3, AAC, WAV and FLAC.
- No page makes a sound before you click or type in it.
- Sliders inside web components can be moved, and some pages no longer close by themselves.
- **YouTube videos still do not play.** YouTube needs a feature that is the next step.

**New in 0.7.1:**

- YouTube, GitHub, Reddit and other sites no longer stay empty. YouTube shows its search results and icons.
- Many pages look more like they should, with newer layout features.

**New in 0.7.0:**

- Aegis blocks ads and trackers, in every window. It uses EasyList and EasyPrivacy, by the
  [EasyList authors](https://easylist.to/), which are part of the program.
- The address bar shows how many were blocked. Click there to see which, or to allow them on a site
  where something is missing.
- Some ads still get through.

Aegis is made by Kavryn and was created by Ishan Munday.

To install, download `aegis-setup.exe` and open it. You need 64-bit Windows 11. Windows 10 may
work, but was not tried.

- **Windows will warn you** that it does not know the publisher, because the project has no code
  signing certificate. "More info" and "Run anyway" go on. Do this only with a file from this page.
- It installs for your Windows account only and needs no administrator rights. You can remove it
  under Settings, Apps, Installed apps.
- Aegis looks for updates shortly after it opens. GitHub then sees your IP address. You can turn
  this off in the settings, under "About". It checks the project's signature before it uses one.
- The licenses of Aegis and all libraries are in `LICENSES.txt`, beside the program.

What it protects, and what it does not:
[docs/WINDOWS_PORT.md](https://github.com/Sharingan001/Aegis-browser/blob/main/docs/WINDOWS_PORT.md).
Report security problems
[privately](https://github.com/Sharingan001/Aegis-browser/security/advisories/new).
