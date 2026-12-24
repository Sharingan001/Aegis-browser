**A preview. Do not use it for real banking or hostile pages yet:** nobody outside the project
has reviewed its security.

**New in 0.5.0:**

- Cookies stay with their site. Trackers and other sites inside a page get no cookies and no storage.
- Sites get fewer cookies when another site sends you there (`SameSite`).
- Some sign-in and payment fields inside other sites may stop working. If so, add the site under
  Settings, Privacy and security, "Sites where other sites may use cookies", and reload it.

Aegis is made by Kavryn and was created by Ishan Munday.

To install, download `aegis-setup.exe` and open it. You need 64-bit Windows 11. Windows 10 may
work, but was not tried.

- **Windows will warn you** that it does not know the publisher, because the project has no code
  signing certificate. "More info" and "Run anyway" go on. Do this only with a file from this page.
- It installs for your Windows account only and needs no administrator rights. You can remove it
  under Settings, Apps, Installed apps.
- Aegis looks for updates only when you ask it to: open the menu and choose "Check for
  Updates". It checks the project's signature before it uses one.
- The licenses of Aegis and all libraries are in `LICENSES.txt`, beside the program.

What it protects, and what it does not:
[docs/WINDOWS_PORT.md](https://github.com/Sharingan001/Aegis-browser/blob/main/docs/WINDOWS_PORT.md).
Report security problems
[privately](https://github.com/Sharingan001/Aegis-browser/security/advisories/new).
