use crate::library::{artist_key, Track};
use rusterize::{Context, Key, Modifiers};
use std::collections::HashMap;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Songs,
    Artists,
}

#[derive(Clone, Default)]
pub struct Search {
    pub filter: Filter,
    pub text: String,
    pub focused: bool,
    pub cursor: usize,
    anchor: usize,
}

impl Search {
    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.text.len();
    }

    pub fn move_to(&mut self, pos: usize, extend: bool) {
        self.cursor = pos;
        if !extend {
            self.anchor = pos;
        }
    }

    pub fn insert(&mut self, text: &str) {
        let range = self.selection();
        let kept =
            self.text[..range.start].chars().count() + self.text[range.end..].chars().count();
        let value: String = text
            .chars()
            .map(|c| if c.is_whitespace() { ' ' } else { c })
            .filter(|c| !c.is_control())
            .take(120usize.saturating_sub(kept))
            .collect();
        let end = range.start + value.len();
        self.text.replace_range(range, &value);
        self.move_to(end, false);
    }

    // Positions are always byte offsets at UTF-8 character boundaries.
    pub fn edit(&mut self, key: Key, mods: Modifiers, ctx: &mut Context) -> bool {
        let range = self.selection();
        let prev = self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        let next = self.text[self.cursor..]
            .chars()
            .next()
            .map_or(self.cursor, |c| self.cursor + c.len_utf8());
        match key {
            Key::Unknown(65) if mods.control => self.select_all(),
            Key::Unknown(86) if mods.control => {
                ctx.read_clipboard();
            }
            Key::Unknown(67 | 88) if mods.control && !range.is_empty() => {
                ctx.write_clipboard(self.text[range].to_owned());
                if key == Key::Unknown(88) {
                    self.insert("");
                    return true;
                }
            }
            Key::Home => self.move_to(0, mods.shift),
            Key::End => self.move_to(self.text.len(), mods.shift),
            Key::Left | Key::Right => {
                let collapse = !mods.shift && !range.is_empty();
                let pos = match (key, collapse) {
                    (Key::Left, true) => range.start,
                    (Key::Left, false) => prev,
                    (_, true) => range.end,
                    (_, false) => next,
                };
                self.move_to(pos, mods.shift);
            }
            Key::Backspace | Key::Delete => {
                if range.is_empty() {
                    self.anchor = if key == Key::Backspace { prev } else { next };
                }
                self.insert("");
                return true;
            }
            _ => {}
        }
        false
    }
}

fn normalize(value: &str) -> String {
    let mut result = String::new();
    let mut space = false;
    for c in value.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            if space && !result.is_empty() {
                result.push(' ');
            }
            result.push(if c == 'ё' { 'е' } else { c });
            space = false;
        } else {
            space = true;
        }
    }
    // Keep names made entirely of punctuation, e.g. the band "!!!", searchable.
    if result.is_empty() {
        return value.trim().to_owned();
    }
    result
}

struct Song {
    title: String,
    artist: String,
    credits: String,
    metadata: String,
}
fn metadata(t: &Track) -> String {
    normalize(&format!("{} {} {}", t.album, t.style, t.lang))
}

pub struct Artist {
    pub name: String,
    pub count: usize,
    key: String,
}

#[derive(Default)]
pub struct Index {
    songs: Vec<Song>,
    pub artists: Vec<Artist>,
}

impl Index {
    pub fn new(tracks: &[Track]) -> Self {
        let mut names = HashMap::new();
        let mut songs = Vec::with_capacity(tracks.len());
        for (i, t) in tracks.iter().enumerate() {
            songs.push(Song {
                title: normalize(&t.title),
                artist: normalize(&t.artist),
                credits: normalize(&t.credits.join(" ")),
                metadata: metadata(t),
            });
            for name in t.artists() {
                let (artist, last) = names.entry(artist_key(name)).or_insert_with(|| {
                    (
                        Artist {
                            name: name.into(),
                            count: 0,
                            key: normalize(name),
                        },
                        None,
                    )
                });
                // The first artist often appears in both the display tag and the full credits.
                if *last != Some(i) {
                    artist.count += 1;
                    *last = Some(i);
                }
            }
        }
        let artists = names.into_values().map(|(artist, _)| artist).collect();
        Self { songs, artists }
    }

    pub fn update_metadata(&mut self, i: usize, track: &Track) {
        self.songs[i].metadata = metadata(track);
    }

    pub fn find(&self, text: &str) -> (Vec<usize>, Vec<usize>) {
        let query = normalize(text);
        let words: Vec<_> = query.split_whitespace().collect();
        let mut songs = Vec::new();
        for (i, song) in self.songs.iter().enumerate() {
            let rank = if query.is_empty() || song.title == query {
                0
            } else if song.title.starts_with(&query) {
                1
            } else if song.artist == query {
                2
            } else if song.title.contains(&query) || song.artist.starts_with(&query) {
                3
            } else if words.iter().all(|word| {
                song.title.contains(word)
                    || song.artist.contains(word)
                    || song.credits.contains(word)
            }) {
                4
            } else if song.metadata.contains(&query) {
                5
            } else {
                continue;
            };
            songs.push((rank, &song.title, &song.artist, i));
        }
        songs.sort_unstable();
        let mut artists: Vec<_> = self
            .artists
            .iter()
            .enumerate()
            .filter(|(_, a)| words.iter().all(|word| a.key.contains(word)))
            .map(|(i, a)| {
                (
                    a.key != query,
                    !a.key.starts_with(&query),
                    &a.key,
                    &a.name,
                    i,
                )
            })
            .collect();
        artists.sort_unstable();
        (
            songs.into_iter().map(|s| s.3).collect(),
            artists.into_iter().map(|a| a.4).collect(),
        )
    }
}
