// mxp-tool: {"about":"Search Gmail or Outlook, read only (adapters gmail, outlook). args: service (gmail|outlook), query?, limit?","net":[],"tags":"mail,adapters"}
const a = args ?? {};
const svc = a.service === "outlook" ? adapters.outlook : a.service === "gmail" ? adapters.gmail : null;
if (!svc) throw new Error("args.service is gmail or outlook");
console.log(JSON.stringify(await svc.search({ query: a.query, limit: a.limit })));
