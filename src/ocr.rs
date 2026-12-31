//! Reads text with what the system already has: Vision on the Mac, Windows OCR on a PC.
use crate::page::Rect;
use anyhow::{Result, anyhow};
use image::RgbaImage;

#[derive(Clone)]
pub struct Line {
    pub text: String,
    pub area: Rect,
}

/// `exact` reads letter by letter, without guessing words; it finds lines that are missed otherwise.
#[cfg(target_os = "macos")]
pub fn lines(p: &RgbaImage, language: &str, exact: bool) -> Result<Vec<Line>> {
    use objc2::{AnyThread, rc::autoreleasepool};
    use objc2_foundation::{NSArray, NSData, NSDictionary, NSString};
    use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequestTextRecognitionLevel};

    let mut png = std::io::Cursor::new(vec![]);
    p.write_to(&mut png, image::ImageFormat::Png)?;
    let (w, h) = (p.width() as f64, p.height() as f64);
    autoreleasepool(|_| {
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setRecognitionLanguages(&NSArray::from_retained_slice(&[NSString::from_str(language)]));
        request.setUsesLanguageCorrection(!exact);
        let data = NSData::with_bytes(png.get_ref());
        let options = NSDictionary::new();
        let handler = VNImageRequestHandler::initWithData_options(VNImageRequestHandler::alloc(), &data, &options);
        handler
            .performRequests_error(&NSArray::from_slice(&[&***request]))
            .map_err(|e| anyhow!("could not read the text: {}", e.localizedDescription()))?;
        let mut lines = vec![];
        for found in request.results().iter().flat_map(|all| all.iter()) {
            let Some(best) = found.topCandidates(1).firstObject() else { continue };
            if best.confidence() < 0.4 {
                continue;
            }
            // SAFETY: plain getter.
            let b = unsafe { found.boundingBox() };
            lines.push(Line {
                text: latin(&best.string().to_string()),
                area: Rect {
                    x: b.origin.x * w,
                    y: (1.0 - b.origin.y - b.size.height) * h,
                    w: b.size.width * w,
                    h: b.size.height * h,
                },
            });
        }
        Ok(lines)
    })
}

#[cfg(windows)]
pub fn lines(p: &RgbaImage, language: &str, _exact: bool) -> Result<Vec<Line>> {
    use windows::{
        Globalization::Language,
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::OcrEngine,
        Storage::Streams::DataWriter,
        core::HSTRING,
    };
    let engine = Language::CreateLanguage(&HSTRING::from(language))
        .and_then(|l| OcrEngine::TryCreateFromLanguage(&l))
        .map_err(|_| match language {
            "en-US" => anyhow!(
                "Windows can't read English yet. Open Settings > Time & language > Language & region, \
                 add English (United States), then try again."
            ),
            "vi-VT" => anyhow!("Windows can't read Vietnamese pages. Teach the app with a text file instead."),
            _ => anyhow!(
                "Windows can't read that language yet. Add it in Settings > Time & language > Language & region, \
                 or teach the app with a text file instead."
            ),
        })?;
    // Windows reads small lettering better when it is larger.
    let most = OcrEngine::MaxImageDimension()?;
    let longest = p.width().max(p.height());
    let scale = (2600.0 / longest as f64).clamp(1.0, 2.0).min(most as f64 / longest as f64);
    let (w, h) = ((p.width() as f64 * scale) as u32, (p.height() as f64 * scale) as u32);
    let mut big = image::imageops::resize(p, w, h, image::imageops::FilterType::CatmullRom);
    for c in big.pixels_mut() {
        c.0.swap(0, 2);
    }
    let writer = DataWriter::new()?;
    writer.WriteBytes(big.as_raw())?;
    let bitmap =
        SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, w as i32, h as i32)?;
    let mut lines = vec![];
    for line in engine.RecognizeAsync(&bitmap)?.get()?.Lines()? {
        let mut words = vec![];
        for word in line.Words()? {
            let b = word.BoundingRect()?;
            let area = [b.X, b.Y, b.Width, b.Height].map(|v| v as f64 / scale);
            words.push(Line {
                text: word.Text()?.to_string(),
                area: Rect { x: area[0], y: area[1], w: area[2], h: area[3] },
            });
        }
        lines.extend(split(words));
    }
    Ok(lines)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn lines(_: &RgbaImage, _: &str, _: bool) -> Result<Vec<Line>> {
    Err(anyhow!("reading text works only on macOS and Windows"))
}

/// Capitals such as THE TYPE can come back as Cyrillic letters that look the same.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn latin(text: &str) -> String {
    const SAME: [(&str, &str); 2] = [("АВЕЅІЈКМНОРСТУХ", "ABESIJKMHOPCTYX"), ("аеѕіјорсухкпт", "aesijopcyxknt")];
    let swap = |c: char| SAME.iter().find_map(|(from, to)| from.chars().zip(to.chars()).find(|p| p.0 == c)).map_or(c, |p| p.1);
    text.chars().map(swap).collect()
}

/// Windows can join two bubbles that sit side by side; a wide gap separates them.
#[cfg_attr(not(windows), allow(dead_code))]
fn split(words: Vec<Line>) -> Vec<Line> {
    let mut lines: Vec<Line> = vec![];
    for word in words {
        match lines.last_mut() {
            Some(last) if word.area.x - last.area.right() < 1.2 * last.area.h.max(word.area.h) => {
                last.text = format!("{} {}", last.text, word.text);
                last.area = last.area.union(&word.area);
            }
            _ => lines.push(word),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookalike_letters_become_latin() {
        assert_eq!(latin("ТНЕ ТУРЕ"), "THE TYPE");
        assert_eq!(latin("Đừng thế!"), "Đừng thế!");
    }

    #[test]
    fn side_by_side_bubbles_are_separated() {
        let word = |t: &str, x| Line { text: t.into(), area: Rect { x, y: 0.0, w: 40.0, h: 20.0 } };
        let texts: Vec<String> =
            split(vec![word("Hello", 0.0), word("there", 48.0), word("Who?", 200.0)]).into_iter().map(|l| l.text).collect();
        assert_eq!(texts, ["Hello there", "Who?"]);
    }
}
