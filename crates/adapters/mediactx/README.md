# mediactx

Images, video, audio, 3D models, fonts, OpenSCAD and Blender behind one server, with one call per job.

**For everyone.** Resize a photo, cut a clip, get stills from a video, check a 3D model is printable, shrink a font,
build a part from a few lines of code. The assistant describes the whole job once instead of running one tiny command
after another, which saves time and tokens.

**For engineers.** One Python 3.11 script, run by `uv` with its dependencies declared in the file header (`mcp`,
`pillow`, `av`, `trimesh`, `fonttools`). Each library is imported inside the tool that needs it, so a call that only
probes an image never loads the 3D stack. Tools take a pipeline (a list of steps), not a single operation.

## Try it

`mediactx.scad`, `{"code": "cube([10,20,5]);", "out": "/path/to/box.stl"}`:

```json
{"out": "/path/to/box.stl", "bytes": 1485}
```

`mediactx.probe`, `{"path": "/path/to/box.stl"}`:

```json
{"kind": "mesh", "vertices": 8, "faces": 12, "bounds": [[0,0,0],[10,20,5]], "watertight": true, "volume": 1000.0}
```

The model can check that the box it made is closed (`watertight`) and has the volume it expected (10 x 20 x 5 =
1000) without opening any viewer.

## Tools

| Tool | What it does |
|---|---|
| `probe` | What a file is, in one line of JSON: image size, audio or video streams and duration, mesh counts and bounds, font family and glyphs. Use it first. |
| `image` | A list of steps (resize, fit, crop, filters and more) applied in order, in one call. |
| `video` | Cut, scale, change fps or speed, mute or keep only audio, in one ffmpeg run; the `out` extension picks the format (mp4, webm, gif, mp3, wav). |
| `frames` | Still frames from a video (one every `every_s` seconds, at most `limit`): look at a video without watching it. |
| `mesh` | Load STL, OBJ, PLY, GLB/GLTF, OFF or 3MF (others through the assimp CLI), apply operations, export. |
| `font` | Font facts, and a subset font that keeps only the characters you need. |
| `scad` | Render OpenSCAD code or a `.scad` file to stl, 3mf, off or a png picture. |
| `blender` | Run Python with the full `bpy` API in a headless Blender, in a child process, never in your open Blender. |

## Good to know

- Output goes to `~/.local/share/mxp/media` unless you give `out` (override: `MXP_MEDIA_DIR`).
- `video` needs `ffmpeg`, `scad` needs `openscad` on your PATH. The first `blender` call fetches `bpy` into uv's cache
  (a few hundred MB), later calls reuse it.
- Python 3.15 lazy imports were tried and do not work with `mcp` yet, so imports stay inside the functions.
