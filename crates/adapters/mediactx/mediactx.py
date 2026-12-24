# /// script
# requires-python = "==3.11.*"
# dependencies = ["pillow", "av", "trimesh", "fonttools", "brotli", "markitdown[pdf,docx,pptx,xlsx,xls,outlook]"]
# ///
"""mediactx: one MCP server for documents, library docs, licences, images, video, meshes, fonts, OpenSCAD and Blender.

Six tools: read, docs, license, probe, edit, make. Run: uv run --script mediactx.py (MXP starts it that way).
This file is only the protocol loop and the tool list; it imports nothing but json, os and sys. Each tool lives in
mx/<name>.py and is imported on its first call, so tools/list never loads pillow, av, trimesh or markitdown.
`python3 mediactx.py --manifest` prints the tool list as tools.json.
"""
import json
import os
import sys


def _tool(name, desc, props, req):
    return {"name": name, "description": desc, "inputSchema": {"type": "object", "properties": {k: {"type": t, "description": d} for k, (t, d) in props.items()}, "required": req}}


_MAX = ("integer", "reply limit in characters, default 10000")
_OUT = ("string", "write the result to this file")

TOOLS = [
    _tool("read", "Document, web page or video link to Markdown: pdf docx pptx xlsx html csv json epub zip; YouTube and other video sites give title, chapters, transcript. Long text is cut and the whole saved to a file.",
          {"source": ("string", "file path or http(s) URL"), "max": _MAX, "out": ("string", "write the whole Markdown here, the reply is only its start"), "lang": ("string", "video subtitle languages, default en,pl")}, ["source"]),
    _tool("docs", "Current docs of a library from Context7 (your question leaves the machine). lib is a name (react) or an id (/vercel/next.js).",
          {"lib": ("string", "library name or Context7 id"), "q": ("string", "one question, e.g. how to set up auth with JWT"), "version": ("string", "only if not the latest"), "max": _MAX}, ["lib", "q"]),
    _tool("license", "SPDX licence help, offline. q is detected: `MIT` facts; `mit or apache-2.0` validate and normalize; `GPL-3.0-only, Apache-2.0 -> MIT` can inbound go into outbound; `permissive` or `gnu` search; `MIT text` full text; `need patent grant` recommend. Not legal advice.",
          {"q": ("string", "licence id, SPDX expression, `A, B -> C`, search words, or a need"), "link": ("string", "for `->`: static (default) or process"), "holder": ("string", "for `text`: copyright holder"), "year": ("string", "for `text`: year"), "out": _OUT}, ["q"]),
    _tool("probe", "Facts about a local file in one line: image size, audio/video streams and duration, 3D mesh bounds and volume, font family. Use before edit.",
          {"source": ("string", "file path")}, ["source"]),
    _tool("edit", "Change an image, video/audio, 3D mesh or font; the kind comes from the extension, the format of out. do = steps joined by `;`. image: resize 800x|x600|800x600|50%, fit WxH, crop L,T,R,B, rotate DEG, flip h|v, gray, blur R, sharpen, bright F, contrast F, quality N. video: cut 10-30, scale 640, fps N, speed F, mute, audio, frames 5 (a still every 5 s). mesh: scale F, center, rotate x|y|z DEG, flip_normals, fill_holes. font: subset TEXT. convert: change nothing, only the format.",
          {"source": ("string", "file path"), "do": ("string", "steps, e.g. `resize 800x; gray`"), "out": ("string", "result file, default in the media dir")}, ["source", "do"]),
    _tool("make", "Build a 3D part from code: OpenSCAD by default (out: stl 3mf off png svg dxf); code that uses bpy runs in headless Blender and may use OUT. source is code or a path to a .scad or .py file.",
          {"source": ("string", "code or file path"), "out": ("string", "result file, default in the media dir"), "size": ("string", "png size, default 800x600"), "defs": ("object", "OpenSCAD -D values")}, ["source"]),
]

# first guess of a weak model -> the real name
ALIAS = {
    "source": ("path", "url", "file", "input", "src", "uri", "filepath", "code", "text"),
    "lib": ("library", "name", "library_id", "id", "package"),
    "q": ("query", "question", "topic", "expression", "license", "id"),
    "do": ("steps", "ops", "op", "action", "operation", "commands"),
    "out": ("output", "dest", "to", "out_path", "output_path"),
}
GROUP = {t["name"]: t["name"] for t in TOOLS}
_mods = {}


def call(name, args):
    if name not in GROUP:
        raise ValueError(f"no tool {name!r}; tools: {', '.join(GROUP)}")
    props = next(t for t in TOOLS if t["name"] == name)["inputSchema"]["properties"]
    args = dict(args or {})
    for real, alts in ALIAS.items():
        if real in props and real not in args:
            for a in alts:
                if a in args and a not in props:
                    args[real] = args.pop(a)
                    break
    if name not in _mods:
        import importlib

        _mods[name] = importlib.import_module("mx." + name)
    return _mods[name].run(args)


def handle(msg):
    m, i = msg.get("method"), msg.get("id")
    if m == "initialize":
        v = (msg.get("params") or {}).get("protocolVersion") or "2025-06-18"
        return {"protocolVersion": v, "capabilities": {"tools": {}}, "serverInfo": {"name": "mediactx", "version": "0.1.0"}, "instructions": "read: documents, pages, videos to Markdown. docs: library docs. license: SPDX help. probe/edit/make: media and 3D. Every tool takes `source` (or lib/q/do), no flags needed."}
    if m == "tools/list":
        return {"tools": TOOLS}
    if m == "ping":
        return {}
    if m == "tools/call":
        p = msg.get("params") or {}
        try:
            real, sys.stdout = sys.stdout, sys.stderr  # a library that prints must not corrupt the protocol
            try:
                text = call(p.get("name"), p.get("arguments"))
            finally:
                sys.stdout = real
            return {"content": [{"type": "text", "text": text}]}
        except Exception as e:  # Fail carries a fix-it message; anything else gets its type name
            from_mx = type(e).__name__ == "Fail"
            return {"content": [{"type": "text", "text": str(e) if from_mx else f"{type(e).__name__}: {e}"}], "isError": True}
    if i is None:
        return None  # notification
    raise KeyError(m)


def main():
    if "--manifest" in sys.argv:
        print(json.dumps({"tools": TOOLS}, indent=2))
        return
    out = sys.stdout
    for line in sys.stdin:
        if not line.strip():
            continue
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        try:
            res = handle(msg)
            if msg.get("id") is None or res is None:
                continue
            reply = {"jsonrpc": "2.0", "id": msg["id"], "result": res}
        except KeyError as e:
            reply = {"jsonrpc": "2.0", "id": msg.get("id"), "error": {"code": -32601, "message": f"method not found: {e.args[0]}"}}
        out.write(json.dumps(reply, ensure_ascii=False, separators=(",", ":")) + "\n")
        out.flush()


if __name__ == "__main__":
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    main()
