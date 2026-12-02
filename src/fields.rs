//! ComicInfo flags shared by `pack`, `webtoon` and `tag`. An empty value removes the element.

use crate::comicinfo::Doc;
use crate::util;

#[derive(clap::Args, Debug, Default)]
#[command(next_help_heading = "ComicInfo (an empty value removes the element)")]
pub struct Fields {
    /// Series name
    #[arg(long)]
    pub series: Option<String>,
    /// Chapter number, such as 12 or 10.5
    #[arg(long, value_parser = parse_number)]
    pub number: Option<String>,
    /// Volume number
    #[arg(long, value_parser = parse_volume)]
    pub volume: Option<String>,
    /// Chapter title
    #[arg(long)]
    pub title: Option<String>,
    /// Chapter summary
    #[arg(long)]
    pub summary: Option<String>,
    /// Language code, such as en or ja
    #[arg(long)]
    pub language: Option<String>,
    /// Writers, separated by commas
    #[arg(long)]
    pub writer: Option<String>,
    /// Artists, separated by commas
    #[arg(long)]
    pub penciller: Option<String>,
    /// Translators, separated by commas
    #[arg(long)]
    pub translator: Option<String>,
    /// Link to a page about the book
    #[arg(long)]
    pub web: Option<String>,
    /// Release date: YYYY, YYYY-MM or YYYY-MM-DD
    #[arg(long, value_parser = parse_date)]
    pub date: Option<Date>,
    /// Manga flag: rtl means read right to left
    #[arg(long, value_enum)]
    pub manga: Option<Manga>,
}

/// Year, month and day as element text; empty strings remove the elements.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Date(pub [String; 3]);

#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq)]
pub enum Manga {
    Rtl,
    Yes,
    No,
}

impl Manga {
    pub fn comic_info(self) -> &'static str {
        match self {
            Manga::Rtl => "YesAndRightToLeft",
            Manga::Yes => "Yes",
            Manga::No => "No",
        }
    }
}

impl Fields {
    pub fn is_empty(&self) -> bool {
        let text = [
            &self.series,
            &self.number,
            &self.volume,
            &self.title,
            &self.summary,
            &self.language,
            &self.writer,
            &self.penciller,
            &self.translator,
            &self.web,
        ];
        text.iter().all(|f| f.is_none()) && self.date.is_none() && self.manga.is_none()
    }

    /// Fields that only make sense for one book.
    pub fn per_book(&self) -> Option<&'static str> {
        if self.number.is_some() {
            Some("--number")
        } else if self.title.is_some() {
            Some("--title")
        } else {
            None
        }
    }

    pub fn apply(&self, doc: &mut Doc) {
        for (name, value) in [
            ("Series", &self.series),
            ("Number", &self.number),
            ("Volume", &self.volume),
            ("Title", &self.title),
            ("Summary", &self.summary),
            ("LanguageISO", &self.language),
            ("Writer", &self.writer),
            ("Penciller", &self.penciller),
            ("Translator", &self.translator),
            ("Web", &self.web),
        ] {
            if let Some(value) = value {
                doc.set(name, value);
            }
        }
        if let Some(Date(parts)) = &self.date {
            for (name, value) in ["Year", "Month", "Day"].into_iter().zip(parts) {
                doc.set(name, value);
            }
        }
        if let Some(manga) = self.manga {
            doc.set("Manga", manga.comic_info());
        }
    }
}

fn parse_number(s: &str) -> Result<String, String> {
    if s.trim().is_empty() {
        return Ok(String::new());
    }
    match s.trim().parse::<f32>() {
        Ok(n) if n.is_finite() && n >= 0.0 => Ok(util::number_string(n)),
        _ => Err("expected a number such as 12 or 10.5".into()),
    }
}

fn parse_volume(s: &str) -> Result<String, String> {
    if s.trim().is_empty() {
        return Ok(String::new());
    }
    s.trim().parse::<u32>().map(|n| n.to_string()).map_err(|_| "expected a whole number".into())
}

fn parse_date(s: &str) -> Result<Date, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(Date::default());
    }
    let parts: Vec<&str> = s.split('-').collect();
    let num = |i: usize, max: u32| -> Result<String, String> {
        match parts.get(i) {
            None => Ok(String::new()),
            Some(p) => match p.parse::<u32>() {
                Ok(n) if (1..=max).contains(&n) => Ok(n.to_string()),
                _ => Err(format!("`{s}` is not a date like 2019, 2019-04 or 2019-04-21")),
            },
        }
    };
    if parts.len() > 3 {
        return Err(format!("`{s}` is not a date like 2019, 2019-04 or 2019-04-21"));
    }
    Ok(Date([num(0, 9999)?, num(1, 12)?, num(2, 31)?]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_normalized() {
        assert_eq!(parse_number("010.50").unwrap(), "10.5");
        assert_eq!(parse_number(" ").unwrap(), "");
        assert!(parse_number("-1").is_err());
        assert!(parse_volume("2.5").is_err());
        assert_eq!(parse_date("2019-04").unwrap(), Date(["2019".into(), "4".into(), String::new()]));
        assert!(parse_date("2019-13").is_err());
        assert!(parse_date("2019-1-2-3").is_err());
    }

    #[test]
    fn apply_sets_and_removes() {
        let mut doc = Doc::parse("<ComicInfo><Title>Old</Title><Year>2001</Year></ComicInfo>").unwrap();
        let fields = Fields {
            title: Some(String::new()),
            number: Some("7".into()),
            date: Some(Date(["2019".into(), String::new(), String::new()])),
            manga: Some(Manga::Rtl),
            ..Fields::default()
        };
        fields.apply(&mut doc);
        assert_eq!(doc.get("Title"), None);
        assert_eq!(doc.get("Number").as_deref(), Some("7"));
        assert_eq!(doc.get("Year").as_deref(), Some("2019"));
        assert_eq!(doc.get("Manga").as_deref(), Some("YesAndRightToLeft"));
        assert!(Fields::default().is_empty());
    }
}
