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
- Every `/v1` route needs the token (`x-mxp-token` header or `?token=`). The token is 16 random bytes, new at every daemon
  start, and `rest.json` is `0600`.

## What the embedded token means off loopback

`GET /` needs no token. It returns the dashboard with the token written into the page (`const T="..."`). The only thing
between a stranger and that token is the Host and Origin check, and both are headers the sender controls.

Measured with curl against a throwaway instance (port 19391, own state dir, stopped afterwards):

| Request | Answer |
|---|---|
| `GET /` with Host `127.0.0.1:19391` | 200, token in the body (1 match of 32 hex characters), no CORS header |
| same, Host `localhost:19391` | 200 |
| same, Host `100.64.0.1:19391` or `box.example.ts.net` | 403 `bad host` |
| same, Host `127.0.0.1:9191` (wrong port) | 403 |
| same, `Origin: https://evil.example` | 403 `foreign origin` |
| `GET /v1/status` without token / with token | 401 / 200 |

Consequences:

1. Anyone who can load `/` with a loopback-looking Host gets the token. Today that is only a process on this machine.
   Behind any proxy that rewrites Host (which phone access needs, see below) the proxy is the only gate.
2. The token is the whole API, not a read-only view: `POST /v1/call` runs any tool of any server, so it can run
   `codemode.run` and `change` with `confirm=true` (push, rewrite), and `POST /v1/servers/{name}/stop` stops servers. The
   page itself offers no login. The gitforge widget being read only does not limit what the token can do.
3. So every route to a phone needs its own authentication that is not the token: an SSH key, a WireGuard peer, a tailnet
   identity, or basic auth or a client certificate in a proxy. The token is a CSRF guard, not a login.
4. A restart of the daemon makes a new token, which revokes a leaked one. It is the only revocation there is.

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

Risks: a phone that is unlocked and has the forward up lets any app on the phone reach `127.0.0.1:9191`, load `/`, and take
the token. A lost phone with a live session is the same; revoke by removing the key and restarting the daemon.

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

Risks: every device on the tailnet, including nodes shared with other people, reaches a page that hands out the token, unless
an ACL limits the port to the phone. Never `tailscale funnel`, which publishes to the internet. The Host rewrite switches off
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

A proper fix, if remote access becomes routine, is in the dashboard and needs a yes first: sign in with a password or a
one-time link that sets a cookie, and stop writing the token into the page for non-loopback requests. That is a change to
`rest.rs` and `dashboard.html` and to the loopback-only rule, so it is not part of this document.

## What is ready on the phone side

- The page has a viewport meta tag, and the gitforge tab was checked at 360 px wide in a separate headless Chromium: no
  horizontal overflow on 10 views, and its buttons, inputs and rows are at least 44 px.
- The dashboard's own tab strip and its "reload config" button are about 37 px high: a host-page issue, left as it is.
- The widget runs in a sandboxed frame without the token; the host page is what holds it, which is why the options above
  protect the page and not only the widget.
