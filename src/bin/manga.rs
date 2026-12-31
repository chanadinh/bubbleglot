//! The same tool for the command line.
use anyhow::{Context, Result, bail};
use manga::{flux, folder, language, learn::Memory, letter, model::{self, Settings}, page};
use std::sync::atomic::AtomicBool;

const HELP: &str = "\
manga translate FOLDER [--to LANGUAGE]      vi, id, es, pt, fr, de or it
                [--page NAME] [--redo] [--ltr] [--notes TEXT] [--model NAME] [--address URL]
                [--bubbles-only]            leaves text on artwork as it is
manga redraw    FOLDER [--to LANGUAGE] [--page NAME]
                                            draws again after you change the .json files
manga paint     FOLDER [--to LANGUAGE] [--page NAME]
                                            FLUX redraws the art behind removed text
                                            (downloads it first if needed, 5 GB)
manga learn     ENGLISH_FOLDER TRANSLATED_FOLDER [--to LANGUAGE]
manga learn     LINES.txt [--to LANGUAGE]   lines like: Are you okay? = Có sao không?
manga select    FOLDER --page NAME [--to LANGUAGE] X Y X Y X Y...
                                            translates missed text inside these corners, 0 to 1
manga read      IMAGE [LANGUAGE]            shows the text it finds
manga write     IMAGE NOTES.json OUT.png    draws one page";

fn main() -> Result<()> {
    let (mut names, mut settings) = (vec![], Settings::load());
    let (mut only, mut redo) = (None, false);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--ltr" => settings.left_to_right = true,
            "--bubbles-only" => settings.outside = false,
            "--redo" => redo = true,
            "--page" => only = Some(value()?),
            "--to" => {
                let code = value()?;
                if language::find(&code).code != code {
                    bail!("unknown language {code}\n\n{HELP}");
                }
                settings.language = code;
            }
            "--notes" => settings.notes = value()?,
            "--model" => settings.model = value()?,
            "--address" => settings.address = value()?,
            flag if flag.starts_with("--") => bail!("unknown option {flag}\n\n{HELP}"),
            _ => names.push(arg),
        }
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (styles, memory) = (letter::styles()?, Memory::new(settings.language()));
    match names[..] {
        ["read", image] => print_blocks(image, "en-US"),
        ["read", image, language] => print_blocks(image, language),
        ["select", folder, ref corners @ ..] => {
            let at: Vec<f64> = corners.iter().map(|c| c.parse()).collect::<Result<_, _>>()?;
            let shape: Vec<[f64; 2]> = at.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
            let pages = folder::open(&std::path::absolute(folder)?, settings.language())?;
            let page = pages.iter().find(|p| only.as_ref().is_some_and(|name| *name == p.name())).context("--page NAME is missing")?;
            let (number, problem) = folder::select(page, &shape, &settings, &styles, &memory, &AtomicBool::new(false))?;
            let block = &page.blocks()?[number];
            println!("{} = {} {}", block.text, block.new.as_deref().unwrap_or(""), problem.unwrap_or_default());
            Ok(())
        }
        ["write", image, notes, out] => {
            let blocks: Vec<page::Block> = serde_json::from_slice(&std::fs::read(notes)?)?;
            let report = letter::write(image.as_ref(), &blocks, out.as_ref(), &styles, None)?;
            println!("{}", report.lines.join("\n"));
            report.no_room.iter().for_each(|t| println!("no room for: {t}"));
            Ok(())
        }
        ["learn", english, translated] => {
            let (e, v) = (std::path::absolute(english)?, std::path::absolute(translated)?);
            println!("Learned {} lines", memory.from_pages(&e, &v)?);
            Ok(())
        }
        ["learn", lines] => {
            println!("Learned {} lines", memory.from_text(&std::path::absolute(lines)?)?);
            Ok(())
        }
        ["paint", folder] => {
            let model = flux::Model::default();
            if !model.installed() {
                println!("Downloading FLUX, {:.1} GB…", flux::Model::size() as f64 / 1e9);
                model.install(&AtomicBool::new(false), |_| {})?;
            }
            model::unload(&settings);
            for page in folder::open(&std::path::absolute(folder)?, settings.language())? {
                if only.as_ref().map_or(page.needs_art(), |name| *name == page.name()) {
                    folder::paint(&page, &model, &styles, &AtomicBool::new(false), |patch, patches, step| {
                        println!("{}: patch {} of {patches}, step {step} of {}", page.name(), patch + 1, flux::STEPS);
                    })?;
                    println!("{} done", page.name());
                }
            }
            Ok(())
        }
        [action @ ("translate" | "redraw"), folder] => {
            let mut failed = 0;
            for page in folder::open(&std::path::absolute(folder)?, settings.language())? {
                let wanted = match &only {
                    Some(name) => *name == page.name(),
                    None => action == "redraw" && page.done() || action == "translate" && (redo || !page.done()),
                };
                if !wanted {
                    continue;
                }
                let done = if action == "redraw" {
                    page.blocks().and_then(|b| folder::redraw(&page, &b, &styles, &memory))
                } else {
                    folder::translate(&page, &settings, &styles, &memory, &AtomicBool::new(false), |_, _| {})
                };
                match done {
                    Ok(remarks) => println!("{} done {}", page.name(), remarks.join("; ")),
                    Err(error) => {
                        failed += 1;
                        println!("{} FAILED: {error:#}", page.name());
                    }
                }
            }
            if failed > 0 { bail!("{failed} pages failed") } else { Ok(()) }
        }
        _ => {
            println!("{HELP}");
            Ok(())
        }
    }
}

fn print_blocks(image: &str, language: &str) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(&page::read(image.as_ref(), language)?)?);
    Ok(())
}
