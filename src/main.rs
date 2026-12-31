//! The window. The work itself is in the library, so the Mac and PC versions match.
#![windows_subsystem = "windows"]
use manga::{
    flux,
    folder::{self, Page},
    language::{self, Language},
    learn::Memory,
    letter,
    model::{self, Settings},
    page::{Block, Draft},
    update::{self, Ready},
    story::Story,
};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, RunEvent, State, WindowEvent, http};
use tauri_plugin_dialog::{DialogExt, FilePath};

#[derive(Default)]
struct Open {
    folder: Option<PathBuf>,
    pages: Vec<Page>,
}

#[derive(Default)]
struct App {
    open: Mutex<Open>,
    /// One job at a time: translating, redrawing or learning.
    busy: AtomicBool,
    stop: AtomicBool,
    /// A new version that takes over when the app closes.
    update: Mutex<Option<Ready>>,
    restart: AtomicBool,
}

/// Marks the app as busy until it is dropped.
struct Work(Arc<App>);

impl Work {
    fn start(app: &Arc<App>) -> Result<Work, String> {
        if app.busy.swap(true, Ordering::SeqCst) {
            return Err("Please wait until the current job is finished.".into());
        }
        app.stop.store(false, Ordering::SeqCst);
        Ok(Work(app.clone()))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::SeqCst);
    }
}

type Shared<'a> = State<'a, Arc<App>>;
type Answer<T> = Result<T, String>;

fn said(error: anyhow::Error) -> String {
    format!("{error:#}")
}

#[derive(Serialize)]
struct PageInfo {
    name: String,
    done: bool,
    /// FLUX could still redraw art on this page.
    art: bool,
}

#[derive(Serialize)]
struct FolderInfo {
    name: String,
    pages: Vec<PageInfo>,
}

/// The learned lines in the chosen language.
fn memory() -> Memory {
    Memory::new(Settings::load().language())
}

impl App {
    fn page(&self, index: usize) -> Answer<Page> {
        self.open.lock().unwrap().pages.get(index).cloned().ok_or("That page is no longer open.".into())
    }
}

#[tauri::command(async)]
fn open_folder(path: PathBuf, app: Shared) -> Answer<FolderInfo> {
    let _work = Work::start(&app)?;
    let folder = if path.is_dir() { path } else { path.parent().unwrap_or(Path::new("")).to_path_buf() };
    let pages = folder::open(&folder, Settings::load().language()).map_err(said)?;
    let info = FolderInfo {
        name: folder.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        pages: pages.iter().map(|p| PageInfo { name: p.name(), done: p.done(), art: p.needs_art() }).collect(),
    };
    *app.open.lock().unwrap() = Open { folder: Some(folder), pages };
    Ok(info)
}

fn picked(path: Option<FilePath>) -> Option<PathBuf> {
    path.and_then(|p| p.into_path().ok())
}

#[tauri::command(async)]
fn pick_folder(title: String, handle: AppHandle) -> Option<PathBuf> {
    picked(handle.dialog().file().set_title(title).blocking_pick_folder())
}

#[tauri::command(async)]
fn pick_text(handle: AppHandle) -> Option<PathBuf> {
    picked(handle.dialog().file().add_filter("Text", &["txt"]).blocking_pick_file())
}

/// The bubbles of a translated page; none if it is not translated yet.
#[tauri::command(async)]
fn bubbles(index: usize, app: Shared) -> Answer<Vec<Block>> {
    let page = app.page(index)?;
    if page.done() && page.notes().exists() { page.blocks().map_err(said) } else { Ok(vec![]) }
}

/// Where the work is: page `place` of `count`, and lines or patches within it.
#[derive(Clone, Serialize)]
struct Progress {
    painting: bool,
    index: usize,
    place: usize,
    count: usize,
    done: usize,
    total: usize,
    step: usize,
    steps: usize,
}

#[derive(Clone, Serialize)]
struct Done {
    index: usize,
    remarks: Vec<String>,
    error: Option<String>,
    art: bool,
}

/// Translates the chosen pages, also if they were done before, or every page that is not done yet.
#[tauri::command(async)]
fn translate(only: Option<Vec<usize>>, app: Shared, handle: AppHandle) -> Answer<()> {
    let work = Work::start(&app)?;
    let stopped = || work.0.stop.load(Ordering::SeqCst);
    let (settings, styles, memory) = (Settings::load(), letter::styles().map_err(said)?, memory());
    let pages = app.open.lock().unwrap().pages.clone();
    let chosen = |index: usize| only.as_ref().is_none_or(|o| o.contains(&index));
    let todo: Vec<usize> = (0..pages.len()).filter(|&i| chosen(i) && (only.is_some() || !pages[i].done())).collect();
    if !todo.is_empty() {
        // Ask first, so a missing model is one clear message and not one per page.
        let models = model::models(&settings).map_err(said)?;
        if !models.contains(&settings.model) && !models.contains(&settings.model.trim_end_matches(":latest").to_string()) {
            return Err(format!("Ollama has no model called “{}”. Choose another one in Options.", settings.model));
        }
    }
    let count = todo.len();
    for (place, index) in todo.into_iter().enumerate() {
        let page = &pages[index];
        let tell = |done, total| {
            let progress = Progress { painting: false, index, place, count, done, total, step: 0, steps: 0 };
            drop(handle.emit("progress", progress));
        };
        tell(0, 0);
        let result = folder::translate(page, &settings, &styles, &memory, &work.0.stop, tell);
        if stopped() {
            return Ok(());
        }
        let (remarks, error) = match result {
            Ok(remarks) => (remarks, None),
            Err(e) => (vec![], Some(said(e))),
        };
        if only.is_some() && error.is_none() {
            let _ = std::fs::remove_file(flux::layer(&page.result)); // FLUX draws this page again too
        }
        let _ = handle.emit("page-done", Done { index, remarks, error, art: page.needs_art() });
    }
    // FLUX comes last: it does not fit in memory together with the translator.
    let paint: Vec<usize> = (0..pages.len()).filter(|&i| chosen(i) && pages[i].needs_art()).collect();
    if !settings.flux || paint.is_empty() {
        return Ok(());
    }
    let flux = flux::Model::default();
    if !flux.installed() {
        return Err("The pages are translated, but the art was not redrawn: FLUX is not downloaded yet. Turn it on again in Options.".into());
    }
    model::unload(&settings);
    let count = paint.len();
    for (place, index) in paint.into_iter().enumerate() {
        let page = &pages[index];
        let result = folder::paint(page, &flux, &styles, &work.0.stop, |done, total, step| {
            let progress = Progress { painting: true, index, place, count, done, total, step, steps: flux::STEPS };
            drop(handle.emit("progress", progress));
        });
        if stopped() {
            break;
        }
        let _ = handle.emit("page-done", Done { index, remarks: vec![], error: result.err().map(said), art: page.needs_art() });
    }
    Ok(())
}

/// The size of FLUX in GB while it is not downloaded yet.
#[tauri::command(async)]
fn flux_missing() -> Option<f64> {
    (!flux::Model::default().installed()).then(|| flux::Model::size() as f64 / 1e9)
}

#[tauri::command(async)]
fn get_flux(app: Shared, handle: AppHandle) -> Answer<()> {
    let work = Work::start(&app)?;
    let tell = |bytes: u64| drop(handle.emit("download", bytes as f64 / 1e9));
    match flux::Model::default().install(&work.0.stop, tell) {
        Err(_) if work.0.stop.load(Ordering::SeqCst) => Ok(()),
        other => other.map_err(said),
    }
}

#[tauri::command]
fn version() -> &'static str {
    update::VERSION
}

/// Gets the newest version ready, and returns its number; none if this is the newest.
#[tauri::command(async)]
fn find_update(app: Shared) -> Answer<Option<String>> {
    // Only one at a time, also when the window is loaded again.
    let mut update = app.update.lock().unwrap();
    update::prepare(&mut update).map_err(said)?;
    Ok(update.as_ref().map(|u| u.version.clone()))
}

#[tauri::command]
fn restart(app: Shared, handle: AppHandle) {
    app.restart.store(true, Ordering::SeqCst);
    handle.exit(0);
}

#[tauri::command]
fn stop(app: Shared) {
    app.stop.store(true, Ordering::SeqCst);
}

/// Saves one bubble, draws the page again and learns from the change.
/// Returns the texts that did not fit.
#[tauri::command(async)]
fn apply(index: usize, bubble: usize, text: String, mood: String, moved: Option<[f64; 2]>, app: Shared) -> Answer<Vec<String>> {
    let _work = Work::start(&app)?;
    let page = app.page(index)?;
    let mut blocks = page.blocks().map_err(said)?;
    let block = blocks.get_mut(bubble).ok_or("That bubble is no longer there.")?;
    // Pages from before learning was added have no draft yet.
    block.draft.get_or_insert_with(|| Draft {
        new: block.new.clone().unwrap_or_default(),
        mood: block.mood.clone().unwrap_or("speech".into()),
    });
    (block.new, block.mood, block.moved) = (Some(text), Some(mood), moved);
    folder::redraw(&page, &blocks, &letter::styles().map_err(said)?, &memory()).map_err(said)
}

#[derive(Serialize)]
struct Selected {
    bubble: usize,
    /// Why it could not be translated.
    problem: Option<String>,
    art: bool,
}

/// Reads and translates the text in a shape that was drawn on the page.
#[tauri::command(async)]
fn select_text(index: usize, shape: Vec<[f64; 2]>, app: Shared) -> Answer<Selected> {
    let work = Work::start(&app)?;
    let (page, settings, styles) = (app.page(index)?, Settings::load(), letter::styles().map_err(said)?);
    let (bubble, problem) = folder::select(&page, &shape, &settings, &styles, &memory(), &work.0.stop).map_err(said)?;
    Ok(Selected { bubble, problem, art: page.needs_art() })
}

#[tauri::command(async)]
fn unselect_text(index: usize, bubble: usize, app: Shared) -> Answer<()> {
    let _work = Work::start(&app)?;
    folder::unselect(&app.page(index)?, bubble, &letter::styles().map_err(said)?).map_err(said)
}

/// Shows the original of one text, or its translation again. Returns why it could not be translated.
#[tauri::command(async)]
fn keep_original(index: usize, bubble: usize, keep: bool, app: Shared) -> Answer<Option<String>> {
    let work = Work::start(&app)?;
    let (settings, styles) = (Settings::load(), letter::styles().map_err(said)?);
    folder::keep(&app.page(index)?, bubble, keep, &settings, &styles, &memory(), &work.0.stop).map_err(said)
}

/// Learns from a text file, or from the open pages in the chosen language.
#[tauri::command(async)]
fn learn(path: PathBuf, app: Shared) -> Answer<usize> {
    let _work = Work::start(&app)?;
    if path.is_file() {
        return memory().from_text(&path).map_err(said);
    }
    let folder = app.open.lock().unwrap().folder.clone().ok_or("Open the English pages first.")?;
    memory().from_pages(&folder, &path).map_err(said)
}

#[tauri::command(async)]
fn learned() -> Answer<usize> {
    memory().load().map(|e| e.len()).map_err(said)
}

#[tauri::command(async)]
fn forget(app: Shared) -> Answer<()> {
    let _work = Work::start(&app)?;
    trash::delete(memory().file).map_err(|e| e.to_string())
}

/// What is remembered about the open pages.
#[tauri::command(async)]
fn story(app: Shared) -> Answer<Story> {
    Ok(Story::load(&app.page(0)?, Settings::load().language()))
}

#[tauri::command(async)]
fn save_story(people: Vec<String>, names: Vec<String>, app: Shared) -> Answer<()> {
    let _work = Work::start(&app)?;
    let page = app.page(0)?;
    let mut story = Story::load(&page, Settings::load().language());
    story.correct(&people, &names);
    story.save(&page).map_err(said)
}

#[tauri::command]
fn languages() -> &'static [Language] {
    &language::ALL
}

#[tauri::command(async)]
fn settings() -> Settings {
    Settings::load()
}

#[tauri::command(async)]
fn save_settings(settings: Settings) -> Answer<()> {
    settings.save().map_err(said)
}

#[tauri::command(async)]
fn models(settings: Settings) -> Answer<Vec<String>> {
    model::models(&settings).map_err(said)
}

/// Shows a finished page in Finder or File Explorer.
#[tauri::command(async)]
fn reveal(index: usize, app: Shared) -> Answer<()> {
    let file = app.page(index)?.result;
    #[cfg(windows)]
    let shown = {
        use std::os::windows::process::CommandExt;
        // Explorer has its own quoting rules.
        std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", file.display())).spawn()
    };
    #[cfg(not(windows))]
    let shown = std::process::Command::new("open").arg("-R").arg(file).spawn();
    shown.map(drop).map_err(|e| e.to_string())
}

/// Serves the pictures of the open folder: /original/0 and /result/0.
fn picture(app: &App, path: &str) -> Option<(Vec<u8>, &'static str)> {
    // The address may arrive percent-encoded as one piece.
    let path = path.replace("%2F", "/");
    let mut parts = path.trim_start_matches('/').split('/');
    let (kind, index) = (parts.next()?, parts.next()?.parse().ok()?);
    let page = app.page(index).ok()?;
    if kind == "small" {
        return Some((small(&page.source)?, "image/jpeg"));
    }
    let file = if kind == "result" { page.result } else { page.source };
    let mime = match file.extension()?.to_string_lossy().to_lowercase().as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        _ => "image/jpeg",
    };
    Some((std::fs::read(file).ok()?, mime))
}

/// A small picture for the list of pages.
fn small(file: &Path) -> Option<Vec<u8>> {
    let mut bytes = std::io::Cursor::new(vec![]);
    let picture = image::ImageReader::open(file).ok()?.with_guessed_format().ok()?.decode().ok()?;
    picture.thumbnail(112, 160).to_rgb8().write_to(&mut bytes, image::ImageFormat::Jpeg).ok()?;
    Some(bytes.into_inner())
}

fn main() {
    let app = Arc::new(App::default());
    let (pictures, closing) = (app.clone(), app.clone());
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app)
        .register_asynchronous_uri_scheme_protocol("page", move |_, request, responder| {
            // Small pictures take a moment to make, and must not hold up the window.
            let pictures = pictures.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let answer = http::Response::builder().header("Cache-Control", "no-store");
                let answer = match picture(&pictures, request.uri().path()) {
                    Some((bytes, mime)) => answer.header("Content-Type", mime).body(bytes),
                    None => answer.status(404).body(vec![]),
                };
                responder.respond(answer.unwrap());
            });
        })
        .on_window_event(|window, event| match event {
            WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
                let _ = window.emit("dropped", paths.first());
            }
            WindowEvent::CloseRequested { .. } => {
                window.state::<Arc<App>>().stop.store(true, Ordering::SeqCst);
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            open_folder, pick_folder, pick_text, bubbles, translate, stop, apply, select_text, unselect_text, keep_original, learn, learned, forget, settings, languages, story, save_story,
            save_settings, models, reveal, flux_missing, get_flux,
            version, find_update, restart
        ])
        .build(tauri::generate_context!())
        .expect("could not open the window")
        .run(move |_, event| {
            // A download that is still going on must not hold up closing.
            if let (RunEvent::Exit, Ok(update)) = (event, closing.update.try_lock())
                && let Some(update) = update.as_ref()
                && let Err(error) = update.install(closing.restart.load(Ordering::SeqCst))
            {
                eprintln!("{error:#}");
            }
        });
}
