# lazytui: agentic-first plan

Status: design done 2026-12-24, waiting go. Nothing in lazytui was edited. Everything below about lazytui comes
from files opened and programs run on 2026-12-24 (cc 16.2.1, inside the sandbox, output in target-dev/lazytui-plan/).
Paths are relative to the lazytui repo unless they start with docs/ or crates/. Guesses are marked GUESS.

Decision of the user: lazytui stays C, stays a small library, and becomes something an agent can debug and test
very well, WITHOUT removing existing structures. So every item below adds a function or a file. No signature in
include/lazytui.h (1034 lines) changes, and no existing widget changes behaviour except the UTF-8 width fixes in
phase 4, which are listed as behaviour changes.

## 1. Audit: what exists today

### 1.1 Shape
- 125 files, 111 C/h files, 17,464 lines. src/ has 75 .c files (85 c/h, 11,738 lines). tests/ has 23 .c files
  (21 test_*.c, bench.c, bench_load.c; 3,615 lines). C99, libc and libm only.
- Build measured: all 75 src/*.c plus examples/demo.c, cc -O2, serial 9.8 s, demo = 715,144 bytes. Parallel
  objects into liblt.a (986,720 bytes) 1.8 s.
- Tests measured: make test flags (ASAN, UBSAN, float-cast-overflow): all 21 tests pass, 0.013 to 1.4 s each.
  test_rob*.c: 18,000 widget calls and 60,000 filepicker calls in 1.34 s.
- lt_app (include/lazytui.h:943-1007) is the whole UI as an indented text spec, a key/value model and named
  events (id, kind). It has 24 spec kinds: 21 in KINDS[] (src/core/io/app.c:122) plus treeview and breadcrumbs
  (kinds.c:92-93) and table (widgets/basic/table.c:77). About 60 widgets exist in total, so most widgets
  are not reachable from a spec. demo uses lt_app_ 77 times (examples/demo.c), TUItemplate.c 23 times.

### 1.2 Headless today (what an agent can already do)
- DESIGN.md says lt_app_render and lt_app_dispatch work without a terminal; tests/test_app.c (198 lines) does it:
  spec, lt_app_render, lt_app_dispatch with synthetic lt_event, lt_canvas_dump, handler checks, bad-spec errors
  with line numbers, CRLF, reload.
- I confirmed it with a 40-line probe using only the public API (target-dev/lazytui-plan/probe_headless.c): load
  a spec, lt_key_parse names, render, dump. Focus moved on Tab; an unused key emitted (*, key, name, index).
  2000 x (key + render + dump) on 40x8: 5.1 us each. render + dump on 200x60: 37.3 us each.
- Missing for an agent, all measured or read:
  - No way to list widgets or ids. lt_app_rect(id) (app.c:413) answers for a known id only; auto ids are _N
    (app.c:332, assign_ids). The tree cannot be walked from outside.
  - lt_canvas_dump (canvas.c:205) prints text only; styles (colour, bold) are lost.
  - lt_key_parse (tty.c:422) has no name for drag, release, move, and no coordinates; lt_key_name (tty.c:447)
    has the same table and prints garbage for LT_K_DRAG, LT_K_RELEASE, LT_K_MOVE (include/lazytui.h:206-208).
  - Byte decoding is static: fill (tty.c:182) and decode (tty.c:320) read an fd, so escape sequences cannot be
    fed from a buffer. (Matters only for testing the decoder itself.)
  - lt_ui_new needs an lt_tty (src/core/fx/ui.c:40); lt_ui_run (ui.c:162) is a single-thread loop, 30 fps tick.
  - lt_tty_wait (tty.c:400-420) polls ONE fd, so a second source (a debug socket) has no place to plug in.
  - The library never logs: grep counts in src/ for fprintf(stderr, assert( and rand( are all 0.

### 1.3 Silent failures (measured with probe_attr.c, probe_headless.c)
- A misspelled attribute loads fine: text txet=x size=1 returns true. Duplicate ids load fine. A pages bind to
  a missing key loads fine. lt_app_load errors exist only for structure (app.c:339-398, messages carry line N).
- lt_app_set on an unknown key creates it (get_m, app.c:11); lt_app_focus on an unknown id is ignored.
- lt_theme_parse of a bad base, bad slot name or bad colour returns a theme without error: parsing
  base=nordd,accent=#ff8800:bold,nosuchslot=red,bar=notacolor gave accent fg 0xff8800 and nothing else said.
  lt_theme_by_name(nordd) returns 0, so a strict check is possible today for the base name only.

### 1.4 UTF-8 (src/core/io/canvas.c, input.c)
- A cell is {uint32_t ch; lt_style st} (canvas.c:9): one code point per cell, no cluster storage.
- rune_width is static (canvas.c:30-39). Zero width: 0x300-0x36F, 0x200B-0x200F, 0xFE00-0xFE0F, 0x20D0-0x20FF.
  Width 2: Hangul jamo 0x1100-0x115F, 0x2E80-0xA4CF, 0xAC00-0xD7A3, 0xF900-0xFAFF, 0xFE30-0xFE6F, 0xFF00-0xFF60,
  0xFFE0-0xFFE6, 0x1F300-0x1F64F, 0x1F900-0x1F9FF, 0x20000-0x3FFFD.
- lt_text (canvas.c:183-195) drops zero-width runes; lt_put (canvas.c:169-181) handles the two halves of a wide
  cell. lt_utf8_width is used 52 times in 32 files; lt_text has 113 call sites. input.c:13-31 (lt_input) counts
  code points, so Backspace on a combined letter removes only the accent.
- Probe results (probe_utf8.c; what lt_utf8_width reported and what lt_text + dump drew; the right answer is my
  judgment, a terminal may differ):
  - ascii 5/5, CJK three characters 6, Polish zazolc with diacritics 6, bad byte 0xFF -> U+FFFD: correct.
  - e + U+0301: width 1, dump shows e only, the accent is dropped.
  - rocket U+1F680: width 1, should be 2 (range 0x1F680-0x1F6FF missing). Grin U+1F600: 2, correct.
  - family emoji (ZWJ sequence): width 6, drawn as 3 emoji with the joiners dropped; one cluster of width 2.
  - heart + VS16: width 1, selector dropped. Thumbs-up + skin tone: 4, should be 2.
  - two Hangul jamo forming one syllable: 3, should be 2. Flag PL (two regional indicators): 2, right by accident.

### 1.5 Themes (src/core/fx/theme.c, 297 lines)
- 16 slots: text dim accent ok warn err bar barbg border title keycap ctrl alt shift label select;
  sizeof(lt_theme) 228 bytes. lt_theme_count() = 25: 5 base (matrix, terminal, temple, mono, mono-reverse;
  NBASE 5 at theme.c:200) plus the PAL[] table (theme.c:83) with dracula, nord, gruvbox, solarized, tokyo-night,
  catppuccin, and others.
- lt_theme_parse (theme.c:245-287, include/lazytui.h:89) takes one string: base=nord,accent=#ff8800:bold,
  bar=green/236,grad=#00f;#0f0. Colours: hex, 8 names, bright-*, 0-255. No file loader, no error output.
- Matrix stays as it is. Side note from earlier work (mem0): matrix dim #005a18 on #000600 has contrast 2.41:1;
  #00aa2d has 6.62:1. Not changed here; see Open questions.

### 1.6 Time and randomness
- lt_now (tty.c:32-37) is CLOCK_MONOTONIC with no hook. lt_ui_after and lt_ui_every read it (ui.c:85), so
  timers cannot be driven by a test. lt_app_tick(a, dt) (app.c:811-817) already takes an explicit dt and is
  deterministic.
- lt_clock_draw takes a struct tm from the caller (include/lazytui.h:685-715); lt_timer takes now. lt_rain takes
  a seed (line 355). The library has no rand(). demo.c has srand(7) (line 936), 11 uses of rand(), time(NULL) and
  localtime (lines 701, 860) and clock_gettime for a search-time label (lines 257-259).
- datepicker.c:76-78 holds English MONTH_NAME, MONTH_ABBR, DOW; timepicker.c:46 holds AM and PM. Own civil
  calendar math (Hinnant). No timezone handling, no locale date format.

### 1.7 i18n
- Only maplabels.c:11-14 (lt_map_set_language, include/lazytui.h:304) has languages: en and pl, from LC_ALL or
  LANG. No gettext, catalog or plural code anywhere (grep 0). User-visible literals found: the datepicker and
  timepicker names above, filepicker.c error strings (cannot read, cannot open with strerror; lines 39, 71-178),
  and 2 hard-coded lt_text literals elsewhere. lt_caps_detect (tty.c:39-57) reads TERM, COLORTERM, LC_ALL,
  LC_CTYPE, LANG; under LANG=C the demo falls back to ASCII glyphs (+-#).

### 1.8 Snapshot and pty tests
- examples/demo.c:960-975: demo --snapshot W H tab [theme]. Measured: 110x34 tab 0 = 4,779 bytes, tab 1 = 5,927,
  200x60 = 16,651; mean 5.8 ms (hyperfine, 636 runs, 4.5-6.7 ms).
- Not deterministic: tab 0 differs between two runs on line 15 only (the search time label, 0.02 ms, from
  demo.c:257-259). Tab 1 was byte-identical after 2.1 s. The theme argument is accepted but the dump has no
  colours, so nord and matrix gave the same md5.
- tests/pty_filepicker.py (59 lines, make pty): pty.fork, exec demo with LT_FOCUS=filepick, 70x120 window, fixed
  sleeps (pump(secs)), regex strips escapes, greps text. Measured 3.86 s wall, 0.08 s CPU: nearly all of it is
  sleeping. It has no cell model and does not wait on a condition.
- bwrap nested in this sandbox works: bwrap --ro-bind / / --dev /dev --proc /proc --unshare-all ./demo
  --snapshot 60 6 1 costs 88.5 ms mean against 5.8 ms bare (hyperfine).

### 1.9 Spec and tree as data (the AST, my reading, GUESS)
- The word AST is not defined by the user. I read it as: the widget tree and the lt_app spec as data that you
  can query and compare. Internals exist: struct anode (src/core/io/appint.h) holds kind, id, line, attrs, kids,
  rect, inner, drawn, focusable, widget state, ops; struct lt_app holds arena, root, model, handlers, hotkeys,
  timers, focus. Nothing of it is public. If the user meant a C source AST (ast-grep over lazytui), that is a
  different job and this plan does not cover it.

## 2. Agentic-first design

Rule: an agent must be able to see the same thing a human sees, as text and as data, without a terminal, and to
act with the same keys a human has. Four layers, each usable alone. All are additions to lib files or new files;
no widget code is touched except where phase 2 says so.

### 2.1 Tree dump as JSON (phase 1)
One function walks struct anode and prints one JSON document. Shape is taken from lazyUI-rs tree_json
(/data/dev/export/lazyUI-rs-public/src/ui.rs:1509-1560) so both libraries share a contract:
  {id, kind, rect:[x,y,w,h], focused, title, bind, prompt, text, rows, selected, value, items, cursor, children[]}
Fields a widget does not have are left out. lazytui adds two fields lazyUI-rs lacks (GUESS that they are
wanted): drawn (bool, anode.drawn) and line (spec line, anode.line) so an error can point at the spec text.
Event JSON is {id, kind, text, index, number}, which equals lt_appevent (include/lazytui.h:963) and the event
JSON of lazyUI-rs (src/ui.rs:300-330).

### 2.2 Key-string playback without a terminal (phase 1)
- A string like ctrl-r tab down down enter x click@12,3 is split on spaces and turned into lt_event values by a
  new parser (lt_key_parse is kept as it is and used for every token without @). Each event goes through
  lt_app_dispatch, then lt_app_render, so hit lists and focus are current for the next token.
- Mouse tokens carry coordinates: click@x,y double-click@x,y right-click@x,y wheel-up@x,y wheel-down@x,y
  drag@x,y release@x,y move@x,y. This fills the gap in 1.2.
- Text typed into an input cannot be a plain word (spaces split tokens): use type:hello_world with
  underscore for space, or paste:... (GUESS on the exact syntax; the test fixes it).

### 2.3 Driver and assertions (phase 1)
A function lt_drive reads JSON lines from a FILE and writes one JSON line back per request, so a test script, an
agent and the MXP adapter all speak the same thing. Commands are named like the lazyUI-rs script language
(src/headless.rs: focus, act, snap, tree, events, expect, describe, rows, total) where lazytui has the same
concept:
  {cmd:load, spec:...}  {cmd:press, keys:...}  {cmd:tick, dt:0.5}  {cmd:set, key:..., value:...}
  {cmd:tree}  {cmd:frame, w:80, h:24, styled:false}  {cmd:events}  {cmd:focus, id:...}
  {cmd:expect, text:...}  {cmd:expect, focus:...}  {cmd:expect, rect:{id:..., x:..., y:..., w:..., h:...}}
Answer: {ok:true, ...} or {ok:false, error:line naming the widget, got:..., want:...}. expect never prints the
whole frame by default; got carries 3 lines of context (GUESS, saves agent tokens).
Because demo-like programs register C handlers, the driver must be linked into the program: the library exports
lt_drive(lt_app*, FILE*, FILE*) and a program adds one flag, --drive W H, that calls it. A stand-alone
binary lt-drive (spec file in, no handlers) is built from the same function for pure layout tests.

### 2.4 Trace and error line (phase 2)
- A ring buffer of records {seq, t, what, id, kind, text}: dispatch in, event out, focus change, model set,
  timer fired, load error. Off by default (zero cost: one branch). {cmd:trace, last:20} returns them.
- Error line: one sentence naming the widget: lazytui: list#files (line 14): unknown attr txet. Format
  is kind#id (line N): message. Today the id is not in the load error (app.c:339-398 gives line N only).
  A strict flag turns the silent cases of 1.3 into errors: unknown attribute, duplicate id, bind to a missing key,
  lt_app_set on an unknown key, lt_app_focus on an unknown id. Default stays as today, so no app breaks.

### 2.5 Deterministic time and seeded randomness (phase 3)
One clock hook (global, because lt_now has no context argument and the library is single-threaded) and one
seeded generator. Under test the clock only moves when the script says tick. demo.c would use both, which
removes the 0.02 ms diff of 1.8.

### 2.6 Live session over a debug socket (phase 6)
For a real pty session an agent cannot get the tree from the screen text alone. The program opens a unix
socket (path from LT_DEBUG, mode 0600) and answers the same JSON lines as lt_drive. lt_tty_wait (tty.c:400)
gets a second fd to poll and a new event kind LT_EV_AUX. Compile-time switch -DLT_DEBUG_SOCKET (GUESS: off in
release builds, because a library should not open sockets unasked). The adapter in section 5 starts the app
in a pty, sets LT_DEBUG, and talks to the socket while the pty gives the real byte stream.

## 3. Language, UTF-8, time, theme and spec designs

Each block lists the functions added to include/lazytui.h and what stays unchanged. Names follow the lt_ prefix.

### 3.1 UTF-8 width and grapheme clusters (phase 4)
Add:
  int    lt_rune_width(uint32_t r);                  /* the old static rune_width, public, tables extended */
  size_t lt_grapheme_len(const char *s);             /* bytes of the first cluster, 0 at end */
  int    lt_grapheme_width(const char *s, size_t n); /* 0, 1 or 2 for one cluster */
Change: lt_utf8_width (include/lazytui.h:191) sums cluster widths instead of rune widths, and lt_text draws a
cluster into one cell (or two for wide). Cell storage: ch keeps one code point; a cluster with more than one rune
sets the top bit of ch and stores an index into a per-canvas string pool (GUESS: pool freed on resize; diff_core
compares ch and style, so equal indexes mean equal text only if the pool interns strings).
Unchanged: struct lt_canvas layout seen by callers, lt_put (one rune), lt_utf8_encode and lt_utf8_decode.
Behaviour changes (intended, each has a test from the 1.4 probe): rocket 1 to 2, family emoji 6 to 2, skin tone 4
to 2, jamo pair 3 to 2, e + accent drawn as one cell. Tables: the Unicode files EastAsianWidth.txt and
emoji-data.txt are the source; I did NOT download them, so the table size is a GUESS (about 150 lines of ranges).
lt_input (input.c:13-31) moves its cursor by cluster: Backspace removes the whole cluster, Left skips it.

### 3.2 i18n catalogs with plurals (phase 5)
Catalog format is the TSV used by lazywebui (docs/LAZYWEBUI.md:244-262) and lazyUI-rs (src/i18n.rs): a header
row key, en, pl, ...; plural keys end in .one .few .many .other; placeholders are {name}.
Add:
  bool        lt_tr_load(const char *tsv, char *err, size_t n);   /* parse text; caller reads the file */
  void        lt_lang_set(const char *code);                       /* NULL: from LC_ALL, LC_MESSAGES, LANG */
  const char *lt_tr(const char *key);                              /* key itself when missing: visible, greppable */
  const char *lt_trn(const char *key, long n);                     /* picks .one/.few/.many/.other by language rule */
  int         lt_fmt(char *out, size_t n, const char *tmpl, const char *const *kv); /* {name} from kv pairs */
Plural rules: a small switch by language code: en/de (one when n==1), pl (one; few for 2-4 except 12-14; many),
ru (same shape, own mod rules), ja/zh/ko (other only), fr (one for 0 and 1). Five rules cover most (GUESS).
Unchanged: lt_map_set_language (keeps working, and later reads the same lt_lang_set value), all widget APIs.
Moved to the catalog with English defaults compiled in, so no catalog still means the same output as today:
datepicker month, abbreviation and weekday names, timepicker AM/PM, filepicker errors. A missing key shows the
key and, in strict mode, adds a trace line.

### 3.3 Clock, timezones, locale format (phases 3 and 5)
Phase 3 (clock, no locale yet):
  typedef double (*lt_clock_fn)(void *ctx);
  void   lt_clock_set(lt_clock_fn fn, void *ctx);   /* NULL restores CLOCK_MONOTONIC */
  void   lt_clock_fixed(double t);                  /* test helper: now stays t until lt_clock_advance */
  void   lt_clock_advance(double dt);
  void   lt_srand(uint64_t seed);  double lt_rand(void);   /* xorshift64, [0,1) */
  lt_ui *lt_ui_new_headless(int w, int h);          /* no tty; run is replaced by explicit steps */
lt_now (tty.c:32) calls the hook when set. Wall clock for clock widgets gets a second hook lt_wall (unix seconds),
because demo.c:701 and 860 use time(NULL) today.
Phase 5 (zones and formats):
  bool lt_localtime(double unix_s, const char *tz, struct tm *out);   /* tz like Europe/Warsaw; NULL = process zone */
  int  lt_fmt_time(char *out, size_t n, const char *fmt, const struct tm *tm);  /* strftime plus %B %b %A %a from the catalog */
lt_localtime sets TZ, calls tzset and localtime_r, then restores TZ. This needs the system tz database, which
libc reads; no parser in lazytui (GUESS: fine on Linux, unverified on a bare container without tzdata).
Locale date order comes from catalog keys fmt.date and fmt.time (pl: %d.%m.%Y, %H:%M). Unchanged: lt_clock_draw
and lt_timer signatures (they already take explicit time).

### 3.4 Theme files (phase 6)
Add:
  bool lt_theme_load(const char *text, lt_theme *out, char *err, size_t n);  /* strict; text = file content */
Grammar: the same as lt_theme_parse but one assignment per line, # comments, base = nord first. Unknown base,
slot or colour gives an error naming the line (fixes 1.3). lt_theme_parse (non-strict) stays byte-for-byte.
lt_theme_dump(const lt_theme*, char*, size_t) writes the same grammar, so a theme round-trips. Matrix and the
other 24 built-in themes are unchanged. The frame dump with styles (phase 0) is what lets a test see a theme.

### 3.5 Spec and tree as data (phases 1 and 6, GUESS on scope)
  char *lt_app_tree_json(const lt_app *a);     /* 2.1; malloc, caller frees */
  char *lt_app_spec_dump(const lt_app *a);     /* normalized spec text from anode, ids filled in */
  int   lt_app_each(const lt_app *a, lt_visit fn, void *ctx);  /* id, kind, rect, depth for every node */
lt_app_spec_dump(load(spec)) loaded again must give an equal tree_json: that is the round-trip test. Diffing two
trees is left to jq or to the driver comparing the JSON text; no diff code goes into the library.
Unchanged: the spec grammar, ids, attrs, all 24 kinds. Widgets outside the 24 kinds stay invisible to the tree
until they get a kind_ops entry (appint.h kind_ops table); that is separate work, not planned here.

## 4. Phases 0-6

Order: agent tools first (0-3), language work second (4-5), live socket and files last (6), because the tests
from 0-3 protect the riskier UTF-8 change. Every phase starts with its test written and run once to see it fail.
Sizes are GUESSES in lines of C (code + test) from the sizes of similar files in the repo.

### Phase 0: deterministic snapshots and a styled dump (about 120 lines, risk low)
- Scope: examples/demo.c (the search time label, lines 257-259, printed as a fixed text under --snapshot);
  src/core/io/canvas.c (+ lt_canvas_dump_styled next to line 205); include/lazytui.h (+1 line); demo snapshot
  code (lines 960-975) uses it when a theme is given; tests/test_dump.c.
- Format of the styled dump: the text rows, then runs {y, x, len, fg, bg, attrs} where the style changes.
- Test (fails first): run demo --snapshot 110 34 0 twice, md5 equal (today line 15 differs); nord and matrix
  styled dumps differ (today the md5 is identical).

### Phase 1: tree JSON, key strings, driver, assertions (about 600 lines, risk medium)
- Scope: new src/core/io/tree.c (lt_app_tree_json, about 150 lines; per-kind extras through a new optional
  describe entry in the kind_ops table, appint.h; NULL means id, kind, rect, focus only), new
  src/core/io/drive.c (lt_drive, expect, about 200), tty.c (lt_event_parse and lt_event_name next to lt_key_parse
  at 422-447, about 60), include/lazytui.h (+12 lines), tests/test_drive.c (about 150), Makefile (+1 target).
- Test (fails first): load a 3-widget spec, press tab, expect focus q, expect rect of q, compare tree_json to a
  stored file. Today it does not link (no lt_app_tree_json) and drag@3,4 has no parser.
- Risk: widget state (rows, selected, cursor) lives in per-kind structs; the describe hook is written widget by
  widget, 24 kinds. Start with id, kind, rect, focused, text; add fields by kind in later small commits.

### Phase 2: trace ring, error line, strict mode (about 220 lines, risk low-medium)
- Scope: src/core/io/app.c (record points in dispatch app.c:737-809, emit 449, load 339-398, set 19, focus),
  new trace.c (ring and JSON, about 80), include (+6 lines: lt_app_trace, lt_app_trace_json, lt_app_error,
  lt_app_strict), drive.c (cmd trace), tests/test_strict.c.
- Test (fails first): in strict mode, a spec with text txet=x fails to load and lt_app_error contains
  text# and txet and line 2. Today load returns true (measured in 1.3). Also: duplicate id, bind to a missing key.
- Risk: a branch per dispatch; trace off must cost nothing measurable. Check with tests/bench.c before and after.

### Phase 3: clock, random, headless ui (about 180 lines, risk low-medium)
- Scope: tty.c lt_now (32-37) calls the hook; ui.c (lt_ui_new_headless beside line 40; the timers at line 85
  use the hook; lt_ui_run is untouched); a new src/core/fx/clock.c (hook, xorshift, about 60); demo.c replaces
  srand/rand/time(NULL) with the lt_ functions; tests/test_clock.c.
- Test (fails first): lt_clock_fixed(0), lt_ui_every(1.0, fn), advance 3.5, step: fn ran 3 times. Today there is
  no way to write this test. Second test: demo --snapshot twice with a different wall time, md5 equal.
- Risk: a global hook is visible to code that already calls lt_now; default (NULL) path must stay CLOCK_MONOTONIC.

### Phase 4: UTF-8 widths and grapheme clusters (about 450 lines, risk high)
- Scope: canvas.c (rune_width at 30-39 public and extended; lt_text 183-195; lt_put 169-181; the cell pool;
  diff_core 322-364 compares clusters), a generated tables file src/core/io/uwidth.c (about 150 lines, from
  the Unicode data files via a script in tools/; not downloaded yet), input.c (13-31 cluster cursor),
  tests/test_utf8.c holding the 12 cases of 1.4. Callers of lt_utf8_width (52 uses in 32 files) change only
  through the function body.
- Test (fails first): the 12 probe cases with the expected values from 1.4; today 5 of 12 give a wrong width
  or a dropped rune (accent, rocket, family, skin tone, jamo, VS16).
- Risk: every widget that measures text changes if its text has clusters; layout in existing screenshots changes
  only for such text. Run the whole make test under ASAN and compare demo snapshots of phase 0 before and after.
  A terminal may disagree with the table (older terminals draw emoji at width 1); keep a width override in
  lt_caps (GUESS).

### Phase 5: i18n, plurals, timezones, locale time (about 420 lines, risk medium)
- Scope: new src/core/io/i18n.c (TSV parse, lt_tr, lt_trn, plural rules, lt_fmt; about 200), new
  src/widgets/datetime/tz.c (lt_localtime, lt_fmt_time; about 80), datepicker.c:76-78 and timepicker.c:46 read
  the catalog with the English defaults compiled in, filepicker.c error strings, maplabels.c reads lt_lang_set,
  tests/test_i18n.c, tests/test_tz.c.
- Test (fails first): pl catalog with key file.count.one/.few/.many: counts 1, 2, 5, 12, 22 pick one, few, many,
  many, few. lt_localtime(1735689600, Europe/Warsaw) hour differs from UTC by 1 (winter). Datepicker month in pl
  reads the catalog name. Today none of the functions exist.
- Risk: TZ handling by environment is process-wide (single thread assumed). Missing tzdata gives UTC and an
  error line (not tested here).

### Phase 6: theme files, spec dump, debug socket (about 380 lines, risk medium)
- Scope: theme.c (lt_theme_load, lt_theme_dump next to 245-297, about 90), tree.c (lt_app_spec_dump, lt_app_each,
  about 70), tty.c (lt_tty_watch(fd) and LT_EV_AUX at 400-420, about 40), ui.c (lt_ui_debug_listen, unix
  socket, about 120, behind -DLT_DEBUG_SOCKET), tests/test_theme.c, extend tests/pty_filepicker.py to talk to the
  socket and wait on a condition instead of fixed sleeps.
- Test (fails first): a theme text with accent = #zzz gives an error naming line 2; spec_dump round trip equal
  to tree_json; pty test: connect to the socket, send tree, got focus filepick, press down, got a changed
  selected. Today the pty test only greps stripped text after fixed sleeps (3.86 s wall).
- Risk: a second fd in the poll loop; resize and signal handling stay as they are. Socket file must be removed
  by the owner at exit; it lives under a directory the adapter owns.

Summary list (lines of C estimated, GUESS): P0 120, P1 600, P2 220, P3 180, P4 450, P5 420, P6 380; total about
2,370 lines on top of 17,464 (13.6 percent). P0-P3 alone, about 1,120 lines, give the agent everything in section 2
except the live socket.

## 5. How an MXP adapter would drive it

Adapter name tui, in crates/adapters/apps/ beside blender, emacs, godot and the others (that folder lists
blender, cascadeur, comfyui, dcc, emacs, gimp, godot, kicad, krita, scad, treejs). Tools:
  tui.start {cmd, args, cols, rows, mode:drive|live, sandbox:true}  -> session id
  tui.tree {id}   tui.press {id, keys}   tui.frame {id, styled}   tui.expect {id, ...}   tui.trace {id, last}
  tui.stop {id}   (stops only the process the adapter started, by session id)
Two modes:
- drive: runs the app as app --drive W H with plain pipes, speaks the JSON lines of 2.3. No pty, no escape
  parsing, fully deterministic after phase 3. Startup is 5.8 ms bare, 88.5 ms under bwrap (measured, 1.8).
- live: pty plus LT_DEBUG socket (phase 6). The pty gives the real escape stream for rendering bugs; the
  socket gives the tree. Rust has libc in Cargo.lock but no pty crate there, so openpty goes through libc
  (about 60 lines, GUESS) or through a small python helper like tests/pty_filepicker.py.
Sandbox: bwrap at /usr/bin/bwrap, as in docs/ISOLATION.md: --ro-bind / / --dev /dev --proc /proc --unshare-all
--die-with-parent, plus one --bind for a session directory that holds the socket and scratch files. Network off.
The tested nested case works (1.8).
Relation to the other UI libraries, from docs/ROADMAP.md:60 (the tree must stay compatible):
- lazyUI-rs (/data/dev/export/lazyUI-rs-public) already has tree_json, a script language and a Harness; the
  future lazyUI-rs monolith would expose the same commands, so one adapter serves both: tui.start with a
  different cmd. No code from lazyUI-rs is copied; only the JSON shape.
- lazywebui (docs/LAZYWEBUI.md:74-125, 160-190) has the tree as {t,k,props,c} and a test runner returning
  tree(), text(), press(act,arg). Mapping to the shared contract (GUESS, I read the doc, not the code):
  t to kind, k to id, props to the named fields, c to children. rect has no meaning in a browser, so rect is
  optional in the contract and the web side omits it. renderText(tree,width) in lazywebui is called the lazytui
  idea (line 183): the text frame from lazytui is the reference for what that function should print.
If the shape does not fit lazywebui, lazytui follows lazyUI-rs and a converter sits in the adapter.

## 6. Gaps found while using MXP

Frictions met while doing this audit (also the input for the ROADMAP wishlist rule):
- No C build or test snippet. ctest is cargo-only, so I wrote xargs loops for the 75-file build, the ASAN build
  and the 21 tests by hand (target-dev/lazytui-plan/build.cmds, san.cmds). A snippet ccq (cc over a file list,
  flags, output dir, timing) would have replaced all of it.
- Output is cut at 16,384 bytes with a note, and there is no range read tool for a file: I used sed -n and
  cut -c by hand. A snippet readr (path, from, to, max width) would do.
- timeout_s must be given twice for codemode.run (top level and inside args), and code is a JSON string, so
  backslashes in regexes fail with invalid parameters code -32602. Writing a long document means chunks of
  heredoc with escaped newlines. A tool codemode.write {path, text} would remove the quoting layer.
- Every codemode call prints a hint on stderr about graphify.show; after the first time it is noise.
- graphify.find without a project asks for one out of 51 (many are old copies, for example a folder named
  tui.stale-duplicate-of-lazytui); it cannot default to the cwd project, so I used rg.
- ast-grep run -p with a C call pattern (lt_app_dispatch with metavariables) printed nothing for src and
  tests; I fell back to rg counts. The sg alias is not installed (ast-grep 0.51.4 is).
- docs/ROADMAP.md is about 62 KiB; a read returns only the first 16 KiB, so finding the right row needs rg.
  The roadmap row says 126 files; I counted 125 (the 17,464 line figure matches).
- No pty tool: tests/pty_filepicker.py shows the need, and the adapter in section 5 would be the first.

## 7. Open questions (each with the default I would take)

1. Does AST mean the widget tree and spec as data (my reading) or a C source AST? Default: widget tree; the C
   AST is left to ast-grep and is not part of this plan.
2. Clock hook global or per app? Default: global hook (lt_now has no context argument; one thread).
3. Unicode tables: generated and vendored, or read from the system at run time? Default: generated by a script
   and vendored as a C file; the library keeps no runtime data files.
4. Debug socket compiled in by default? Default: off, -DLT_DEBUG_SOCKET in dev builds and in the adapter's build.
5. Who reads catalog and theme files? Default: the library parses text only, the caller reads the file (libc
   only, no path policy inside the library).
6. Fix the matrix dim colour (2.41:1 contrast)? Default: no, matrix stays as it is; add a matrix-hc theme later.
7. Strict mode default? Default: off in the library, on in every test (lt_app_strict(a, true) in the test helper).
8. Adapter first step: drive mode only (pipes, no pty) or both? Default: drive mode first, live mode after phase 6.

## 8. What I did not check

- The Unicode data files (EastAsianWidth, emoji-data, grapheme break rules): no download; table size and the
  cluster rules in 3.1 are from memory and are GUESSES. Real terminals differ on emoji width; I tested the
  library only, not any terminal.
- Frame cost of the cluster pool (no benchmark), and how many widgets read cell.ch directly (not counted).
- The kind_ops hooks of the 24 kinds: I read the struct, not each widget, so the work of the describe hook
  (phase 1) is estimated, not measured.
- lazyUI-rs beyond README.md lines 20-50, src/ui.rs:300-330, 1509-1560, 1790 and the script commands in
  src/headless.rs; lazywebui from docs/LAZYWEBUI.md only (no TypeScript code opened).
- tzdata presence in a bare container, TZ switching under threads, locale names outside en and pl.
- The 20 test files other than test_app.c and test_rob*.c; lean4/ (README only: nothing is proved);
  the stale copy of lazytui under /data/dev/base/holyC; the kitty keyboard protocol decoder.
- docs/ROADMAP.md was read to row 60 and by rg; the rest of its 62 KiB was not read.
- Nothing was run on a live terminal; all runs were --snapshot, probes, or a pty inside the sandbox.

## 9. Guesses in one list

AST meaning (1.9, 3.5); sizes of all phases (4); extra tree fields drawn and line (2.1); the type-token syntax
(2.2); got context of 3 lines (2.3); socket compile-time switch (2.6); cluster pool design and table size (3.1);
five plural rules (3.2); tz via TZ and libc (3.3); width override in lt_caps (phase 4); openpty size (5); the
lazywebui field mapping (5).
