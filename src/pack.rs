//! `pack`: any supported book into a CBZ tanaki reads directly.

use crate::cbz::{self, Page};
use crate::comicinfo::Doc;
use crate::fields::Fields;
use crate::input::{self, Book};
use crate::{Context, Result, util};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Image folders, CBZ/ZIP, CBR/RAR, CB7/7z, CBT/tar, PDF or EPUB files, or folders holding them
    #[arg(required = true)]
    pub inputs: Vec<PathBuf>,
    /// Output .cbz file (one book only) or folder; defaults to next to each book
    #[arg(short, long)]
    pub output: Option<PathBuf>,
    /// Replace output files that already exist
    #[arg(long)]
    pub overwrite: bool,
    /// Resolution for PDF pages that have to be rendered
    #[arg(long, default_value_t = 200)]
    pub dpi: u32,
    #[command(flatten)]
    pub fields: Fields,
}

pub fn run(args: Args) -> Result<()> {
    convert(args, &|pages| Ok(pages))
}

/// Converts every book, passing its pages through `transform` before writing.
pub fn convert(args: Args, transform: &dyn Fn(Vec<Page>) -> Result<Vec<Page>>) -> Result<()> {
    let books = input::find_all(&args.inputs)?;
    if books.len() > 1
        && let Some(flag) = args.fields.per_book()
    {
        return Err(format!("{flag} applies to one book, but {} were found", books.len()).into());
    }
    let single_file = args.output.as_deref().is_some_and(|o| util::ext(o) == "cbz");
    if single_file && books.len() > 1 {
        return Err(format!("-o names one file, but {} books were found; pass a folder", books.len()).into());
    }
    if let Some(dir) = args.output.as_deref().filter(|_| !single_file) {
        fs::create_dir_all(dir).context(dir.display())?;
    }

    let mut failed = 0;
    for book in &books {
        let output = match &args.output {
            Some(file) if single_file => file.clone(),
            Some(dir) => dir.join(format!("{}.cbz", util::stem(book))),
            None => book.with_extension("cbz"),
        };
        if output.exists() && !args.overwrite {
            warn!("{} exists; skipped (pass --overwrite to replace it)", output.display());
            continue;
        }
        let result = input::open(book, args.dpi).and_then(|b| {
            let doc = book_doc(&b, book, &args.fields);
            let pages = transform(b.pages)?;
            write(&output, doc, &pages)
        });
        match result {
            Ok(pages) => println!("{} -> {} ({pages} pages)", book.display(), output.display()),
            Err(e) => {
                eprintln!("error: {}: {e}", book.display());
                failed += 1;
            }
        }
    }
    crate::finish(failed, books.len())
}

/// The book's own ComicInfo, then EPUB metadata, then flags, then a number read from the name.
pub fn book_doc(book: &Book, path: &Path, fields: &Fields) -> Doc {
    let mut doc = Doc::load(book.comic_info.as_deref(), path);
    doc.fill("Title", book.title.as_deref());
    doc.fill("Writer", (!book.writers.is_empty()).then(|| book.writers.join(", ")).as_deref());
    doc.fill("LanguageISO", book.language.as_deref());
    fields.apply(&mut doc);
    let stem = util::stem(path);
    let name = doc.get("Series").and_then(|s| util::strip_series(&stem, &s).map(str::to_string)).unwrap_or(stem);
    let parts = util::parse_name(&name);
    doc.fill("Number", parts.number.map(util::number_string).as_deref());
    doc.fill("Volume", parts.volume.filter(|v| v.fract() == 0.0).map(util::number_string).as_deref());
    doc
}

/// Adds page sizes to the ComicInfo and writes the CBZ; returns the page count.
pub fn write(output: &Path, mut doc: Doc, pages: &[Page]) -> Result<usize> {
    if pages.is_empty() {
        return Err("no images".into());
    }
    let dims: Vec<_> =
        pages.iter().map(|p| imagesize::blob_size(&p.data).ok().map(|s| (s.width as u32, s.height as u32))).collect();
    doc.set_pages(&dims);
    cbz::write(output, &doc.to_xml(), pages)?;
    Ok(pages.len())
}
