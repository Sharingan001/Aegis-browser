# Aegis Browser — Security Policy

## Reporting a vulnerability

**Do not file a public GitHub issue for security vulnerabilities.**

Report it privately on GitHub:
https://github.com/Sharingan001/Aegis-browser/security/advisories/new

Include:
- A description of the vulnerability and the component affected
- Steps to reproduce or a proof-of-concept (against your own test environment only)
- The potential impact and affected versions
- Whether you would like to be credited in the advisory

## Response targets

| Timeframe | Target |
|---|---|
| Acknowledgement | Within 5 business days |
| Initial assessment | Within 10 business days |
| Coordinated disclosure | Agreed with reporter; default 90 days |

## Scope

In scope: the Aegis browser codebase, configuration, and built-in modules.
Out of scope: the Servo engine itself (report those to the Servo project,
https://github.com/servo/servo/security).

## Upstream security releases

Aegis is pinned to one Servo version, given in `Cargo.toml`. A new version is adopted
after every check in `docs/VERIFY.md` passes against it. Security updates are new releases; only the newest
one is supported. In Aegis, "Check for Updates" finds them.

## Limits

Aegis is not a product of the Servo project, Mozilla or the Tor Project. Do not report
Aegis issues to them.
