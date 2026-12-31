//! Dark reading themes need the rendered page pixels inverted; a translucent
//! overlay alone would leave black text on a dark background.

use std::path::{Path, PathBuf};

/// Produce (or reuse) a themed variant of `source`. Light themes keep the
/// original page and are handled by the viewer overlay.
pub fn themed_page(source: &Path, output: &Path, tint: u32, invert: bool) -> Option<PathBuf> {
    if !invert {
        return Some(source.to_path_buf());
    }
    if output.is_file() {
        return Some(output.to_path_buf());
    }
    let mut image = image::open(source).ok()?.to_rgba8();
    let tint_r = ((tint >> 16) & 0xff) as f32;
    let tint_g = ((tint >> 8) & 0xff) as f32;
    let tint_b = (tint & 0xff) as f32;
    for pixel in image.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        let r = 255 - r;
        let g = 255 - g;
        let b = 255 - b;
        pixel.0 = [
            (r as f32 * 0.82 + tint_r * 0.18) as u8,
            (g as f32 * 0.82 + tint_g * 0.18) as u8,
            (b as f32 * 0.82 + tint_b * 0.18) as u8,
            a,
        ];
    }
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).ok()?;
    }
    image.save(output).ok()?;
    Some(output.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_theme_reuses_the_original() {
        let source = Path::new("/tmp/page.png");
        assert_eq!(
            themed_page(source, Path::new("/tmp/dark.png"), 0, false),
            Some(source.to_path_buf())
        );
    }
}
