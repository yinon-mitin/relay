//! The text under a post. Addresses are hidden behind words, as links.
use crate::media::Kind;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Caption {
    pub text: String,
    pub links: Vec<Link>,
}

/// Telegram counts in UTF-16 units.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub start: usize,
    pub length: usize,
    pub url: String,
}

impl From<&str> for Caption {
    fn from(text: &str) -> Self {
        Caption {
            text: text.to_string(),
            links: Vec::new(),
        }
    }
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

impl Caption {
    fn link(&mut self, words: &str, url: &str) {
        self.links.push(Link {
            start: units(&self.text),
            length: units(words),
            url: url.to_string(),
        });
        self.text.push_str(words);
    }

    /// Adds a line that says where the files of the post are from: one link
    /// when all are from one page, otherwise a link for each page, named by
    /// the places its files have in the post.
    pub fn sources(&mut self, files: &[(Kind, &str)], language: &str) {
        let mut pages: Vec<(&str, Vec<usize>)> = Vec::new();
        for (n, (_, page)) in files.iter().enumerate() {
            if !page.starts_with("http") {
                continue;
            }
            match pages.iter_mut().find(|(p, _)| p == page) {
                Some((_, places)) => places.push(n),
                None => pages.push((page, vec![n])),
            }
        }
        if pages.is_empty() {
            return;
        }
        if !self.text.is_empty() {
            self.text.push_str("\n\n");
        }
        let words = Words::of(language);
        if pages.len() == 1 && pages[0].1.len() == files.len() {
            return self.link(words.source, pages[0].0);
        }
        for (n, (page, places)) in pages.iter().enumerate() {
            if n > 0 {
                self.text.push_str(" - ");
            }
            let all = |is: fn(Kind) -> bool| places.iter().all(|p| is(files[*p].0));
            let what = if all(|k| matches!(k, Kind::Photo | Kind::File)) {
                words.photo
            } else if all(|k| k == Kind::Video) {
                words.video
            } else {
                words.mixed
            };
            self.link(&format!("{what} {}", ranges(places)), page);
        }
    }
}

/// Places from 0 as people write them: 1–3, 5.
fn ranges(places: &[usize]) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &p in places {
        match runs.last_mut() {
            Some((_, end)) if *end + 1 == p => *end = p,
            _ => runs.push((p, p)),
        }
    }
    let say = |(a, b): &(usize, usize)| match b - a {
        0 => format!("{}", a + 1),
        1 => format!("{}, {}", a + 1, b + 1),
        _ => format!("{}–{}", a + 1, b + 1),
    };
    runs.iter().map(say).collect::<Vec<_>>().join(", ")
}

struct Words {
    source: &'static str,
    photo: &'static str,
    video: &'static str,
    mixed: &'static str,
}

impl Words {
    fn of(language: &str) -> Words {
        match language {
            "ru" => Words {
                source: "Источник",
                photo: "Фото",
                video: "Видео",
                mixed: "Файлы",
            },
            _ => Words {
                source: "Source",
                photo: "Photo",
                video: "Video",
                mixed: "Files",
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Kind::{Photo, Video};

    /// The text, and what each link covers of it.
    fn made(own: &str, files: &[(Kind, &str)]) -> (String, Vec<(String, String)>) {
        let mut c = Caption::from(own);
        c.sources(files, "ru");
        let all: Vec<u16> = c.text.encode_utf16().collect();
        let cut = |l: &Link| String::from_utf16(&all[l.start..l.start + l.length]).unwrap();
        let links = c.links.iter().map(|l| (cut(l), l.url.clone())).collect();
        (c.text, links)
    }

    fn link(words: &str, url: &str) -> (String, String) {
        (words.into(), url.into())
    }

    #[test]
    fn one_page_is_one_link() {
        let (text, links) = made("", &[(Photo, "https://a/1"), (Video, "https://a/1")]);
        assert_eq!(text, "Источник");
        assert_eq!(links, [link("Источник", "https://a/1")]);
    }

    #[test]
    fn several_pages_are_links_named_by_place() {
        let files = [
            (Photo, "https://a/1"),
            (Video, "https://a/2"),
            (Photo, "https://a/3"),
            (Photo, "https://a/3"),
            (Photo, "https://a/3"),
            (Photo, "https://a/1"),
        ];
        // An emoji takes two units.
        let (text, links) = made("Привет 🎉", &files);
        assert_eq!(text, "Привет 🎉\n\nФото 1, 6 - Видео 2 - Фото 3–5");
        let pages = ["https://a/1", "https://a/2", "https://a/3"];
        let words = ["Фото 1, 6", "Видео 2", "Фото 3–5"];
        assert_eq!(links, [0, 1, 2].map(|n| link(words[n], pages[n])));
    }

    #[test]
    fn own_files_have_no_link_but_keep_their_place() {
        assert_eq!(made("Hi", &[(Photo, "")]).0, "Hi");
        let (text, links) = made("", &[(Photo, ""), (Photo, "https://a/1")]);
        assert_eq!(text, "Фото 2");
        assert_eq!(links.len(), 1);
    }
}
