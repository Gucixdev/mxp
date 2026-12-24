#!/usr/bin/env bash
# Plain bash test of recall.sh against a fake daemon (python3 http.server on a random loopback port).
# Run: crates/adapters/MAIN/mem0/hooks/test-recall.sh   (needs bash, python3, curl, jq; no network beyond 127.0.0.1)
# The server is started here and stopped here by its pid; temp files stay in one mktemp folder.
# shellcheck disable=SC2015,SC2181 # "check && ok || bad": ok never fails
set -u
here=$(cd "$(dirname "$0")" && pwd)
hook=$here/recall.sh
tmp=$(mktemp -d)
pid=
fail=0
stop() { [ -n "$pid" ] && kill "$pid" 2>/dev/null; pid=; }
trap stop EXIT

# The token is built at run time, so no token-shaped literal sits in this file.
token=$(printf '%s%s%s' 'tok' "$(date +%s%N)" "$RANDOM")

cat >"$tmp/server.py" <<'PY'
import http.server, json, sys
tmp, want = sys.argv[1], sys.argv[2]
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_POST(self):
        n = int(self.headers.get("Content-Length", 0))
        body = self.rfile.read(n).decode()
        open(tmp + "/last-body", "w").write(body)
        open(tmp + "/last-path", "w").write(self.path)
        if self.headers.get("x-mxp-token") != want:
            self.send_response(401); self.end_headers(); self.wfile.write(b"token needed"); return
        mode = open(tmp + "/mode").read().strip()
        if mode == "few":
            res = [{"name": "user-rule-a", "description": "rule one", "kind": "note"},
                   {"name": "user-rule-b", "description": "rule two", "kind": "note"},
                   {"memory": "plain fact line", "kind": "fact"}]
        elif mode == "many":
            res = [{"name": "user-rule-%03d" % i, "description": "d" * 90, "kind": "note"} for i in range(100)]
        else:
            res = []
        out = {"results": res}
        if mode == "wrapped":
            out = {"content": [{"type": "text", "text": json.dumps({"results": [{"name": "wrapped-rule", "description": "via content"}]})}]}
        data = json.dumps(out).encode()
        self.send_response(200); self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data))); self.end_headers(); self.wfile.write(data)
srv = http.server.HTTPServer(("127.0.0.1", 0), H)
open(tmp + "/port", "w").write(str(srv.server_address[1]))
srv.serve_forever()
PY

python3 -I "$tmp/server.py" "$tmp" "$token" &
pid=$!
for _ in $(seq 50); do [ -s "$tmp/port" ] && break; sleep 0.1; done
port=$(cat "$tmp/port" 2>/dev/null)
[ -n "$port" ] || { echo "FAIL fake daemon did not start"; exit 1; }
mkdir -p "$tmp/state"
printf '{"pid":1,"port":%s,"token":"%s"}\n' "$port" "$token" >"$tmp/state/rest.json"

ok() { printf 'ok   %s\n' "$1"; }
bad() { printf 'FAIL %s\n' "$1"; fail=$((fail + 1)); }
run() { MXP_STATE=$tmp/state bash "$hook" "$@" >"$tmp/out" 2>"$tmp/err"; echo $? >"$tmp/rc"; }

# 1 normal reply: hits printed, exit 0, header line first, request shape as documented
echo few >"$tmp/mode"
run "user rule"
[ "$(cat "$tmp/rc")" = 0 ] && grep -q '^- user-rule-a: rule one$' "$tmp/out" && grep -q '^- plain fact line$' "$tmp/out" && ok "prints hits as plain lines" || bad "prints hits"
head -n1 "$tmp/out" | grep -q '^Standing rules from mem0' && ok "header line first" || bad "header line"
[ "$(cat "$tmp/last-path")" = /v1/call ] && jq -e '.tool == "mem0.search" and .args.agent_id == "mxp-dev" and .args.top_k == 8 and .args.query == "user rule" and .args.kind == "note"' "$tmp/last-body" >/dev/null && ok "request: tool, agent_id, top_k 8, query, kind" || bad "request shape"

t0=$(date +%s%N)
for _ in 1 2 3 4 5 6 7 8 9 10; do run "user rule"; done
echo "info one run against the fake daemon: $((($(date +%s%N) - t0) / 10000000)) ms (mean of 10, includes process start)"

# 2 query defaults to the folder name
(cd "$tmp" && MXP_STATE=$tmp/state bash "$hook" >"$tmp/out" 2>/dev/null)
[ "$(jq -r .args.query "$tmp/last-body")" = "$(basename "$tmp")" ] && ok "default query is the folder name" || bad "default query"

# 3 output cap: 100 hits of about 110 bytes each must stay within 3000 bytes and end on a whole line
echo many >"$tmp/mode"
run "user rule"
size=$(wc -c <"$tmp/out")
[ "$size" -le 3000 ] && [ "$size" -gt 2800 ] && ok "cap: $size bytes (limit 3000)" || bad "cap: $size bytes"
tail -n1 "$tmp/out" | grep -Eq '^- user-rule-[0-9]{3}: d{90}$' && ok "cap: last line is whole" || bad "cap: last line cut"
MXP_RECALL_CAP=500 MXP_STATE=$tmp/state bash "$hook" "x" >"$tmp/out" 2>/dev/null
[ "$(wc -c <"$tmp/out")" -le 500 ] && ok "cap: MXP_RECALL_CAP=500 honoured ($(wc -c <"$tmp/out") bytes)" || bad "cap env"

# 4 content[0].text wrapped reply and empty reply
echo wrapped >"$tmp/mode"
run q
grep -q '^- wrapped-rule: via content$' "$tmp/out" && ok "reads a reply wrapped in content[0].text" || bad "wrapped reply"
echo none >"$tmp/mode"
run q
[ ! -s "$tmp/out" ] && [ "$(cat "$tmp/rc")" = 0 ] && ok "no hits: prints nothing, exit 0" || bad "no hits"

# 5 token never printed: not on stdout or stderr, also with the server returning 401 and with sh -x off
echo few >"$tmp/mode"
run q
cat "$tmp/out" "$tmp/err" | grep -qF "$token" && bad "token printed on a normal run" || ok "token not in stdout or stderr (normal run)"
printf '{"pid":1,"port":%s,"token":"%s"}\n' "$port" "wrong-$token" >"$tmp/state/rest.json"
run q
[ ! -s "$tmp/out" ] && [ "$(cat "$tmp/rc")" = 0 ] && ok "wrong token (HTTP 401): prints nothing, exit 0" || bad "wrong token"
cat "$tmp/out" "$tmp/err" | grep -qF "$token" && bad "token printed on a 401 run" || ok "token not in stdout or stderr (401 run)"
printf '{"pid":1,"port":%s,"token":"%s"}\n' "$port" "$token" >"$tmp/state/rest.json"

# 6 daemon down: stop the fake, same rest.json, a call must print nothing, exit 0, and not hang
stop
start=$(date +%s)
run q
elapsed=$(($(date +%s) - start))
[ ! -s "$tmp/out" ] && [ ! -s "$tmp/err" ] && [ "$(cat "$tmp/rc")" = 0 ] && [ "$elapsed" -le 5 ] && ok "daemon down: no output, exit 0, ${elapsed} s" || bad "daemon down (rc $(cat "$tmp/rc"), ${elapsed} s)"

# 7 no rest.json and a broken one
mkdir -p "$tmp/empty"
MXP_STATE=$tmp/empty bash "$hook" q >"$tmp/out" 2>"$tmp/err"
[ ! -s "$tmp/out" ] && [ ! -s "$tmp/err" ] && ok "no rest.json: no output, exit 0" || bad "no rest.json"
echo '{not json' >"$tmp/empty/rest.json"
MXP_STATE=$tmp/empty bash "$hook" q >"$tmp/out" 2>"$tmp/err"
[ "$?" = 0 ] && [ ! -s "$tmp/out" ] && ok "broken rest.json: no output, exit 0" || bad "broken rest.json"

if [ "$fail" = 0 ]; then echo "all passed"; else echo "$fail failed"; exit 1; fi
