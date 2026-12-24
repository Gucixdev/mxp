# Skills in bstruct: measure, split into chunks, retrieve, surface, review

A measured design. Nothing in it is built; the numbers come from transcripts, the live store and the public
`claude-skills` repo, read on 2026-12-24. Scope: usage measurement, chunking, retrieval, what a session start injects,
lifecycle proposals. Not here (own rows in [ROADMAP.md](ROADMAP.md)): publishing public and private, `bwrite`, the push
layer through the gateway, SQL and the widget. Where this doc meets them it says so.

## 1. What was measured and how

| Source | What was read | Limit |
|---|---|---|
| `~/.claude/projects/**/*.jsonl` | only structured fields: tool name `Skill` and its `skill` argument, `skill_listing.names`, `invoked_skills[].name`, timestamps, session id. No message text was read or printed. | 108 files (29 main sessions, 79 subagent files carry the parent session id), 2026-11-23 to 2026-12-24. Older sessions are gone. A skill typed as a slash command by the user is not a `Skill` call and is not counted (needs message text: NOT CHECKED). |
| `~/.local/share/mxp/bstruct/bstruct.db` | opened read-only | live file, it changed by a few bytes during the work (claude 7,655 to 7,659) |
| `bstruct.find` | the real tool through the gateway, 14 phrases | one run each, no repeats |
| `Gucixdev/claude-skills` | `bin/skills-find`, `bin/skills-retrieve`, `evals/retrieval*.tsv`, `evals/recall` (385 files fetched with `forge.grab`) | public copy, run once on a 12-thread machine |

The scripts are in `target-dev/skills-design/` (`usage.py`, `usage2.py` to `usage4.py`, `dbstat.py`, `digest.py`,
`chunker.py`, `replica.py`, `life.py`, `dups.py`); they are not committed. A codemode snippet `skillusage` is the way to
keep the first one.

## 2. Usage: 21 of 47 skills were used, 26 never

The user has 47 skill folders with a `SKILL.md`. In the 29 sessions there are 162 `Skill` calls; 24 sessions made at
least one. 159 of the calls name one of his skills, 3 name others (`dataviz` 2, `plugin-authoring` 1).

| Skill | Priority | Sessions | Uses | Last used |
|---|---|---|---|---|
| workflow | 0 | 20 | 24 | 2026-12-23 |
| rules | 0 | 20 | 24 | 2026-12-23 |
| code | 0 | 20 | 23 | 2026-12-23 |
| claude | 0 | 20 | 23 | 2026-12-23 |
| karpathy | 0 | 18 | 22 | 2026-12-23 |
| own-toolchain | 1 | 11 | 11 | 2026-12-23 |
| machine | 1 | 6 | 6 | 2026-12-24 |
| whiteboard-programming | 1 | 4 | 5 | 2026-12-05 |
| skill-everything | 1 | 3 | 4 | 2026-12-24 |
| publish-anything | 1 | 3 | 3 | 2026-12-23 |
| which-license | 2 | 2 | 2 | 2026-12-05 |
| teardown | 2 | 2 | 2 | 2026-12-12 |
| godot | 2 | 2 | 2 | 2026-12-18 |
| ui, paying-demand, model-surgery, ml-engineer, gael, founder, ecommerce, cleandocs | 2 | 1 each | 1 each | 2026-11-24 to 2026-12-06 |

Never used in 29 sessions (26): unslop-anything, skillmaxxing, ship-anything, seed, scrape-everything, reanimate, rea,
orchestrator, nonconformist, languages, hardware-anything, external-toolchain, evolve, economist,
distribute-everything, designer, decide, day-trader, conventions, cli-everything, bash-everything,
automate-everything, audit-everything, ask-older-brother, announce-anything, alienspace.

What the numbers say:

- By priority: p0 5 of 5 used, p1 5 of 9, p2 11 of 30, p3 0 of 1, p5 0 of 1 (`designer` has no priority: its
  `SKILL.md` and `index.html` are 0 bytes and bstruct refused to import it).
- Beyond the five p0 skills the user's skills were loaded 41 times in 18 sessions (0 to 5 distinct per session). The
  never-used set holds 320,380 of 723,865 body bytes in the store (44%) and 50 of the 130 parts.
- The never-used skills were visible: every one of the 47 is named in the start list (`skill_listing.names`) in 14 to
  27 of the 29 sessions (the 14s are skills added late). Visible and never loaded is a routing problem, not a hiding
  problem. The start list costs 29,816 to 30,251 bytes per session (535 initial listings, 227 to 286 skills); the 47
  skills of the user are 9,570 of the 29,816 bytes in one listing (32%), 1,581 of them for the 26 never-used.
- Search by tag: before this work `bstruct.find` was called 2 times in 29 sessions (both in the session that built it,
  with 4 `put`), `bstruct.get` 0 times, with a `tag` argument 0 times. `bin/skills tags` 2 calls and `bin/skills ls`
  3 calls, in at most 4 sessions. `bin/skills find` 9 calls, all in one session. The Skill tool is the only path in use
  (162 calls). The claim in the user's wish is true: no session searched by tag.
- Parts are invisible: the `Skill` tool loads `SKILL.md` only, so which part (`rules/discipline`) helped cannot be
  read from transcripts. `Read` of a file inside a skill folder happened in 8 skills, at most 4 sessions each.
- 18 of 29 sessions called all five p0 skills. The client then re-attaches the loaded text (`invoked_skills`: 347
  attachments, 275 of them holding each p0 skill, about 9.5 per session). Whether each one costs tokens again: NOT
  CHECKED.

## 3. How bstruct stores and searches today

Source: `crates/adapters/MAIN/bstruct` (1,104 lines in `main.rs`, `store.rs`, `doc.rs`).

- One table `recs(name, version, kind, about, tags, requires, priority, body, hash, deleted, ts)`; every changed text is
  a new version; the same text again is not (FNV-1a over kind, about, tags, requires, priority, body). FTS5 table
  `rec_fts(name, about, tags, body)`, tokenizer `porter unicode61`, holds the current version only. `rates` holds
  ratings (0 rows today).
- Kinds: `skill`, `playbook`, `hook`, `eval`. All 177 rows are `skill`. Part = a record named `name/part` (import of
  `references/*.md`), priority 9, `tags` copied from the parent, `about` made as `name (part)` or taken from the first heading of the part.
- `find`: BM25 with weights name 10, about 5, tags 3, text 1, moved by `(avg rating - 3) * 0.5`. All words must match
  (each as a prefix, `"word"*`); only when that finds nothing, any word. `tag` is an exact filter on the tag words. No
  words lists by priority. No stop words, no chunks, no embedding, no byte cap (only `limit`, 1 to 50).
- `get`: digest (text before `<!-- digest -->`, else up to the second heading, at most 60 lines), `requires` and what is
  missing, outline of parts with line counts; `part=` one section or `name/part`.
- Store today: 177 records (47 top-level, 130 parts), 723,865 body bytes, 10,067 lines, 224 distinct tags (142 used
  once, `dev` on 27 of 47), 46 of 47 top-level tagged.

Weak spots, each measured:

1. The digest is empty for most skills. Only `code` has the mark. Digest bytes: code 1,180, karpathy 385, claude 324,
   workflow 76, rules 74 (a heading and one line). `get` shows the outline instead of the content that matters.
2. 114 of 130 parts have an `about` that is auto-made (`rules (discipline)`) or at most 20 bytes; the weight 5 field
   carries no words. 47 of the 130 parts are over 4,000 bytes (largest 12,496); 25 of the 47 top-level over 4,000.
3. 64% of `rules` (4,279 of 6,690 bytes) is its `Parts` link list; `claude` is mostly a map (2,798 bytes of one
   section). Index text is loaded as if it were instruction.
4. All-words-first has no fallback once it finds anything, so a longer natural phrase can return a wrong record
   (section 4).

## 4. `bstruct.find` on real task phrases

Ten phrases written for this test (two in Polish), top 3 of `limit=3`. A part record of the expected skill counts as a
hit. The phrases share words with the skill descriptions, so the rate is an upper bound.

| Phrase | Expected | Top 3 returned | Hit |
|---|---|---|---|
| write a commit message and push to github | conventions | conventions, publish-anything, conventions/email | 1 |
| scan the repo for secrets and personal paths before making it public | publish-anything | publish-anything | 1 |
| quantize a model to 4 bit gguf for 4 GB VRAM | model-surgery | model-surgery, model-surgery/quant, model-surgery/split | 1 |
| add a GDScript addon to my Godot project | godot | godot, godot/blender, languages/others | 1 |
| rewrite this GUI app as a single bash script | bash-everything | bash-everything, rea, languages/bash | 1 |
| find an app idea from 1 star reviews that already earns money | paying-demand | paying-demand, ecommerce | 1 |
| which license should I pick for this code | which-license | workflow/vibemix | 0 |
| uporzadkuj dokumentacje repo, README jest nieaktualny | cleandocs | cleandocs, external-toolchain, audit-everything | 1 |
| get data out of a website into a table | scrape-everything | scrape-everything, ui, reanimate | 1 |
| make the attention kernel faster and catch up with llama.cpp | ml-engineer | ml-engineer, model-surgery/linear-attention, languages/cpp | 1 |

Hit rate 9 of 10 in the top 3 (top 1: 9 of 10). Four more phrases that do not copy description words (`my name is in
the git history, is it safe to make the repo public`, `should I build this product idea or kill it`, `how do I get rid
of a file without rm`, `my terminal editor does not start`) found publish-anything (1), founder (1), rules/trash-not-rm
(2, parent `rules` 3), own-toolchain (1): 4 of 4.

A stricter and independent test: the 30 task lines of `claude-skills/evals/retrieval.tsv` and `retrieval-heldout.tsv`
(written for another ranker) run through a replica of `Store::find` (same FTS5 table, same weights, same AND then OR;
not the tool itself, `replica.py`):

| Level | Top 3 | Top 1 |
|---|---|---|
| right skill (any record of it) | 24 of 30 (80%) | 22 of 30 |
| right part (the exact `name/part` or `SKILL.md`) | 15 of 30 (50%) | not counted |

The misses: `what format should my commit message have` returns `code/thinking` (all words match it as prefixes, so
the OR step never runs), `which license` returns `workflow/vibemix`, and `which free API providers ...` returns
`code/test`. Search quality at skill level is acceptable; the gap is that nobody calls it (section 2) and that it
answers with whole records.

## 5. What `skills find` and `skills retrieve` do (claude-skills)

- `bin/skills-find` (123 lines, Python): chunks every `SKILL.md` and `references/*.md` at headings, cuts a section at
  blank lines after about 700 bytes, drops a chunk that only lists links, BM25 (k1 1.5, b 0.75) over lower-cased words
  with the heading counted three times, output capped by bytes (default 3,000), `path:line  score` before each chunk.
  984 chunks, 612,191 bytes, median 472 characters, largest 4,275.
- `bin/skills-retrieve` (229 lines): the same chunks; weighted reciprocal rank fusion (constant 60) of the BM25 ranking
  (weight 0.3) and cosine over all-MiniLM-L6-v2 embeddings (weight 1.0), the encoder written in numpy on the local
  Hugging Face cache (88 MB), vectors cached by chunk hash (384 dimensions, 1.5 MB for 984 chunks). Without the model
  it falls back to words and says so. `--lexical`, `-k`, `-m`, `-s`, `--json`.
- `evals/retrieval.tsv` and `retrieval-heldout.tsv`: 15 lines each, `TASK<TAB>PATH`, the path being the file whose chunk
  must be in the first k (a suffix match); the first set was looked at while tuning, the second was not. `evals/recall`
  prints recall@3 and @5 per ranker.

Run on 2026-12-24 (30 cases, file level):

| Ranker | recall@3 | recall@5 |
|---|---|---|
| `find` (BM25 over chunks) | 17 of 30 (57%): 7/15 and 10/15 | 18 of 30 (60%) |
| `retrieve --lexical` | 17 of 30 | 18 of 30 |
| `retrieve` (words + embeddings) | 22 of 30 (73%): 10/15 and 12/15 | 26 of 30 (87%) |

Cost of the vote: first embedding of about 300 new chunks took 3 min 34 s (24 CPU minutes); a warm query takes 0.31 s
(1.1 s the first call, 0.08 s lexical), and one answer of 3 chunks was 2,368 bytes. All 1,058 chunks of the store
would need about 12 minutes once (estimate: 0.71 s per chunk), then only edited chunks. A background process started
from the sandbox did not survive the end of the call; the run had to be in the foreground.

## 6. Design

### 6.1 Chunks are derived, the record stays the source

`recs.body` is not touched. A new table is rebuilt for a record on every `put` that makes a new version, in the same
transaction (determinism: dropping the table and rebuilding gives the same rows).

```
chunks(id TEXT PRIMARY KEY, rec TEXT, version INT, ord INT, type TEXT, title TEXT,
       line_from INT, line_to INT, bytes INT, tags TEXT, text TEXT)
chunk_fts(title, tags, text)        -- FTS5, porter unicode61, current versions only
uses(rec, part, session, ts, how)   -- how: skill-tool, find, get, push, transcript
```

`id` is `name#slug-of-title` (`rules#never`), stable across versions while the title stays. `line_from` and `line_to`
map a chunk back to the source lines, so a chunk is always a quotation of its record, never a rewrite.

Split rules (a prototype in `chunker.py` gave the sizes below):

1. Cut at headings of level 2 and 3 outside code fences (the function `headings` of `doc.rs` already does this).
2. A section over 1,200 bytes is cut at blank lines near 700 bytes; never inside a fence; a section with no blank
   line is cut at a line. Hard maximum 1,500 bytes, except one fenced block, which stays whole.
3. A piece under 150 bytes joins the next piece of its section (55 of 1,058 today).
4. A section whose lines are all links to parts is type `index`: stored, not indexed, shown only by `get`.
5. Each chunk keeps its heading line first, and the record's `about` and tags are in the index, not repeated in the
   text.

Prototype result over the 177 records (cap 1,200): 1,058 chunks, 722,301 bytes, median 522, 90th percentile 1,362,
largest 4,570 (a link list); 82 chunks over 1,500 bytes, 15 over 2,500. With rule 4 and the fence exception the large
tail is mostly index sections.

### 6.2 Types and sizes

| Type | What it holds | Target bytes | Maximum | Where it comes from |
|---|---|---|---|---|
| `instruction` | what to do or never do; imperative; one idea | 300 to 700 | 1,200 | cut from the skill |
| `expertise` | facts, techniques, tables, background, checked | 500 to 1,000 | 1,500 | cut from the skill |
| `example` | a worked case or code with its caption | 400 to 1,200 | 1,500 (one fence may exceed) | cut from the skill |
| `experience` | a dated lesson with a `trigger`, linked to a skill | 200 to 400 | 600 | not cut: the mem0 kind `experience`, linked by `skill:`; filled by the lessons path of the publish row |
| `index` | link lists | any | none | cut, not indexed |

The type of a cut chunk comes from the author when present (a line `<!-- type: example -->` under the heading) and
otherwise from a suggestion. The suggestion in the prototype (code fence share, words such as trap or measured,
bullet share) gave: 609 expertise, 383 instruction, 33 example, 33 experience; the one of the 33 experience chunks that was inspected
(`rules` `Parts`, 4,279 bytes) is an index list, wrongly typed; the rest were not checked. Its accuracy was not measured (no hand labels): NOT CHECKED. So the plan does not trust it: `put
action=chunks name=X` prints the plan (type, title, bytes) and writes nothing; the user or the model fixes it with the
marker. Honest expectation: skills are mostly instructions and expertise; real experience chunks appear only when
lessons are linked (the publish row, part 4).

### 6.3 Retrieval

`find` gains `type`, `max_bytes`, `level` (`record` default for compatibility, `chunk`) and keeps `tag`, `kind`,
`limit`. Steps for `level=chunk`:

1. Words: lower-case, drop stop words (about 60 English and 40 Polish; the list is data in `doc.rs`), keep the rest.
2. Candidates: `chunk_fts` with all remaining words joined by OR, `bm25(title 8, tags 3, text 1)`, top 50. A chunk that
   has every word gets a bonus (score times 1.5). No AND-first gate, so `which license should I pick for this code`
   becomes `license pick code`.
3. Record route: the existing record-level BM25 (name 10, about 5, tags 3) top 10 adds a bonus to its chunks, so a
   skill whose description matches pulls its best chunks up.
4. Tags: a query word that is a tag and carries weight (used by at most 10 of the 47 skills; `dev` on 27 does not)
   adds the tag bonus. `tag=` stays an exact filter and, for chunks, matches the tags of the record. Tags in the
   index already get idf, so a tag used once is the strongest term; 142 of 224 tags are used once, which is a list to
   prune (lifecycle).
5. Optional vote (phase 2): vectors in `chunk_vec(chunk_id, model, dim, vec BLOB)`, cosine in Rust, fused with the
   lexical rank by weighted reciprocal rank (60; lexical 0.3, dense 1.0 as `skills-retrieve`). The model stays outside
   bstruct (it has no model and no network inside): a helper on PATH, `bembed`, a port of the 229-line retrieve script
   (`requires: ?cmd:bembed`), is called with a 2 s limit; on no answer the lexical rank is the answer and the line says
   `lexical`. Free and local only. Gate: ship it only when it beats the lexical rank on the eval set below by at least
   3 of 30 cases (the public repo's numbers: 17 to 22).
6. At most 2 chunks per record in the top k, so one long skill does not fill the answer.
7. Output, one block per chunk, ranked, capped:

```
rules#never  instruction  v1 p0  612 B  rules.md:21-34  score 7.4
<the chunk text, heading first>
...
[3 chunks, 2,368 of 3,000 bytes; next: get rules#never | find ... max_bytes=6000]
```

### 6.4 Byte cap

Default `max_bytes` 3,000 (the value of both claude-skills scripts; one measured answer of 3 chunks was 2,368), range 300
to 12,000. Chunks are added in rank order until the next would pass the cap; the first chunk is always shown, cut at a
line boundary with a note `cut, get ID for the rest`, so a large chunk cannot return nothing. The header line counts.
The cap is the same on `get part=` (cap 6,000, outline for the rest).

### 6.5 Start of the session: inject chunks, not five skills

Today `session-start` tells the model to load the priority-0 skills, which the model does with five `Skill` calls. Bytes
of the five (size 3,319 to 8,015 each on disk; loaded content is the same without the header):

| Record | Body bytes | Loaded content (median) | Instruction chunks | Parts |
|---|---|---|---|---|
| claude | 7,659 | 7,637 | none (`How to use them` 1,050 is replaced by the routing line) | 1 (2,723) |
| code | 2,685 | 2,752 | 1,091 + 532 + 394 + 453 = 2,470 | 17 (79,745) |
| karpathy | 3,517 | 3,576 | four rules 363 + 417 + 567 + 581 = 1,928 | 0 |
| rules | 6,690 | 6,758 | `Never` 1,356 + `Always` 975 = 2,331 | 11 (30,493) |
| workflow | 2,671 | 2,742 | `Always` 1,589 | 10 (34,393) |
| Total | 23,222 | 23,465 | 8,318 (four skills) | 147,354 |

Proposed `SessionStart` hook output: `find always=true max_bytes=9000` (a flag on a chunk, set by the author with
`<!-- always -->`), plus one routing line. The `claude` skill's map is replaced by the start list the client already
gives and by `bstruct.find`; its routing line is about 300 bytes (estimate).

| Case | Bytes at start | Change |
|---|---|---|
| now, a session that loads all five (18 of 29) | 23,465 | |
| always chunks 8,318 + routing line 300 | 8,618 | -14,847 (-63%) |
| the same plus the first prompt's chunks (`UserPromptSubmit`, cap 3,000; the push-layer row) | at most 11,618 | -11,847 (-50%) |
| average over all 29 sessions: now 462,148 / 29 | 15,936 | |
| average with the hook in every session | 8,618 | -7,318 (-46%) |

The average saves less than the per-session figure because the hook also runs in the 5 sessions that loaded nothing.
Two parts of the saving are certain (rules `Parts` 4,279 bytes and the `claude` map are indexes); the rest depends on
whether the model keeps the same behaviour with the rules cut to instructions. That needs paired sessions: NOT
CHECKED. Latency of a call from a hook through the gateway: NOT CHECKED (row 58 lists it too). The hook lives outside
the repo, so the user installs it with `!`; the hook needs an off switch (an environment variable, name to choose).

### 6.6 Lifecycle: only proposals

A new action `put action=review n=20` (reads `uses`, `recs`, `chunks`; writes nothing) returns a list. Each line has
the name, the reason, the evidence and the proposed step. Steps are `rewrite-about`, `split`, `merge`, `archive`. A step
never runs by itself; the user accepts it with a normal `put`. Nothing is deleted: `archive` is a new version with
`state=archived` (a new column, default `active`; `find` skips archived unless `state=any`), all versions stay, and the
record count before and after a review is equal.

| Check | Reason | Today's result |
|---|---|---|
| `unused` | no use in the last N sessions and imported at least 14 days ago | N=29 (whole window): 26 of 47; N=20: 29; N=10: 36; N=5: 37 |
| `empty` | body empty or import refused | `designer` (0 bytes) |
| `no-about` | `about` auto-made or under 20 bytes | 114 of 130 parts |
| `heavy` | a top-level record over 8,000 bytes | own-toolchain 9,935, reanimate 9,622, ecommerce 8,491 |
| `duplicate` | share of 4-word shingles of the smaller record found in another (cross-skill) | none at 30% with 6-word shingles; best pair `rules/research` and `rules/rtfm` at 14% |
| `tag-noise` | a tag used once on a record that has 10 or more tags | 142 tags used once; one record has 54 tags |

The measured fact for lifecycle: near duplicates are not the problem (one pair at 14%), unused skills are. The 26
unused hold 320,380 bytes, and nothing says why. The first step is not archive but `rewrite-about`: a skill the
start list names with a weak line is never loaded. N should be read against 29 sessions in 32 days.

## 7. Tests: red first, then green

Each test is written before the change and must fail for the stated reason today. Fixtures are small in-memory stores
as in `store.rs`; the eval file is a copy of the 30 public lines plus the 14 phrases of section 4 (44 lines),
kept as `crates/adapters/MAIN/bstruct/evals/find.tsv` (`TASK<TAB>record or part`), run by a test that prints recall.

| Test | Red today | Green when |
|---|---|---|
| `which_license_phrase_finds_it` | top 3 for `which license should I pick for this code` is `workflow/vibemix` | `which-license` in the top 3 |
| `eval_recall_chunk_lexical` | part-level top 3: 15 of 30 (replica) | at least 22 of 30 (what the public ranker reaches with embeddings) with words, tags and stop words only |
| `eval_recall_vote` (phase 2, skipped without `bembed`) | not applicable | at least 3 more cases than the lexical run, else the vote is not shipped |
| `chunks_quote_the_source` | no chunker | every chunk equals `body` lines `line_from..line_to`; the chunks of a record in order cover it, apart from `index` sections |
| `chunks_stay_small` | median 522, 82 chunks over 1,500 | no chunk over 1,500 bytes except a single fence; median under 800 |
| `chunks_rebuild_is_identical` | not applicable | drop `chunks`, rebuild: same ids, same text; `recs` rows unchanged (count and hashes) |
| `new_version_replaces_chunks` | not applicable | after a changed `put`, `find` returns the new chunk, not the old; `get version=1` still reads the old body |
| `answer_is_capped` | `limit=50` on a long skill returns the whole records | `max_bytes=1000` gives at most 1,000 bytes and a first chunk that is cut, not dropped |
| `tag_filter_returns_chunks_of_that_tag` | `tag=git limit=10` returns 10 records, 8 of them parts that only inherit the tag | with `type=instruction` only matching chunks, none from a record without the tag |
| `always_chunks_fit_the_hook` | not applicable | `find always=true max_bytes=9000` returns all always chunks of the fixture and at most 9,000 bytes; a smaller cap drops chunks and says so |
| `session_start_bytes` | 23,465 bytes for the five bodies | output of the hook on the real store is at most 9,000 bytes (measured, printed) |
| `review_never_deletes` | not applicable | `review` on a fixture with 3 unused records lists them; `count()` and every `hash` are equal before and after; `archive` accepted by `put` keeps all versions |
| `uses_are_logged` | `get` leaves no trace | a `get` and a `find` add rows to `uses` with part, session and time |

A real-store check, not a unit test: the `session_start_bytes` line and the eval recall are printed by one command and
pasted into the ROADMAP row when the work is done; a claim without them is not made.

## 8. Size of the work (estimates, lines)

| Part | Lines |
|---|---|
| `chunk.rs`: split, fence rule, suggestion, markers | 200 |
| `store.rs`: tables, rebuild in `put`, chunk `find`, tag bonus, grouping, cap | 230 |
| `main.rs`: new arguments, `chunks` preview, `always`, `review` | 140 |
| `uses` log and `skillusage` snippet | 80 |
| tests and eval file | 320 |
| phase 2: vectors and cosine in Rust | 90 |
| phase 2: `bembed` helper (port of `skills-retrieve`) | 150 (Python) |

Phase 1 about 970 lines, against 1,104 in the crate now. Order: tests red, chunker, chunk `find` with the eval gate,
`always` and the hook text, `uses` and `review`, then the vote if the gate says so.

## 9. Open questions, with defaults

1. Where does the usage log live? Default: a `uses` table in `bstruct.db`, filled by `find` and `get` themselves and by
   an offline transcript count (this doc's `usage.py`, as a snippet). The alternative, a mem0 experience, cannot hold
   counts per session cheaply.
2. Who assigns chunk types? Default: the author, by marker, with the suggestion shown in the `chunks` preview; the
   suggestion is not used silently until 40 hand-labelled chunks give it at least 80% per type.
3. Embedding vote now or later? Default: later, behind the 3-case gate, as an optional helper; phase 1 is words, tags
   and stop words, which are free and need no model.
4. Which chunks are `always`, and the cap? Default: the instruction chunks measured above (8,318 bytes) with a cap of
   9,000; shrink toward 4,000 only after the eval and a week of paired sessions. Rules and workflow chunks are changed
   by proposals only.
5. What does `archive` do to the client's own start list? Default: it only hides the record in `find`; the skill folder
   stays and stays in the client list until the exporter of the shared-structure row writes the folder. The number to
   watch is `unused` at N=29, with `rewrite-about` tried first.

## 10. Not checked

- Skills the user typed as slash commands (need message text). Whether `invoked_skills` re-attachments cost tokens
  each time. Latency of `bstruct.find` from a hook. Model behaviour with fewer bytes at start. Accuracy of the type
  suggestion. Embedding recall on the bstruct chunks themselves (the 22 of 30 is the public repo's own chunks). Sessions
  older than 2026-11-23. The count of `find` calls includes this task's own calls after the first measurement; the
  figure of 2 calls is the one taken before them.
