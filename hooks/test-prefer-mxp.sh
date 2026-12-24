#!/usr/bin/env bash
# Checks hooks/prefer-mxp and hooks/subagent-mxp against fake hook input in a private HOME.
# Usage: hooks/test-prefer-mxp.sh [path-to-prefer-mxp]   (default: the one beside this file)
set -u
here=$(dirname "$(readlink -f "$0")")
hook=${1:-$here/prefer-mxp}
start=$here/subagent-mxp
tmp=$(mktemp -d)
export HOME=$tmp XDG_RUNTIME_DIR=$tmp
fail=0
ok() { echo "ok   $1"; }
bad() { echo "FAIL $1"; fail=1; }
run() { printf '%s' "$2" | python3 "$1"; }

grep_cmd='"tool_name":"Bash","tool_input":{"command":"rg foo src"}'

# 1. two agents in the same second both get the reminder (the old global 90 s quiet window swallowed the second)
a=$(run "$hook" "{$grep_cmd,\"agent_id\":\"agent-a\"}")
b=$(run "$hook" "{$grep_cmd,\"agent_id\":\"agent-b\"}")
[ -n "$a" ] && [ -n "$b" ] && ok "two agents, same second: both reminded" || bad "two agents, same second: a='${a:0:20}' b='${b:0:20}'"

# 2. the same agent asking twice is reminded twice
c=$(run "$hook" "{$grep_cmd,\"agent_id\":\"agent-a\"}")
[ -n "$c" ] && ok "same agent twice: reminded again" || bad "same agent twice: second reminder missing"

# 3. the log has the agent id as a 4th column
log=$HOME/.local/state/mxp/nudges.log
[ "$(cut -f4 "$log" | sort -u | tr '\n' ' ')" = "agent-a agent-b " ] && ok "log carries agent id" || bad "log columns: $(cut -f4 "$log" | sort -u | tr '\n' ' ')"

# 4. MXP's own tools and plain safe commands stay quiet
q=$(run "$hook" '{"tool_name":"mcp__mxp__call","tool_input":{}}')
[ -z "$q" ] && ok "mxp call: no reminder" || bad "mxp call got a reminder"
q=$(run "$hook" '{"tool_name":"Bash","tool_input":{"command":"mxp status"}}')
[ -z "$q" ] && ok "mxp wrapper: no reminder" || bad "mxp wrapper got a reminder"

# 5. servers that MXP fronts through adapters
for t in mcp__context7__query-docs mcp__deepwiki__ask_wiki_question; do
  q=$(run "$hook" "{\"tool_name\":\"$t\",\"tool_input\":{}}")
  case $q in *"fronted by MXP"*) ok "$t reminded";; *) bad "$t not reminded";; esac
done

# 6. reminder always names the MXP route
case $a in *mcp__mxp__call*) ok "reminder names mcp__mxp__call";; *) bad "reminder lacks mcp__mxp__call";; esac

# 7. the start hook gives every session and subagent the same rules, as valid JSON
if [ -f "$start" ]; then
  for ev in SessionStart SubagentStart; do
    o=$(printf '{"hook_event_name":"%s"}' "$ev" | python3 "$start")
    printf '%s' "$o" | python3 -c '
import json,sys
d=json.load(sys.stdin)["hookSpecificOutput"]
assert d["hookEventName"]==sys.argv[1] and "mcp__mxp__call" in d["additionalContext"] and len(d["additionalContext"])<1500
' "$ev" 2>/dev/null && ok "$ev: context injected" || bad "$ev: bad output '${o:0:40}'"
  done
else
  bad "hooks/subagent-mxp missing"
fi

# 12. Read, Write, Edit, WebFetch and WebSearch are reminded too, each with its own text
for pair in "Read:graphify.show" "Write:codemode.run" "Edit:codemode.run" "MultiEdit:codemode.run" "WebFetch:net:true" "WebSearch:forge.grab"; do
  t=${pair%%:*}; w=${pair#*:}
  o=$(run "$hook" "{\"tool_name\":\"$t\",\"tool_input\":{\"file_path\":\"x.rs\"},\"agent_id\":\"agent-f\"}")
  case "$o" in *"$w"*) ok "$t: reminded ($w)";; *) bad "$t: no reminder with $w: '${o:0:40}'";; esac
done

[ $fail = 0 ] && echo "all passed" || { echo "failures"; exit 1; }
