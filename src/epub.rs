//! EPUB books: images in spine order, with title, creators and language from the package file.

use crate::cbz::{MAX_ENTRY, Page};
use crate::input::Book;
use crate::{Context, Result, util};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use zip::ZipArchive;

type Zip = ZipArchive<BufReader<File>>;

pub fn read(path: &Path) -> Result<Book> {
    let mut zip = ZipArchive::new(BufReader::new(File::open(path)?)).context("not an EPUB")?;
    let container = entry_text(&mut zip, "META-INF/container.xml")?;
    let opf_path = rootfile(&container).ok_or("META-INF/container.xml names no package file")?;
    let opf = Package::parse(&entry_text(&mut zip, &opf_path)?).context(&opf_path)?;

    let mut book = Book { title: opf.title, writers: opf.creators, language: opf.language, ..Book::default() };
    let mut seen = HashSet::new();
    for idref in &opf.spine {
        let Some((href, media)) = opf.manifest.get(idref) else {
            warn!("{}: spine item `{idref}` is not in the manifest", path.display());
            continue;
        };
        let item = resolve(&opf_path, href);
        if media.starts_with("image/") {
            add_page(&mut zip, &mut book.pages, &mut seen, item, path)?;
        } else if media.contains("html") {
            let html = entry_text(&mut zip, &item)?;
            for src in image_refs(&html) {
                add_page(&mut zip, &mut book.pages, &mut seen, resolve(&item, &src), path)?;
            }
        }
    }
    if book.pages.is_empty() {
        return Err("no images found (text EPUB?)".into());
    }
    Ok(book)
}

fn add_page(zip: &mut Zip, pages: &mut Vec<Page>, seen: &mut HashSet<String>, name: String, epub: &Path) -> Result<()> {
    if util::mime_from_ext(&name).is_none() || !seen.insert(name.clone()) {
        return Ok(());
    }
    match zip.by_name(&name) {
        Ok(entry) => {
            if entry.size() > MAX_ENTRY {
                return Err(format!("{name}: larger than 256 MiB").into());
            }
            let mut data = Vec::new();
            entry.take(MAX_ENTRY).read_to_end(&mut data)?;
            pages.push(Page { name, data });
        }
        Err(_) => warn!("{}: {name} is referenced but missing", epub.display()),
    }
    Ok(())
}

fn entry_text(zip: &mut Zip, name: &str) -> Result<String> {
    let entry = zip.by_name(name).context(name)?;
    let mut data = Vec::new();
    entry.take(MAX_ENTRY).read_to_end(&mut data)?;
    Ok(String::from_utf8_lossy(&data).into_owned())
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)
        .and_then(|a| a.normalized_value(quick_xml::XmlVersion::default()).ok().map(|v| v.into_owned()))
}

fn rootfile(container: &str) -> Option<String> {
    let mut reader = Reader::from_str(container);
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "rootfile" => {
                return attr(&e, "full-path");
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

#[derive(Debug, Default)]
struct Package {
    /// id -> (href, media type)
    manifest: HashMap<String, (String, String)>,
    spine: Vec<String>,
    title: Option<String>,
    creators: Vec<String>,
    language: Option<String>,
}

impl Package {
    fn parse(xml: &str) -> Result<Package> {
        let mut reader = Reader::from_str(xml);
        let mut pkg = Package::default();
        loop {
            let event = reader.read_event()?;
            let (Event::Start(e) | Event::Empty(e)) = &event else {
                if matches!(event, Event::Eof) {
                    break;
                }
                continue;
            };
            match e.local_name().as_ref() {
                "item" => {
                    if let (Some(id), Some(href)) = (attr(e, "id"), attr(e, "href")) {
                        pkg.manifest.insert(id, (href, attr(e, "media-type").unwrap_or_default()));
                    }
                }
                "itemref" => pkg.spine.extend(attr(e, "idref")),
                name @ ("title" | "creator" | "language") if matches!(event, Event::Start(_)) => {
                    let raw = reader.read_text(e.name())?;
                    let text = quick_xml::escape::unescape(&raw)?.trim().to_string();
                    match name {
                        _ if text.is_empty() => {}
                        "title" => pkg.title = pkg.title.or(Some(text)),
                        "creator" => pkg.creators.push(text),
                        _ => pkg.language = pkg.language.or(Some(text)),
                    }
                }
                _ => {}
            }
        }
        Ok(pkg)
    }
}

/// `img@src` and SVG `image@href` values in document order.
fn image_refs(html: &str) -> Vec<String> {
    let mut reader = Reader::from_str(html);
    reader.config_mut().check_end_names = false;
    let mut refs = Vec::new();
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                "img" => refs.extend(attr(&e, "src")),
                "image" => refs.extend(attr(&e, "href")),
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    refs
}

/// Resolves `href` against the folder of `base`, decoding `%XX` and dropping `#` and `?` parts.
fn resolve(base: &str, href: &str) -> String {
    let href = href.split(['#', '?']).next().unwrap_or_default();
    let href = percent_decode(href);
    let mut parts: Vec<&str> = match href.starts_with('/') {
        true => Vec::new(),
        false => base.split('/').collect(),
    };
    parts.pop();
    for part in href.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
        match (bytes[i], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_handles_relative_and_encoded_paths() {
        assert_eq!(resolve("OEBPS/content.opf", "Text/p1.xhtml"), "OEBPS/Text/p1.xhtml");
        assert_eq!(resolve("OEBPS/Text/p1.xhtml", "../Images/Neon%20Koi%2001.jpg#x"), "OEBPS/Images/Neon Koi 01.jpg");
        assert_eq!(resolve("content.opf", "./img/a.png"), "img/a.png");
        assert_eq!(resolve("a/b.xhtml", "/root.png"), "root.png");
    }

    #[test]
    fn package_reads_manifest_spine_and_metadata() {
        let opf = r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf"><metadata
            xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Neon Koi &amp; Friends</dc:title>
            <dc:creator>Aoi Mori</dc:creator><dc:language>ja</dc:language></metadata><manifest>
            <item id="p1" href="p1.xhtml" media-type="application/xhtml+xml"/>
            <item id="c" href="cover.jpg" media-type="image/jpeg"/></manifest>
            <spine><itemref idref="c"/><itemref idref="p1"/></spine></package>"#;
        let pkg = Package::parse(opf).unwrap();
        assert_eq!(pkg.title.as_deref(), Some("Neon Koi & Friends"));
        assert_eq!(pkg.creators, ["Aoi Mori"]);
        assert_eq!(pkg.language.as_deref(), Some("ja"));
        assert_eq!(pkg.spine, ["c", "p1"]);
        assert_eq!(pkg.manifest["p1"].0, "p1.xhtml");
    }

    #[test]
    fn image_refs_reads_img_and_svg_image() {
        let html =
            r#"<html><body><p>&nbsp;<br></p><img src="a.jpg"/><svg><image xlink:href="b.png"/></svg></body></html>"#;
        assert_eq!(image_refs(html), ["a.jpg", "b.png"]);
    }
}
