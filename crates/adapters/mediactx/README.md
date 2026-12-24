# mediactx

One server for reading, looking things up and converting: documents, web pages and videos to Markdown, library docs,
images (Pillow, and ImageMagick for svg, heic, avif, jxl, psd, pdf and more), video, 3D models, fonts and where to find
free ones, OpenSCAD and Blender. Six tools. Software licences are not here any more: they are the codemode adapter
`adapters.license` (the Python code stays in `moved-out/license/`, see below).

**For everyone.** Ask the assistant to read a PDF, find out how a library works today, shrink a photo, turn an SVG logo
into a padded PNG, find an installed font under the SIL Open Font License that has Polish letters, cut a clip or build a
part from a few lines of code. Each job is one call.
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
| tools | 14: probe image video frames mesh font scad blender (Python), convert video info (Rust), resolve docs license (Rust) | 6: `read` `docs` `probe` `edit` `make` `fonts` |
| tool list, bytes of names, descriptions, schemas | 12223 (about 3060 tokens) | 3654 (about 913 tokens; 3544 with `license` and without ImageMagick and `fonts`; `tools.json` 5263 to 5353 bytes) |
| start until `tools/list` answers | mediactx 0.61 s; the two Rust servers 0.003 s | 0.029 to 0.040 s (7 runs) |
| first call that loads a library | n/a | `read` 1.3 s (markitdown), `probe` or `edit` on an image 0.3 s, `make` 1.1 s; later calls 0.00 to 0.02 s |
| ImageMagick call, svg to png with `density`, `pad` and `tint` | n/a | 121 ms (one `magick` process; `probe` of an svg 11 ms) |
| `fonts` over 986 installed fonts (647 families) | n/a | 0.9 s cold (every name table read with `struct`), 0.08 s warm; no library imported |

The old Python server answered in 0.61 s because it imported the `mcp` package (about 0.55 s with its imports). The Rust servers started
faster, but a model paid for 14 tool descriptions on every conversation.

## Try it

`make`, `{"source": "cube([10,20,5]);", "out": "box.stl"}`:

```
out=box.stl bytes=1485 vertices=8 faces=12 bounds=[0.0,0.0,0.0]..[10.0,20.0,5.0] watertight=yes volume=1000.0
```

The model sees that the box is closed and has the volume it expected (10 x 20 x 5 = 1000) in the same reply, without
opening a viewer.

`edit`, `{"source": "logo.svg", "do": "density 192; pad 240x240 white; tint blue 30", "out": "logo.png"}` (a 100x50 SVG;
Pillow cannot read SVG, so this goes to ImageMagick), then `probe` of the SVG:

```
out=logo.png size=240x240 bytes=132 via=imagemagick
kind=image format=SVG size=100x50 mode=sRGB frames=1 via=imagemagick bytes=112
```

`fonts`, `{"license": "ofl", "has": "żółw", "limit": 3}`, then `{"license": "freefont"}` on a machine without GNU FreeFont
(nothing was installed; the second reply is the package to install):

```
104 fonts: ofl=104 freefont=0 free=0 other=0 unknown=0 (showing 3)
Adwaita Mono | Bold | OFL-1.1 | /usr/share/fonts/Adwaita/AdwaitaMono-Bold.ttf
Adwaita Mono | Bold Italic | OFL-1.1 | /usr/share/fonts/Adwaita/AdwaitaMono-BoldItalic.ttf
Adwaita Mono | Italic | OFL-1.1 | /usr/share/fonts/Adwaita/AdwaitaMono-Italic.ttf

0 fonts: ofl=0 freefont=0 free=0 other=0 unknown=0
FreeFont is not installed. On Arch and derivatives: pacman -S gnu-free-fonts (licence GPL-3.0-or-later with font exception, https://www.gnu.org/software/freefont/)
```

## Tools

Every tool takes `source` (a path or a link) or, for `docs` and `fonts`, `lib` and `q`; `fonts` needs no argument. Output goes to `out` when you
give it, otherwise to `~/.local/share/mxp/media` (`MXP_MEDIA_DIR`) under a name that is the same for the same input.
Wrong but obvious argument names (`path`, `url`, `file`, `query`, `steps`) are accepted.

| Tool | Call | What you get |
|---|---|---|
| `read` | `{"source":"report.pdf"}` or a link; optional `max`, `out`, `lang` | The document, web page or video as Markdown. Video sites (YouTube, Vimeo, Twitch, TikTok and more) give title, chapters and a transcript from the subtitles; the video itself is never downloaded. Text longer than `max` (10000 characters) keeps head and tail and the whole goes to a file named in the reply. |
| `docs` | `{"lib":"tokio","q":"spawn a task"}` | Current docs from Context7. `lib` is a name or an id such as `/vercel/next.js`; a name is resolved to the best id in the same call and the reply starts with the id and the other candidates. |
| `probe` | `{"source":"clip.mp4"}` | One line of facts: image size (svg, heic, avif, jxl, psd, exr, tga, jp2 through `magick identify`), audio and video streams and duration, mesh counts, bounds, volume, font family, style, glyphs and licence. |
| `edit` | `{"source":"photo.png","do":"resize 800x; gray"}` | Changes an image, video, audio file, mesh or font; the kind comes from the extension and the format from the extension of `out`. Steps are joined by `;`: image `resize 800x`, `fit WxH`, `crop L,T,R,B`, `rotate`, `flip`, `gray`, `blur`, `sharpen`, `bright`, `contrast`, `quality`, and the ImageMagick ones `trim [5%]`, `pad WxH [COLOR]`, `tint COLOR [PCT]`, `sheet COLS [CELL]` (contact sheet of the frames of a gif, up to 64), `density DPI` (svg and pdf raster size); video `cut 10-30`, `scale 640`, `fps`, `speed`, `mute`, `audio`, `frames 5` (a still every 5 s); mesh `scale`, `center`, `rotate z 90`, `flip_normals`, `fill_holes`; font `subset TEXT`; `convert` changes nothing but the format. Images stay with Pillow when the source and `out` are png, jpg, gif, webp, bmp, tif or ico and no step is ImageMagick's; otherwise `magick` does it and the reply ends in `via=imagemagick`. A vector or camera source with no `out` becomes a png (heic a jpg). |
| `fonts` | `{"license":"ofl","has":"ąęż"}` | Installed fonts from fontconfig, one row per font `family \| style \| licence \| file`, with a first line of counts by licence class. Filters: `q` (words of the family or style), `style`, `license` (`ofl`, `freefont`, `free` for any free licence, `other`, `unknown`), `has` (characters the font must cover), `limit` (40). The licence is read from the name table of the file (ids 0, 13, 14). Without GNU FreeFont, `license=freefont` says so and names the package. |
| `make` | `{"source":"cube([10,20,5]);"}` | OpenSCAD code, or a path to a `.scad` file, to stl, 3mf, off, png, svg or dxf by the extension of `out`; `defs` sets `-D` values, `size` the png size. Code that uses `bpy` runs in a headless Blender in a child process and may use `OUT` for the output path. |

A mistake returns the fix: `read` without a source says ``pass `source`, e.g. {"source":"report.pdf"} or ...``, `resise 10`
says `did you mean 'resize'?` and lists the steps with an example.

## What it runs on

Free and local, except `docs` (the hosted Context7 API; your question leaves the machine).

| Dependency | Used for |
|---|---|
| `markitdown` with `pdf`, `docx`, `pptx`, `xlsx`, `xls`, `outlook` extras (MIT, Microsoft) | `read`: documents and pages; pulls pdfminer.six, mammoth, python-pptx, openpyxl, pandas, xlrd, olefile, magika and onnxruntime |
| `pillow` (MIT-CMU) | `edit` and `probe` on images |
| `av` (PyAV, BSD-3-Clause) | `probe` of audio and video, `edit` with `frames`; its wheels bundle FFmpeg libraries, check their terms before you redistribute |
| `trimesh` (MIT) | meshes: load, edit, export, volume |
| `fonttools` and `brotli` (MIT) | fonts: facts, subset, woff and woff2 |
| `ffmpeg` program | `edit` on video and audio |
| `magick` program (ImageMagick 7; `MXP_MAGICK` overrides the command; licence: the ImageMagick License, Apache-style) | `edit` and `probe` for svg, heic, avif, jxl, psd, pdf, exr, xcf, tga, dds, jp2 and the steps `trim`, `pad`, `tint`, `sheet`, `density`. Which formats work depends on the delegates built into your copy: `magick -list format` is read once per run. Missing: the error names the package `imagemagick` |
| `gs` (Ghostscript, AGPL-3.0-or-later), optional | reading the first page of a PDF; without it the error says so |
| `fc-list` and `fc-match` (fontconfig) | `fonts` |
| `openscad` program | `make` |
| `yt-dlp` program (`MXP_YTDLP` overrides the command; `uvx yt-dlp` when it is not installed) | `read` of video links |
| `bpy` | `make` with Blender code; fetched by uv on the first call (a few hundred MB, cached), never installed with the server |
| `assimp` program, optional | meshes in formats trimesh cannot read |

`CONTEXT7_API_KEY` raises the Context7 rate limit, `CONTEXT7_API_URL` points at another compatible API.

## ImageMagick: what is checked

`magick` can read scripts and fetch URLs from a file name, so no text from the caller becomes an option or a prefix:

- A path that starts with `@`, `-` or `|`, holds a control character, or (for names that can reach `magick`) holds any of
  `: [ ] % * ? { }` is refused before anything runs: `msl:x`, `url:http://...`, `label:@/etc/hostname`, `x.png[0]`. The
  error says what was refused. The same holds for `out`. Names of video, audio, mesh and font files keep their `: [ ]`.
- The path is made absolute and gets a coder prefix chosen from its extension (`SVG:/abs/a.svg[0]`, `PNG:/abs/o.png`). Only
  the first frame is read, except by `sheet`.
- Steps are parsed to numbers, and colours are matched against `none`, a name of letters or `#hex`. The argument list is built
  from those; `pad 10x10 red -write x.png` and `trim 5%\n-script x` are errors and `magick` is not started.
- `mx/magick/policy.xml` is put first in `MAGICK_CONFIGURE_PATH`. It denies the coders MSL, MVG, TEXT, TXT, LABEL, CAPTION,
  PANGO, SCRIPT, URL, HTTP, HTTPS, FTP, EPHEMERAL, INLINE and a few more, the paths `-`, `fd:*`, `@*`, `|*`, `*../*`, and
  sets the limits memory 2 GiB, map 4 GiB, disk 8 GiB, time 120 s, 4 threads, 256 frames, 64 kpx per side. Every call also
  passes `-limit` for the five main ones. The system policy is still read after it.
- Checked on ImageMagick 7.1.2-36: the policy blocks `msl:`, `mvg:` and `text:` and stops `https://` from starting `curl`.
  It does not stop `ephemeral:` or `vid:` (they are not coders in this build); those are kept out only by the path rules above.
  An SVG with an external entity (`<!ENTITY x SYSTEM "file:///etc/hostname">`) fails to render through librsvg, with or without the policy.
- `bright` is `-evaluate Multiply` and `contrast` is `-brightness-contrast 0x((F-1)*100)`, an approximation of Pillow's
  contrast; `tests/test_magick.py` renders ten steps in both backends and allows 6 percent of the pixels to differ.

## Licences

The `license` tool is gone: it is the codemode adapter `adapters.license` (TypeScript, 10 tests). Calling `license` here returns
a message that names it. The Python code (`license.py`, `spdx.tsv` with 740 licences, `exceptions.tsv` with 86) is kept in
`moved-out/license/`, because the codemode test `adapters/license/adapter.test.ts` runs it and compares the answers.

## Files

- `mediactx.py`: protocol loop and tool list. `python3 mediactx.py --manifest` prints `tools.json`, the manifest the
  gateway reads (`mxp manifest` can write the same).
- `mx/`: one module per tool, plus `common.py` for shared helpers. New: `im.py` (ImageMagick: path checks, step to argument
  translation, `identify`, contact sheet), `fonts.py` (fontconfig search, name table reader, licence classes, FreeFont hint),
  `magick/policy.xml` (the ImageMagick security policy above).
- `moved-out/license/`: the licence tool, moved and not deleted: `mx/license.py`, the two tables, a frozen `common.py`, its
  two tests and a README. Run its tests with `python3 -m pytest -q -p no:cacheprovider tests` in that folder.
- `tests/` and `check`: `./check` runs 117 tests (21 `fonts`, 79 ImageMagick, 17 the rest; 1 live test is skipped) with pytest
  through uv; it adds `fonttools` (MIT) to build the font fixtures. They drive the server over stdio with
  `tests/mcpclient.py` against a private media dir and HOME (uv keeps its real cache), with a fake Context7, a fake yt-dlp and a fake
  `magick` that logs its arguments, so they need no network and never touch a running gateway. Two of them are the lazy proof: one fails when a heavy import appears at
  module level, one runs the server with plain `python3` (none of the dependencies installed) under `-X importtime`
  and requires `tools/list` and a `fonts` search to work without loading pillow, av, trimesh, numpy, fontTools or markitdown.
  `MXP_LIVE=1 ./check` also calls the real Context7. `tests/helpers.py` holds what the three test files share.
- `python3 tests/mcpclient.py uv run --script mediactx.py` prints the tool list size and the start time.

## Good to know

- Python 3.15 `lazy import` was tried earlier and does not work with the `mcp` package yet; the server no longer uses
  that package, so the plain function-level imports stay.
- The first start after a change of the dependency list makes uv install them (a few seconds, once).
- The old `markitdown` and `refs` Rust servers are merged into this one; their code is not in the workspace any more.
- GNU FreeFont: on Arch it is the package `gnu-free-fonts` (repository extra, GPL-3.0-or-later, 3.19 MiB to download, 6.65 MiB
  installed). `fonts` does not need it: without it `license=freefont` returns 0 fonts and this hint. The rule that marks a font as
  FreeFont (family FreeSans, FreeSerif or FreeMono, or a GPL text with a font exception and the Free Software Foundation) was tested on generated fonts only.
- `edit` of a PNG with a palette (what `magick` writes by default) failed in `bright`, `contrast`, `blur` and `sharpen` with
  "image has wrong mode"; the picture is converted to RGB first now.
