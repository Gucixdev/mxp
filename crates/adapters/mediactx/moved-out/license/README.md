The `license` tool of mediactx moved to codemode as `adapters.license` (TypeScript, crates/adapters/MAIN/codemode/adapters/license); mediactx no longer offers it.
This is the original Python code (`mx/license.py`, the SPDX tables, a frozen copy of `mx/common.py`) and its two tests, kept because the codemode test still runs this Python live and compares answers.
Run its tests with `python3 -m pytest -q -p no:cacheprovider tests` from this folder; the codemode adapter test and `build-data.ts` read `../../../../mediactx/moved-out/license/mx`.
