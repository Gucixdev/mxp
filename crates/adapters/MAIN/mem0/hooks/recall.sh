#!/usr/bin/env bash
# Session start hook: ask mem0 (through the local MXP daemon) for the standing rules and print a short list.
# Plain stdout of a SessionStart hook goes into the model context (Claude Code); other CLIs: see docs/SHARED-SKILLS.md.
#   recall.sh [QUERY]     QUERY default: the name of the current folder
# Env: MXP_STATE (state dir with rest.json), MXP_RECALL_AGENT (default mxp-dev), MXP_RECALL_KIND (default note,
#      empty = all kinds), MXP_RECALL_CAP (output bytes, default 3000), MXP_RECALL_TOP (hits, default 8).
# Talks only to 127.0.0.1 on the port in rest.json; the token is read from that file and never printed.
# A hook must never block a session: every failure (no daemon, no jq or curl, bad reply) prints nothing and exits 0.
set -u
export LC_ALL=C
cap=${MXP_RECALL_CAP:-3000}
top=${MXP_RECALL_TOP:-8}
agent=${MXP_RECALL_AGENT:-mxp-dev}
kind=${MXP_RECALL_KIND-note}
dir=${MXP_STATE:-${XDG_STATE_HOME:-${HOME:-/nonexistent}/.local/state}/mxp}

[ -t 0 ] || cat >/dev/null 2>&1
command -v curl >/dev/null 2>&1 && command -v jq >/dev/null 2>&1 || exit 0
[ -r "$dir/rest.json" ] || exit 0
port=$(jq -r '.port // empty' "$dir/rest.json" 2>/dev/null)
token=$(jq -r '.token // empty' "$dir/rest.json" 2>/dev/null)
case $port in '' | *[!0-9]*) exit 0 ;; esac
[ -n "$token" ] || exit 0

query=${1:-$(basename "$PWD")}
body=$(jq -nc --arg q "$query" --arg a "$agent" --arg k "$kind" --argjson n "$top" \
  '{tool:"mem0.search", timeout_s:3, args:({query:$q, agent_id:$a, top_k:$n, brief:true} + (if $k == "" then {} else {kind:$k} end))}') || exit 0

# The token goes to curl through a config on stdin, so it is not in the process list.
reply=$(printf 'header = "x-mxp-token: %s"\n' "$token" |
  curl -sf --noproxy '*' --connect-timeout 1 --max-time 4 -K - \
    -H 'Content-Type: application/json' --data "$body" "http://127.0.0.1:$port/v1/call" 2>/dev/null) || exit 0

# A tool result may arrive as the object itself, as structuredContent, or as JSON text in content[0].
lines=$(printf '%s' "$reply" | jq -r '
  (.structuredContent // (try (.content[0].text | fromjson) catch null) // .) | .results[]? |
  if .name then "- " + .name + (if .description then ": " + .description else "" end)
  else "- " + ((.memory // "") | gsub("\n"; " ")) end' 2>/dev/null) || exit 0
[ -n "$lines" ] || exit 0

out=$(printf 'Standing rules from mem0 (agent %s, query "%s"):\n%s' "$agent" "$query" "$lines")
if [ "${#out}" -gt "$cap" ]; then
  out=${out:0:cap}
  out=${out%$'\n'*} # drop the cut last line
fi
printf '%s\n' "$out"
exit 0
