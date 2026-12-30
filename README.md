# Manga Translator

Translates English manga and comic pages into Vietnamese, on your own computer. It reads the
bubbles, translates them with a local [Ollama](https://ollama.com) model, and letters the result to
fit each bubble or box. Your originals are never changed. For Mac (Apple silicon) and Windows 10/11.

## Install on a Mac

1. Download `Manga-Translator-Mac.dmg` from the
   [latest release](https://github.com/chanadinh/manga-translator/releases/latest) and open it.
2. Drag Manga Translator onto Applications.
3. The first time you open it, macOS says it could not verify the app, because it is not checked by
   Apple. Click Done, open System Settings > Privacy & Security and click Open Anyway.

To update, quit the app and do steps 1 and 2 again.

To avoid that warning, get the same installer from Terminal instead. It needs
[Homebrew](https://brew.sh), then the first time `brew install gh` and `gh auth login`:

```
gh release download --repo chanadinh/manga-translator --pattern Manga-Translator-Mac.dmg --dir ~/Downloads --clobber && open ~/Downloads/Manga-Translator-Mac.dmg
```

While this repository is private, only GitHub accounts that can see it can download the app.

## Install on Windows

Download `Manga-Translator-Windows.zip` from the releases page and unzip it. The app is not signed, so
if Windows warns you, choose More info, then Run anyway. The window has not been tested on a real PC
yet.

## Use it

1. Install Ollama and get a model. The app looks for one called `heretic`; choose any other in Options.

   ```
   ollama pull hf.co/llmfan46/Qwen3.5-9B-Ultra-Uncensored-Heretic-GGUF:Q4_K_M
   ollama cp hf.co/llmfan46/Qwen3.5-9B-Ultra-Uncensored-Heretic-GGUF:Q4_K_M heretic
   ```
2. Open the app and drop in a folder of PNG, JPG or WebP pages.
3. Press Translate. Pages are saved in a folder next to yours, ending in `-translate`.
4. Click a bubble to change its words or mood. The app remembers your corrections for later pages.

## Fonts

Each mood has its own font, listed in `fonts.json`. The fonts are not included. Install them, or on
Windows put them in a `fonts` folder next to the app. Without them a system font is used.

To use other fonts, save your own `fonts.json` in `~/Library/Application Support/Manga Translator/`
(Windows: `%APPDATA%\Manga Translator\`).

## Build it

Needs Rust. `src/` does the work and `ui/` is the window, shared by both versions.

- `./build-mac.sh` makes the Mac app, then `./build-dmg.sh` puts it in an installer
- `./build-windows.sh` makes the Windows app, on a Mac with `brew install rustup mingw-w64`
- `cargo test --lib` runs the tests
