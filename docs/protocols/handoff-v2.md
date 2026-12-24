# Hand-off protocol, version 2

How one Aegis window asks another to open an address. Code: `src/handoff.rs`.
Version 1 used an inherited Linux socket and is gone.

## Rules

A page moves only to another Cell of the same preset, or to a preset or Cell with a higher
surface level (S1 < S2 < S3 < S4), and never to Banking. Banking does not listen at all. The address must be `http` or `https`, without
a user name or password, and must not name this computer, a private network, a
documentation or test range, or an onion service. Both ends apply these rules; the
receiver does not rely on the sender. The receiver also refuses any address that is not
in the standard form the URL library writes.

A link that the user opens in another program has rules of its own (D-049). Windows then
runs `aegis link <address>`, which uses this pipe with `link` in place of the sender's
name. Only the main Standard window takes it. The address must be `http` or `https`,
without a user name or password, and no onion service. Local addresses are allowed, because
no page chose them. `about:blank` asks for a new tab: Aegis was started while its window
was open.

A name that a name server resolves to a private address is not noticed.

## Transport

- A named pipe, `\\.\pipe\aegis-handoff-<id>`, where the id comes from the profile folder.
- Only the same Windows user can open it, and not over the network. The first pipe with
  the name must be ours, or the window reports that it cannot receive.
- Both ends check that the other process runs from the same program file.

A program that runs as the same user and can inject code into Aegis can still use the
pipe. It could also read the profile directly, so this gives it nothing new.

## Messages

Four bytes with the length (big endian, 1 to 65536), then that much JSON with `"v": 2`.
Unknown fields, types or versions close the connection without an answer.

| Type | From | Fields |
|---|---|---|
| `open` | Sender | `from` and `to` (`standard`, `standard+Work` or `standard~` and 16 digits; `from` can also be `link`), `url` |
| `accepted` | Receiver | none |
| `refused` | Receiver | `reason` |

One connection carries one request and one answer.

## Order

1. The sender writes `handoff-started` to its audit log. If that fails, nothing is sent.
2. The receiver writes `handoff-received` to its own log. If that fails, it refuses.
3. The receiver answers `accepted`, then opens the page in a new tab.
4. The sender records `handoff-accepted`, `-refused`, `-not-sent`, or `-unknown` when the
   address went out but no answer came back.

The receiver gives up after 5 seconds and the sender after 10, so a page that was
reported as refused does not open later.
