# mediactx

One server for reading, looking things up and converting: documents, web pages and videos to Markdown, library docs,
software licences, images, video, 3D models, fonts, OpenSCAD and Blender. Six tools.

**For everyone.** Ask the assistant to read a PDF, find out how a library works today, check whether you may mix a GPL
library into an MIT project, shrink a photo, cut a clip or build a part from a few lines of code. Each job is one call.
The tools are made so that the first guess of a small model works: one `source` argument that can be a path or a link,
short step lists instead of nested options, and error messages that contain the call that fixes the mistake.

**For engineers.** One Python 3.11 package run by `uv run --script mediactx.py`; the dependencies are declared in the
file header, so uv installs them once and reuses them. The server speaks MCP over stdio with the standard library only
(no `mcp` package): `mediactx.py` holds the protocol loop and the tool list and imports `json`, `os` and `sys`. Each
tool is a module in `mx/` that is imported on its first call, and every heavy library is imported inside the function
that needs it. A test fails if a library outside the standard library appears at module level.

## Numbers

Measured on this machine, warm uv cache, 5 to 7 runs, from process start to the answer of `tools/list`:

| | before (3 servers) | after |
|---|---|---|
| tools | 14: probe image video frames mesh font scad blender (Python), convert video info (Rust), resolve docs license (Rust) | 6: `read` `docs` `license` `probe` `edit` `make` |
| tool list, bytes of names, descriptions, schemas | 12223 (about 3060 tokens) | 3544 (about 890 tokens) |
| start until `tools/list` answers | mediactx 0.61 s; the two Rust servers 0.003 s | 0.031 to 0.035 s |
| first call that loads a library | n/a | `read` 1.3 s (markitdown), `probe` or `edit` on an image 0.3 s, `make` 1.1 s, `license` 0.1 s; later calls 0.00 to 0.02 s |

The old Python server answered in 0.61 s because it imported the `mcp` package (about 0.55 s with its imports). The Rust servers started
faster, but a model paid for 14 tool descriptions on every conversation.

## Try it

`make`, `{"source": "cube([10,20,5]);", "out": "box.stl"}`:

```
out=box.stl bytes=1485 vertices=8 faces=12 bounds=[0.0,0.0,0.0]..[10.0,20.0,5.0] watertight=yes volume=1000.0
```

The model sees that the box is closed and has the volume it expected (10 x 20 x 5 = 1000) in the same reply, without
opening a viewer.

`license`, `{"q": "GPL-3.0-only, Apache-2.0 -> MIT"}`:

```
into MIT (permissive), static:
GPL-3.0-only (strong-copyleft): no - strong-copyleft would force the whole result to GPL-3.0-only; take the idea, write your own code
Apache-2.0 (permissive): yes - permissive: keep its notice; the combined work is effectively governed by Apache terms too
not legal advice
```

## Tools

Every tool takes `source` (a path or a link) or, for `docs` and `license`, `lib` and `q`. Output goes to `out` when you
give it, otherwise to `~/.local/share/mxp/media` (`MXP_MEDIA_DIR`) under a name that is the same for the same input.
Wrong but obvious argument names (`path`, `url`, `file`, `query`, `steps`) are accepted.

| Tool | Call | What you get |
|---|---|---|
| `read` | `{"source":"report.pdf"}` or a link; optional `max`, `out`, `lang` | The document, web page or video as Markdown. Video sites (YouTube, Vimeo, Twitch, TikTok and more) give title, chapters and a transcript from the subtitles; the video itself is never downloaded. Text longer than `max` (10000 characters) keeps head and tail and the whole goes to a file named in the reply. |
| `docs` | `{"lib":"tokio","q":"spawn a task"}` | Current docs from Context7. `lib` is a name or an id such as `/vercel/next.js`; a name is resolved to the best id in the same call and the reply starts with the id and the other candidates. |
| `license` | `{"q":"MIT"}` | `q` is detected: an id gives facts, `mit or apache-2.0` is validated and normalized, `A, B -> C` says whether A and B may go into a project under C (`link: process` for a separate program), `permissive` or `gnu general` searches, `MIT text` returns the licence text (with `holder`, `year`, `out` it fills and writes a LICENSE file), `need patent grant` recommends. |
| `probe` | `{"source":"clip.mp4"}` | One line of facts: image size, audio and video streams and duration, mesh counts, bounds, volume, font family. |
| `edit` | `{"source":"photo.png","do":"resize 800x; gray"}` | Changes an image, video, audio file, mesh or font; the kind comes from the extension and the format from the extension of `out`. Steps are joined by `;`: image `resize 800x`, `fit WxH`, `crop L,T,R,B`, `rotate`, `flip`, `gray`, `blur`, `sharpen`, `bright`, `contrast`, `quality`; video `cut 10-30`, `scale 640`, `fps`, `speed`, `mute`, `audio`, `frames 5` (a still every 5 s); mesh `scale`, `center`, `rotate z 90`, `flip_normals`, `fill_holes`; font `subset TEXT`; `convert` changes nothing but the format. |
| `make` | `{"source":"cube([10,20,5]);"}` | OpenSCAD code, or a path to a `.scad` file, to stl, 3mf, off, png, svg or dxf by the extension of `out`; `defs` sets `-D` values, `size` the png size. Code that uses `bpy` runs in a headless Blender in a child process and may use `OUT` for the output path. |

A mistake returns the fix: `read` without a source says ``pass `source`, e.g. {"source":"report.pdf"} or ...``, `resise 10`
says `did you mean 'resize'?` and lists the steps with an example.

## What it runs on

Free and local, except `docs` (the hosted Context7 API; your question leaves the machine) and `license ... text` (one
file from the spdx/license-list-data repository on GitHub; only the id leaves).

| Dependency | Used for |
|---|---|
| `markitdown` with `pdf`, `docx`, `pptx`, `xlsx`, `xls`, `outlook` extras (MIT, Microsoft) | `read`: documents and pages; pulls pdfminer.six, mammoth, python-pptx, openpyxl, pandas, xlrd, olefile, magika and onnxruntime |
| `pillow` (MIT-CMU) | `edit` and `probe` on images |
| `av` (PyAV, BSD-3-Clause) | `probe` of audio and video, `edit` with `frames`; its wheels bundle FFmpeg libraries, check their terms before you redistribute |
| `trimesh` (MIT) | meshes: load, edit, export, volume |
| `fonttools` and `brotli` (MIT) | fonts: facts, subset, woff and woff2 |
| `ffmpeg` program | `edit` on video and audio |
| `openscad` program | `make` |
| `yt-dlp` program (`MXP_YTDLP` overrides the command; `uvx yt-dlp` when it is not installed) | `read` of video links |
| `bpy` | `make` with Blender code; fetched by uv on the first call (a few hundred MB, cached), never installed with the server |
| `assimp` program, optional | meshes in formats trimesh cannot read |

The SPDX list (`mx/spdx.tsv`, 740 licences, and `mx/exceptions.tsv`, 86 exceptions) is a file in the package. The
family and compatibility rules in `mx/license.py` are a quick reading, not legal advice; this part is meant to grow.
`CONTEXT7_API_KEY` raises the Context7 rate limit, `CONTEXT7_API_URL` points at another compatible API.

## Files

- `mediactx.py`: protocol loop and tool list. `python3 mediactx.py --manifest` prints `tools.json`, the manifest the
  gateway reads (`mxp manifest` can write the same).
- `mx/`: one module per tool, plus `common.py` for shared helpers.
- `tests/` and `check`: `./check` runs 17 tests (and 1 live test, skipped) with pytest through uv. They drive the server over stdio with
  `tests/mcpclient.py` against a private media dir and HOME, with a fake Context7 and a fake yt-dlp, so they need no
  network and never touch a running gateway. Two of them are the lazy proof: one fails when a heavy import appears at
  module level, one runs the server with plain `python3` (none of the dependencies installed) under `-X importtime`
  and requires `tools/list` and `license` to work without loading pillow, av, trimesh, numpy, fontTools or markitdown.
  `MXP_LIVE=1 ./check` also calls the real Context7.
- `python3 tests/mcpclient.py uv run --script mediactx.py` prints the tool list size and the start time.

## Good to know

- Python 3.15 `lazy import` was tried earlier and does not work with the `mcp` package yet; the server no longer uses
  that package, so the plain function-level imports stay.
- The first start after a change of the dependency list makes uv install them (a few seconds, once).
- The old `markitdown` and `refs` Rust servers are merged into this one; their code is not in the workspace any more.
