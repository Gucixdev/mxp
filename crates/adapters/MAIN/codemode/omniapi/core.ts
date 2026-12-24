// The transport, the errors and the plan helpers are shared with the adapters (../adapters/core.ts): one module, so that
// `omni.*` and `adapters.*` in one script use the same bridge. Kept as a file so that `./core.ts` imports keep working.
export * from "../adapters/core.ts";
