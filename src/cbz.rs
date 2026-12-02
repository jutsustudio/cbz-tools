//! Reading and writing CBZ archives.

use crate::{Result, util};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// One page image of a book.
#[derive(Debug, Clone)]
pub struct Page {
    pub name: String,
    pub data: Vec<u8>,
}

pub const MAX_ENTRY: u64 = 256 << 20;

/// Entries tanaki skips: hidden paths and macOS resource forks.
pub fn skipped(name: &str) -> bool {
    name.split('/').any(|c| c.starts_with('.') || c == "__MACOSX")
}

fn stored() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
}

fn open(path: &Path) -> Result<ZipArchive<BufReader<File>>> {
    Ok(ZipArchive::new(BufReader::new(File::open(path)?))?)
}

fn read_entry(entry: impl Read, size: u64, name: &str) -> Result<Vec<u8>> {
    if size > MAX_ENTRY {
        return Err(format!("{name}: larger than 256 MiB").into());
    }
    let mut data = Vec::with_capacity(size as usize);
    entry.take(MAX_ENTRY + 1).read_to_end(&mut data)?;
    Ok(data)
}

/// Pages in natural order and the root ComicInfo.xml.
pub fn read(path: &Path) -> Result<(Vec<Page>, Option<String>)> {
    let mut zip = open(path)?;
    let (mut pages, mut comic_info) = (Vec::new(), None);
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let name = entry.name()?.into_owned();
        let is_info = name.eq_ignore_ascii_case("ComicInfo.xml");
        if entry.is_dir() || skipped(&name) || !is_info && util::mime_from_ext(&name).is_none() {
            continue;
        }
        let size = entry.size();
        let data = read_entry(entry, size, &name)?;
        if is_info {
            comic_info = Some(String::from_utf8_lossy(&data).into_owned());
        } else {
            pages.push(Page { name, data });
        }
    }
    pages.sort_by(|a, b| util::natural_cmp(&a.name, &b.name));
    Ok((pages, comic_info))
}

/// Only the root ComicInfo.xml, without reading pages.
pub fn read_comic_info(path: &Path) -> Result<Option<String>> {
    let mut zip = open(path)?;
    for i in 0..zip.len() {
        if zip.by_index_raw(i)?.name()?.eq_ignore_ascii_case("ComicInfo.xml") {
            let entry = zip.by_index(i)?;
            let size = entry.size();
            let data = read_entry(entry, size, "ComicInfo.xml")?;
            return Ok(Some(String::from_utf8_lossy(&data).into_owned()));
        }
    }
    Ok(None)
}

/// Writes ComicInfo.xml first and the pages as `001.jpg`, ..., all stored, so tanaki can serve
/// pages straight from the file.
pub fn write(path: &Path, xml: &str, pages: &[Page]) -> Result<()> {
    let digits = pages.len().to_string().len().max(3);
    util::atomic_write(path, |file| {
        let mut zip = ZipWriter::new(BufWriter::new(file));
        zip.start_file("ComicInfo.xml", stored())?;
        zip.write_all(xml.as_bytes())?;
        for (i, page) in pages.iter().enumerate() {
            let ext = util::sniff(&page.data)
                .or_else(|| page.name.rsplit_once('.').map(|(_, e)| e))
                .unwrap_or("jpg")
                .to_lowercase();
            zip.start_file(format!("{:0digits$}.{ext}", i + 1), stored())?;
            zip.write_all(&page.data)?;
        }
        zip.finish()?.flush()?;
        Ok(())
    })
}

/// Swaps ComicInfo.xml and copies every other entry byte for byte.
pub fn replace_comic_info(path: &Path, xml: &str) -> Result<()> {
    let mut src = open(path)?;
    util::atomic_write(path, |file| {
        let mut zip = ZipWriter::new(BufWriter::new(file));
        zip.start_file("ComicInfo.xml", stored())?;
        zip.write_all(xml.as_bytes())?;
        for i in 0..src.len() {
            let entry = src.by_index_raw(i)?;
            if !entry.name()?.eq_ignore_ascii_case("ComicInfo.xml") {
                zip.raw_copy_file(entry)?;
            }
        }
        zip.finish()?.flush()?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("cbz-tools-cbz-{}-{name}.cbz", std::process::id()))
    }

    #[test]
    fn write_then_read_round_trips() {
        let path = temp("round");
        let pages = vec![
            Page { name: "b.png".into(), data: b"\x89PNG\r\n\x1a\nxx".to_vec() },
            Page { name: "a.jpeg".into(), data: b"\xFF\xD8\xFFxx".to_vec() },
        ];
        write(&path, "<ComicInfo/>", &pages).unwrap();
        let mut zip = open(&path).unwrap();
        let names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
        assert_eq!(names, ["ComicInfo.xml", "001.png", "002.jpg"]);
        assert_eq!(zip.by_index(1).unwrap().compression(), CompressionMethod::Stored);
        let (read_pages, info) = read(&path).unwrap();
        assert_eq!(info.as_deref(), Some("<ComicInfo/>"));
        assert_eq!(read_pages[0].data, pages[0].data);

        replace_comic_info(&path, "<ComicInfo><Number>2</Number></ComicInfo>").unwrap();
        assert_eq!(read_comic_info(&path).unwrap().as_deref(), Some("<ComicInfo><Number>2</Number></ComicInfo>"));
        assert_eq!(read(&path).unwrap().0.len(), 2);
        std::fs::remove_file(path).unwrap();
    }
}
