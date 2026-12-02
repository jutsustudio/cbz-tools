//! ComicInfo.xml editing that keeps every element it does not touch.

use quick_xml::Reader;
use quick_xml::events::Event;
use std::fmt::Write;
use std::path::Path;

/// Element order of the ComicInfo 2.1 schema; readers that validate expect it.
const ORDER: [&str; 44] = [
    "Title",
    "Series",
    "Number",
    "Count",
    "Volume",
    "AlternateSeries",
    "AlternateNumber",
    "AlternateCount",
    "Summary",
    "Notes",
    "Year",
    "Month",
    "Day",
    "Writer",
    "Penciller",
    "Inker",
    "Colorist",
    "Letterer",
    "CoverArtist",
    "Editor",
    "Translator",
    "Publisher",
    "Imprint",
    "Genre",
    "Tags",
    "Web",
    "PageCount",
    "LanguageISO",
    "Format",
    "BlackAndWhite",
    "Manga",
    "Characters",
    "Teams",
    "Locations",
    "ScanInformation",
    "StoryArc",
    "StoryArcNumber",
    "SeriesGroup",
    "AgeRating",
    "Pages",
    "CommunityRating",
    "MainCharacterOrTeam",
    "Review",
    "GTIN",
];

/// The children of `<ComicInfo>` as (name, raw XML) in document order.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Doc {
    children: Vec<(String, String)>,
}

impl Doc {
    /// None when the XML is broken or its root is not `<ComicInfo>`.
    pub fn parse(xml: &str) -> Option<Doc> {
        let xml = xml.trim_start_matches('\u{feff}');
        let mut reader = Reader::from_str(xml);
        let (mut doc, mut depth, mut root) = (Doc::default(), 0usize, false);
        let mut open: Option<(String, usize)> = None;
        loop {
            let event = reader.read_event().ok()?;
            let end = reader.buffer_position() as usize;
            // Attribute values cannot hold `<`, so the last one before `end` opens the tag.
            let start = || xml[..end].rfind('<').unwrap_or(0);
            match event {
                Event::Start(e) => {
                    if depth == 0 {
                        root = e.local_name().as_ref() == "ComicInfo";
                        if !root {
                            return None;
                        }
                    } else if depth == 1 {
                        open = Some((e.name().as_ref().to_string(), start()));
                    }
                    depth += 1;
                }
                Event::Empty(e) => {
                    if depth == 0 {
                        root = e.local_name().as_ref() == "ComicInfo";
                        if !root {
                            return None;
                        }
                    } else if depth == 1 {
                        doc.children.push((e.name().as_ref().to_string(), xml[start()..end].to_string()));
                    }
                }
                Event::End(_) => {
                    depth = depth.checked_sub(1)?;
                    if depth == 1
                        && let Some((name, from)) = open.take()
                    {
                        doc.children.push((name, xml[from..end].to_string()));
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        (root && depth == 0).then_some(doc)
    }

    /// Parses `xml` when there is one; a broken file is reported and replaced by an empty one.
    pub fn load(xml: Option<&str>, book: &Path) -> Doc {
        xml.map_or_else(Doc::default, |xml| {
            Doc::parse(xml).unwrap_or_else(|| {
                warn!("{}: ComicInfo.xml is not valid XML; writing a new one", book.display());
                Doc::default()
            })
        })
    }

    /// Text of the first element called `name`, trimmed; None when missing or empty.
    pub fn get(&self, name: &str) -> Option<String> {
        let (_, raw) = self.children.iter().find(|(n, _)| n == name)?;
        // A self-closing element gives an inverted range, which `get` turns into None.
        let inner = raw.get(raw.find('>')? + 1..raw.rfind('<')?)?;
        let text = match inner.strip_prefix("<![CDATA[").and_then(|s| s.strip_suffix("]]>")) {
            Some(cdata) => cdata.to_string(),
            None => quick_xml::escape::unescape(inner).ok()?.into_owned(),
        };
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_string())
    }

    /// Sets an element's text; an empty value removes the element.
    pub fn set(&mut self, name: &str, value: &str) {
        let value: String =
            value.trim().chars().filter(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r')).collect();
        let fragment = (!value.is_empty()).then(|| format!("<{name}>{}</{name}>", quick_xml::escape::escape(&value)));
        self.put(name, fragment);
    }

    /// Sets an element only when it is missing.
    pub fn fill(&mut self, name: &str, value: Option<&str>) {
        if let Some(value) = value
            && self.get(name).is_none()
        {
            self.set(name, value);
        }
    }

    /// Writes `PageCount` and `Pages` for pages with known (width, height).
    pub fn set_pages(&mut self, dims: &[Option<(u32, u32)>]) {
        self.set("PageCount", &dims.len().to_string());
        let mut pages = String::from("<Pages>");
        for (i, dim) in dims.iter().enumerate() {
            match dim {
                Some((w, h)) => write!(pages, "<Page Image=\"{i}\" ImageWidth=\"{w}\" ImageHeight=\"{h}\" />"),
                None => write!(pages, "<Page Image=\"{i}\" />"),
            }
            .unwrap();
        }
        pages.push_str("</Pages>");
        self.put("Pages", Some(pages));
    }

    fn put(&mut self, name: &str, fragment: Option<String>) {
        let first = self.children.iter().position(|(n, _)| n == name);
        match (first, fragment) {
            (Some(i), Some(fragment)) => {
                self.children[i].1 = fragment;
                let mut seen = 0;
                self.children.retain(|(n, _)| {
                    seen += usize::from(n == name);
                    n != name || seen == 1
                });
            }
            (Some(_), None) => self.children.retain(|(n, _)| n != name),
            (None, Some(fragment)) => {
                let rank = |n: &str| ORDER.iter().position(|o| *o == n);
                let mine = rank(name).unwrap_or(ORDER.len());
                let at = self.children.iter().position(|(n, _)| rank(n).is_some_and(|r| r > mine));
                self.children.insert(at.unwrap_or(self.children.len()), (name.to_string(), fragment));
            }
            (None, None) => {}
        }
    }

    pub fn to_xml(&self) -> String {
        let mut out = String::from(concat!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
            "<ComicInfo xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" ",
            "xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n"
        ));
        for (_, fragment) in &self.children {
            out.push_str("  ");
            out.push_str(fragment);
            out.push('\n');
        }
        out.push_str("</ComicInfo>\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\u{feff}<?xml version=\"1.0\"?>\n<ComicInfo>\n  <Series>Neon &amp; Koi</Series>\n  \
        <Number>3</Number>\n  <Custom a=\"x>y\"><Inner/></Custom>\n  <Year>2019</Year>\n  <Notes/>\n</ComicInfo>";

    #[test]
    fn parse_keeps_children_verbatim() {
        let doc = Doc::parse(SAMPLE).unwrap();
        let names: Vec<&str> = doc.children.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["Series", "Number", "Custom", "Year", "Notes"]);
        assert_eq!(doc.children[2].1, "<Custom a=\"x>y\"><Inner/></Custom>");
        assert_eq!(doc.get("Series").as_deref(), Some("Neon & Koi"));
        assert_eq!(doc.get("Notes"), None);
    }

    #[test]
    fn parse_rejects_other_roots_and_broken_xml() {
        assert_eq!(Doc::parse("<Other><Series>x</Series></Other>"), None);
        assert_eq!(Doc::parse("<ComicInfo><Series>x</Number></ComicInfo>"), None);
        assert_eq!(Doc::parse("<ComicInfo><Series>x</Series>"), None);
        assert_eq!(Doc::parse("<ComicInfo/>"), Some(Doc::default()));
    }

    #[test]
    fn set_replaces_inserts_in_schema_order_and_removes() {
        let mut doc = Doc::parse(SAMPLE).unwrap();
        doc.set("Number", "4");
        doc.set("Title", "Koi <3");
        doc.set("Summary", "A & B");
        doc.set("Year", "");
        doc.set("Manga", "YesAndRightToLeft");
        let names: Vec<&str> = doc.children.iter().map(|(n, _)| n.as_str()).collect();
        // Unknown elements keep their place; a new one goes before the first that follows it in the schema.
        assert_eq!(names, ["Title", "Series", "Number", "Custom", "Summary", "Notes", "Manga"]);
        assert_eq!(doc.get("Title").as_deref(), Some("Koi <3"));
        let again = Doc::parse(&doc.to_xml()).unwrap();
        assert_eq!(again, doc);
    }

    #[test]
    fn set_pages_writes_count_and_dims() {
        let mut doc = Doc::default();
        doc.set_pages(&[Some((800, 1200)), None]);
        let xml = doc.to_xml();
        let info = crate::meta::parse_comic_info(&xml).unwrap();
        assert_eq!(info.page_count, Some(2));
        assert_eq!(info.pages[0].width, Some(800));
        assert_eq!(info.pages[1].height, None);
    }

    #[test]
    fn fill_only_sets_missing() {
        let mut doc = Doc::parse(SAMPLE).unwrap();
        doc.fill("Series", Some("Other"));
        doc.fill("Writer", Some("Aoi Mori"));
        doc.fill("Penciller", None);
        assert_eq!(doc.get("Series").as_deref(), Some("Neon & Koi"));
        assert_eq!(doc.get("Writer").as_deref(), Some("Aoi Mori"));
    }
}
