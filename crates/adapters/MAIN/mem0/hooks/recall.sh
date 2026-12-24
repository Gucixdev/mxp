#!/usr/bin/env bash
# Claude Code hook: put earlier experiences from mem0 into the context.
#   SessionStart       -> the experiences seen most often (plain stdout is added to the context)
#   PostToolUseFailure -> experiences matching the first lines of the error (JSON additionalContext)
# Not wired anywhere by itself: add it to settings.json by hand (see README, "Recall for a hook").
# Needs jq and the mem0 binary ($MXP_MEM0_BIN, else `mem0` on PATH). Prints nothing when there is nothing to say.
set -u
bin=${MXP_MEM0_BIN:-mem0}
command -v "$bin" >/dev/null 2>&1 || exit 0
in=$(cat)
ev=$(printf '%s' "$in" | jq -r '.hook_event_name // empty')

case "$ev" in
SessionStart)
  out=$("$bin" recall --kind experience -n 5 2>/dev/null)
  [ -n "$out" ] && printf 'Earlier experiences (mem0, most repeated first):\n%s\n' "$out"
  ;;
PostToolUseFailure)
  # Words of the first two lines of the error, without the "Exit code N" line, cut to 200 characters.
  q=$(printf '%s' "$in" | jq -r '.error // empty' | grep -v '^Exit code' | head -n 2 | tr -c '[:alnum:]\n' ' ' | tr -s ' \n' ' ' | cut -c1-200)
  [ -z "${q// /}" ] && exit 0
  # shellcheck disable=SC2086
  out=$("$bin" recall --kind experience -n 3 $q 2>/dev/null)
  [ -z "$out" ] && exit 0
  jq -n --arg c "Earlier experiences that match this error (mem0):
$out" '{hookSpecificOutput:{hookEventName:"PostToolUseFailure",additionalContext:$c}}'
  ;;
esac
exit 0
