# external

Small helpers around the model: shrink noisy output, cut rambling from text, save a checkpoint of your work.

**For everyone.** Three little tools that save money and lose nothing. One squeezes a wall of repeated log lines
into a few. One removes the "Sure! I would be happy to help!" padding from text. One saves a snapshot of your files
and the chat so you can get back to it.

**For engineers.** Rule based, local, no model inside. English and Polish. State lives in `~/.local/share/mxp/external`
(override: `MXP_EXTERNAL_DIR`).

## Try it

`external.lean`, `{"text": "compiling a\ncompiling a\ncompiling a\nwarning: x 1\nwarning: x 2\n<red>error<reset>: boom\n"}`
(with real colour codes in the text):

```
compiling a  (x3)
warning: x 1  (x2, digits differ)
error: boom
-- 83 -> 63 bytes, ~5 tokens saved
```

`external.terse`, `{"text": "Sure! I would be happy to help. Basically, the build is actually failing because of a missing file. Let me know if you need anything else!"}`:

```
I would be happy to help. The build is failing because of a missing file.
-- 65 bytes, ~17 tokens saved
```

Note what stayed: `terse` works from fixed rules and kept "I would be happy to help." It removes what the rules name,
nothing more.

## Tools

| Tool | What it does |
|---|---|
| `lean` | Strips colour codes, folds repeated lines (also lines that differ only in digits) into one with a count, prunes noise. Takes `text` or a `path`; `max` caps the result. |
| `terse` | Removes filler openers and closers, padding words and phrases, in English and Polish. |
| `checkpoint` | `save` copies files or folders (and optionally the newest session transcript) into a named folder with a manifest; `list` shows them; more actions restore or inspect. |

`checkpoint list` returns entries like `{"checkpoint": "20261223-222449-mxp-readme", "files": 1, "note": "live test", "session": false}`.

## Good to know

- The token counts are estimates (bytes divided by a constant), good for comparing, not for billing.
- `cargo test -p external` runs 5 tests.
