# Dashboard from a phone

A design, not a change. Nothing here is turned on, and nothing in the tree opens a listener, edits a firewall or touches
`servers.toml`. The commands below are for you to try; the ones that were not run are marked.

## What is bound today

- The REST face and the dashboard share one listener: `[rest] listen`, default `127.0.0.1:9191`. If the port is taken the
  next nine are tried; the port that won is in `rest.json` in the state dir.
- The code refuses any other host: `rest.rs` prints `REST only binds to loopback` and starts nothing for
  `0.0.0.0:9191` or a LAN address. So "just bind it wider" is not a config line; it is a code change and a decision.
- Guards on every request: the `Host` header must be exactly `127.0.0.1:<port>` or `localhost:<port>`, and a request
  with an `Origin` must have `Origin == http://<Host>`. Both stop DNS rebinding and other web pages.
- Every `/v1` route needs the token (`x-mxp-token` header; `?token=` is refused since the dashboard session change) or the
  dashboard's session cookie. The token is 16 random bytes, new at every daemon start, and `rest.json` is `0600`. The
  cookie is a separate random value, see "What the dashboard session means off loopback".

## What the dashboard session means off loopback

Since the dashboard session change (README, "Dashboard access") the page no longer contains the token. `GET /` needs no
credential and starts a session: an HttpOnly, SameSite=Strict cookie (128 random bits, 12 h, in daemon memory only) and a
CSRF value in the page. Writes need that CSRF value in `x-mxp-csrf` and an `Origin` equal to the Host.

What it fixes: a copy of the page (a saved file, a proxy log, a cache entry) holds no long-lived credential, and a web page of another site or a rebinding name can neither read the cookie nor make a
write. The Host and Origin checks are unchanged.

Measured with the 8 tests in `rest.rs` over a real socket (not with a phone or a browser):

| Request | Answer |
|---|---|
| `GET /` with Host `127.0.0.1:<port>` | 200, no token in the body, one `Set-Cookie` with HttpOnly, SameSite=Strict, Path=/, Max-Age=43200 |
| same, Host `evil.example`, `127.0.0.1:1` or `127.0.0.1` | 403 |
| `GET /v1/status` with the cookie / without / with an unknown cookie | 200 / 401 / 401 |
| `POST` with the cookie, no CSRF header / wrong value / another session's value / no Origin / foreign Origin | 403 each |
| `POST` with the cookie, own CSRF value, own Origin | passes the guard |
| `x-mxp-token` header (gateway) on a read and on a write, no Origin, no CSRF | passes the guard |
| `?token=` in the URL | 401 |

Consequences:

1. Anyone who can load `/` with a loopback-looking Host still gets a working session and can call any tool, as before.
   The difference is what leaks: a session (12 h, dies at a daemon restart) instead of the token. The token also opened
   the `token.server` form used by trusted children; a session cannot.
2. A session is the whole dashboard API, not a read-only view: `POST /v1/call` runs any tool of any server, so it can run
   `codemode.run` and `change` with `confirm=true` (push, rewrite), and the stop route stops servers.
3. So every route to a phone still needs its own authentication that is not the session: an SSH key, a WireGuard peer, a
   tailnet identity, or basic auth or a client certificate in a proxy. The cookie is a CSRF and rebinding guard, not a login.
4. Revocation: a daemon restart drops every session and makes a new token. There is no per-session revoke yet.

## The Host rule decides which options work

- A forward that keeps the port (phone `127.0.0.1:9191` to PC `127.0.0.1:9191`) passes: the Host the phone's browser
  sends is `127.0.0.1:9191`.
- A forward on another port, a LAN address, a tailnet name or a TLS front end fails with 403, because Host or Origin no
  longer match. Those need a proxy that rewrites `Host` and `Origin`, and that proxy then holds the keys.

## Options

| Option | Cost | Works with the code as is | Auth that keeps strangers out | Verdict |
|---|---|---|---|---|
| A. SSH port forward from the phone | free (an SSH app; sshd on the PC) | yes | SSH key | recommended |
| B. `tailscale serve` | free personal plan, check current limits | no, needs a Host rewrite | tailnet identity and ACL | second choice |
| C. WireGuard | free, you run the keys and one open UDP port | no (it carries packets, nothing listens on its address) | the peer key | transport only, combine with A |
| D. Reverse proxy with TLS on the internet | a domain, about the price of one a year, plus an open 443 | no, needs a Host rewrite | basic auth or client certificate | not recommended |

### A. SSH port forward (recommended)

No change to the daemon. The phone opens an SSH session whose only job is to carry `127.0.0.1:9191` over.

On the PC: sshd running, key login only (`PasswordAuthentication no`). On the phone, an SSH client with local forwarding:
Termux (`pkg install openssh`), Termius, ConnectBot or Blink. Put the phone's public key in `~/.ssh/authorized_keys` and
restrict it to the one forward so a stolen key cannot get a shell:

```
restrict,port-forwarding,permitopen="127.0.0.1:9191" ssh-ed25519 AAAA... phone
```

On the phone (Termux), keep the same port on both sides because of the Host rule:

```
ssh -N -L 9191:127.0.0.1:9191 USER@PC_HOST
```

Then open `http://127.0.0.1:9191/` in the phone browser. Loopback counts as a secure context, so no certificate is needed.
Deep link to the git tab: `http://127.0.0.1:9191/#w-gitforge//absolute/path/to/repo|status`.

If `9191` was busy when the daemon started, read the real port from `rest.json` in the state dir and use it on both sides.

Away from home the PC must be reachable by SSH: same Wi-Fi works with no setup; otherwise reach it over option C or a free
Tailscale address, and keep sshd listening only there.

Not run: this needs a phone. The Host and Origin behavior it relies on is in the table above.

Risks: a phone that is unlocked and has the forward up lets any app on the phone reach `127.0.0.1:9191`, load `/`, and get a
session of its own (the cookie lives in the browser, the page source holds a CSRF value, the token never reaches the phone).
A lost phone with a live forward is the same; revoke by removing the key and restarting the daemon, which drops all sessions.
The phone browser keeps the cookie for `127.0.0.1` only, so it is sent on the forwarded port and nowhere else.

### B. `tailscale serve`

`tailscale serve` terminates TLS on the tailnet name and forwards to a local port. Pointed straight at 9191 it sends
`Host: <name>.ts.net`, which the dashboard answers with 403. It needs a rewriting proxy between them. Caddy on loopback
(not run, Caddy and Tailscale are not installed on the test machine):

```
# Caddyfile
:9195 {
    bind 127.0.0.1
    reverse_proxy 127.0.0.1:9191 {
        header_up Host 127.0.0.1:9191
        header_up Origin http://127.0.0.1:9191
    }
}
```

```
caddy run --config Caddyfile
tailscale serve --bg http://127.0.0.1:9195      # check `tailscale serve --help` for your version
```

Then `https://<name>.<tailnet>.ts.net/` from a phone on the tailnet. Cost: free personal plan, a Tailscale account, and the
Tailscale app on the phone.

Risks: every device on the tailnet, including nodes shared with other people, reaches a page that hands out a session, unless
an ACL limits the port to the phone. The proxy must pass `Cookie` and `Set-Cookie` and rewrite `Origin` too (it does in the
Caddyfile above). Never `tailscale funnel`, which publishes to the internet. The Host rewrite switches off
the rebinding guard for everything that can reach the proxy.

### C. WireGuard

A tunnel between the phone and the PC (kernel module on Linux, the WireGuard app on the phone). It adds an interface, not a
listener on the dashboard: the daemon listens on loopback only, so the tunnel alone shows nothing. Use it as the road for A
(`ssh -N -L 9191:127.0.0.1:9191 USER@10.8.0.1`) with sshd bound to the tunnel address.

```
# PC /etc/wireguard/wg0.conf
[Interface]
Address = 10.8.0.1/24
ListenPort = 51820
PrivateKey = <output of: wg genkey>
[Peer]
PublicKey = <phone public key>
AllowedIPs = 10.8.0.2/32
```

Cost: free; behind NAT you need UDP 51820 forwarded on the router or a reachable relay. Risks: you own key handling and the
open UDP port; a leaked phone key is a peer on your network until you remove it.

### D. Reverse proxy with TLS

Caddy or nginx on a public name with a Let's Encrypt certificate, ports 80 and 443 open, Host and Origin rewritten as in B,
and basic auth with a hashed password or a client certificate in front. It works from any network.

Risks: the one thing between the internet and a code-execution API is a single password or a certificate, plus whatever bug
the proxy or the page has. The page is built for loopback. Do not do this unless there is no other way.

## Recommendation

Use A now: free, no daemon change, nothing listens beyond loopback, and the SSH key (restricted with `permitopen`) is the
login the dashboard lacks. Add C or a free Tailscale address only when you need it away from home.

The token no longer sits in the page. If remote access becomes routine, the next step is a login in front of the session:
a one-time link printed by `mxp` (or a password) that must be presented to `GET /` before a cookie is set, so a stranger on
the forwarded port gets nothing. That changes who may start a session, so it is not part of this document.

## What is ready on the phone side

- The page has a viewport meta tag, and the gitforge tab was checked at 360 px wide in a separate headless Chromium: no
  horizontal overflow on 10 views, and its buttons, inputs and rows are at least 44 px.
- The dashboard's own tab strip and its "reload config" button are about 37 px high: a host-page issue, left as it is.
- The widget runs in a sandboxed frame without network, cookie or storage; the host page holds the CSRF value and the
  browser holds the cookie, which is why the options above protect the page and not only the widget.
