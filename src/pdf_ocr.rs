//! Optional OCR for scanned PDF pages.
//!
//! On Windows the built-in `Windows.Media.Ocr` engine is used, so OCR works
//! offline and ships with the language packs the user already installed. Other
//! platforms fall back to the PDF text layer extracted in [`crate::pdf`].

use std::path::Path;

use anyhow::Result;

/// One recognized word, normalized to the page.
#[derive(Clone, Debug)]
pub struct OcrWord {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[cfg(windows)]
pub fn ocr_png(path: &Path, width: u32, height: u32) -> Result<Vec<OcrWord>> {
    use anyhow::{Context, anyhow};
    use windows::Graphics::Imaging::BitmapDecoder;
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::{FileAccessMode, StorageFile};
    use windows::core::HSTRING;

    let path = HSTRING::from(path.as_os_str());
    let file = StorageFile::GetFileFromPathAsync(&path)
        .map_err(|error| anyhow!("opening page image: {error}"))?
        .get()
        .map_err(|error| anyhow!("opening page image: {error}"))?;
    let stream = file
        .OpenAsync(FileAccessMode::Read)
        .map_err(|error| anyhow!("opening page stream: {error}"))?
        .get()
        .map_err(|error| anyhow!("opening page stream: {error}"))?;
    let decoder = BitmapDecoder::CreateAsync(&stream)
        .map_err(|error| anyhow!("decoding page image: {error}"))?
        .get()
        .map_err(|error| anyhow!("decoding page image: {error}"))?;
    let bitmap = decoder
        .GetSoftwareBitmapAsync()
        .map_err(|error| anyhow!("reading page bitmap: {error}"))?
        .get()
        .map_err(|error| anyhow!("reading page bitmap: {error}"))?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().context(
        "OCR is unavailable: install a language pack with OCR support in Windows settings",
    )?;
    let result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|error| anyhow!("recognizing page text: {error}"))?
        .get()
        .map_err(|error| anyhow!("recognizing page text: {error}"))?;

    let width = decoder
        .PixelWidth()
        .map(|value| value.max(1))
        .unwrap_or(width.max(1)) as f32;
    let height = decoder
        .PixelHeight()
        .map(|value| value.max(1))
        .unwrap_or(height.max(1)) as f32;
    let mut words = Vec::new();
    let lines = result
        .Lines()
        .map_err(|error| anyhow!("reading OCR lines: {error}"))?;
    for line in lines {
        let line_words = line
            .Words()
            .map_err(|error| anyhow!("reading OCR words: {error}"))?;
        for word in line_words {
            let text = word
                .Text()
                .map(|text| text.to_string_lossy())
                .unwrap_or_default();
            let text = text.trim().to_string();
            if text.is_empty() {
                continue;
            }
            let Ok(rect) = word.BoundingRect() else {
                continue;
            };
            words.push(OcrWord {
                text,
                x: (rect.X / width).clamp(0.0, 1.0),
                y: (rect.Y / height).clamp(0.0, 1.0),
                w: (rect.Width / width).clamp(0.0, 1.0),
                h: (rect.Height / height).clamp(0.0, 1.0),
            });
        }
    }
    Ok(words)
}

#[cfg(not(windows))]
pub fn ocr_png(_path: &Path, _width: u32, _height: u32) -> Result<Vec<OcrWord>> {
    anyhow::bail!("OCR is only available on Windows; this PDF has no text layer")
}
