const { invoke, convertFileSrc } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const moods = ["speech", "narration", "thought", "shout", "angry", "whisper", "nervous", "happy", "scary"];

let languages = [], folder = "";
let pages = [], current = -1, bubbles = [], chosen = -1;
let ticked = new Set(), lastTick = 0;
let busy = "", settings = {}, version = 0, opened = 0, failures = [];

const canStop = () => ["translate", "flux", "select"].includes(busy);
function status(text) { $("status").textContent = text; }

function show() {
  const page = pages[current];
  $("empty").hidden = pages.length > 0;
  for (const part of ["view", "side", "into", "go"]) $(part).hidden = !page;
  document.querySelector("nav").hidden = !page;
  choices();
  $("again").disabled = !!busy || !page?.done;
  $("reveal").disabled = !page?.done;
  $("lasso").disabled = !!busy || !page?.done;
  $("lasso").title = page?.done ? "Draw around text that was missed (L)" : "Translate the page first";
  for (const id of ["choose", "choose-first", "learn-text", "save-story"]) $(id).disabled = !!busy;
  for (const list of document.querySelectorAll(".language")) list.disabled = !!busy;
  $("learn-pages").disabled = !!busy || !pages.length;
  $("forget").disabled = !!busy || $("count").textContent === "0";
  $("restart").disabled = !!busy;
  $("place").textContent = `${current + 1} / ${pages.length}`;
  $("previous").disabled = current <= 0;
  $("next").disabled = current >= pages.length - 1;
  pages.forEach((p, i) => {
    const row = p.row;
    row.classList.toggle("done", p.done);
    row.setAttribute("aria-current", i === current);
    row.setAttribute("aria-label", `${p.name}, ${p.done ? "translated" : "not translated"}`);
    row.lastChild.lastChild.textContent = p.done ? "✓ Translated" : "Not translated";
    row.previousSibling.checked = ticked.has(i);
    row.previousSibling.disabled = !!busy;
  });
  changed();
}

/** The list of pages with small pictures, made once for each folder. */
function listPages() {
  $("pages").replaceChildren(...pages.map((p, i) => {
    const line = document.createElement("div"), tick = document.createElement("input");
    tick.type = "checkbox";
    tick.setAttribute("aria-label", `Select ${p.name}`);
    tick.onclick = (e) => {
      // With Shift, everything since the last tick follows.
      const [from, to] = e.shiftKey ? [Math.min(lastTick, i), Math.max(lastTick, i)] : [i, i];
      for (let n = from; n <= to; n += 1) tick.checked ? ticked.add(n) : ticked.delete(n);
      lastTick = i;
      show();
    };
    const picture = new Image(), text = document.createElement("span"), name = document.createElement("span"), state = document.createElement("small");
    picture.loading = "lazy";
    picture.alt = "";
    picture.src = `${convertFileSrc(`small/${i}`, "page")}?${version}`;
    name.textContent = p.name;
    text.append(name, state);
    p.row = document.createElement("button");
    p.row.title = p.name;
    p.row.append(picture, text);
    p.row.onclick = () => select(i);
    line.append(tick, p.row);
    return line;
  }));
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
  for (const id of ["back", "remove", "keep", "translate-it"]) $(id).disabled = !!busy;
  $("apply").disabled = !!busy || !block || ($("text").value === (block.new ?? "") && $("mood").value === usual(block));
}

// Without this, the picture under a bubble is dragged instead of its text.
addEventListener("dragstart", (e) => e.preventDefault());

/** Moves the text of a bubble along with the mouse, and letters it again where it is let go. */
function drag(start, mark, i) {
  if (busy || start.button) return;
  const sheet = mark.parentElement.getBoundingClientRect(), [, , w, h] = bubbles[i].box, from = bubbles[i].moved ?? [0, 0], index = current;
  let to = null;
  mark.setPointerCapture(start.pointerId);
  mark.onpointermove = (e) => {
    const [x, y] = [e.clientX - start.clientX, e.clientY - start.clientY];
    if (!to && Math.hypot(x, y) < 4) return; // a click
    to = [from[0] + x / sheet.width, from[1] + y / sheet.height];
    mark.classList.add("moving");
    mark.style.translate = `${(to[0] / w) * 100}% ${(to[1] / h) * 100}%`;
  };
  mark.onpointerup = mark.onpointercancel = async (e) => {
    mark.onpointermove = mark.onpointerup = mark.onpointercancel = null;
    mark.classList.remove("moving");
    if (!to || index !== current) return;
    mark.onclick = null; // letting go is not a click
    if (e.type === "pointercancel" || busy) return select(current, chosen);
    if (chosen !== i) choose(i);
    if (!(await apply(to))) select(index, i);
  };
}

/** Drawing around text that was missed, on either of the two pages. */
function lasso(on) {
  $("lasso").setAttribute("aria-pressed", on);
  document.querySelectorAll(".lasso").forEach((s) => s.remove());
  if (!on) return;
  choose(-1);
  status("Draw around the text, or drag across it. Esc cancels.");
  for (const side of ["original", "result"]) {
    const sheet = document.createElementNS("http://www.w3.org/2000/svg", "svg"), line = document.createElementNS(sheet.namespaceURI, "path");
    sheet.setAttribute("class", "lasso");
    sheet.setAttribute("viewBox", "0 0 1 1");
    sheet.setAttribute("preserveAspectRatio", "none");
    sheet.append(line);
    sheet.onpointerdown = (e) => {
      if (busy || e.button) return;
      const frame = sheet.getBoundingClientRect(), part = (v) => Math.min(1, Math.max(0, v));
      const at = (e) => [part((e.clientX - frame.left) / frame.width), part((e.clientY - frame.top) / frame.height)];
      const drawn = [at(e)];
      sheet.setPointerCapture(e.pointerId);
      const draw = (shape) => line.setAttribute("d", `M${shape.map((p) => p.join(" ")).join("L")}Z`);
      sheet.onpointermove = (e) => {
        drawn.push(at(e));
        draw(shaped(drawn, frame));
      };
      sheet.onpointerup = sheet.onpointercancel = (e) => {
        sheet.onpointermove = sheet.onpointerup = sheet.onpointercancel = null;
        const shape = shaped(drawn, frame), size = (n) => Math.max(...shape.map((p) => p[n])) - Math.min(...shape.map((p) => p[n]));
        if (e.type === "pointercancel" || size(0) * frame.width < 6 || size(1) * frame.height < 6) return line.removeAttribute("d");
        draw(shape);
        sheet.classList.add("reading");
        selectText(shape);
      };
    };
    $(side).querySelector(".page").append(sheet);
  }
}

/** What was drawn, or the box from corner to corner if it is about a straight line. */
function shaped(drawn, frame) {
  const [a, b] = [drawn[0], drawn.at(-1)];
  const x = (p) => (p[0] - a[0]) * frame.width, y = (p) => (p[1] - a[1]) * frame.height;
  const long = Math.hypot(x(b), y(b));
  const straight = long > 0 && drawn.every((p) => Math.abs(x(p) * y(b) - y(p) * x(b)) / long < long * 0.12 + 2);
  return straight ? [a, [b[0], a[1]], b, [a[0], b[1]]] : drawn;
}

async function selectText(shape) {
  const index = current;
  stopped = false;
  // What was written under Story counts here as well.
  const found = (await keepStory()) && (await job("select", "Reading and translating…", () => invoke("select_text", { index, shape })));
  if (current === index) lasso(false);
  if (!found) return;
  pages[index].art = found.art;
  if (current === index) await select(index, found.bubble);
  else show();
  const block = bubbles[found.bubble];
  if (found.problem && !stopped) tell("The text is selected, but not translated", `${found.problem}\n\nYou can write the translation yourself.`);
  else if (current === index && !block?.new) status("Selected. Write what it should say.");
  else status(found.art && settings.flux ? "Added. The next Translate also redraws the art behind it with FLUX." : "Added");
}
$("lasso").onclick = () => lasso($("lasso").getAttribute("aria-pressed") !== "true");
/** Shows the original of the chosen line, or its translation again. */
async function keepOriginal(keep) {
  const [index, bubble] = [current, chosen];
  const missing = !keep && !bubbles[bubble].new;
  stopped = false;
  const problem = await job(missing ? "select" : "keep", missing ? "Translating…" : "Drawing…", () => invoke("keep_original", { index, bubble, keep }));
  if (problem === undefined) return;
  if (current === index) await select(index, bubble);
  if (problem && !stopped) tell("This line is not translated", `${problem}\n\nYou can write the translation yourself.`);
  status(keep ? "The original stays here" : "Translated again");
}
$("keep").onclick = () => keepOriginal(true);
$("translate-it").onclick = () => keepOriginal(false);
$("remove").onclick = async () => {
  const [index, bubble] = [current, chosen];
  if ((await job("remove", "Drawing…", async () => { await invoke("unselect_text", { index, bubble }); return true; })) !== true) return;
  status("Removed");
  if (current === index) select(index);
};

/** Lines without a bubble that were left as they are, such as stray letters, are not shown. */
const worth = (block) => block.drawn || block.keep || block.plain || block.new || /\p{L}{2}/u.test(block.text);

/** All lines of the page; the chosen one opens for changes. */
function listLines() {
  $("lines").append($("editor")); // keep it when the list is emptied
  let number = 0;
  $("list").replaceChildren(...bubbles.flatMap((block, i) => {
    if (!worth(block)) return [];
    const item = document.createElement("li"), row = document.createElement("button");
    const english = document.createElement("span"), text = document.createElement("span");
    item.dataset.bubble = i;
    number += 1;
    row.dataset.number = number;
    document.querySelectorAll(`.mark-box[data-bubble="${i}"]`).forEach((m) => { m.dataset.number = number; });
    english.textContent = block.text || "Could not be read";
    english.className = "english";
    text.textContent = block.keep ? "Original kept" : block.new ?? "";
    text.classList.toggle("kept-text", !!block.keep);
    row.append(english, text);
    row.onclick = () => choose(chosen === i ? -1 : i);
    // Pointing at a line shows where it is on the page.
    row.onmouseenter = row.onmouseleave = (e) =>
      document.querySelectorAll(`.mark-box[data-bubble="${i}"]`).forEach((m) => m.classList.toggle("near", e.type === "mouseenter"));
    item.append(row);
    return [item];
  }));
  $("line-count").textContent = number || "";
  $("hint").textContent = !number ? (pages[current].done ? "No text was found on this page." : "The lines of this page show up here once it is translated.")
    : "Click a line or a bubble to change its words or font. Drag a text on the translated page to move it. Something was missed? Choose Select Text and draw around it.";
}

const usual = (block) => block.mood ?? (block.shape === "box" ? "narration" : "speech");

/** Puts another picture on a page. A changed one takes over once it is loaded, so the page does not flash. */
async function picture(side, address, changed) {
  const old = $(side).querySelector("img");
  if (old.getAttribute("src") === address) return;
  if (!changed) return void (old.src = address);
  const next = old.cloneNode(), now = version;
  next.onload = old.onload;
  next.src = address;
  await next.decode().catch(() => {});
  if (now === version) $(side).querySelector("img").replaceWith(next);
}

async function select(index, keep = -1) {
  const same = index === current && !$("result").querySelector(".page").hidden;
  if (index !== current) {
    lasso(false);
    // A new page starts where it is read first.
    fits.forEach((f) => f.scrollTo(settings.leftToRight ? 0 : f.scrollWidth, 0));
  }
  current = index;
  const page = pages[index];
  page.row.scrollIntoView({ block: "nearest" });
  const found = await invoke("bubbles", { index }).catch((e) => (tell("Something went wrong", e), []));
  if (current !== index) return; // another page was chosen meanwhile
  bubbles = found;
  version += 1;
  const address = (kind, of) => `${convertFileSrc(`${kind}/${index}`, "page")}?${of}`;
  picture("original", address("original", opened));
  const result = $("result");
  result.querySelector(".page").hidden = !page.done;
  result.querySelector(".none").hidden = page.done;
  if (page.done) picture("result", address("result", version), same);
  for (const side of ["original", "result"]) {
    const sheet = $(side).querySelector(".page");
    sheet.querySelectorAll(".mark-box").forEach((m) => m.remove());
    bubbles.forEach((block, i) => {
      if (!worth(block)) return;
      const mark = document.createElement("button");
      const [x, y, w, h] = block.box;
      mark.className = "mark-box";
      mark.dataset.bubble = i;
      mark.setAttribute("aria-label", `Bubble: ${block.new || block.text}`);
      mark.style.cssText = `left:${x * 100}%;top:${y * 100}%;width:${w * 100}%;height:${h * 100}%`;
      mark.onclick = () => choose(i);
      if (side === "result" && block.new && !block.keep) {
        const [right, down] = block.moved ?? [0, 0];
        mark.style.translate = `${(right / w) * 100}% ${(down / h) * 100}%`;
        mark.classList.add("movable");
        mark.title = "Drag to move the text";
        mark.onpointerdown = (e) => drag(e, mark, i);
      }
      sheet.append(mark);
    });
  }
  listLines();
  choose(keep < bubbles.length ? keep : -1);
}

function choose(index) {
  chosen = index;
  document.querySelectorAll(".mark-box").forEach((m) => m.classList.toggle("on", +m.dataset.bubble === index));
  const block = bubbles[index], item = $("list").querySelector(`li[data-bubble="${index}"]`);
  $("list").querySelectorAll("li").forEach((li) => li.classList.toggle("on", li === item));
  $("editor").hidden = !item;
  if (item) {
    tab("lines");
    item.append($("editor"));
    item.scrollIntoView({ block: "nearest" });
    if (!$("view").contains(document.activeElement)) $("text").focus({ preventScroll: true });
    $("text").value = block.new ?? "";
    $("mood").value = usual(block);
    $("back").hidden = !block.moved;
    $("remove").hidden = !block.drawn;
    if (zoom > 1) document.querySelector(`${$("view").dataset.show === "original" ? "#original" : "#result"} .mark-box[data-bubble="${index}"]`)?.scrollIntoView({ block: "nearest", inline: "nearest" });
    $("keep").hidden = !!block.drawn;
    $("editor").classList.toggle("kept", !!block.keep);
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
  if (!path || busy || !(await keepStory())) return;
  const found = await job("open", "Opening…", () => invoke("open_folder", { path }));
  if (!found) return;
  // The same folder is opened again when the language changes.
  const again = path === folder && found.pages.length === pages.length;
  folder = path;
  pages = found.pages;
  version += 1;
  opened = version;
  listPages();
  if (!again) ticked.clear();
  $("name").textContent = found.name;
  status(`${pages.length} pages, ${pages.filter((p) => p.done).length} translated`);
  await select(again ? current : 0);
  await showStory();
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
  if (!(await keepStory())) return showLanguage();
  // "Two classmates, tớ/cậu" helps only in Vietnamese, so the notes are kept apart.
  const kept = { ...settings.otherNotes, [settings.language]: settings.notes };
  settings = { ...settings, language: code, notes: kept[code] ?? "", otherNotes: kept };
  showLanguage();
  await invoke("save_settings", { settings }).catch((e) => tell("Could not save the language", e));
  if (folder) await open(folder);
}

async function pickFolder() {
  picking = true;
  const path = await invoke("pick_folder", { title: "Choose a folder of English pages" }).finally(() => { picking = false; });
  open(path);
}

let fluxSize = 0, stopped = false, painted = { pages: 0, patches: 0 };
async function translate(only = null) {
  // What was written under Story counts, also without pressing Save.
  if (busy || !(await keepStory())) return;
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
  if (await ask("Translate this page again?", "This replaces the changes you made to its bubbles. Text you selected and originals you kept stay.", "Translate Again")) translate([page]);
};
$("choose").onclick = $("choose-first").onclick = pickFolder;
$("reveal").onclick = () => invoke("reveal", { index: current }).catch((e) => tell("Something went wrong", e));
$("previous").onclick = () => current > 0 && select(current - 1);
$("next").onclick = () => current < pages.length - 1 && select(current + 1);

const fits = [...document.querySelectorAll(".fit")];
let zoom = 1, place = { x: 0, y: 0 };
/** Zooms around a point of the window, which is the middle without one. 1 shows the whole page. */
function zoomTo(value, at) {
  const fit = fits.find((f) => at && f.contains(at.target)) ?? fits.find((f) => f.offsetWidth);
  const was = zoom, frame = fit?.getBoundingClientRect(), sheet = fit?.querySelector(".page");
  zoom = Math.min(8, Math.max(1, Math.abs(value - 1) < 0.04 ? 1 : value));
  if (!fit || zoom === was) return;
  const [x, y] = at ? [at.clientX, at.clientY] : [frame.left + frame.width / 2, frame.top + frame.height / 2];
  const before = sheet.getBoundingClientRect(), part = [(x - before.left) / before.width, (y - before.top) / before.height];
  $("view").style.setProperty("--zoom", zoom);
  $("view").classList.toggle("zoomed", zoom > 1);
  $("whole").textContent = `${Math.round(zoom * 100)}%`;
  $("out").disabled = zoom === 1;
  $("in").disabled = zoom === 8;
  const after = sheet.getBoundingClientRect();
  fit.scrollBy(after.left + part[0] * after.width - x, after.top + part[1] * after.height - y);
  follow(fit);
}
function follow(fit) {
  place = { x: fit.scrollLeft, y: fit.scrollTop };
  fits.filter((f) => f !== fit && (f.scrollLeft !== place.x || f.scrollTop !== place.y)).forEach((f) => f.scrollTo(place.x, place.y));
}
for (const picture of document.querySelectorAll(".page img")) {
  picture.onload = () => picture.closest(".page").style.setProperty("--ratio", picture.naturalWidth / picture.naturalHeight);
}
// Both pages show the same part.
for (const fit of fits) {
  fit.onscroll = () => fit.offsetWidth && follow(fit);
}
$("in").onclick = () => zoomTo(zoom * 1.25);
$("out").onclick = () => zoomTo(zoom / 1.25);
$("whole").onclick = () => zoomTo(1);
$("out").disabled = true;
// Pinching arrives as a wheel with Ctrl on Windows, and as a gesture on the Mac.
$("sheets").addEventListener("wheel", (e) => {
  if (!e.altKey && !e.ctrlKey) return;
  e.preventDefault();
  const lines = e.deltaMode ? 30 : 1; // some mice count in lines
  zoomTo(zoom * Math.exp(-Math.max(-120, Math.min(120, (e.deltaY || e.deltaX) * lines)) * (e.ctrlKey ? 0.01 : 0.003)), e);
}, { passive: false });
let pinched = 1;
$("sheets").addEventListener("gesturestart", (e) => { e.preventDefault(); pinched = zoom; });
$("sheets").addEventListener("gesturechange", (e) => { e.preventDefault(); zoomTo(pinched * e.scale, e); });

/** Which of the two pages is shown: original, result or both. */
function look(at) {
  $("view").dataset.show = at;
  document.querySelectorAll("#tools [data-show]").forEach((b) => b.setAttribute("aria-pressed", b.dataset.show === at));
  fits.forEach((f) => f.scrollTo(place.x, place.y));
}
function keepLook(at) {
  localStorage.setItem("look", at);
  look(at);
}
document.querySelectorAll("#tools [data-show]").forEach((b) => { b.onclick = () => keepLook(b.dataset.show); });
look(localStorage.getItem("look") ?? "both");

const writing = () => document.querySelector("dialog[open]") || /^(TEXTAREA|SELECT|INPUT)$/.test(document.activeElement?.tagName) && document.activeElement.type !== "checkbox";
addEventListener("keydown", (e) => {
  if (e.key === "Escape" && !busy && $("lasso").getAttribute("aria-pressed") === "true") return lasso(false), status("");
  if (e.key === "Escape" && chosen >= 0 && !document.querySelector("dialog[open]")) return choose(-1);
  if (!pages.length || writing() || e.metaKey || e.ctrlKey || e.altKey) return;
  if (e.key === "ArrowLeft") $("previous").click();
  else if (e.key === "ArrowRight") $("next").click();
  else if (e.key.toLowerCase() === "o") look("original");
  else if (e.key === "+" || e.key === "=") $("in").click();
  else if (e.key === "-") $("out").click();
  else if (e.key === "0") $("whole").click();
  else if (e.key.toLowerCase() === "l") $("lasso").click();
  else return;
  e.preventDefault();
});
addEventListener("keyup", (e) => { if (e.key.toLowerCase() === "o") look(localStorage.getItem("look") ?? "both"); });
addEventListener("blur", () => look(localStorage.getItem("look") ?? "both"));

function tab(name) {
  for (const each of ["lines", "story"]) {
    $(each).hidden = each !== name;
    $(`tab-${each}`).setAttribute("aria-selected", each === name);
  }
}
$("tab-lines").onclick = () => tab("lines");
$("tab-story").onclick = () => tab("story");
tab("lines");

$("mood").replaceChildren(...moods.map((m) => new Option(m[0].toUpperCase() + m.slice(1), m)));
$("text").oninput = $("mood").onchange = changed;
$("text").onkeydown = (e) => {
  if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && !$("apply").disabled) $("editor").requestSubmit();
};
$("editor").onsubmit = (e) => {
  e.preventDefault();
  apply(bubbles[chosen].moved ?? null);
};
$("back").onclick = () => apply(null);
async function apply(moved) {
  const [index, bubble] = [current, chosen];
  const said = await job("apply", "Drawing…", () =>
    invoke("apply", { index, bubble, text: $("text").value.trim(), mood: $("mood").value, moved }));
  if (!said) return false;
  status("Saved");
  if (current === index) await select(index, bubble);
  if (said.length) tell("That text is too long for its bubble", "Try a shorter line.");
  count();
  return true;
}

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
    ...settings, model: $("model").value || settings.model,
    address: $("address").value.trim() || "http://127.0.0.1:11434", leftToRight: $("direction").value === "ltr",
    outside: $("outside").checked, flux: $("flux").checked, updates: $("updates").checked,
  };
  return invoke("save_settings", { settings }).catch((e) => tell("Could not save the options", e));
}
$("open-options").onclick = () => {
  $("address").value = settings.address;
  $("outside").checked = settings.outside;
  $("flux").checked = settings.flux;
  $("updates").checked = settings.updates;
  $("direction").value = settings.leftToRight ? "ltr" : "rtl";
  count();
  findModels();
  $("options").showModal();
};
async function showStory() {
  if (!pages.length) return;
  const story = await invoke("story").catch((e) => { tell("Could not open the story", e); });
  if (!story) return;
  $("people").value = story.people.join("\n");
  $("people").placeholder = language().people;
  $("names").value = story.names.join(", ");
  $("notes").value = settings.notes;
  storyWas = storyText();
}
let storyWas = "";
const storyText = () => ["people", "names", "notes"].map((id) => $(id).value).join("\0");
/** Saves the story if it was changed. */
async function keepStory() {
  if (storyText() === storyWas || !pages.length) return true;
  const people = $("people").value.split("\n"), names = $("names").value.split(/[,\n]/);
  settings = { ...settings, notes: $("notes").value };
  try {
    await invoke("save_story", { people, names });
    await invoke("save_settings", { settings });
  } catch (error) {
    tell("Could not save the story", error);
    return false;
  }
  storyWas = storyText();
  return true;
}
$("story").onsubmit = async (e) => {
  e.preventDefault();
  if (await keepStory()) status("Saved");
};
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
  // New names were found; what is being written stays.
  if (storyText() === storyWas) showStory();
});
listen("dropped", ({ payload }) => open(payload));

let lastCheck = 0, picking = false;
/** Gets the newest version ready. It takes over when the app closes, or right away if nothing is open here. */
async function keepUpdated() {
  if (!settings.updates || Date.now() - lastCheck < 3600e3) return;
  lastCheck = Date.now();
  const found = await findUpdate().catch(() => {}); // no connection is not worth a message here
  // Only one try for each version: if it does not work out, the app must not restart again and again.
  if (!found || localStorage.getItem("tried") === found) return;
  if (pages.length || busy || picking || document.querySelector("dialog[open]")) return;
  localStorage.setItem("tried", found);
  status(`Updating to version ${found}…`);
  invoke("restart");
}
setInterval(keepUpdated, 600e3);
addEventListener("focus", keepUpdated);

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

invoke("version").then((v) => {
  $("version").textContent = v;
  const last = localStorage.getItem("version");
  localStorage.setItem("version", v);
  if (last && last !== v) status(`Updated to version ${v}`);
});
Promise.all([invoke("settings"), invoke("languages")]).then(([s, all]) => {
  [settings, languages] = [s, all];
  for (const list of document.querySelectorAll(".language")) {
    list.replaceChildren(...all.map((l) => new Option(l.own, l.code)));
    list.onchange = () => setLanguage(list.value);
  }
  // The first time, start with the language of this computer if it is on the list.
  if (settings.language) showLanguage();
  else setLanguage(all.find((l) => l.code === navigator.language.slice(0, 2).toLowerCase())?.code ?? all[0].code);
  keepUpdated();
});
