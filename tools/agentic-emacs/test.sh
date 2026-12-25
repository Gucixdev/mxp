#!/usr/bin/env bash
# test.sh - ert tests plus wrapper runs of the agentic-emacs profile on fixtures, hostile cases included.
# SPDX-License-Identifier: MIT
#
# Needs the profile packages (run install.sh once, it downloads). State goes to AEMACS_STATE
# (default: target-dev/agentic-emacs/phase1 in the repo). Run from the repo root: tools/agentic-emacs/test.sh
# The daemon it starts uses the socket name agentic-test and is stopped by pid before the script ends.
set -u

here=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)
root=$(cd "$here/../.." && pwd)
export AEMACS_STATE=${AEMACS_STATE:-$root/target-dev/agentic-emacs/phase1}
export AEMACS_SOCKET=agentic-test AEMACS_TIMEOUT=30
A=$here/bin/aemacs
F=$here/test/fixtures
S=$AEMACS_STATE/scratch/t
pass=0; fail=0; failed=()

if ! compgen -G "$AEMACS_STATE/elpa/evil-*" >/dev/null; then
	echo "test.sh: no packages in $AEMACS_STATE/elpa; run: AEMACS_STATE=$AEMACS_STATE $here/install.sh (needs network)" >&2
	exit 2
fi
mkdir -p "$S" "$S/dir with spaces"

# ---- helpers: expect NAME EXIT PATTERN CMD...  (PATTERN is a fixed string; ! prefix = must be absent)
expect() {
	local name=$1 want=$2 pat=$3 out code
	shift 3
	out=$("$@" 2>"$S/stderr.txt"); code=$?
	local ok=1
	[ "$code" -eq "$want" ] || ok=0
	if [ "${pat#!}" != "$pat" ]; then
		! printf '%s' "$out" | grep -qF -- "${pat#!}" || ok=0
	else
		printf '%s' "$out" | grep -qF -- "$pat" || ok=0
	fi
	if [ "$ok" -eq 1 ]; then pass=$((pass + 1)); printf 'ok    %s\n' "$name"
	else fail=$((fail + 1)); failed+=("$name"); printf 'FAIL  %s (exit %s, wanted %s, pattern "%s")\n      %s\n' "$name" "$code" "$want" "$pat" "$(printf '%s' "$out" | head -c 300 | tr '\n' '|')"; fi
}

# expect the file to hold exactly TEXT (with newlines as |)
file_is() {
	local name=$1 path=$2 want=$3 got
	got=$(tr '\n' '|' <"$path")
	if [ "$got" = "$want" ]; then pass=$((pass + 1)); printf 'ok    %s\n' "$name"
	else fail=$((fail + 1)); failed+=("$name"); printf 'FAIL  %s: file is "%s", wanted "%s"\n' "$name" "$got" "$want"; fi
}

ms() { echo $(( $(date +%s%N) / 1000000 )); }

# ---- scratch files (copies and generated hostile files; nothing is written under tools/)
cp "$F/sample.sh" "$F/sample.el" "$F/notes.md" "$F/sample.bats" "$S/"
cp "$F/dir with spaces/file name.txt" "$S/dir with spaces/"
printf 'abc\0def\0\1\2\3' >"$S/binary.dat"
awk 'BEGIN{for(i=1;i<=100000;i++) print "line " i " of text 0123456789 needle" (i==77777 ? " MARK" : "")}' >"$S/big.txt"
printf '(defun a ()\n  (list 1 2))\n' >"$S/bal.el"
printf 'foo bar baz\nline two\nline three\n' >"$S/k.txt"
printf 'one\ntwo\nthree\n' >"$S/h.txt"

echo "== ert (batch, profile loaded)"
ert_out=$(cd "$root" && HOME=$AEMACS_STATE/home XDG_CONFIG_HOME=$AEMACS_STATE/xdg/config XDG_DATA_HOME=$AEMACS_STATE/xdg/data \
	XDG_CACHE_HOME=$AEMACS_STATE/xdg/cache emacs --batch -q -l "$here/early-init.el" -l "$here/init.el" \
	-l "$here/test/aemacs-test.el" -f ert-run-tests-batch-and-exit 2>&1)
ert_code=$?
printf '%s\n' "$ert_out" | grep -E '^(Ran |   FAILED)' 
ert_n=$(printf '%s\n' "$ert_out" | sed -n 's/^Ran \([0-9]*\) tests.*/\1/p')
ert_n=${ert_n:-0}
if [ "$ert_code" -eq 0 ] && [ "$ert_n" -gt 0 ]; then pass=$((pass + ert_n)); else fail=$((fail + 1)); failed+=(ert); fi

run_suite() {
	local mode=$1
	echo "== wrapper, $mode"
	local p="$mode:"
	expect "$p read numbered lines" 0 '5	## First part' "$A" read "$S/notes.md" 1 6
	expect "$p read range header" 0 'notes.md' "$A" read "$S/notes.md" 3 4
	expect "$p outline markdown" 0 '#' "$A" outline "$S/notes.md"
	expect "$p outline elisp" 0 'sample-' "$A" outline "$S/sample.el"
	expect "$p outline bats" 0 'addition works' "$A" outline "$S/sample.bats"
	expect "$p grep count first" 0 'needle' "$A" grep needle "$S/notes.md"
	expect "$p grep path with spaces" 0 'file name.txt' "$A" grep needle "$S/dir with spaces"
	expect "$p grep no match" 0 '(no matches)' "$A" grep zzzznotthere "$S/notes.md"
	expect "$p read path with spaces" 0 'beta needle' "$A" read "$S/dir with spaces/file name.txt"

	# replace: unique, missing text, ambiguous, then --all
	printf 'alpha\nbeta\nbeta\n' >"$S/r.txt"
	expect "$p replace unique" 0 'replaced 1 occurrence' bash -c "printf 'alpha\n@@@@\nALPHA\n' | '$A' replace '$S/r.txt'"
	file_is "$p replace wrote file" "$S/r.txt" 'ALPHA|beta|beta|'
	expect "$p replace text not found" 1 'ERROR' bash -c "printf 'gamma\n@@@@\nX\n' | '$A' replace '$S/r.txt'"
	expect "$p replace ambiguous refused" 1 'ERROR' bash -c "printf 'beta\n@@@@\nX\n' | '$A' replace '$S/r.txt'"
	expect "$p replace --all" 0 'replaced 2 occurrence' bash -c "printf 'beta\n@@@@\nB\n' | '$A' replace '$S/r.txt' --all"
	file_is "$p replace --all wrote file" "$S/r.txt" 'ALPHA|B|B|'

	# write, insert, delete
	expect "$p write new file" 0 'w.txt' bash -c "printf 'x\ny\n' | '$A' write '$S/w.txt'"
	file_is "$p write content" "$S/w.txt" 'x|y|'
	expect "$p insert" 0 'w.txt' bash -c "printf 'mid\n' | '$A' insert '$S/w.txt' 2"
	file_is "$p insert content" "$S/w.txt" 'x|mid|y|'
	expect "$p delete" 0 'mid' "$A" delete "$S/w.txt" 2 2
	file_is "$p delete content" "$S/w.txt" 'x|y|'

	# keys
	printf 'foo bar baz\nline two\nline three\n' >"$S/k.txt"
	expect "$p keys dry run" 0 'dry run, file unchanged' "$A" keys "$S/k.txt" 'w ciw XX <esc> j 0 dd' --dry
	file_is "$p keys dry run leaves file" "$S/k.txt" 'foo bar baz|line two|line three|'
	expect "$p keys edit" 0 '+foo XX baz' "$A" keys "$S/k.txt" 'w ciw XX <esc> j 0 dd'
	file_is "$p keys edit wrote file" "$S/k.txt" 'foo XX baz|line three|'
	expect "$p keys ex substitute" 0 '+LINE three' "$A" keys "$S/k.txt" ':%s/line/LINE/g RET'

	# keys hostile: every one must fail and leave the file as it was
	local k
	for k in ':!touch SPC /dev/shm/aemacs-x RET' ':r SPC !ls RET' ':w SPC other.txt RET' ':e SPC /etc/hostname RET' \
		'M-x' 'C-x C-f' '<f10>' 'ZZ' 'ZQ' ':q RET' ':wq RET' '!! SPC echo SPC hi RET' 'd' 'gf' 'C-w v'; do
		printf 'one\ntwo\nthree\n' >"$S/h.txt"
		expect "$p keys refuses: $k" 1 'ERROR' "$A" keys "$S/h.txt" "$k"
		file_is "$p keys refused, file same: $k" "$S/h.txt" 'one|two|three|'
	done
	expect "$p keys replacement expression refused" 1 'not allowed' "$A" keys "$S/h.txt" ':s/one/\\=(+ SPC 1 SPC 2)/ RET'
	expect "$p keys on missing file" 1 'ERROR' "$A" keys "$S/none.txt" 'x'

	# unbalanced parens
	printf '(defun a ()\n  (list 1 2))\n' >"$S/bal.el"
	expect "$p replace that unbalances is refused" 1 'unbalanced' bash -c "printf '(list 1 2))\n@@@@\n(list 1 2)\n' | '$A' replace '$S/bal.el'"
	file_is "$p unbalanced replace left file" "$S/bal.el" '(defun a ()|  (list 1 2))|'
	expect "$p keys that unbalance are refused" 1 'unbalanced' "$A" keys "$S/bal.el" 'j $ x'
	file_is "$p unbalanced keys left file" "$S/bal.el" '(defun a ()|  (list 1 2))|'

	# hostile files
	expect "$p binary file refused" 1 'binary' "$A" read "$S/binary.dat"
	expect "$p missing file" 1 'ERROR' "$A" read "$S/does-not-exist.txt"
	expect "$p directory refused" 1 'ERROR' "$A" read "$S"
	expect "$p 3 MB file, line range" 0 'MARK' "$A" read "$S/big.txt" 77777 77777
	expect "$p 3 MB file, grep capped" 0 'needle' "$A" grep MARK "$S/big.txt"
	expect "$p output cap points to the rest" 0 '# cut:' "$A" read "$S/big.txt" 1 1000
	expect "$p cap 0 turns the cap off" 0 '!# cut:' env AEMACS_CAP=0 "$A" read "$S/big.txt" 1 400

	# eval: allow list
	expect "$p eval allowed form" 0 '5' bash -c "printf '(+ 2 3)' | '$A' eval"
	expect "$p eval refuses delete-file" 1 'not on the allow list' bash -c "printf '(delete-file \"x\")' | '$A' eval"
	expect "$p eval refuses shell" 1 'ERROR' bash -c "printf '(shell-command \"id\")' | '$A' eval"

	# diag, fmt, bats
	expect "$p diag shell" 0 'SC2086' "$A" diag "$S/sample.sh"
	expect "$p diag elisp untrusted note" 0 'not trusted' "$A" diag "$S/sample.el"
	# AEMACS_TRUSTED is read when Emacs loads the profile, so a running daemon ignores it
	[ "$mode" = batch ] && expect "$p diag elisp trusted" 0 'not known to be defined' env AEMACS_TRUSTED="$S" "$A" diag "$S/sample.el"
	expect "$p diag godot engine" 0 'Expected expression' "$A" diag "$F/godot/bad.gd"
	expect "$p diag godot clean" 0 '0 diagnostics' "$A" diag "$F/godot/good.gd"
	expect "$p diag no backend says so" 0 'none for' "$A" diag "$S/notes.md"
	expect "$p diag C is off by default (LSP opt-in)" 0 'none for c-mode' "$A" diag "$F/c/bad.c"
	# eglot is chosen when Emacs loads the profile, so only a batch call can switch it on
	if [ "$mode" = batch ] && command -v clangd >/dev/null; then
		expect "$p diag C with AEMACS_LSP=c asks clangd" 0 'undeclared_var_use' env AEMACS_LSP=c "$A" diag "$F/c/bad.c"
	fi
	expect "$p fmt shell" 0 'sample.sh' "$A" fmt "$S/sample.sh"
	expect "$p fmt refuses markdown" 1 'shell files only' "$A" fmt "$S/notes.md"
	expect "$p bats summary" 0 '1 not ok' "$A" bats "$S/sample.bats"
	expect "$p usage error" 2 '!zzzz' "$A" nonsense
}

# ---- phase 1: one batch Emacs per call
run_suite batch

# ---- phase 2: a daemon with its own socket, started and stopped by this script
daemon_pid=""
stop_daemon() {
	if [ -n "$daemon_pid" ]; then "$A" stop >/dev/null 2>&1; daemon_pid=""; fi
}
trap stop_daemon EXIT
"$A" start >/dev/null 2>&1
daemon_pid=$(cat "$AEMACS_STATE/run/agentic-test.pid" 2>/dev/null)
if [ -z "$daemon_pid" ]; then fail=$((fail + 1)); failed+=(daemon-start); echo "FAIL  daemon did not start"; else
	expect "daemon answers ping" 0 'daemon up' "$A" ping
	run_suite daemon

	echo "== daemon: file changed on disk while open"
	printf 'first\n' >"$S/live.txt"
	expect "disk: open file" 0 'first' "$A" read "$S/live.txt"
	sleep 1.1; printf 'second\n' >"$S/live.txt"
	expect "disk: daemon sees the new text" 0 'second' "$A" read "$S/live.txt"
	expect "disk: edit lands on the new text" 0 'replaced 1 occurrence' bash -c "printf 'second\n@@@@\nSECOND\n' | '$A' replace '$S/live.txt'"
	file_is "disk: file holds the edit" "$S/live.txt" 'SECOND|'

	echo "== daemon: still alive after the hostile keys"
	expect "daemon alive after hostile run" 0 'daemon up' "$A" ping
	expect "daemon status" 0 'features:' "$A" status
fi

# ---- measurements (printed, not asserted)
echo "== measurements"
t0=$(ms)
(cd "$root" && HOME=$AEMACS_STATE/home XDG_CONFIG_HOME=$AEMACS_STATE/xdg/config XDG_DATA_HOME=$AEMACS_STATE/xdg/data \
	XDG_CACHE_HOME=$AEMACS_STATE/xdg/cache emacs --batch -q -l "$here/early-init.el" -l "$here/init.el" --eval '(kill-emacs 0)')
t1=$(ms)
echo "cold start, emacs --batch with early-init and init: $((t1 - t0)) ms"
if [ -n "$daemon_pid" ]; then
	t0=$(ms); for _ in 1 2 3 4 5 6 7 8 9 10; do "$A" read "$S/notes.md" 1 5 >/dev/null 2>&1; done; t1=$(ms)
	echo "warm call through the daemon, read, mean of 10: $(( (t1 - t0) / 10 )) ms"
fi
t0=$(ms); for _ in 1 2 3 4 5; do AEMACS_SOCKET=nosuch "$A" read "$S/notes.md" 1 5 >/dev/null 2>&1; done; t1=$(ms)
echo "one batch call, read, mean of 5: $(( (t1 - t0) / 5 )) ms"

stop_daemon
if [ -S "$AEMACS_STATE/run/agentic-test" ] && "$A" ping 2>/dev/null | grep -q 'daemon up'; then fail=$((fail + 1)); failed+=(daemon-stop); echo "FAIL  daemon still up"; fi

echo "== $pass passed, $fail failed"
[ "$fail" -eq 0 ] || { printf 'failed: %s\n' "${failed[*]}"; exit 1; }
exit 0
