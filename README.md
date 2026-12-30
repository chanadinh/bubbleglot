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

To avoid that warning, get the same installer from Terminal instead. It needs
[Homebrew](https://brew.sh), then the first time `brew install gh` and `gh auth login`:

```
gh release download --repo chanadinh/manga-translator --pattern Manga-Translator-Mac.dmg --dir ~/Downloads --clobber && open ~/Downloads/Manga-Translator-Mac.dmg
```

While this repository is private, only GitHub accounts that can see it can download the app.

## Install on Windows

1. Download `Manga-Translator-Setup.exe` from the
   [latest release](https://github.com/chanadinh/manga-translator/releases/latest) and open it. It needs no
   administrator password.
2. The app is not signed, so if Windows warns you, choose More info, then Run anyway.

Remove the app in Settings > Apps. If you would rather not install it, the
zip holds the same app, without automatic updates. The window has not been tested on a real PC yet.

## Updates

The app looks for a new version when it opens, downloads it and checks it. It takes over when you close the
app, or right away with the Restart to Update button. Turn this off in Options, where you can also check by
hand. The Mac app has to be in a folder such as Applications, not in the opened installer.

While this repository is private, updates need [GitHub CLI](https://cli.github.com) on that computer, signed
in once with `gh auth login` as someone who can see the repository.

## Use it

1. Install Ollama and get a model. The app looks for one called `heretic`; choose any other in Options.

   ```
   ollama pull hf.co/llmfan46/Qwen3.5-9B-Ultra-Uncensored-Heretic-GGUF:Q4_K_M
   ollama cp hf.co/llmfan46/Qwen3.5-9B-Ultra-Uncensored-Heretic-GGUF:Q4_K_M heretic
   ```
2. Open the app and drop in a folder of PNG, JPG or WebP pages.
3. Press Translate to do every page that is not done yet, or tick the pages you want first. Hold Shift to
   tick several at once. The bar at the bottom shows about how long it will take. Pages are saved in a folder next to yours, ending in `-translate`.
4. Click a bubble to change its words or mood. The app remembers your corrections for later pages.

Text on artwork, outside the bubbles, is translated too, unless you turn that off in Options. The old
letters are erased and the drawing behind them is rebuilt from the art around it. Signs that are part of the drawing
are left alone; click one and type a translation to replace it. To put an original text back, clear its
translation.

### Redraw the art with FLUX

For the best result, turn on "Redraw the art behind that text with FLUX" in Options. The app then downloads
FLUX once (5 GB) and runs it itself, on Mac and Windows. It works after the translation and adds 2 minutes
or more for each group of texts on artwork. Speech bubbles and the rest of the page are not changed. The
redrawn art is kept in the hidden folder `.art` next to the results, so later edits are quick.

- Mac: Apple silicon and macOS 26 or newer, 16 GB of memory.
- Windows: a graphics card with Vulkan (NVIDIA, AMD or Intel), 6 GB of video memory or more is best. Not
  tested on a real PC yet.

FLUX is kept in `~/Library/Application Support/Manga Translator/flux` (Windows:
`%APPDATA%\Manga Translator\flux`); delete that folder to get the space back. It is made of
[stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp) (MIT),
[FLUX.2 klein 4B](https://huggingface.co/black-forest-labs/FLUX.2-klein-4B) (Apache 2.0) and
[Qwen3 4B](https://huggingface.co/Qwen/Qwen3-4B) (Apache 2.0).

## Fonts

Each mood has its own font, listed in `fonts.json`. The fonts are not included. Install them, or on
Windows put them in a `fonts` folder next to the app. Without them a system font is used.

To use other fonts, save your own `fonts.json` in `~/Library/Application Support/Manga Translator/`
(Windows: `%APPDATA%\Manga Translator\`).

## Build it

Needs Rust. `src/` does the work and `ui/` is the window, shared by both versions.

- `./build-mac.sh` makes the Mac app, then `./build-dmg.sh` puts it in an installer
- `./build-windows.sh` makes the Windows app, on a Mac with `brew install rustup mingw-w64`,
  then `./build-setup.sh` makes its installer (`brew install makensis`)
- `cargo test --lib` runs the tests
