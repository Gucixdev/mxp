#!/usr/bin/env bash
# gdtest - run Godot SceneTree test scripts headless and report PASS / FAIL / SCRIPT-ERROR / TIMEOUT.
#
# usage: gdtest.sh [--timeout N] [--project DIR] [--glob GLOB] [--ignore REGEX] [--import] PATH...
#   PATH     a script (.gd) or a folder; a folder is searched for GLOB (default test_*.gd)
#   --project DIR  Godot project to run in (default: nearest folder up from the first PATH that
#                  holds project.godot, else a scratch project in target-dev/gdtest/scratch)
#   --timeout N    seconds per script, default 20 (env GDTEST_TIMEOUT)
#   --glob GLOB    test file name pattern for folders, default test_*.gd
#   --ignore REGEX drop output lines matching REGEX before classifying (known environment noise,
#                  e.g. 'GDExtension|dynamic library|open_library' for a missing C++ extension)
#   --import       run `godot --headless --import` first (needed for class_name scripts)
#
# One project per run. Runs `godot --headless --path DIR --script FILE` with HOME and XDG_*
# inside target-dev/gdtest. Classes:
#   TIMEOUT       killed after N seconds (only the process this run started)
#   SCRIPT-ERROR  output holds a "SCRIPT ERROR" or "ERROR:" line, whatever the exit code
#                 (godot exits 0 after a runtime error in _init: a false green)
#   FAIL          non-zero exit code
#   PASS          exit 0 and no error line
# Exit: 0 all PASS, 1 any other class, 2 usage error. Output is at most 60 lines.
set -u

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
WORK="$ROOT/target-dev/gdtest"
GODOT=${GODOT:-$(command -v godot || true)}
[ -z "$GODOT" ] && [ -x "$HOME/.local/bin/godot" ] && GODOT="$HOME/.local/bin/godot"
TMO=${GDTEST_TIMEOUT:-20}; GLOB='test_*.gd'; PROJ=''; IGN=''; DOIMPORT=0; ARGS=()
MAXLINES=60

die() { echo "gdtest: $*" >&2; exit 2; }
while [ $# -gt 0 ]; do
  case "$1" in
    --timeout) TMO=${2:?--timeout N}; shift 2 ;;
    --project) PROJ=${2:?--project DIR}; shift 2 ;;
    --glob) GLOB=${2:?--glob GLOB}; shift 2 ;;
    --ignore) IGN=${2:?--ignore REGEX}; shift 2 ;;
    --import) DOIMPORT=1; shift ;;
    -h|--help) sed -n '2,22p' "${BASH_SOURCE[0]}"; exit 0 ;;
    --) shift; ARGS+=("$@"); break ;;
    -*) die "unknown option $1" ;;
    *) ARGS+=("$1"); shift ;;
  esac
done
[ ${#ARGS[@]} -gt 0 ] || die "usage: gdtest.sh [--timeout N] [--project DIR] [--glob GLOB] [--ignore REGEX] [--import] PATH..."
[ -n "$GODOT" ] && [ -x "$GODOT" ] || die "godot not found (set GODOT=/path/to/godot)"
case "$TMO" in ''|*[!0-9]*) die "timeout must be whole seconds" ;; esac

# collect scripts
SCRIPTS=()
for a in "${ARGS[@]}"; do
  if [ -d "$a" ]; then
    a=$(cd "$a" && pwd)
    while IFS= read -r f; do SCRIPTS+=("$f"); done < <(fd -t f -H -g "$GLOB" -E .godot -E target-dev "$a" | sort)
  elif [ -f "$a" ]; then
    SCRIPTS+=("$(cd "$(dirname "$a")" && pwd)/$(basename "$a")")
  else
    die "no such file or folder: $a"
  fi
done
[ ${#SCRIPTS[@]} -gt 0 ] || die "no scripts found (glob $GLOB)"

# project
findproj() { local d=$1; [ -f "$d" ] && d=$(dirname "$d"); d=$(cd "$d" && pwd)
  while [ "$d" != / ]; do [ -f "$d/project.godot" ] && { echo "$d"; return; }; d=$(dirname "$d"); done; }
if [ -z "$PROJ" ]; then
  PROJ=$(findproj "${ARGS[0]}")
  if [ -z "$PROJ" ]; then
    PROJ="$WORK/scratch"; mkdir -p "$PROJ"
    [ -f "$PROJ/project.godot" ] || printf '[application]\nconfig/name="gdtest-scratch"\n' > "$PROJ/project.godot"
  fi
fi
[ -f "$PROJ/project.godot" ] || die "no project.godot in $PROJ"
PROJ=$(cd "$PROJ" && pwd)

# sandboxed dirs
mkdir -p "$WORK/home" "$WORK/xdg/data" "$WORK/xdg/config" "$WORK/xdg/cache"
export HOME="$WORK/home" XDG_DATA_HOME="$WORK/xdg/data" XDG_CONFIG_HOME="$WORK/xdg/config" XDG_CACHE_HOME="$WORK/xdg/cache"
RUN="$WORK/logs/run-$(date +%Y%m%d-%H%M%S)-$$"; mkdir -p "$RUN"

view() { if [ -n "$IGN" ]; then rg -v -e "$IGN" "$1"; else cat "$1"; fi; }
now_ms() { local t=${EPOCHREALTIME/./}; echo $((t / 1000)); }

# one script under timeout; sets CLASS, RC, MS
run_one() { # $1 log, rest: godot args
  local log=$1; shift; local t0 t1
  t0=$(now_ms)
  timeout -k 2 "$TMO" "$GODOT" --headless --path "$PROJ" "$@" >"$log" 2>&1
  RC=$?; t1=$(now_ms); MS=$((t1 - t0))
}

OUT=(); DET=(); np=0; nf=0; ne=0; nt=0
if [ "$DOIMPORT" = 1 ]; then
  run_one "$RUN/import.log" --import
  OUT+=("$(printf 'IMPORT  %6dms  exit %s' "$MS" "$RC")")
fi

i=0
for s in "${SCRIPTS[@]}"; do
  i=$((i + 1)); log="$RUN/$(printf '%02d' "$i")-$(basename "$s" .gd).log"
  run_one "$log" --script "$s"
  if [ "$RC" = 124 ] || [ "$RC" = 137 ]; then CLASS=TIMEOUT; nt=$((nt + 1))
  elif view "$log" | rg -q 'SCRIPT ERROR|^ERROR:'; then CLASS=SCRIPT-ERROR; ne=$((ne + 1))
  elif [ "$RC" != 0 ]; then CLASS=FAIL; nf=$((nf + 1))
  else CLASS=PASS; np=$((np + 1)); fi
  rel=${s#"$PROJ"/}
  if [ "$rel" = "$s" ]; then rel=${s#"$PWD"/}
    [ "$rel" = "$s" ] && rel=".../$(echo "$s" | rev | cut -d/ -f1-3 | rev)"; fi
  OUT+=("$(printf '%-12s %6dms  %s' "$CLASS" "$MS" "$rel")")
  if [ "$CLASS" != PASS ]; then
    DET+=("-- $CLASS $rel (exit $RC, log ${log#"$ROOT"/})")
    if [ "$CLASS" = TIMEOUT ]; then
      DET+=("   no exit after ${TMO}s, last output:")
      while IFS= read -r l; do DET+=("   ${l:0:150}"); done < <(view "$log" | rg -v "^\s*$" | tail -n 5)
    else
      n=0
      while IFS= read -r l; do DET+=("   ${l:0:150}"); n=$((n + 1)); done \
        < <(view "$log" | rg -N -m 5 'SCRIPT ERROR|ERROR:|\bFAIL(ED|URE)?\b|Parse Error|   at: ' || view "$log" | rg -v "^\s*$" | tail -n 5)
      [ "$n" = 0 ] && while IFS= read -r l; do DET+=("   ${l:0:150}"); done < <(view "$log" | rg -v "^\s*$" | tail -n 5)
    fi
  fi
done

HINT=''
if [ $((ne + nf)) -gt 0 ] && [ "$DOIMPORT" = 0 ] && [ ! -f "$PROJ/.godot/global_script_class_cache.cfg" ]; then
  HINT="hint: project has no .godot class cache; class_name parse errors need --import"
fi
SUM="pass $np  fail $nf  script-error $ne  timeout $nt  total ${#SCRIPTS[@]}  (timeout ${TMO}s each)"
FOOT="logs: ${RUN#"$ROOT"/}"

# at most MAXLINES lines: script lines, summary, details, footer
PRINT=()
if [ ${#OUT[@]} -gt 30 ]; then
  hidden=0
  for l in "${OUT[@]}"; do case "$l" in PASS*) hidden=$((hidden + 1)) ;; *) PRINT+=("$l") ;; esac; done
  PRINT+=("($hidden PASS lines hidden)")
else PRINT=("${OUT[@]}"); fi
PRINT+=("$SUM")
room=$((MAXLINES - ${#PRINT[@]} - 2))
if [ ${#DET[@]} -gt "$room" ]; then
  [ "$room" -lt 1 ] && room=1
  cut=$(( ${#DET[@]} - room + 1 ))
  PRINT+=("${DET[@]:0:$((room - 1))}" "... $cut more detail lines cut, see logs")
else PRINT+=("${DET[@]}"); fi
[ -n "$HINT" ] && PRINT+=("$HINT")
PRINT+=("$FOOT")
printf '%s\n' "${PRINT[@]}"
[ $((nf + ne + nt)) = 0 ]
