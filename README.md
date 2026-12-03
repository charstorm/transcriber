# transcriber

A lightweight, handsfree speech-transcription desktop app built with
[Tauri](https://tauri.app/). A compact, frameless, always-on-top window that
records the moment it launches, runs voice-activity detection locally, and sends
each speech segment to an OpenAI-compatible chat-completions endpoint for
transcription.

> Name is not final — currently `transcriber`. To rename later, change
> `productName`/`identifier` in `src-tauri/tauri.conf.json`, the `package`/`lib`
> names in `src-tauri/Cargo.toml` (and the `*_lib::run()` call in `main.rs`), and
> the window `title`.

## How it works

The audio pipeline runs entirely in the web frontend:

1. **Capture + VAD** — [`@ricky0123/vad-web`](https://github.com/ricky0123/vad)
   (Silero VAD via onnxruntime-web/WASM) captures the mic and emits speech
   segments.
2. **Encode** — each segment is converted to 16 kHz mono WAV → base64.
3. **Transcribe** — queued segments are sent one at a time to the configured
   endpoint (default: OpenRouter). Chat models also receive a short excerpt of
   the preceding transcript and return its exact continuation, including the
   punctuation and whitespace needed at the join.
4. **Display** — the chat model supplies sentence and paragraph breaks. The
   app adds a space at a chunk boundary when a letter or digit would otherwise
   touch the previous text. The dedicated transcription endpoint starts each
   chunk on a new line. On that route the app sends the optional `language`
   from config.yaml and the words of the configured voice commands as
   `keyterms` (single words only; the API rejects phrases). If a model rejects
   keyterms, the request is retried without them.

Rust (Tauri) provides the native window, the clipboard (auto-copy on close),
and — on Linux — auto-grants the WebKitGTK microphone permission.

### Local Nemotron

Check **Local** in the title bar to transcribe on this computer without an API
key. Nemotron uses modified beam search and biases recognition toward the
configured voice command phrases. It keeps up to 500 ms of microphone audio
before detected speech and passes the full trailing audio captured during the
VAD's wait of at least one second.
The checkbox persists across launches. Uncheck it to use the configured remote
model.

Local recognition runs in Rust with Sherpa-ONNX. On Linux, put the 160 ms INT8
model files in `${XDG_DATA_HOME:-~/.local/share}/com.medrenova.transcriber/models/`, inside
a folder named `sherpa-onnx-nemotron-speech-streaming-en-0.6b-160ms-int8-2026-04-25`.
You can also set `TRANSCRIBER_NEMOTRON_MODEL_DIR` to the absolute directory
containing `tokens.txt` and the encoder, decoder, and joiner ONNX files.
Existing setups can still set `TRANSCRIBER_LOCALASR_DIR` to use the model under
that project's `models/` directory.

### VAD/onnx assets are vendored, not CDN

`scripts/copy-vad-assets.mjs` copies the VAD worklet, Silero model, and the
matching onnxruntime WASM out of `node_modules` into `public/vad/` so the app
works fully offline. It runs automatically before `dev` and `build`.

## Configuration

Open the ⚙ button in the titlebar. Settings persist in `localStorage`:

- **Endpoint URL** — any OpenAI-compatible `chat/completions` URL.
- **API Key** — sent as `Authorization: Bearer …`.
- **Model** — e.g. `google/gemini-2.5-flash`.
- **Output tags** (main window, remembered between runs) — wrap everything the
  app sends out (close paste, both voice commands, copy) as `<voice>` or
  `<comments>`, each tag on its own line, or send it plain with Direct. The
  default is `<voice>`.
- **Auto-record on launch** — start listening as soon as the app opens.
- **Auto-copy on close** — copy the transcript to the clipboard when closing.

## Shortcuts (in-app, fixed for now)

| Key | Action |
| --- | --- |
| `Ctrl+M` | Start / stop recording |
| `Ctrl+C` | Copy transcript |
| `Ctrl+X` | Cut transcript |
| `Ctrl+L` | Clear transcript |
| `Esc` | Copy (if auto-copy on) & quit |

## Develop

```bash
npm install
npm run tauri dev      # launches the app (needs a display)
```

## Build

```bash
npm run tauri build    # produces a bundled binary for the current platform
```

## Platform support / roadmap

- **Linux** — primary target (developed on Wayland).
- **Windows** — planned next; the core is platform-agnostic, only bundling and
  the Linux-only mic-permission hook need adjustment.
- **Global shortcuts** — planned (`tauri-plugin-global-shortcut`); currently
  in-app only.
- **Configurable shortcuts** — planned; currently fixed.
- **Auto-paste** — intentionally deferred (not portable).
