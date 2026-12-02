//! End-to-end runs of the binary on generated books. The archive and PDF tests need `bsdtar` and
//! `pdftoppm` on PATH, as the tool itself does.

use image::{ImageFormat, Rgb, RgbImage};
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

struct Out {
    ok: bool,
    stdout: String,
    stderr: String,
}

fn run(args: &[&str]) -> Out {
    let out = Command::new(env!("CARGO_BIN_EXE_cbz-tools")).args(args).output().unwrap();
    Out {
        ok: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// `run` that must succeed.
fn ok(args: &[&str]) -> Out {
    let out = run(args);
    assert!(out.ok, "{args:?} failed:\n{}{}", out.stdout, out.stderr);
    out
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cbz-tools-cli-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn s(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn encode(image: &RgbImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, format).unwrap();
    out.into_inner()
}

fn png(w: u32, h: u32, color: [u8; 3]) -> Vec<u8> {
    encode(&RgbImage::from_pixel(w, h, Rgb(color)), ImageFormat::Png)
}

fn jpeg(w: u32, h: u32) -> Vec<u8> {
    encode(&RgbImage::from_fn(w, h, |x, y| Rgb([x as u8 * 4, y as u8 * 4, 90])), ImageFormat::Jpeg)
}

fn write_zip(path: &Path, files: &[(&str, &[u8])], method: CompressionMethod) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name, data) in files {
        zip.start_file(*name, SimpleFileOptions::default().compression_method(method)).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

struct Entry {
    name: String,
    method: CompressionMethod,
    data: Vec<u8>,
}

fn entries(path: &Path) -> Vec<Entry> {
    let mut zip = ZipArchive::new(File::open(path).unwrap()).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut entry = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            Entry { name: entry.name().unwrap().into_owned(), method: entry.compression(), data }
        })
        .collect()
}

fn names(path: &Path) -> Vec<String> {
    entries(path).into_iter().map(|e| e.name).collect()
}

fn comic_info(path: &Path) -> String {
    let entry = entries(path).into_iter().find(|e| e.name == "ComicInfo.xml").expect("no ComicInfo.xml");
    String::from_utf8(entry.data).unwrap()
}

fn assert_contains(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "missing `{part}` in:\n{text}");
    }
}

const RED: [u8; 3] = [200, 30, 30];
const BLUE: [u8; 3] = [30, 30, 200];

#[test]
fn pack_folder_writes_a_stored_cbz_with_page_sizes() {
    let dir = scratch("pack-folder");
    let book = dir.join("Neon Koi 012");
    fs::create_dir(&book).unwrap();
    fs::write(book.join("10.png"), png(30, 40, RED)).unwrap();
    fs::write(book.join("2.png"), png(30, 40, BLUE)).unwrap();
    fs::write(book.join("1.jpeg"), jpeg(30, 40)).unwrap();
    fs::write(book.join(".DS_Store"), b"junk").unwrap();
    let out = dir.join("out");

    ok(&["pack", s(&book), "-o", s(&out), "--series", "Neon Koi"]);
    let cbz = out.join("Neon Koi 012.cbz");
    let all = entries(&cbz);
    assert_eq!(names(&cbz), ["ComicInfo.xml", "001.jpg", "002.png", "003.png"]);
    assert!(all.iter().all(|e| e.method == CompressionMethod::Stored));
    assert_eq!(all[2].data, png(30, 40, BLUE));
    assert_contains(
        &comic_info(&cbz),
        &["<Series>Neon Koi</Series>", "<Number>12</Number>", "<PageCount>3</PageCount>", "ImageWidth=\"30\""],
    );

    let again = ok(&["pack", s(&book), "-o", s(&out)]);
    assert_contains(&again.stderr, &["exists; skipped"]);
}

#[test]
fn pack_repacks_a_deflated_cbz_and_keeps_unknown_elements() {
    let dir = scratch("pack-cbz");
    let book = dir.join("Neon Koi 003.cbz");
    let xml = "<?xml version=\"1.0\"?><ComicInfo><Series>Neon Koi</Series><Number>3</Number>\
        <Custom>keep me</Custom></ComicInfo>";
    let page = png(20, 20, RED);
    let files: [(&str, &[u8]); 3] = [("ComicInfo.xml", xml.as_bytes()), ("p/01.png", &page), ("p/02.png", &page)];
    write_zip(&book, &files, CompressionMethod::Deflated);

    ok(&["pack", s(&book), "--overwrite", "--title", "Night Market"]);
    let all = entries(&book);
    assert_eq!(names(&book), ["ComicInfo.xml", "001.png", "002.png"]);
    assert!(all.iter().all(|e| e.method == CompressionMethod::Stored));
    assert_contains(
        &comic_info(&book),
        &["<Title>Night Market</Title>", "<Number>3</Number>", "<Custom>keep me</Custom>", "<PageCount>2</PageCount>"],
    );
}

#[test]
fn organize_builds_the_library_layout() {
    let dir = scratch("organize");
    let src = dir.join("downloads");
    let page = png(10, 10, RED);
    for chapter in ["Chapter 1", "Chapter 2"] {
        let folder = src.join("Neon Koi").join(chapter);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("1.png"), &page).unwrap();
    }
    write_zip(&src.join("Neon Koi v02 c012.5.cbz"), &[("1.png", &page)], CompressionMethod::Stored);
    // A second copy of chapter 2.
    write_zip(&src.join("Neon Koi 002.cbz"), &[("1.png", &page)], CompressionMethod::Stored);
    let lib = dir.join("library");

    let dry = ok(&["organize", s(&src), "-l", s(&lib), "--dry-run"]);
    assert_contains(&dry.stdout, &["0001.cbz", "0002.cbz", "0012.5.cbz"]);
    assert!(!lib.exists());

    let real = ok(&["organize", s(&src), "-l", s(&lib), "--language", "en"]);
    assert_contains(&real.stderr, &["also"]);
    let series = lib.join("Neon Koi");
    let mut files: Vec<String> =
        fs::read_dir(&series).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    files.sort();
    assert_eq!(files, ["0001.cbz", "0002.cbz", "0012.5.cbz", "series.json"]);
    assert_contains(
        &comic_info(&series.join("0012.5.cbz")),
        &["<Series>Neon Koi</Series>", "<Number>12.5</Number>", "<Volume>2</Volume>", "<LanguageISO>en</LanguageISO>"],
    );
    let json: serde_json::Value = serde_json::from_slice(&fs::read(series.join("series.json")).unwrap()).unwrap();
    assert_eq!(json["title"], "Neon Koi");

    let again = ok(&["organize", s(&src), "-l", s(&lib)]);
    assert_contains(&again.stderr, &["exists; skipped"]);
}

#[test]
fn tag_edits_comic_info_and_leaves_pages_alone() {
    let dir = scratch("tag");
    let book = dir.join("Neon Koi 004.cbz");
    let page = png(10, 10, BLUE);
    let xml = b"<ComicInfo><Series>Neon Koi</Series></ComicInfo>";
    write_zip(&book, &[("ComicInfo.xml", xml), ("001.png", &page)], CompressionMethod::Stored);

    ok(&["tag", s(&book), "--number", "4", "--writer", "Aoi Mori"]);
    let shown = ok(&["tag", s(&book)]);
    assert_contains(&shown.stdout, &["<Series>Neon Koi</Series>", "<Number>4</Number>", "<Writer>Aoi Mori</Writer>"]);
    assert_eq!(entries(&book)[1].data, page);

    fs::copy(&book, dir.join("Neon Koi 005.cbz")).unwrap();
    let both = run(&["tag", s(&dir), "--number", "5"]);
    assert!(!both.ok);
    assert_contains(&both.stderr, &["applies to one book"]);
    ok(&["tag", s(&dir), "--language", "ja"]);
    assert_contains(&comic_info(&dir.join("Neon Koi 005.cbz")), &["<LanguageISO>ja</LanguageISO>"]);
}

#[test]
fn series_merges_json_and_keeps_one_cover() {
    let dir = scratch("series");
    let folder = dir.join("Neon Koi");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("series.json"), r#"{"title": "Old", "links": {"home": "x"}}"#).unwrap();

    ok(&[
        "series",
        s(&folder),
        "--title",
        "Neon Koi",
        "--status",
        "Completed",
        "--direction",
        "rtl",
        "--genre",
        "Drama",
        "--genre",
        "Romance",
        "--author",
        "Aoi Mori:writer",
    ]);
    let read =
        || -> serde_json::Value { serde_json::from_slice(&fs::read(folder.join("series.json")).unwrap()).unwrap() };
    let json = read();
    assert_eq!(json["title"], "Neon Koi");
    assert_eq!(json["status"], "completed");
    assert_eq!(json["readingDirection"], "RIGHT_TO_LEFT");
    assert_eq!(json["genres"], serde_json::json!(["Drama", "Romance"]));
    assert_eq!(json["authors"][0]["role"], "writer");
    assert_eq!(json["links"]["home"], "x");

    ok(&["series", s(&folder), "--genre", ""]);
    assert!(read().get("genres").is_none());

    fs::write(folder.join("cover.jpg"), jpeg(10, 15)).unwrap();
    let cover = dir.join("new-cover.png");
    fs::write(&cover, png(10, 15, RED)).unwrap();
    ok(&["series", s(&folder), "--cover", s(&cover)]);
    assert!(folder.join("cover.png").is_file());
    assert!(!folder.join("cover.jpg").exists());
    assert_contains(&ok(&["series", s(&folder)]).stdout, &["cover: cover.png"]);

    assert!(!run(&["series", s(&folder), "--status", "paused"]).ok);
}

#[test]
fn check_passes_a_clean_library_and_reports_a_broken_one() {
    let lib = scratch("check");
    let page = png(10, 10, RED);
    let good = lib.join("Neon Koi");
    fs::create_dir(&good).unwrap();
    fs::write(good.join("series.json"), r#"{"title": "Neon Koi", "status": "ongoing"}"#).unwrap();
    for n in [1, 2] {
        let xml = format!("<ComicInfo><Number>{n}</Number></ComicInfo>");
        let files: [(&str, &[u8]); 2] = [("ComicInfo.xml", xml.as_bytes()), ("001.png", &page)];
        write_zip(&good.join(format!("000{n}.cbz")), &files, CompressionMethod::Stored);
    }
    let clean = ok(&["check", s(&lib)]);
    assert_contains(&clean.stdout, &["1 series, 2 books: 0 errors, 0 warnings"]);
    assert_contains(&ok(&["check", s(&good)]).stdout, &["1 series, 2 books"]);

    let bad = lib.join("Night Market");
    fs::create_dir(&bad).unwrap();
    fs::write(bad.join("series.json"), r#"{"title": "Night Market", "status": "paused"}"#).unwrap();
    write_zip(&bad.join("0001.cbz"), &[("001.png", &page)], CompressionMethod::Deflated);
    write_zip(&bad.join("0003.cbz"), &[("001.png", &page)], CompressionMethod::Stored);
    fs::write(bad.join("0004.cbz"), b"not a zip").unwrap();
    write_zip(&bad.join("0005.cbz"), &[("001.png", &jpeg(10, 10))], CompressionMethod::Stored);
    fs::write(bad.join("cover.jpg"), jpeg(10, 10)).unwrap();
    fs::write(bad.join("cover.png"), &page).unwrap();
    fs::write(bad.join("extra.cbr"), b"rar").unwrap();

    let broken = run(&["check", s(&lib)]);
    assert!(!broken.ok);
    assert_contains(
        &broken.stdout,
        &[
            "Night Market/0001.cbz: 1 pages are deflated",
            "Night Market/0004.cbz: cannot open as ZIP",
            "Night Market/0005.cbz: 001.png: jpg data under a .png name",
            "status `paused` reads as ongoing",
            "2 cover files",
            "Night Market/extra.cbr: tanaki reads only .cbz",
            "missing chapters 2, 4",
            "2 series, 6 books: 1 errors, 4 warnings",
        ],
    );
}

#[test]
fn webtoon_cuts_through_flat_rows() {
    let dir = scratch("webtoon");
    let strip = dir.join("Neon Koi 001");
    fs::create_dir(&strip).unwrap();
    // Dark panels on rows 20..80 of every 100, inset from the sides; the rest is white.
    let panels = |w: u32, h: u32| {
        RgbImage::from_fn(w, h, |x, y| match (20..80).contains(&(y % 100)) && x >= w / 10 && x < w - w / 10 {
            true => Rgb([20, 20, 20]),
            false => Rgb([255, 255, 255]),
        })
    };
    for n in 1..=3 {
        fs::write(strip.join(format!("{n}.png")), encode(&panels(100, 700), ImageFormat::Png)).unwrap();
    }
    // A narrower page is scaled up to the common width.
    fs::write(strip.join("4.png"), encode(&panels(50, 350), ImageFormat::Png)).unwrap();
    let out = dir.join("out");

    ok(&["webtoon", s(&strip), "-o", s(&out), "--height", "400", "--format", "png"]);
    let pages: Vec<RgbImage> = entries(&out.join("Neon Koi 001.cbz"))
        .into_iter()
        .filter(|e| e.name != "ComicInfo.xml")
        .map(|e| image::load_from_memory(&e.data).unwrap().into_rgb8())
        .collect();
    assert!(pages.len() >= 6, "{} pages", pages.len());
    assert!(pages.iter().all(|p| p.width() == 100));
    assert_eq!(pages.iter().map(|p| p.height()).sum::<u32>(), 2800);
    for page in &pages[..pages.len() - 1] {
        assert!((300..=500).contains(&page.height()), "page of {} rows", page.height());
    }
    // The tool's own test for a flat row: every pixel within 10 per channel of the first.
    for (i, page) in pages.iter().enumerate().skip(1) {
        let first = page.get_pixel(0, 0).0;
        let spread = (0..100).flat_map(|x| page.get_pixel(x, 0).0.into_iter().zip(first)).map(|(a, b)| a.abs_diff(b));
        let spread = spread.max().unwrap();
        assert!(spread <= 10, "page {i} starts on a row that varies by {spread}: a cut went through a panel");
    }
}

#[test]
fn pack_reads_tar_and_7z_archives() {
    let dir = scratch("archives");
    let pages = dir.join("pages");
    fs::create_dir(&pages).unwrap();
    fs::write(pages.join("1.png"), png(10, 10, RED)).unwrap();
    fs::write(pages.join("2.png"), png(10, 10, BLUE)).unwrap();
    fs::write(pages.join("ComicInfo.xml"), "<ComicInfo><Series>Neon Koi</Series><Number>8</Number></ComicInfo>")
        .unwrap();
    for (ext, format) in [("cbt", "ustar"), ("cb7", "7zip")] {
        let archive = dir.join(format!("Neon Koi 008.{ext}"));
        let made = Command::new("bsdtar")
            .args(["--format", format, "-cf", s(&archive), "-C", s(&pages), "."])
            .status()
            .unwrap();
        assert!(made.success());
        let out = dir.join(ext);
        ok(&["pack", s(&archive), "-o", s(&out)]);
        let cbz = out.join("Neon Koi 008.cbz");
        assert_eq!(names(&cbz), ["ComicInfo.xml", "001.png", "002.png"], "{ext}");
        assert_contains(&comic_info(&cbz), &["<Number>8</Number>"]);
    }
}

/// Three pages: a JPEG scan, raw RGB pixels under FlateDecode, and vector art only.
fn write_pdf(path: &Path, jpg: &[u8], rgb: &[u8], (rw, rh): (i64, i64)) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let image = |w: i64, h: i64| {
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => w,
            "Height" => h,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8i64,
        }
    };
    let mut dct = image(40, 60);
    dct.set("Filter", "DCTDecode");
    let dct = Stream::new(dct, jpg.to_vec());
    let mut flate = Stream::new(image(rw, rh), rgb.to_vec());
    flate.compress().unwrap();

    let mut kids = Vec::new();
    for (stream, (w, h)) in [(Some(dct), (40, 60)), (Some(flate), (rw, rh)), (None, (200i64, 300i64))] {
        let (content, resources) = match stream {
            Some(stream) => {
                let id = doc.add_object(stream);
                (format!("q {w} 0 0 {h} 0 0 cm /Im0 Do Q"), dictionary! { "XObject" => dictionary! { "Im0" => id } })
            }
            None => ("0 0 1 rg 20 20 160 260 re f".to_string(), Dictionary::new()),
        };
        let content = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0i64.into(), 0i64.into(), w.into(), h.into()],
            "Contents" => content,
            "Resources" => resources,
        });
        kids.push(Object::from(page));
    }
    let count = kids.len() as i64;
    doc.objects
        .insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.save(path).unwrap();
}

#[test]
fn pack_takes_pdf_scans_as_they_are_and_renders_the_rest() {
    let dir = scratch("pdf");
    let jpg = jpeg(40, 60);
    let rgb: Vec<u8> = (0..30 * 45).flat_map(|i: u32| [(i % 251) as u8, 0, 128]).collect();
    let pdf = dir.join("Neon Koi 009.pdf");
    write_pdf(&pdf, &jpg, &rgb, (30, 45));
    let out = dir.join("out");

    ok(&["pack", s(&pdf), "-o", s(&out), "--dpi", "72"]);
    let all = entries(&out.join("Neon Koi 009.cbz"));
    let got: Vec<&str> = all.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(got, ["ComicInfo.xml", "001.jpg", "002.png", "003.jpg"]);
    assert_eq!(all[1].data, jpg, "the JPEG scan must be copied byte for byte");
    let flat = image::load_from_memory(&all[2].data).unwrap().into_rgb8();
    assert_eq!((flat.width(), flat.height()), (30, 45));
    assert_eq!(flat.into_raw(), rgb);
    let rendered = image::load_from_memory(&all[3].data).unwrap();
    assert_eq!((rendered.width(), rendered.height()), (200, 300));
}

#[test]
fn pack_reads_epub_images_in_spine_order_with_metadata() {
    let dir = scratch("epub");
    let epub = dir.join("Neon Koi Vol. 1.epub");
    let container = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;
    let opf = r#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>Neon Koi, Vol. 1</dc:title><dc:creator>Aoi Mori</dc:creator><dc:language>en</dc:language>
  </metadata>
  <manifest>
    <item id="p1" href="text/p1.xhtml" media-type="application/xhtml+xml"/>
    <item id="p2" href="text/p2.xhtml" media-type="application/xhtml+xml"/>
    <item id="a" href="images/a%20b.png" media-type="image/png"/>
    <item id="b" href="images/b.png" media-type="image/png"/>
  </manifest>
  <spine><itemref idref="p2"/><itemref idref="p1"/></spine>
</package>"#;
    let p1 = r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><img src="../images/a%20b.png"/></body></html>"#;
    let p2 = r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><svg xmlns="http://www.w3.org/2000/svg"
        xmlns:xlink="http://www.w3.org/1999/xlink"><image xlink:href="../images/b.png"/></svg></body></html>"#;
    let (red, blue) = (png(10, 10, RED), png(12, 12, BLUE));
    let files: [(&str, &[u8]); 7] = [
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", container.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
        ("OEBPS/text/p1.xhtml", p1.as_bytes()),
        ("OEBPS/text/p2.xhtml", p2.as_bytes()),
        ("OEBPS/images/a b.png", &red),
        ("OEBPS/images/b.png", &blue),
    ];
    write_zip(&epub, &files, CompressionMethod::Deflated);
    let out = dir.join("out");

    ok(&["pack", s(&epub), "-o", s(&out)]);
    let cbz = out.join("Neon Koi Vol. 1.cbz");
    let all = entries(&cbz);
    assert_eq!(names(&cbz), ["ComicInfo.xml", "001.png", "002.png"]);
    assert_eq!(all[1].data, blue);
    assert_eq!(all[2].data, red);
    assert_contains(
        &comic_info(&cbz),
        &["<Title>Neon Koi, Vol. 1</Title>", "<Writer>Aoi Mori</Writer>", "<LanguageISO>en</LanguageISO>"],
    );
}
