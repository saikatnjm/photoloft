//! The search box: free words (names, folders, captions, tags) plus a few filters, such as
//! `tag:beach rating:>=4 label:red starred year:2021 album:"Best of"`.
use crate::library::Photo;
use crate::tags::{within, Tag, LABELS};
use std::cmp::Ordering;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmp {
    Eq,
    Ge,
    Le,
    Gt,
    Lt,
}

impl Cmp {
    fn holds(self, o: Ordering) -> bool {
        match self {
            Cmp::Eq => o.is_eq(),
            Cmp::Ge => o.is_ge(),
            Cmp::Le => o.is_le(),
            Cmp::Gt => o.is_gt(),
            Cmp::Lt => o.is_lt(),
        }
    }
}

/// What was typed, in lower case. Every part has to match.
#[derive(Debug, Default, PartialEq)]
pub struct Query {
    pub words: Vec<String>,
    pub tags: Vec<String>,
    pub ratings: Vec<(Cmp, u8)>,
    pub labels: Vec<u8>,
    pub starred: bool,
    pub years: Vec<String>,
    pub albums: Vec<String>,
}

/// Splits on spaces, keeping quoted parts together: `album:"Best of"` is one piece.
fn split(text: &str) -> Vec<String> {
    let (mut out, mut piece, mut quoted) = (Vec::new(), String::new(), false);
    for c in text.chars() {
        match c {
            '"' | '“' | '”' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => out.push(std::mem::take(&mut piece)),
            c => piece.push(c),
        }
    }
    out.push(piece);
    out.retain(|p| !p.trim().is_empty());
    out
}

fn rating(value: &str) -> Option<(Cmp, u8)> {
    let ops = [(">=", Cmp::Ge), ("<=", Cmp::Le), (">", Cmp::Gt), ("<", Cmp::Lt), ("=", Cmp::Eq)];
    let (cmp, n) = ops.iter().find_map(|&(op, c)| value.strip_prefix(op).map(|n| (c, n))).unwrap_or((Cmp::Eq, value));
    n.parse::<u8>().ok().filter(|n| *n <= 5).map(|n| (cmp, n))
}

/// Unknown filters are searched for as ordinary words. A filter still being typed (`tag:`,
/// `rating:>=`) does nothing yet, so the photos don't vanish half way.
pub fn parse(text: &str) -> Query {
    let mut q = Query::default();
    for piece in split(&text.to_lowercase()) {
        if piece == "starred" {
            q.starred = true;
            continue;
        }
        let known = piece.split_once(':').is_some_and(|(key, value)| match key {
            "tag" => {
                q.tags.extend(Some(value.trim_matches('/').to_string()).filter(|v| !v.is_empty()));
                true
            }
            "album" => {
                q.albums.extend(Some(value.to_string()).filter(|v| !v.is_empty()));
                true
            }
            "rating" => {
                let typing = value.chars().all(|c| "<>=".contains(c));
                q.ratings.extend(rating(value));
                typing || rating(value).is_some()
            }
            "label" => {
                let found = LABELS.iter().position(|l| l.to_lowercase() == value);
                q.labels.extend(found.map(|n| n as u8));
                value.is_empty() || found.is_some()
            }
            "year" => {
                let whole = value.len() == 4 && value.bytes().all(|b| b.is_ascii_digit());
                q.years.extend(whole.then(|| value.to_string()));
                value.is_empty() || whole
            }
            _ => false,
        });
        if !known {
            q.words.push(piece);
        }
    }
    q
}

/// A query made ready for one pass over the library.
pub struct Filter {
    query: Query,
    /// For each free word, the tags whose name holds it.
    word_tags: Vec<HashSet<i64>>,
    /// For each `tag:`, the tags that satisfy it.
    tag_sets: Vec<HashSet<i64>>,
    /// For each `album:`, the photos in it.
    album_sets: Vec<HashSet<i64>>,
}

impl Filter {
    /// `album` gives the photos of the album with this (lower case) name.
    pub fn new(text: &str, tags: &[Tag], album: impl Fn(&str) -> HashSet<i64>) -> Self {
        let query = parse(text);
        let names: Vec<(i64, String)> = tags.iter().map(|t| (t.id, t.name.to_lowercase())).collect();
        let pick = |f: &dyn Fn(&str) -> bool| -> HashSet<i64> { names.iter().filter(|(_, n)| f(n)).map(|t| t.0).collect() };
        let word_tags = query.words.iter().map(|w| pick(&|n| n.contains(w))).collect();
        // `tag:places` takes in Places/Dhaka, `tag:dhaka` finds it too; a name not typed out in
        // full matches the tags that start with it.
        let tag_sets = query
            .tags
            .iter()
            .map(|v| {
                let exact = pick(&|n| within(n, v) || n.split('/').any(|p| p == v));
                if exact.is_empty() {
                    pick(&|n| n.starts_with(v) || n.split('/').any(|p| p.starts_with(v)))
                } else {
                    exact
                }
            })
            .collect();
        let album_sets = query.albums.iter().map(|a| album(a)).collect();
        Self { query, word_tags, tag_sets, album_sets }
    }

    pub fn matches(&self, p: &Photo, tags: &[i64]) -> bool {
        let q = &self.query;
        if (q.starred && !p.star)
            || !q.ratings.iter().all(|&(c, n)| c.holds(p.rating.cmp(&n)))
            || (!q.labels.is_empty() && !q.labels.contains(&p.label))
            || !q.years.iter().all(|y| p.taken.starts_with(y.as_str()))
            || !self.tag_sets.iter().all(|s| tags.iter().any(|t| s.contains(t)))
            || !self.album_sets.iter().all(|s| s.contains(&p.id))
        {
            return false;
        }
        if q.words.is_empty() {
            return true;
        }
        let (name, folder, caption) = (p.name.to_lowercase(), p.folder.to_lowercase(), p.caption.to_lowercase());
        q.words.iter().zip(&self.word_tags).all(|(w, with)| {
            name.contains(w) || folder.contains(w) || caption.contains(w) || tags.iter().any(|t| with.contains(t))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_filter() {
        let q = parse(r#"Sea TAG:Beach rating:>=4 rating:3 Label:Red starred year:2021 album:"Best Of" "old town""#);
        assert_eq!(q.words, ["sea", "old town"]);
        assert_eq!(q.tags, ["beach"]);
        assert_eq!(q.ratings, [(Cmp::Ge, 4), (Cmp::Eq, 3)]);
        assert_eq!(q.labels, [1]);
        assert!(q.starred);
        assert_eq!(q.years, ["2021"]);
        assert_eq!(q.albums, ["best of"]);
        assert_eq!(parse("rating:<2 rating:<=1 rating:>0").ratings, [(Cmp::Lt, 2), (Cmp::Le, 1), (Cmp::Gt, 0)]);
        assert_eq!(parse(r#"tag:"New York" album:"Unfinished"#).albums, ["unfinished"]);
        assert_eq!(parse("label:none").labels, [0]);
    }

    #[test]
    fn unknown_and_half_typed_filters() {
        let q = parse("camera:canon rating:9 label:mauve year:21 10:30 rating:x");
        assert_eq!(q.words, ["camera:canon", "rating:9", "label:mauve", "year:21", "10:30", "rating:x"]);
        assert_eq!(parse("tag: rating: rating:>= label: year: album: "), Query::default());
    }

    #[test]
    fn matches_a_small_library() {
        let photo = |id, name: &str, rating, label, caption: &str, star| Photo {
            id,
            path: name.into(),
            folder: "/p/Trips".into(),
            name: name.into(),
            mtime: 0,
            ctime: 0,
            size: 0,
            taken: if id == 1 { "2021:05:01 10:00:00".into() } else { "2020:05:01 10:00:00".into() },
            star,
            edits: Default::default(),
            rating,
            label,
            caption: caption.into(),
        };
        let photos = [
            (photo(1, "a.jpg", 5, 1, "Sunset at the Sea", true), vec![1]),
            (photo(2, "b.jpg", 3, 0, "", false), vec![2]),
            (photo(3, "seal.jpg", 0, 4, "", false), vec![]),
        ];
        let tags = [Tag { id: 1, name: "Places/Dhaka".into(), count: 1 }, Tag { id: 2, name: "Beach".into(), count: 1 }];
        let found = |text: &str| {
            let f = Filter::new(text, &tags, |a| if a == "best" { [2].into() } else { HashSet::new() });
            photos.iter().filter(|(p, t)| f.matches(p, t)).map(|(p, _)| p.id).collect::<Vec<_>>()
        };
        assert_eq!(found(""), [1, 2, 3]);
        assert_eq!(found("SEA"), [1, 3]);
        assert_eq!(found("trips sunset"), [1]);
        assert_eq!(found("dhaka"), [1]);
        assert_eq!(found("tag:places"), [1]);
        assert_eq!(found("tag:dhaka"), [1]);
        assert_eq!(found("tag:bea"), [2]);
        assert_eq!(found("tag:nothing"), [0i64; 0]);
        assert_eq!(found("rating:>=3"), [1, 2]);
        assert_eq!(found("rating:0"), [3]);
        assert_eq!(found("label:blue"), [3]);
        assert_eq!(found("starred year:2021"), [1]);
        assert_eq!(found("year:2020 rating:3"), [2]);
        assert_eq!(found(r#"album:"Best""#), [2]);
        assert_eq!(found("album:none"), [0i64; 0]);
    }
}
