# markitdown

Turn any document or video link into Markdown the model can read.

**For everyone.** PDFs, Word and PowerPoint files, spreadsheets, web pages, e-books, images with text, audio and
YouTube videos are hard for an assistant to read as they are. This turns them into plain text with headings and
tables intact. For a video it gives the title, the channel and the full transcript.

**For engineers.** A thin Rust server over Microsoft's [markitdown](https://github.com/microsoft/markitdown), started
through `uvx`, plus `yt-dlp` for video subtitles. Big results are written to a file and the reply points to it, so a
long PDF does not flood the context.

## Try it

`markitdown.convert`, `{"source": "/path/to/README.md", "max": 300}`:

```
# MXP, the model extension protocol

One MCP backbone in Rust (`mxp`, formerly own-mcp) and the servers that run on it. ...

... 16323 bytes cut, all of it in ~/.local/share/mxp/markitdown/bade08ffb4137496.md ...
```

`markitdown.info` shows what it runs:

```
uvx --from markitdown[pdf,docx,pptx,xlsx,xls,outlook,youtube-transcription] markitdown
markitdown 0.1.10
```

## Tools

| Tool | What it does |
|---|---|
| `convert` | A file, folder-less path or URL to Markdown. `max` limits what is returned, `out` writes it to a file. |
| `video` | A video link as one Markdown file: title, channel, date, duration, description, and the subtitles (manual or automatic) as a transcript. |
| `info` | The command and version in use. |

## Good to know

- Needs `uv` (and `yt-dlp` for `video`). `uvx` downloads markitdown on first use; everything is free.
- Settings: `MXP_MARKITDOWN` (the command), `MXP_MARKITDOWN_EXTRAS` (which format extras), `MXP_MARKITDOWN_DIR`
  (where long results go), `MXP_YTDLP`.
- `cargo test -p markitdown` runs 2 tests.
