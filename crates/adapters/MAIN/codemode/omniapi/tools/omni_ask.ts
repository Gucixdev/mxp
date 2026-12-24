// mxp-tool: {"about":"Ask any LLM provider that has a key (omniapi llm.ask: failover, continuation). args: prompt, model?, system?, task?, paid?","net":[],"tags":"llm,omniapi"}
const a = args ?? {};
if (typeof a.prompt !== "string" || !a.prompt) throw new Error("args.prompt is required");
const r = await omni.llm.ask({ prompt: a.prompt, model: a.model, system: a.system, task: a.task, paid: a.paid === true });
console.log(JSON.stringify({ text: r.text, provider: r.provider, model: r.model, tokens: r.tokens, tried: r.tried }));
