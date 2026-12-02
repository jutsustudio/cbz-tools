//! PDF pages: the embedded scan when a page is exactly one image, a pdftoppm render otherwise.

use crate::cbz::Page;
use crate::input::{self, TempDir};
use crate::{Context, Result, util};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::ffi::OsStr;
use std::path::Path;

pub fn read(path: &Path, dpi: u32) -> Result<Vec<Page>> {
    let doc = Document::load(path).context("cannot read PDF")?;
    let mut tmp = None;
    let mut pages = Vec::new();
    for (n, id) in doc.get_pages() {
        let (data, ext) = match embedded(&doc, id) {
            Some(found) => found,
            None => (render(path, n, dpi, &mut tmp)?, "jpg"),
        };
        pages.push(Page { name: format!("{n}.{ext}"), data });
    }
    Ok(pages)
}

/// The page's only image, unchanged for JPEG and as PNG for raw pixels, when nothing else shapes
/// how the page looks: no rotation, no masks, and the image fills the page.
fn embedded(doc: &Document, page: ObjectId) -> Option<(Vec<u8>, &'static str)> {
    let images = doc.get_page_images(page).ok()?;
    let [image] = images.as_slice() else { return None };
    let rotate = inherited(doc, page, b"Rotate").and_then(|r| r.as_i64().ok()).unwrap_or(0);
    let (pw, ph) = page_size(doc, page)?;
    let (w, h) = (image.width, image.height);
    if rotate.rem_euclid(360) != 0 || w <= 0 || h <= 0 || pw <= 0.0 || ph <= 0.0 {
        return None;
    }
    let ratio = (w as f32 / h as f32) / (pw / ph);
    let dict = image.origin_dict;
    if !(0.95..=1.05).contains(&ratio) || [b"SMask".as_slice(), b"Mask", b"Decode"].iter().any(|k| dict.has(k)) {
        return None;
    }
    let channels = components(doc, dict)?;
    let filters = image.filters.clone().unwrap_or_default();
    match filters.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["DCTDecode"] => (util::sniff(image.content) == Some("jpg")).then(|| (image.content.to_vec(), "jpg")),
        [] | ["FlateDecode"] if image.bits_per_component == Some(8) => {
            let stream = doc.get_object(image.id).ok()?.as_stream().ok()?;
            let expected = w as usize * h as usize * channels as usize;
            let pixels = stream.decompressed_content_with_limit(expected + 1).ok()?;
            if pixels.len() != expected {
                return None;
            }
            let (w, h) = (w as u32, h as u32);
            let image = match channels {
                1 => image::DynamicImage::ImageLuma8(image::GrayImage::from_raw(w, h, pixels)?),
                _ => image::DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, pixels)?),
            };
            let mut png = std::io::Cursor::new(Vec::new());
            image.write_to(&mut png, image::ImageFormat::Png).ok()?;
            Some((png.into_inner(), "png"))
        }
        _ => None,
    }
}

/// 1 for gray, 3 for RGB; None for CMYK, indexed and the rest, which go through rendering.
fn components(doc: &Document, dict: &Dictionary) -> Option<u8> {
    let space = dict.get_deref(b"ColorSpace", doc).ok()?;
    let n = match space {
        Object::Name(name) => match name.as_slice() {
            b"DeviceGray" | b"CalGray" => 1,
            b"DeviceRGB" | b"CalRGB" => 3,
            _ => return None,
        },
        Object::Array(items) => match items.first()?.as_name().ok()? {
            b"CalGray" => 1,
            b"CalRGB" => 3,
            b"ICCBased" => {
                let (_, profile) = doc.dereference(items.get(1)?).ok()?;
                profile.as_stream().ok()?.dict.get(b"N").ok()?.as_i64().ok()?
            }
            _ => return None,
        },
        _ => return None,
    };
    matches!(n, 1 | 3).then_some(n as u8)
}

/// A page attribute, looked up through parent page-tree nodes as PDF inheritance works.
fn inherited<'a>(doc: &'a Document, mut id: ObjectId, key: &[u8]) -> Option<&'a Object> {
    for _ in 0..32 {
        let dict = doc.get_dictionary(id).ok()?;
        if let Ok(value) = dict.get_deref(key, doc) {
            return Some(value);
        }
        id = dict.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

fn page_size(doc: &Document, page: ObjectId) -> Option<(f32, f32)> {
    let rect = inherited(doc, page, b"CropBox").or_else(|| inherited(doc, page, b"MediaBox"))?.as_array().ok()?;
    let n: Vec<f32> = rect.iter().filter_map(|v| v.as_float().ok()).collect();
    let [x0, y0, x1, y1] = n.as_slice() else { return None };
    Some(((x1 - x0).abs(), (y1 - y0).abs()))
}

fn render(path: &Path, page: u32, dpi: u32, tmp: &mut Option<TempDir>) -> Result<Vec<u8>> {
    if tmp.is_none() {
        *tmp = Some(TempDir::new()?);
    }
    let dir = tmp.as_ref().unwrap().path();
    let (pdf, prefix) = (std::path::absolute(path)?, dir.join(format!("p{page}")));
    let (page, dpi) = (page.to_string(), dpi.to_string());
    let args: [&OsStr; 13] = [
        "-f".as_ref(),
        page.as_ref(),
        "-l".as_ref(),
        page.as_ref(),
        "-r".as_ref(),
        dpi.as_ref(),
        "-jpeg".as_ref(),
        "-jpegopt".as_ref(),
        "quality=90".as_ref(),
        "-singlefile".as_ref(),
        "-q".as_ref(),
        pdf.as_os_str(),
        prefix.as_os_str(),
    ];
    input::run("pdftoppm", args, "install poppler (brew install poppler / apt install poppler-utils)")?;
    let out = prefix.with_extension("jpg");
    let data = std::fs::read(&out).context(format!("page {page}"))?;
    let _ = std::fs::remove_file(out);
    Ok(data)
}
