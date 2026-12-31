<p align="center"><img src="docs/banner.png" alt="BubbleGlot: comics that speak your language. Free, private, on your own computer."></p>
<p align="center">
  English manga in, your language out. Free, private and on your own computer.<br>
  Vietnamese · Indonesian · Spanish · Brazilian Portuguese · French · German · Italian<br>
  <a href="https://github.com/chanadinh/bubbleglot/releases/latest"><b>Download for Mac and Windows</b></a> · <a href="README.vi.md">Tiếng Việt</a>
</p>
<p align="center">
  <a href="https://github.com/chanadinh/bubbleglot/releases/latest"><img src="https://img.shields.io/github/v/release/chanadinh/bubbleglot" alt="Latest release"></a>
  <a href="https://github.com/chanadinh/bubbleglot/releases"><img src="https://img.shields.io/github/downloads/chanadinh/bubbleglot/total" alt="Downloads"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/chanadinh/bubbleglot" alt="MIT license"></a>
</p>

![An English manga page, and the same page lettered in Vietnamese by BubbleGlot](docs/before-after.jpg)

Drop in a folder of pages. BubbleGlot finds the text, translates it with an AI model that runs on your computer,
erases the English and letters the translation so that it fits every bubble. No account, no API key, no cost per
page, and no page ever leaves your computer.

## Why it's different

- **It sounds like people talking.** Is it tớ/cậu or anh/em, tú or usted, du or Sie? The model first works out who
  speaks to whom, and you can describe the characters in one line.
- **It remembers the story.** Names are found and kept, also in the next chapter. Write once under Story who talks how
  to whom, such as "Saito to the old director: cháu/bác", and it goes with every page.
- **It learns your style.** Correct a bubble and later pages follow your wording. It can also learn from pages you
  already translated.
- **Mature (18+) comics too.** Online translators often refuse or soften adult dialogue. The suggested model is
  uncensored and runs on your computer, so you can translate it, edit every line and letter it in private. For
  adults only, and never for sexual content involving minors.
- **It letters like a comic.** Text is shaped to the bubble, boxes stay boxes, and shouting, thoughts and whispers
  get their own fonts.
- **You have the last word.** All lines of a page are in one list beside it. Change the words or the font, drag a text
  to another place, or keep the original.
- **It misses something? Draw around it.** Select Text works like a lasso: circle a sound or small text that was not
  found, also letters stacked below each other, and it is read, translated and lettered.
- **See the small print.** Hold Alt and scroll, pinch, or use − and + to zoom. Original and translation stay side by
  side at the same place.
- **It cleans up the artwork.** Text on the drawing is erased and the art behind it rebuilt. Optionally FLUX.2
  redraws it, also on your computer.
- **It's small.** The download is about 6 MB, written in Rust, with no Python to set up. It updates itself.

**Sounds too.** New in 2.5.0: sounds stay sounds, spiky bubbles keep their shape, and free comic fonts
are included.

![Two panels before and after: SCRUB and ROLF become Vietnamese sounds, and the spiky bubbles keep their shape](docs/sounds.jpg)

![The BubbleGlot window, with the original page next to the Vietnamese one](docs/window.jpg)

## What you need

| | Mac | Windows |
|---|---|---|
| **System** | macOS 14 or newer | Windows 10 (22H2) or 11, 64-bit |
| **Computer** | Apple silicon (M1 or newer) | Graphics card with 8 GB for good speed; it works without one, but slowly |
| **Memory** | 16 GB | 16 GB |
| **Free space** | 8 GB | 12 GB |
| **FLUX art cleanup** (optional) | macOS 26, 5 GB more space | 5 GB more space and a graphics card with Vulkan |

Most of this is for the AI model, which takes about 6 GB of memory; the app itself is about 6 MB. With 8 GB of memory,
choose a smaller Ollama model in Options; the translations will be simpler. You need the internet only to install,
to update and to download models.

Tested on a MacBook Air M2 with 16 GB, where a page takes about 1 to 3 minutes. The Windows column has not been tried on
a real PC yet.

## Get started

1. **Install BubbleGlot** (below).
2. **Install [Ollama](https://ollama.com)** and get a model. This is the one BubbleGlot was tuned with (6 GB):

   ```
   ollama pull hf.co/llmfan46/Qwen3.5-9B-Ultra-Uncensored-Heretic-GGUF:Q4_K_M
   ollama cp hf.co/llmfan46/Qwen3.5-9B-Ultra-Uncensored-Heretic-GGUF:Q4_K_M heretic
   ```

   Any other Ollama model works too; choose it in Options.
3. **Choose your language and drop in a folder** of PNG, JPG or WebP pages, then press Translate. Tick pages to do only those.

Results go in a folder next to yours, ending in `-translate` (or `-translate-es` and so on for the other languages). Your originals are never changed. On a MacBook Air
M2 with 16 GB, a page takes about 1 to 3 minutes.

### Mac (Apple silicon)

Paste this into Terminal:

```
curl -fL https://github.com/chanadinh/bubbleglot/releases/latest/download/BubbleGlot-Mac.zip -o /tmp/BubbleGlot.zip && ditto -x -k /tmp/BubbleGlot.zip /Applications && open /Applications/BubbleGlot.app
```

Or open [BubbleGlot-Mac.dmg](https://github.com/chanadinh/bubbleglot/releases/latest/download/BubbleGlot-Mac.dmg)
and drag the app to Applications. Apple has not checked the app, so macOS then stops it the first time: click Done,
open System Settings > Privacy & Security and click Open Anyway.

### Windows 10 and 11

Run [BubbleGlot-Setup.exe](https://github.com/chanadinh/bubbleglot/releases/latest/download/BubbleGlot-Setup.exe).
It needs no administrator password. The app is not signed, so if Windows warns you, choose More info, then Run anyway.

The Windows version is new and has not been tried on many PCs. Please
[tell me how it goes](https://github.com/chanadinh/bubbleglot/issues).

## Good to know

**Editing.** Click a bubble to change its words or mood. Clear a translation to get the original text back. Signs
that are part of the drawing are left alone until you type a translation for them.

**Redraw the art with FLUX.** Turn it on in Options. BubbleGlot downloads FLUX once (5 GB) and runs it after the
translation. It adds 2 minutes or more for each group of texts on artwork, and only the spots where letters were are
changed. On a Mac it needs macOS 26 and 16 GB of memory; on Windows a graphics card with Vulkan, best with 6 GB
or more.

**Fonts.** Free comic fonts with every letter of the seven languages are in the app, so there is nothing to install. To use
your own, save a `fonts.json` like [this one](fonts.json) in the app's folder: `~/Library/Application Support/BubbleGlot`
on a Mac, `%APPDATA%\BubbleGlot` on Windows. Where a font is missing, or lacks a letter, the free one is used.

**Updates.** BubbleGlot looks for the newest version when it opens and now and then after that. If you have no pages
open, it updates right away; otherwise when you close it. You can turn that off in Options.

**What goes online.** Only the check for updates and the FLUX download. Pages and text stay on your computer, unless
you point BubbleGlot at an Ollama on another machine.

**Languages.** The original has to be in English. Vietnamese has been used and tuned the most; the other languages
are new. If something sounds wrong in yours, or you miss one, [tell me](https://github.com/chanadinh/bubbleglot/issues):
adding a language that uses the Latin alphabet takes one short entry in [src/language.rs](src/language.rs).
Learned lines and notes are kept apart for each language.

**Limits.** AI makes mistakes: read the pages before you share them.
Please use it for comics that you have the right to translate.

## Build it

Needs Rust. `src/` does the work and `ui/` is the window, shared by both versions.

- `./build-mac.sh` makes the Mac app, then `./build-dmg.sh` puts it in an installer
- `./build-windows.sh` makes the Windows app, on a Mac with `brew install rustup mingw-w64`, then
  `./build-setup.sh` makes its installer (`brew install makensis`)
- `cargo test --lib` runs the tests

Ideas, bug reports and pull requests are welcome. If BubbleGlot is useful to you, a star helps others find it.

## Credits

BubbleGlot is under the [MIT license](LICENSE). That does not cover the art in the pictures, nor the fonts, which are
free under the [SIL Open Font License](fonts/Font%20license.txt): Itim, Mali, Bangers, Patrick Hand, Mynerve and
Sedgwick Ave.

The manga page at the top is by Ringoya, used with permission; the English version is by ichigo.moe and the
Vietnamese by BubbleGlot. The panels with the sounds and the page in the window are from *Give My Regards to Black Jack* by SHUHO
SATO, changed: translated into Vietnamese by BubbleGlot.

It builds on [Ollama](https://ollama.com), [Tauri](https://tauri.app),
[stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp) (MIT),
[FLUX.2 klein 4B](https://huggingface.co/black-forest-labs/FLUX.2-klein-4B) (Apache 2.0) and
[Qwen3 4B](https://huggingface.co/Qwen/Qwen3-4B) (Apache 2.0).
