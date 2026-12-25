#!/usr/bin/env bash
# Test of gdtest.sh against the fixtures in tools/gdtest/test/. Needs godot. Exit 0 = all checks pass.
# GDTEST_BIN overrides the runner under test (used to see the checks fail first).
set -u
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
BIN=${GDTEST_BIN:-$HERE/gdtest.sh}
FX=$HERE/test
bad=0; n=0
check() { n=$((n + 1)); if [ "$2" = ok ]; then echo "ok   $1"; else echo "FAIL $1  ($2)"; bad=$((bad + 1)); fi; }
has() { printf '%s\n' "$1" | rg -q -- "$2" && echo ok || echo "no match: $2"; }

t0=$(date +%s)
out=$("$BIN" --timeout 3 "$FX" 2>&1); rc=$?
t1=$(date +%s)
check "folder run exits 1" "$([ "$rc" = 1 ] && echo ok || echo "rc=$rc")"
check "pass fixture is PASS" "$(has "$out" '^PASS +[0-9]+ms +test_pass\.gd')"
check "exit 1 fixture is FAIL" "$(has "$out" '^FAIL +[0-9]+ms +test_fail\.gd')"
check "false green is SCRIPT-ERROR" "$(has "$out" '^SCRIPT-ERROR +[0-9]+ms +test_false_green\.gd')"
check "parse error is SCRIPT-ERROR" "$(has "$out" '^SCRIPT-ERROR +[0-9]+ms +test_parse_error\.gd')"
check "hang is TIMEOUT" "$(has "$out" '^TIMEOUT +[0-9]+ms +test_hang\.gd')"
check "summary counts" "$(has "$out" 'pass 1  fail 1  script-error 2  timeout 1  total 5')"
check "false green detail shows the error" "$(has "$out" 'SCRIPT ERROR: Invalid call')"
check "logs path printed" "$(has "$out" '^logs: target-dev/gdtest/logs/run-')"
lines=$(printf '%s\n' "$out" | wc -l)
check "output at most 60 lines ($lines)" "$([ "$lines" -le 60 ] && echo ok || echo "$lines lines")"
el=$((t1 - t0))
check "hang killed within timeout+6 s (${el}s)" "$([ "$el" -le 9 ] && echo ok || echo "${el}s")"
left=$(pgrep -f 'godot.*--script.*test_hang[.]gd' | wc -l)
check "no godot left running" "$([ "$left" = 0 ] && echo ok || echo "$left left")"

out=$("$BIN" "$FX/test_pass.gd" 2>&1); rc=$?
check "single passing script exits 0" "$([ "$rc" = 0 ] && echo ok || echo "rc=$rc")"
check "single script summary" "$(has "$out" 'pass 1  fail 0  script-error 0  timeout 0  total 1')"

"$BIN" >/dev/null 2>&1; rc=$?
check "no args exits 2" "$([ "$rc" = 2 ] && echo ok || echo "rc=$rc")"
"$BIN" "$FX/no_such.gd" >/dev/null 2>&1; rc=$?
check "missing file exits 2" "$([ "$rc" = 2 ] && echo ok || echo "rc=$rc")"

echo "$((n - bad))/$n checks passed"
[ "$bad" = 0 ]
