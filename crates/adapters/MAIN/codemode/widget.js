// codemode widget: usage stats and saved snippets.
// Runs in the dashboard's sandboxed frame with `own` and `root`; own.call() reaches only this server's tools.
root.innerHTML = `
  <div style="display:flex;gap:.5em;margin-bottom:.6em;align-items:center">
    <button class=a data-v=heatmap title="Runs by weekday and hour">heatmap</button>
    <button class=a data-v=top title="Most used commands">top commands</button>
    <button class=a data-v=recent title="Latest runs">recent</button>
    <button class=a data-v=fails title="Runs that failed">fails</button>
    <input type=text id=q placeholder="search saved snippets" style="margin:0;flex:1">
  </div>
  <pre id=out>…</pre>`;
const out = root.querySelector("#out");
const show = (p) => p.then((r) => { out.textContent = r.text || "(empty)"; }, (e) => { out.textContent = "error: " + e.message; });
const stats = (view) => show(own.call("stats", { view }));
root.querySelector("div").onclick = (e) => { if (e.target.dataset.v) stats(e.target.dataset.v); };
root.querySelector("#q").oninput = (e) => {
  const q = e.target.value.trim();
  show(own.call("snippet", q ? { action: "search", query: q } : { action: "list" }));
};
own.on("show", () => stats("heatmap"));
stats("heatmap");
