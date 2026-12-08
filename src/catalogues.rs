use super::online::{cached_image, field, json, norm, Info};
use anyhow::{Context, Result};
use serde_json::Value;
use std::{
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};
pub fn artist_matches(a: &str, b: &str) -> bool {
    if a.trim().is_empty() || b.trim().is_empty() {
        return false;
    }
    if norm(a) == norm(b) {
        return true;
    }
    fn tokens(s: &str) -> Vec<String> {
        let s = s.to_lowercase().replace('ё', "е");
        let mut v: Vec<_> = s
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        v.sort();
        v
    }
    let a = tokens(a);
    let b = tokens(b);
    a == b
        || (a.len() == 2
            && b.len() == 2
            && (0..2).any(|i| {
                a[i] == b[i] && {
                    let (x, y) = (&a[1 - i], &b[1 - i]);
                    x.chars().count().min(y.chars().count()) >= 4
                        && (x.starts_with(y) || y.starts_with(x))
                }
            }))
}
pub fn title_matches(a: &str, b: &str) -> bool {
    fn clean(s: &str) -> String {
        let mut v = s.trim().to_lowercase();
        for tail in [
            " (official audio)",
            " (official video)",
            " [official audio]",
            " (original mix)",
        ] {
            if let Some(t) = v.strip_suffix(tail) {
                v = t.to_owned();
            }
        }
        norm(&v)
    }
    clean(a) == clean(b)
}
fn matches(
    artist: &str,
    other: &str,
    album: &str,
    other_album: &str,
    secs: u32,
    length: u64,
) -> bool {
    if artist.is_empty() {
        (!album.is_empty() && norm(album) == norm(other_album))
            || (secs > 0 && length > 0 && length.abs_diff(secs as u64) <= 2)
    } else {
        artist_matches(artist, other)
    }
}
fn rank(album: &str, other: &str, secs: u32, length: u64) -> (bool, u64) {
    (
        !album.is_empty() && norm(album) != norm(other),
        length.abs_diff(secs as u64),
    )
}
fn choose<'a>(
    candidates: Vec<(&'a Value, &'a str, &'a str, u64)>,
    artist: &str,
    album: &str,
    secs: u32,
) -> Option<&'a Value> {
    let first = candidates.first()?.1;
    if artist.is_empty() && candidates.iter().any(|a| !artist_matches(a.1, first)) {
        return None;
    }
    candidates
        .into_iter()
        .min_by_key(|v| rank(album, v.2, secs, v.3))
        .map(|v| v.0)
}
fn valid_id(id: &str) -> bool {
    id.len() == 36 && id.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
}
fn musicbrainz(
    http: &ureq::Agent,
    title: &str,
    artist: &str,
    album: &str,
    secs: u32,
    cover: &Path,
) -> Result<Option<Info>> {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let get = |q: &str| -> Result<Value> {
        {
            let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(prev) = *last {
                std::thread::sleep(Duration::from_millis(1050).saturating_sub(prev.elapsed()));
            }
            *last = Some(Instant::now());
        }
        json(
            http.get("https://musicbrainz.org/ws/2/recording/")
                .query("fmt", "json")
                .query("limit", "30")
                .query("query", q),
        )
    };
    let esc = |v: &str| v.replace('\\', "\\\\").replace('"', "\\\"");
    let broad = format!("recording:\"{}\"", esc(title));
    let mut queries = vec![];
    if !artist.is_empty() {
        queries.push(format!("{broad} AND artist:\"{}\"", esc(artist)));
    }
    queries.push(broad);
    for q in queries {
        let res = get(&q)?;
        let mut candidates = vec![];
        for v in res["recordings"].as_array().context("Нет списка записей")? {
            if !title_matches(title, field(v, "title")) {
                continue;
            }
            let credit = &v["artist-credit"][0];
            let name = field(credit, "name");
            let ms = v["length"].as_u64().unwrap_or(0) / 1000;
            let releases = v["releases"].as_array();
            let release = releases.and_then(|r| {
                r.iter()
                    .find(|r| !album.is_empty() && norm(field(r, "title")) == norm(album))
                    .or(r.first())
            });
            let al = release.map_or("", |r| field(r, "title"));
            if matches(artist, name, album, al, secs, ms)
                || artist_matches(artist, field(&credit["artist"], "name"))
            {
                candidates.push((v, name, al, ms));
            }
        }
        let Some(v) = choose(candidates, artist, album, secs) else {
            continue;
        };
        let id = field(v, "id");
        if !valid_id(id) {
            continue;
        }
        let releases = v["releases"].as_array();
        let release = releases.and_then(|r| {
            r.iter()
                .find(|r| !album.is_empty() && norm(field(r, "title")) == norm(album))
                .or(r.first())
        });
        let mut lines = Vec::new();
        if let Some(r) = release {
            lines.push(format!("Альбом   {}", field(r, "title")));
        }
        let date = field(v, "first-release-date");
        if !date.is_empty() {
            lines.push(format!("Первый выпуск   {date}"));
        }
        if let Some(ms) = v["length"].as_u64() {
            lines.push(format!(
                "Длительность   {}:{:02}",
                ms / 60000,
                ms / 1000 % 60
            ));
        }
        if lines.is_empty() {
            lines.push(field(v, "title").to_owned());
        }
        let image = release
            .filter(|r| valid_id(field(r, "id")))
            .map(|r| {
                cached_image(
                    http,
                    &format!(
                        "https://coverartarchive.org/release/{}/front-250",
                        field(r, "id")
                    ),
                    cover,
                )
            })
            .unwrap_or_default();
        return Ok(Some(Info {
            text: lines.join("\n\n"),
            link: format!("https://musicbrainz.org/recording/{id}"),
            source: "MusicBrainz".into(),
            cover: image,
            ..Default::default()
        }));
    }
    Ok(None)
}
fn apple(
    http: &ureq::Agent,
    title: &str,
    artist: &str,
    album: &str,
    secs: u32,
) -> Result<Option<Info>> {
    let country = if format!("{artist}{title}")
        .chars()
        .any(|c| ('А'..='я').contains(&c))
    {
        "ru"
    } else {
        "us"
    };
    let res = json(
        http.get("https://itunes.apple.com/search")
            .query("term", &format!("{artist} {title}"))
            .query("entity", "song")
            .query("country", country)
            .query("limit", "30"),
    )?;
    let mut candidates = vec![];
    for v in res["results"].as_array().context("Нет результатов")? {
        let name = field(v, "artistName");
        let al = field(v, "collectionName");
        let secs2 = v["trackTimeMillis"].as_u64().unwrap_or(0) / 1000;
        if title_matches(title, field(v, "trackName"))
            && matches(artist, name, album, al, secs, secs2)
        {
            candidates.push((v, name, al, secs2));
        }
    }
    Ok(choose(candidates, artist, album, secs).map(|v| {
        let mut lines = vec![];
        for (key, label) in [
            ("collectionName", "Альбом"),
            ("releaseDate", "Дата выпуска"),
            ("primaryGenreName", "Жанр"),
        ] {
            let raw = field(v, key);
            let value = if key == "releaseDate" {
                raw.split('T').next().unwrap_or(raw)
            } else {
                raw
            };
            if !value.is_empty() {
                lines.push(format!("{label}   {value}"));
            }
        }
        Info {
            text: lines.join("\n\n"),
            link: field(v, "trackViewUrl").into(),
            source: "Apple Music".into(),
            ..Default::default()
        }
    }))
}
pub fn track(
    http: &ureq::Agent,
    title: &str,
    artist: &str,
    album: &str,
    secs: u32,
    cover: &Path,
) -> Result<Info> {
    let mut reachable = false;
    let mut metadata = None;
    for broad in [false, true] {
        if let Ok(v) = super::online::deezer(http, title, artist, album, secs, cover, broad) {
            reachable = true;
            if !v.source.is_empty() {
                if !v.cover.is_empty() {
                    return Ok(v);
                }
                metadata = Some(v);
                break;
            }
        }
        if artist.is_empty() {
            break;
        }
    }
    if let Ok(result) = musicbrainz(http, title, artist, album, secs, cover) {
        reachable = true;
        if let Some(record) = result {
            if let Some(primary) = metadata.as_mut() {
                primary.cover = record.cover;
            } else {
                return Ok(record);
            }
        }
    }
    if let Some(primary) = metadata {
        return Ok(primary);
    }
    if let Ok(result) = apple(http, title, artist, album, secs) {
        reachable = true;
        if let Some(record) = result {
            return Ok(record);
        }
    }
    anyhow::ensure!(reachable, "Каталоги недоступны");
    Ok(Info {
        text: "Совпадение в каталогах не найдено.".into(),
        ..Default::default()
    })
}
#[test]
fn matching_names() {
    assert!(artist_matches("Максим Фадеев", "Фадеев Макс"));
    assert!(!artist_matches("Макс", "Максим"));
    assert!(!title_matches("Numb", "Numb (Live)"));
}
