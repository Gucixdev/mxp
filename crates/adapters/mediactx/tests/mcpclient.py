"""A small stdio MCP client, used by test_mediactx.py and by `python3 tests/mcpclient.py CMD...` to time tools/list. No dependencies."""
import json
import subprocess
import sys
import time


class Client:
    def __init__(self, cmd, env=None):
        self.t0 = time.perf_counter()
        self.p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env)
        self.n = 0
        self.init = self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}})
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params=None):
        self.n += 1
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params or {}}) + "\n")
        self.p.stdin.flush()
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise RuntimeError("server closed: " + self.p.stderr.read()[-2000:])
            m = json.loads(line)
            if m.get("id") == self.n:
                if "error" in m:
                    raise RuntimeError(m["error"])
                return m["result"]

    def tools(self):
        return self.rpc("tools/list")["tools"]

    def call(self, name, args):
        """(text, is_error)"""
        r = self.rpc("tools/call", {"name": name, "arguments": args})
        return "\n".join(c["text"] for c in r["content"]), bool(r.get("isError"))

    def close(self):
        self.p.stdin.close()
        self.p.wait(15)
        return self.p.stderr.read()


if __name__ == "__main__":
    times = []
    for _ in range(7):
        c = Client(sys.argv[1:])
        tools = c.tools()
        times.append(time.perf_counter() - c.t0)
        c.close()
    size = sum(len(json.dumps(t, separators=(",", ":"))) for t in tools)
    print(f"tools {[t['name'] for t in tools]}\nbytes {size} (~{size // 4} tokens)\nstart to tools/list, seconds, sorted: {[round(x, 3) for x in sorted(times)]}")
