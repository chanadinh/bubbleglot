# Manga Translator

Translates English manga and comic pages into Vietnamese, on your own computer. It reads the
bubbles, translates them with a local [Ollama](https://ollama.com) model, and letters the result to
fit each bubble or box. Your originals are never changed. For Mac (Apple silicon) and Windows 10/11.

## Use it

1. Install Ollama and get a model. The app looks for one called `heretic`; choose any other in Options.

   ```
   ollama pull hf.co/llmfan46/Qwen3.5-9B-Ultra-Uncensored-Heretic-GGUF:Q4_K_M
   ollama cp hf.co/llmfan46/Qwen3.5-9B-Ultra-Uncensored-Heretic-GGUF:Q4_K_M heretic
   ```
2. Open the app and drop in a folder of PNG, JPG or WebP pages.
3. Press Translate. Pages are saved in a folder next to yours, ending in `-translate`.
4. Click a bubble to change its words or mood. The app remembers your corrections for later pages.

The apps are not signed. On a Mac, allow it in System Settings > Privacy & Security. On Windows,
choose More info, then Run anyway.

The Windows window has not been tested on a real PC yet.

## Fonts

Each mood has its own font, listed in `fonts.json`. The fonts are not included. Install them, or on
Windows put them in a `fonts` folder next to the app. Without them a system font is used.

To use other fonts, save your own `fonts.json` in `~/Library/Application Support/Manga Translator/`
(Windows: `%APPDATA%\Manga Translator\`).

## Build it

Needs Rust. `src/` does the work and `ui/` is the window, shared by both versions.

- `./build-mac.sh` makes the Mac app
- `./build-windows.sh` makes the Windows app, on a Mac with `brew install rustup mingw-w64`
- `cargo test --lib` runs the tests
