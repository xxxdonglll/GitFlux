//! Query construction, strict local calendar dates and bounded page sizes.
use git_model::Query;

pub const FIRST_PAGE: usize = 200;
pub const MORE: usize = 400;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Criteria {
    pub author: String,
    pub path: String,
    pub since: String,
    pub until: String,
}
impl Criteria {
    pub fn active(&self) -> bool {
        !self.author.is_empty()
            || !self.path.is_empty()
            || !self.since.is_empty()
            || !self.until.is_empty()
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        for date in [&self.since, &self.until] {
            if !date.is_empty() && !date_ok(date) {
                return Err(i18n::ui().use_a_valid_yyyy_mm_dd_date);
            }
        }
        if !self.since.is_empty() && !self.until.is_empty() && self.since > self.until {
            return Err(i18n::ui().start_date_must_precede_or_equal_end);
        }
        if self.path.split('/').any(|s| s == "..") || self.path.starts_with('/') {
            return Err(i18n::ui().enter_a_repository_relative_path);
        }
        Ok(())
    }
    pub fn query(&self, text: &str) -> Query {
        let (search, path) = if !self.active()
            && let Some(p) = text.strip_prefix("path:")
        {
            ("", p)
        } else {
            (text, self.path.as_str())
        };
        Query {
            search: search.into(),
            literal_message: self.active(),
            path: (!path.is_empty()).then(|| path.replace('\\', "/")),
            author: self.author.clone(),
            since: self.since.clone(),
            until: self.until.clone(),
            ..Default::default()
        }
    }
}
fn date_ok(s: &str) -> bool {
    if s.len() != 10
        || !s.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return false;
    }
    let y = s[..4].parse::<usize>().unwrap();
    let m = s[5..7].parse::<usize>().unwrap();
    let d = s[8..].parse::<usize>().unwrap();
    let leap = y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    let last = match m {
        2 => 28 + usize::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    y >= 1970 && (1..=last).contains(&d)
}
#[test]
fn dates_and_literal_paths() {
    assert!(date_ok("2024-02-29"));
    for bad in [
        "2023-02-29",
        "2025-11-31",
        "2024-04-00",
        "202四-0-03",
        "next week",
        "2024-13-01",
    ] {
        assert!(!date_ok(bad))
    }
    let filter = Criteria {
        since: "2024-03-11".into(),
        until: "2024-03-10".into(),
        ..Default::default()
    };
    assert!(filter.validate().is_err());
    assert_eq!(
        Criteria::default()
            .query(r"path:中文\[1].rs")
            .path
            .as_deref(),
        Some("中文/[1].rs")
    );
}
