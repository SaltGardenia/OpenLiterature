//! CPU rendering of PDF pages for the reading pane.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail};
use hayro::{
    PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings,
    hayro_syntax::Pdf, render, vello_cpu::color::palette::css::WHITE,
};

pub struct RenderedPage {
    pub png_path: PathBuf,
    pub page_index: usize,
    pub page_count: usize,
    pub width: u32,
    pub height: u32,
}

/// Render one page of a PDF to a PNG file inside `output_dir`.
pub fn render_page(pdf_path: &Path, page_index: usize, output_dir: &Path) -> Result<RenderedPage> {
    let data = fs::read(pdf_path).with_context(|| format!("reading {}", pdf_path.display()))?;
    let pdf = Pdf::new(data).map_err(|error| anyhow!("could not parse PDF: {error}"))?;
    let pages = pdf.pages();
    let page_count = pages.len();
    if page_count == 0 {
        bail!("the PDF has no pages");
    }
    let page_index = page_index.min(page_count - 1);
    let Some(page) = pages.iter().nth(page_index) else {
        bail!("page {} does not exist", page_index + 1);
    };

    let cache = RenderCache::new();
    let interpreter = InterpreterSettings::default();
    let pixmap = render(
        page,
        &cache,
        &interpreter,
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: 1.6,
            y_scale: 1.6,
            bg_color: WHITE,
        },
    );
    let width = u32::from(pixmap.width());
    let height = u32::from(pixmap.height());
    let png = pixmap
        .into_png()
        .map_err(|error| anyhow!("encoding PDF page: {error}"))?;
    fs::create_dir_all(output_dir).with_context(|| format!("creating {}", output_dir.display()))?;
    let png_path = output_dir.join(format!("page-{}.png", page_index + 1));
    fs::write(&png_path, png).with_context(|| format!("writing {}", png_path.display()))?;

    Ok(RenderedPage {
        png_path,
        page_index,
        page_count,
        width,
        height,
    })
}

/// Render the first page as a stable preview image used by imported notes.
pub fn render_cover(pdf_path: &Path, output_dir: &Path) -> Result<(PathBuf, usize)> {
    let rendered = render_page(pdf_path, 0, output_dir)?;
    let cover = output_dir.join("first-page.png");
    fs::copy(&rendered.png_path, &cover).with_context(|| format!("writing {}", cover.display()))?;
    let _ = fs::remove_file(&rendered.png_path);
    Ok((cover, rendered.page_count))
}
