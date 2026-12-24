The `docs` tool of mediactx (library docs from Context7) moved to codemode as `adapters.context7` (TypeScript, crates/adapters/MAIN/codemode/adapters/context7); mediactx no longer offers it.
This is the original Python code (`mx/docs.py`, a frozen copy of `mx/common.py`) and its two tests, kept as the reference of what the tool did: name to id, ask, cut long answers.
Run its tests with `python3 -m pytest -q -p no:cacheprovider tests` from this folder; `MXP_LIVE=1` also calls the real Context7.
