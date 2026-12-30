const { invoke, convertFileSrc } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const moods = ["speech", "narration", "thought", "shout", "angry", "whisper", "nervous", "happy", "scary"];

let pages = [], current = -1, bubbles = [], chosen = -1;
let busy = "", settings = {}, version = 0, failures = [];

const canStop = () => busy === "translate" || busy === "flux";
function status(text) { $("status").textContent = text; }

function show() {
  const page = pages[current];
  $("empty").hidden = pages.length > 0;
  $("view").hidden = $("side").hidden = !page;
  $("go").textContent = canStop() ? "Stop" : "Translate";
  $("go").disabled = busy ? !canStop() : !pages.some((p) => !p.done || (settings.flux && p.art));
  $("again").disabled = !!busy || !page?.done;
  $("reveal").disabled = !page?.done;
  for (const id of ["choose", "choose-first", "learn-text"]) $(id).disabled = !!busy;
  $("learn-pages").disabled = !!busy || !pages.length;
  $("forget").disabled = !!busy || $("count").textContent === "0";
  $("bar").hidden = !busy;
  $("pages").replaceChildren(...pages.map((p, i) => {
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
    return row;
  }));
  const block = bubbles[chosen];
  $("editor").hidden = !block;
  $("hint").hidden = !!block;
  changed();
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
    show();
  }
}

async function open(path) {
  if (!path || busy) return;
  const folder = await job("open", "Opening…", () => invoke("open_folder", { path }));
  if (!folder) return;
  pages = folder.pages;
  $("name").textContent = folder.name;
  status(`${pages.length} pages, ${pages.filter((p) => p.done).length} translated`);
  await select(0);
}

async function pickFolder() {
  open(await invoke("pick_folder", { title: "Choose a folder of English pages" }));
}

let stopped = false;
async function translate(only = null) {
  failures = [];
  stopped = false;
  await job("translate", "Starting…", async () => {
    await invoke("translate", { only });
    status(stopped ? "Stopped. Press Translate to continue." : `${pages.filter((p) => p.done).length} of ${pages.length} pages translated`);
  });
  if (failures.length) tell("Some pages failed", failures.slice(0, 5).join("\n"));
}

$("go").onclick = () => {
  if (!canStop()) return translate();
  stopped = true;
  status("Stopping…");
  invoke("stop");
};
$("again").onclick = async () => {
  const page = current;
  if (await ask("Translate this page again?", "This replaces the changes you made to its bubbles.", "Translate Again")) translate(page);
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
    outside: $("outside").checked, flux: $("flux").checked,
  };
  return invoke("save_settings", { settings }).catch((e) => tell("Could not save the options", e));
}
$("open-options").onclick = () => {
  $("notes").value = settings.notes;
  $("address").value = settings.address;
  $("outside").checked = settings.outside;
  $("flux").checked = settings.flux;
  $("direction").value = settings.leftToRight ? "ltr" : "rtl";
  count();
  findModels();
  $("options").showModal();
};
$("address").onchange = async () => { await keepSettings(); findModels(); };
$("options").addEventListener("close", async () => { await keepSettings(); show(); });

$("flux").onchange = async () => {
  const size = $("flux").checked && (await invoke("flux_missing"));
  if (!size) return;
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
$("learn-pages").onclick = async () => learn(await invoke("pick_folder", { title: "Choose the same pages in Vietnamese" }));
$("learn-text").onclick = async () => learn(await invoke("pick_text"));
$("forget").onclick = async () => {
  if (!(await ask("Forget all learned lines?", "The list goes to the Trash or Recycle Bin. Your pages stay as they are.", "Forget"))) return;
  await job("forget", "", () => invoke("forget"));
  count();
};

listen("progress", ({ payload: { index, line, lines, painting } }) => {
  if (stopped) return;
  if (painting) return status(`Redrawing the art on ${pages[index].name}…`);
  status(`Translating ${pages[index].name}` + (lines ? `: line ${Math.min(line + 1, lines)} of ${lines}` : "…"));
});
listen("download", ({ payload }) => {
  if (!stopped) status(`Downloading FLUX: ${payload.toFixed(1)} GB`);
});
listen("page-done", ({ payload: { index, error, art } }) => {
  if (error) failures.push(`${pages[index].name}: ${error}`);
  else [pages[index].done, pages[index].art] = [true, art];
  if (index === current) select(index);
  else show();
});
listen("dropped", ({ payload }) => open(payload));

invoke("settings").then((s) => { settings = s; });
count();
