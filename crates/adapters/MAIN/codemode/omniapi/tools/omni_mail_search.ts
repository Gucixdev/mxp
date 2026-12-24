// mxp-tool: {"about":"Search Gmail or Outlook, read only (omniapi mail). args: service (gmail|outlook), query?, limit?","net":[],"tags":"mail,omniapi"}
const a = args ?? {};
const svc = a.service === "outlook" ? omni.mail.outlook : a.service === "gmail" ? omni.mail.gmail : null;
if (!svc) throw new Error("args.service is gmail or outlook");
console.log(JSON.stringify(await svc.search({ query: a.query, limit: a.limit })));
