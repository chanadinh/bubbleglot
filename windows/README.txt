Manga Translator for Windows 10 and 11

1. Unzip the whole folder. Keep the files together.
2. Install Ollama from https://ollama.com. Then open Terminal and run these two
   lines, one after the other (about a 6.4 GB download):
       ollama pull hf.co/llmfan46/Qwen3.5-9B-Ultra-Uncensored-Heretic-GGUF:Q4_K_M
       ollama cp hf.co/llmfan46/Qwen3.5-9B-Ultra-Uncensored-Heretic-GGUF:Q4_K_M heretic
   Any other Ollama model works too; choose it in Options.
3. Open "Manga Translator.exe". Windows may warn about an unknown app,
   because it is not signed: choose More info, then Run anyway.

If no window opens, install the "WebView2 Runtime" from Microsoft. Windows 11
and up-to-date Windows 10 already have it.

If it says Windows can't read English: Settings > Time & language >
Language & region > Add a language > English (United States).

Comic fonts: put them in a folder called "fonts" next to the app. Without them
the app uses a plain Windows font.
manga.exe is the same tool for the command line.
