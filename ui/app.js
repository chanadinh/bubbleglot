const { invoke, convertFileSrc } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const moods = ["speech", "narration", "thought", "shout", "angry", "whisper", "nervous", "happy", "scary"];

let languages = [], folder = "";
let pages = [], current = -1, bubbles = [], chosen = -1;
let ticked = new Set(), lastTick = 0;
let busy = "", settings = {}, version = 0, failures = [];

const canStop = () => busy === "translate" || busy === "flux";
function status(text) { $("status").textContent = text; }

function show() {
  const page = pages[current];
  $("empty").hidden = pages.length > 0;
  $("view").hidden = $("side").hidden = !page;
  choices();
  $("again").disabled = !!busy || !page?.done;
  $("reveal").disabled = !page?.done;
  for (const id of ["choose", "choose-first", "learn-text"]) $(id).disabled = !!busy;
  for (const list of document.querySelectorAll(".language")) list.disabled = !!busy;
  $("learn-pages").disabled = $("open-story").disabled = !!busy || !pages.length;
  $("forget").disabled = !!busy || $("count").textContent === "0";
  $("restart").disabled = !!busy;
  $("pages").replaceChildren(...pages.map((p, i) => {
    const line = document.createElement("div"), tick = document.createElement("input");
    tick.type = "checkbox";
    tick.checked = ticked.has(i);
    tick.disabled = !!busy;
    tick.setAttribute("aria-label", `Select ${p.name}`);
    tick.onclick = (e) => {
      // With Shift, everything since the last tick follows.
      const [from, to] = e.shiftKey ? [Math.min(lastTick, i), Math.max(lastTick, i)] : [i, i];
      for (let n = from; n <= to; n += 1) tick.checked ? ticked.add(n) : ticked.delete(n);
      lastTick = i;
      e.shiftKey ? show() : choices();
    };
    const row = document.createElement("button");
    const mark = document.createElement("span"), name = document.createElement("span");
    mark.className = "mark";
    mark.textContent = p.done ? "✓" : "○";
    name.textContent = p.name;
    row.title = p.name;
    row.setAttribute("aria-current", i === current);
    row.setAttribute("aria-label", `${p.name}, ${p.done ? "translated" : "not translated"}`);
    row.append(mark, name);
    row.onclick = () => select(i);
    line.append(tick, row);
    return line;
  }));
  const block = bubbles[chosen];
  $("editor").hidden = !block;
  $("hint").hidden = !!block;
  changed();
}

/** The parts that depend on which pages are ticked. */
function choices() {
  const count = ticked.size;
  $("go").textContent = canStop() ? "Stop" : count ? `Translate ${count} Page${count > 1 ? "s" : ""}` : "Translate";
  $("go").disabled = busy ? !canStop() : !count && !pages.some((p) => !p.done || (settings.flux && p.art));
  $("go").title = count || canStop() ? "" : "Translates every page that is not done yet";
  $("all-row").hidden = !pages.length;
  $("all").checked = count > 0 && count === pages.length;
  $("all").indeterminate = count > 0 && count < pages.length;
  $("all").disabled = !!busy;
  $("all-text").textContent = count ? `${count} selected` : "Select all";
}
$("all").onclick = () => {
  ticked = new Set($("all").checked ? pages.keys() : []);
  show();
};

/** The bar at the bottom, with an estimate of the time left. Work is counted in units, such as pages. */
const bar = {
  /** `kind` remembers how long a unit took last time; `usual` is a first guess in seconds. */
  start(kind, usual) {
    this.stop();
    Object.assign(this, { kind, begun: Date.now(), first: null, end: undefined, rate: +localStorage.getItem(`seconds-${kind}`) || usual });
    this.timer = setInterval(() => this.draw(), 1000);
  },
  /** `step` is how much the next report will add, so that the bar can move in between. */
  set(text, done, total, step, then = "") {
    const now = Date.now();
    this.first ??= done;
    const seconds = (now - this.begun) / 1000, made = done - this.first;
    if (made > 0 && seconds > 5) {
      // The more is done, the more the real speed counts.
      const sure = Math.min(1, made / Math.min(2, total));
      this.pace = sure * (seconds / made) + (1 - sure) * this.rate;
    } else this.pace = this.rate;
    Object.assign(this, { text, done, total, step, then, at: now });
    this.draw();
  },
  draw() {
    if (stopped || !this.total) return;
    const since = (Date.now() - this.at) / 1000;
    const done = Math.min(this.total, this.done + Math.min(this.step * 0.95, since / this.pace));
    $("bar").hidden = false;
    $("bar").value = done / this.total;
    // Small corrections only make the time jump up and down.
    const left = (this.total - done) * this.pace, now = Date.now() / 1000;
    if (this.end === undefined || Math.abs(now + left - this.end) > 5 + left * 0.15) this.end = now + left;
    status(`${this.text} · ${timeLeft(this.end - now)}${this.then}`);
  },
  stop() {
    clearInterval(this.timer);
    if (this.kind && this.done - this.first >= 0.5) localStorage.setItem(`seconds-${this.kind}`, this.pace);
    Object.assign(this, { kind: "", total: 0 });
    $("bar").hidden = true;
  },
};
function timeLeft(seconds) {
  if (seconds < 10) return "a few seconds left";
  if (seconds < 50) return `about ${Math.ceil(seconds / 10) * 10} seconds left`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `about ${Math.max(1, minutes)} min left`;
  return `about ${Math.floor(minutes / 60)} h ${minutes % 60} min left`;
}

function changed() {
  const block = bubbles[chosen];
  $("apply").disabled = !!busy || !block || ($("text").value === (block.new ?? "") && $("mood").value === usual(block));
}

const usual = (block) => block.mood ?? (block.shape === "box" ? "narration" : "speech");

async function select(index, keep = -1) {
  current = index;
  const page = pages[index];
  const found = await invoke("bubbles", { index }).catch((e) => (tell("Something went wrong", e), []));
  if (current !== index) return; // another page was chosen meanwhile
  bubbles = found;
  version += 1;
  const address = (kind) => `${convertFileSrc(`${kind}/${index}`, "page")}?${version}`;
  $("original").querySelector("img").src = address("original");
  const result = $("result");
  result.querySelector(".page").hidden = !page.done;
  result.querySelector(".none").hidden = page.done;
  if (page.done) result.querySelector("img").src = address("result");
  for (const side of ["original", "result"]) {
    const sheet = $(side).querySelector(".page");
    sheet.querySelectorAll(".mark-box").forEach((m) => m.remove());
    bubbles.forEach((block, i) => {
      if (!block.plain && !block.new && !/\p{L}{2}/u.test(block.text)) return;
      const mark = document.createElement("button");
      const [x, y, w, h] = block.box;
      mark.className = "mark-box";
      mark.dataset.bubble = i;
      mark.setAttribute("aria-label", `Bubble: ${block.new || block.text}`);
      mark.style.cssText = `left:${x * 100}%;top:${y * 100}%;width:${w * 100}%;height:${h * 100}%`;
      mark.onclick = () => choose(i);
      sheet.append(mark);
    });
  }
  choose(keep < bubbles.length ? keep : -1);
}

function choose(index) {
  chosen = index;
  document.querySelectorAll(".mark-box").forEach((m) => m.classList.toggle("on", +m.dataset.bubble === index));
  const block = bubbles[index];
  if (block) {
    $("english").textContent = block.text;
    $("text").value = block.new ?? "";
    $("mood").value = usual(block);
  }
  show();
}

function ask(title, text, yes) {
  $("ask-title").textContent = title;
  $("ask-text").textContent = text;
  $("ask-yes").textContent = yes ?? "OK";
  $("ask-no").hidden = !yes;
  const box = $("ask");
  box.returnValue = "no";
  box.showModal();
  return new Promise((done) => box.addEventListener("close", () => done(box.returnValue === "yes"), { once: true }));
}
const tell = (title, text) => ask(title, String(text));

/** Runs one job with the controls locked. */
async function job(kind, text, work) {
  if (busy) return;
  busy = kind;
  status(text);
  show();
  try {
    return await work();
  } catch (error) {
    status("");
    tell("Something went wrong", error);
  } finally {
    busy = "";
    bar.stop();
    show();
  }
}

async function open(path) {
  if (!path || busy) return;
  const found = await job("open", "Opening…", () => invoke("open_folder", { path }));
  if (!found) return;
  // The same folder is opened again when the language changes.
  const again = path === folder && found.pages.length === pages.length;
  folder = path;
  pages = found.pages;
  if (!again) ticked.clear();
  $("name").textContent = found.name;
  status(`${pages.length} pages, ${pages.filter((p) => p.done).length} translated`);
  await select(again ? current : 0);
}

const language = () => languages.find((l) => l.code === settings.language) ?? languages[0];
function showLanguage() {
  const { code, name, notes, line } = language();
  for (const list of document.querySelectorAll(".language")) list.value = code;
  for (const place of document.querySelectorAll(".language-name")) place.textContent = name;
  $("notes").placeholder = `For example: ${notes}`;
  $("line").textContent = line;
}
/** Each language has its own results, so the folder is opened again. */
async function setLanguage(code) {
  // "Two classmates, tớ/cậu" helps only in Vietnamese, so the notes are kept apart.
  const kept = { ...settings.otherNotes, [settings.language]: settings.notes };
  settings = { ...settings, language: code, notes: kept[code] ?? "", otherNotes: kept };
  showLanguage();
  await invoke("save_settings", { settings }).catch((e) => tell("Could not save the language", e));
  if (folder) await open(folder);
}

async function pickFolder() {
  open(await invoke("pick_folder", { title: "Choose a folder of English pages" }));
}

let fluxSize = 0, stopped = false, painted = { pages: 0, patches: 0 };
async function translate(only = null) {
  failures = [];
  stopped = false;
  await job("translate", "Starting…", async () => {
    painted = { pages: 0, patches: 0 };
    await invoke("translate", { only });
    status(stopped ? "Stopped. Press Translate to continue." : `${pages.filter((p) => p.done).length} of ${pages.length} pages translated`);
  });
  if (failures.length) tell("Some pages failed", failures.slice(0, 5).join("\n"));
}

$("go").onclick = () => {
  if (!canStop()) return translateChosen();
  stopped = true;
  bar.stop();
  status("Stopping…");
  invoke("stop");
};
async function translateChosen() {
  if (!ticked.size) return translate();
  const only = [...ticked].sort((a, b) => a - b), again = only.filter((i) => pages[i].done).length;
  const what = again === 1 ? "One of these pages is" : `${again} of these pages are`;
  if (again && !(await ask("Translate again?", `${what} already translated. This replaces the changes you made there.`, "Translate Again"))) return;
  await translate(only);
}
$("again").onclick = async () => {
  const page = current;
  if (await ask("Translate this page again?", "This replaces the changes you made to its bubbles.", "Translate Again")) translate([page]);
};
$("choose").onclick = $("choose-first").onclick = pickFolder;
$("reveal").onclick = () => invoke("reveal", { index: current }).catch((e) => tell("Something went wrong", e));
$("large").onclick = () => {
  const on = $("view").classList.toggle("large");
  $("large").setAttribute("aria-pressed", on);
};

$("mood").replaceChildren(...moods.map((m) => new Option(m[0].toUpperCase() + m.slice(1), m)));
$("text").oninput = $("mood").onchange = changed;
$("text").onkeydown = (e) => {
  if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && !$("apply").disabled) $("editor").requestSubmit();
};
$("editor").onsubmit = async (e) => {
  e.preventDefault();
  const [index, bubble] = [current, chosen];
  const said = await job("apply", "Drawing…", () =>
    invoke("apply", { index, bubble, text: $("text").value.trim(), mood: $("mood").value }));
  if (!said) return;
  status("Saved");
  if (current === index) await select(index, bubble);
  if (said.length) tell("That text is too long for its bubble", "Try a shorter line.");
  count();
};

async function count() {
  $("count").textContent = await invoke("learned").catch(() => 0);
  show();
}
async function findModels() {
  let names = [];
  $("ollama").textContent = "";
  try { names = await invoke("models", { settings }); } catch (error) { $("ollama").textContent = error; }
  $("model").replaceChildren(...[...new Set([...names, settings.model])].sort().map((n) => new Option(n, n)));
  $("model").value = settings.model;
}
function keepSettings() {
  settings = {
    ...settings, model: $("model").value || settings.model, notes: $("notes").value,
    address: $("address").value.trim() || "http://127.0.0.1:11434", leftToRight: $("direction").value === "ltr",
    outside: $("outside").checked, flux: $("flux").checked, updates: $("updates").checked,
  };
  return invoke("save_settings", { settings }).catch((e) => tell("Could not save the options", e));
}
$("open-options").onclick = () => {
  $("notes").value = settings.notes;
  $("address").value = settings.address;
  $("outside").checked = settings.outside;
  $("flux").checked = settings.flux;
  $("updates").checked = settings.updates;
  $("direction").value = settings.leftToRight ? "ltr" : "rtl";
  count();
  findModels();
  $("options").showModal();
};
$("open-story").onclick = async () => {
  const story = await invoke("story").catch((e) => { tell("Could not open the story", e); });
  if (!story) return;
  $("people").value = story.people.join("\n");
  $("people").placeholder = language().people;
  $("names").value = story.names.join(", ");
  $("story").returnValue = "";
  $("story").showModal();
};
$("story").addEventListener("close", async () => {
  if ($("story").returnValue !== "yes") return;
  const people = $("people").value.split("\n"), names = $("names").value.split(/[,\n]/);
  await invoke("save_story", { people, names }).then(() => status("Saved"), (e) => tell("Could not save the story", e));
});
$("address").onchange = async () => { await keepSettings(); findModels(); };
$("options").addEventListener("close", async () => { await keepSettings(); show(); });

$("flux").onchange = async () => {
  const size = $("flux").checked && (await invoke("flux_missing"));
  if (!size) return;
  fluxSize = size;
  if (busy || !(await ask("Download FLUX?", `It is ${size.toFixed(1)} GB, needed once. You can stop and go on later.`, "Download"))) {
    $("flux").checked = false;
    return;
  }
  $("options").close();
  stopped = false;
  await job("flux", "Downloading FLUX…", () => invoke("get_flux"));
  const missing = await invoke("flux_missing");
  if (missing) {
    settings.flux = $("flux").checked = false;
    await keepSettings();
  }
  status(missing ? "FLUX is not downloaded. Turn it on in Options to go on." : "FLUX is ready");
  show();
};

async function learn(path) {
  if (!path) return;
  $("options").close();
  const lines = await job("learn", "Learning…", () => invoke("learn", { path }));
  if (lines !== undefined) status(`Learned ${lines} lines`);
  count();
}
$("learn-pages").onclick = async () => learn(await invoke("pick_folder", { title: `Choose the same pages in ${language().name}` }));
$("learn-text").onclick = async () => learn(await invoke("pick_text"));
$("forget").onclick = async () => {
  if (!(await ask("Forget all learned lines?", "This is for all languages. The list goes to the Trash or Recycle Bin. Your pages stay as they are.", "Forget"))) return;
  await job("forget", "", () => invoke("forget"));
  count();
};

listen("progress", ({ payload: { painting, index, place, count, done, total, step, steps } }) => {
  if (stopped) return;
  const name = pages[index].name, of = count > 1 ? ` (page ${place + 1} of ${count})` : "";
  const kind = painting ? "flux" : "translate";
  if (bar.kind !== kind) bar.start(kind, painting ? 120 : 110);
  if (!painting) {
    // Reading comes before the first line, and drawing after the last one.
    const part = total ? 0.1 + (0.85 * done) / total : 0;
    const line = total ? `: line ${Math.min(done + 1, total)} of ${total}` : "";
    return bar.set(`Translating ${name}${of}${line}`, place + part, count, total ? 0.85 / total : 0.1, settings.flux ? ", then FLUX" : "");
  }
  if (done === 0 && step === 0) {
    painted.pages += 1;
    painted.patches += total;
  }
  // The pages to come probably have as many patches as those before.
  const before = painted.patches - total, all = painted.patches + ((count - place - 1) * painted.patches) / painted.pages;
  // Loading the model and finishing the picture take about as long as a step together.
  const part = step ? 0.12 + (0.8 * step) / steps : 0;
  const text = `Redrawing the art on ${name}${of}: ${total > 1 ? `patch ${done + 1} of ${total}, ` : ""}step ${Math.min(step + 1, steps)} of ${steps}`;
  bar.set(text, before + done + part, all, step === steps ? 0.08 : 0.12 + 0.8 / steps);
});
listen("download", ({ payload }) => {
  if (stopped) return;
  if (bar.kind !== "download") bar.start("download", 60);
  bar.set(`Downloading FLUX: ${payload.toFixed(1)} of ${fluxSize.toFixed(1)} GB`, payload, fluxSize, 0);
});
listen("page-done", ({ payload: { index, error, art } }) => {
  if (error) failures.push(`${pages[index].name}: ${error}`);
  else {
    [pages[index].done, pages[index].art] = [true, art];
    ticked.delete(index);
  }
  if (index === current) select(index);
  else show();
});
listen("dropped", ({ payload }) => open(payload));

/** Gets a new version ready; it takes over when the app closes. */
async function findUpdate() {
  const found = await invoke("find_update");
  if (found) {
    $("restart").textContent = `Restart to Update to ${found}`;
    $("restart").hidden = false;
  }
  return found;
}
$("restart").onclick = () => invoke("restart");
$("find-update").onclick = async () => {
  $("find-update").disabled = true;
  $("update-status").textContent = "Checking…";
  try {
    const found = await findUpdate();
    $("update-status").textContent = found ? `Version ${found} is ready. It takes over when you close the app.` : "You have the newest version.";
  } catch (error) { $("update-status").textContent = error; }
  $("find-update").disabled = false;
};

invoke("version").then((v) => { $("version").textContent = v; });
Promise.all([invoke("settings"), invoke("languages")]).then(([s, all]) => {
  [settings, languages] = [s, all];
  for (const list of document.querySelectorAll(".language")) {
    list.replaceChildren(...all.map((l) => new Option(l.own, l.code)));
    list.onchange = () => setLanguage(list.value);
  }
  // The first time, start with the language of this computer if it is on the list.
  if (settings.language) showLanguage();
  else setLanguage(all.find((l) => l.code === navigator.language.slice(0, 2).toLowerCase())?.code ?? all[0].code);
  if (s.updates) findUpdate().catch(() => {}); // no connection is not worth a message here
});
