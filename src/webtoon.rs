//! `webtoon`: re-cuts a long-strip book into pages of even height. Cuts go through rows of one
//! flat color where there is one nearby, so panels and speech bubbles stay whole.

use crate::cbz::Page;
use crate::{Result, pack};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{ImageFormat, RgbImage};
use std::collections::HashMap;
use std::io::Cursor;

#[derive(clap::Args, Debug)]
// Flattening pack::Args brings a group also named `Args`; clap needs the ids to differ.
#[group(id = "WebtoonArgs")]
pub struct Args {
    /// Page height in pixels; defaults to twice the strip width
    #[arg(long)]
    pub height: Option<u32>,
    /// Page image format
    #[arg(long, value_enum, default_value_t = Format::Jpg)]
    pub format: Format,
    /// JPEG quality
    #[arg(long, default_value_t = 90, value_parser = clap::value_parser!(u8).range(1..=100))]
    pub quality: u8,
    // Last, so the options above are not listed under the ComicInfo heading it brings.
    #[command(flatten)]
    pub pack: pack::Args,
}

#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq)]
pub enum Format {
    Jpg,
    Png,
}

pub fn run(args: Args) -> Result<()> {
    let Args { pack, height, format, quality } = args;
    pack::convert(pack, &|pages| restitch(pages, height, format, quality))
}

fn restitch(pages: Vec<Page>, height: Option<u32>, format: Format, quality: u8) -> Result<Vec<Page>> {
    let mut widths: HashMap<u32, usize> = HashMap::new();
    for page in &pages {
        if let Ok(size) = imagesize::blob_size(&page.data) {
            *widths.entry(size.width as u32).or_default() += 1;
        }
    }
    // The most common width; a tie goes to the wider one so less is scaled up.
    let width = widths.into_iter().max_by_key(|&(w, n)| (n, w)).map(|(w, _)| w).ok_or("no readable images")?;
    let mut strip = Strip::new(width, height.unwrap_or(width.saturating_mul(2)).max(1));
    let mut pieces = Vec::new();
    for page in pages {
        let image = image::load_from_memory(&page.data).map_err(|e| format!("{}: {e}", page.name))?.into_rgb8();
        let image = match image.width() == width {
            true => image,
            false => {
                let scaled = (u64::from(image.height()) * u64::from(width) / u64::from(image.width())).max(1);
                imageops::resize(&image, width, scaled as u32, FilterType::Lanczos3)
            }
        };
        strip.push(image.as_raw(), &mut pieces);
    }
    strip.finish(&mut pieces);
    pieces.into_iter().enumerate().map(|(i, rows)| encode(rows, width, i + 1, format, quality)).collect()
}

/// RGB rows waiting to be cut into pieces of about `height` rows.
struct Strip {
    row_bytes: usize,
    height: usize,
    rows: Vec<u8>,
    /// The last piece cut, held back so a short tail can join it.
    pending: Option<Vec<u8>>,
}

impl Strip {
    fn new(width: u32, height: u32) -> Strip {
        Strip { row_bytes: width as usize * 3, height: height as usize, rows: Vec::new(), pending: None }
    }

    fn push(&mut self, rows: &[u8], out: &mut Vec<Vec<u8>>) {
        self.rows.extend_from_slice(rows);
        while self.rows.len() / self.row_bytes > self.height + self.height / 4 {
            let cut = cut_at(&self.rows, self.row_bytes, self.height);
            let rest = self.rows.split_off(cut * self.row_bytes);
            let piece = std::mem::replace(&mut self.rows, rest);
            out.extend(self.pending.replace(piece));
        }
    }

    fn finish(mut self, out: &mut Vec<Vec<u8>>) {
        let tail = std::mem::take(&mut self.rows);
        match self.pending.take() {
            Some(mut last) if tail.len() / self.row_bytes < self.height / 4 => {
                last.extend(tail);
                out.push(last);
            }
            last => {
                out.extend(last);
                if !tail.is_empty() {
                    out.push(tail);
                }
            }
        }
    }
}

/// The row nearest `height` whose pixels all match its first pixel within 10 per channel, or
/// `height` when none is within a quarter of it. `rows` must hold more than 1.25 × `height` rows.
fn cut_at(rows: &[u8], row_bytes: usize, height: usize) -> usize {
    let flat = |y: usize| {
        let row = &rows[y * row_bytes..(y + 1) * row_bytes];
        row.as_chunks::<3>().0.iter().all(|px| px.iter().zip(&row[..3]).all(|(a, b)| a.abs_diff(*b) <= 10))
    };
    (0..=height / 4).flat_map(|d| [height - d, height + d]).find(|&y| flat(y)).unwrap_or(height)
}

fn encode(rows: Vec<u8>, width: u32, n: usize, format: Format, quality: u8) -> Result<Page> {
    let height = (rows.len() / (width as usize * 3)) as u32;
    let image = RgbImage::from_raw(width, height, rows).ok_or("pixel buffer does not match the page size")?;
    let mut data = Vec::new();
    let ext = match format {
        Format::Jpg => {
            image.write_with_encoder(JpegEncoder::new_with_quality(&mut data, quality))?;
            "jpg"
        }
        Format::Png => {
            image.write_to(&mut Cursor::new(&mut data), ImageFormat::Png)?;
            "png"
        }
    };
    Ok(Page { name: format!("{n}.{ext}"), data })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two-pixel-wide rows: a flat row is two equal pixels, a busy one black then white.
    fn rows(flat: &[bool]) -> Vec<u8> {
        flat.iter().flat_map(|f| if *f { [0; 6] } else { [0, 0, 0, 255, 255, 255] }).collect()
    }

    fn heights(pieces: &[Vec<u8>]) -> Vec<usize> {
        pieces.iter().map(|p| p.len() / 6).collect()
    }

    #[test]
    fn cut_prefers_the_nearest_flat_row() {
        let mut flat = [false; 30];
        assert_eq!(cut_at(&rows(&flat), 6, 8), 8);
        flat[9] = true;
        assert_eq!(cut_at(&rows(&flat), 6, 8), 9);
        flat[7] = true;
        assert_eq!(cut_at(&rows(&flat), 6, 8), 7);
    }

    #[test]
    fn strip_keeps_every_row() {
        let mut out = Vec::new();
        let mut strip = Strip::new(2, 8);
        strip.push(&rows(&[false; 12]), &mut out);
        strip.push(&rows(&[false; 9]), &mut out);
        strip.finish(&mut out);
        assert_eq!(heights(&out), [8, 8, 5]);
    }

    #[test]
    fn short_tail_joins_the_last_piece() {
        let mut flat = [false; 11];
        flat[10] = true;
        let mut out = Vec::new();
        let mut strip = Strip::new(2, 8);
        strip.push(&rows(&flat), &mut out);
        strip.finish(&mut out);
        assert_eq!(heights(&out), [11]);
    }
}
