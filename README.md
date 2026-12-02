<p align="center">
  <img src="docs/hero.png" alt="cbz-tools: CBR, CB7, PDF, EPUB and image folders in, a clean CBZ library out" width="100%">
</p>

<p align="center">
  <a href="https://github.com/jutsustudio/cbz-tools/actions/workflows/ci.yml"><img src="https://github.com/jutsustudio/cbz-tools/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/Rust-2024-141414?logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/In-CBR%20%C2%B7%20CB7%20%C2%B7%20PDF%20%C2%B7%20EPUB-141414" alt="In: CBR, CB7, PDF, EPUB">
  <img src="https://img.shields.io/badge/Out-CBZ%20%2B%20ComicInfo-141414" alt="Out: CBZ and ComicInfo">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-E0402B" alt="MIT"></a>
</p>

<p align="center">
  <a href="https://mangaki.app/cbz-tools/">Website</a> ·
  <a href="#install">Install</a> ·
  <a href="#commands">Commands</a> ·
  <a href="#formats">Formats</a> ·
  <a href="#library-layout">Library layout</a> ·
  <a href="https://mangaki.app/">Mangaki app</a>
</p>

---

A comics server is only as good as the files it is given. Scans arrive as folders of
images, CBR and CB7 archives, PDFs and EPUBs. Chapters can be numbered three different
ways in one series, and deflated archives cost CPU on every page view.

cbz-tools is one command-line binary that fixes this before the server sees it:

- converts every common format to CBZ;
- writes ComicInfo.xml with page sizes;
- files books into `<Series>/0001.cbz`;
- edits `series.json` and covers;
- checks a library the way tanaki will read it.

It works only on files already on your disk. It does not download anything.

## Highlights

- **Any format in, one format out.** Image folders, ZIP/CBZ, RAR/CBR, 7z/CB7, tar/CBT, PDF
  and EPUB become a stored (uncompressed) CBZ with pages named `001.jpg`, `002.png`, …
- **No needless re-encoding.** Pages are copied byte for byte. Two cases are different:
  - A PDF page that is a single JPEG scan is extracted as that JPEG.
  - A PDF page that is a single raw bitmap becomes a lossless PNG.
  - Only vector pages, or pages built from several images, are rendered.
- **Metadata that survives.** ComicInfo.xml is edited in place:
  - Elements cbz-tools does not set are kept as they were.
  - New elements go in schema order.
  - `<Pages>` gets every page's width and height, so readers lay out pages before
    loading them.
- **Names read the way people write them.** For example, `Neon Koi v02 c012.5 [Group].cbr`,
  `Chapter 7` inside a `Neon Koi` folder, and `Neon Koi - 003.pdf` each give a series, a
  chapter and a volume.
- **Safe to re-run.**
  - Sources are never changed or deleted.
  - Existing outputs are skipped unless you pass `--overwrite`.
  - Every file is written to `.part` first and then renamed, so a server never reads a
    half-written book.
- **Webtoon re-cutting.** Long strips are cut into pages of even height through flat rows,
  so panels and speech bubbles stay whole.

## Install

With a Rust toolchain:

```bash
cargo install --git https://github.com/jutsustudio/cbz-tools
```

Or build from a checkout:

```bash
cargo build --release
```

The binary is then at `target/release/cbz-tools`.

Two external tools are used when present:

| Tool | Needed for | macOS | Debian / Ubuntu |
|---|---|---|---|
| `bsdtar` (libarchive) | CBR, CB7, CBT, RAR, 7z, tar | built in | `apt install libarchive-tools` |
| `pdftoppm` (Poppler) | PDF pages that have to be rendered | `brew install poppler` | `apt install poppler-utils` |

Image folders, CBZ, EPUB and PDFs made of plain scans need neither.

## Commands

### `pack`: convert to CBZ

```bash
cbz-tools pack "Neon Koi 012.cbr"                       # writes "Neon Koi 012.cbz" next to it
cbz-tools pack downloads/ -o converted/                  # every book found under downloads/
cbz-tools pack "Chapter 7/" -o "Neon Koi 007.cbz" --series "Neon Koi" --number 7
cbz-tools pack "Neon Koi 003.cbz" --overwrite            # repack a deflated CBZ as stored
```

A folder that holds images and no subfolders is one book. Any other folder is searched for
books. The book's own ComicInfo.xml is kept, and the ComicInfo flags change single
elements:

- `--series`, `--number`, `--volume`, `--title`, `--summary`
- `--language`, `--writer`, `--penciller`, `--translator`
- `--web`, `--date`, `--manga`

An empty value removes an element. EPUB title, author and language fill in what is
missing, and a chapter number is read from the file name when ComicInfo has none.

### `organize`: build the library

```bash
cbz-tools organize downloads/ -l /srv/manga --dry-run    # print the plan
cbz-tools organize downloads/ -l /srv/manga --language en
```

Each book is converted and copied to `<library>/<Series>/<number>.cbz`, for example
`Neon Koi/0012.5.cbz`. A `series.json` with the title is created when missing.

The series comes from the first of these that has one:

1. `--series`
2. ComicInfo
3. the file name
4. the parent folder

The chapter number comes from ComicInfo, then from the name. When two inputs give the same
chapter, the first one is kept and the others are reported.

### `tag`: read or edit ComicInfo.xml

```bash
cbz-tools tag "Neon Koi/0004.cbz"                        # print ComicInfo.xml
cbz-tools tag "Neon Koi/0004.cbz" --number 4 --writer "Aoi Mori"
cbz-tools tag "Neon Koi/" --language ja                  # every book in the folder
```

Only ComicInfo.xml is rewritten; the pages are copied byte for byte. Flags that only make
sense for one book, `--number` and `--title`, refuse to touch several.

### `series`: edit series.json and the cover

```bash
cbz-tools series "/srv/manga/Neon Koi"                   # show series.json and the cover
cbz-tools series "/srv/manga/Neon Koi" --status completed --direction rtl \
  --author "Aoi Mori:writer" --genre Drama --genre Romance --cover cover.png
```

The flags cover every field tanaki reads:

- `--title`, `--alt-title`, `--summary`
- `--status`, `--type`, `--direction`
- `--age-rating`, `--year`, `--publisher`, `--language`
- `--author`, `--genre`, `--tag`
- `--cover`

Values are checked against what tanaki accepts. Keys you set by hand, including ones
cbz-tools does not know, are kept. `--cover` removes any other `cover.*` file, because
tanaki picks one at random when there are several. An empty value (`""`) removes a key.

### `check`: find problems before the server does

```bash
cbz-tools check /srv/manga
```

```
note: Night Market/extra.cbr: tanaki reads only .cbz; convert it with `cbz-tools pack`
warning: Night Market/series.json: status `paused` reads as ongoing
warning: Night Market: 2 cover files (cover.jpg, cover.png); tanaki picks one at random, keep one
warning: Night Market/0001.cbz: 1 pages are deflated, so tanaki inflates them on every read; repack with `cbz-tools pack --overwrite`
error: Night Market/0004.cbz: cannot open as ZIP: invalid Zip archive: Could not find EOCD
warning: Night Market/0005.cbz: 001.png: jpg data under a .png name, served with the wrong type
note: Night Market: missing chapters 2, 4
2 series, 6 books: 1 errors, 4 warnings
```

It reports:

- archives tanaki cannot open, and encrypted or unsupported pages;
- deflated pages;
- image data that does not match its extension;
- `<Pages>` sizes that are wrong;
- duplicate and missing chapters;
- values in `series.json` that tanaki ignores;
- extra cover files;
- books in formats tanaki does not read.

The exit code is non-zero when there are errors.

### `webtoon`: re-cut long strips

```bash
cbz-tools webtoon "Night Market 001/" --height 2000
```

All pages are scaled to the most common width and joined. The joined strip is cut into
pages about `--height` pixels tall (twice the width by default). Each cut goes on the
nearest row of one flat color, if there is one within a quarter of the height. Output is
JPEG (`--quality`, default 90) or PNG (`--format png`).

## Formats

| Input | How it is read |
|---|---|
| Folder of images | JPEG, PNG, WebP, GIF, AVIF, JPEG XL in natural order (`2.png` before `10.png`); a `ComicInfo.xml` at the top is kept |
| CBZ / ZIP | Directly; subfolders are flattened in natural order |
| CBR / RAR, CB7 / 7z, CBT / tar | Extracted with `bsdtar` |
| PDF | Single-image pages are taken as they are; other pages are rendered with `pdftoppm` at `--dpi` (default 200) |
| EPUB | Images in spine order, from image items and `<img>` / SVG `<image>` in pages; title, author and language go to ComicInfo |

Hidden files and `__MACOSX` folders are skipped everywhere.

## Library layout

`organize` writes the layout tanaki scans, which Komga and Kavita read as well:

```
/srv/manga/
  Neon Koi/
    series.json        {"title": "Neon Koi", "status": "ongoing", ...}
    cover.jpg
    0001.cbz
    0002.cbz
    0012.5.cbz
  Night Market/
    ...
```

See tanaki's [Library layout](https://github.com/jutsustudio/tanaki#library-layout) for
every `series.json` field.

## Contributing

Bug reports and pull requests are welcome. cbz-tools prepares files that are already on
disk. Downloading, scraping or anything tied to a particular website is out of scope.

Before you send a pull request, run:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

`tests/cli.rs` runs the binary on books it generates: folders, CBZ, CBT, CB7, PDF and EPUB.
It needs `bsdtar` and `pdftoppm` on `PATH`.

## Related

- [tanaki](https://github.com/jutsustudio/tanaki): the small Komga-compatible server these
  libraries are made for.
- [Mangaki](https://mangaki.app/): the iOS reader that tanaki serves
  ([source](https://github.com/jutsustudio/mangaki)).
- [manga-translate](https://github.com/jutsustudio/manga-translate): translates manga pages.
- [chapter-tracker](https://github.com/jutsustudio/chapter-tracker): your own reading list for
  manga, manhwa, manhua and novels on Cloudflare's free plan.

## License

MIT. See [LICENSE](LICENSE).
