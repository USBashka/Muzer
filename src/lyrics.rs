use crate::{
    catalogues::{artist_matches, title_matches},
    online::{field, json, Info},
};
use anyhow::{Context, Result};
use lofty::{file::TaggedFileExt, tag::ItemKey};
use std::{
    fs,
    path::Path,
    time::{Duration, UNIX_EPOCH},
};
pub fn signature(path: &Path) -> String {
    [
        path.to_owned(),
        path.with_extension("lrc"),
        path.with_extension("txt"),
    ]
    .iter()
    .map(|p| {
        fs::metadata(p)
            .ok()
            .and_then(|m| {
                Some(format!(
                    "{}-{}",
                    m.len(),
                    m.modified()
                        .ok()?
                        .duration_since(UNIX_EPOCH)
                        .ok()?
                        .as_nanos()
                ))
            })
            .unwrap_or_default()
    })
    .collect::<Vec<_>>()
    .join("/")
}
fn clean(s: &str) -> String {
    s.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| {
            let mut line = line.trim_end();
            while let Some(rest) = line.strip_prefix('[') {
                let Some((tag, after)) = rest.split_once(']') else {
                    break;
                };
                if [
                    "ar:", "al:", "ti:", "by:", "offset:", "length:", "re:", "ve:",
                ]
                .iter()
                .any(|k| tag.to_lowercase().starts_with(k))
                {
                    return None;
                }
                if tag.split_once(':').is_some_and(|(m, s)| {
                    !m.is_empty()
                        && m.chars().all(|c| c.is_ascii_digit())
                        && s.chars()
                            .all(|c| c.is_ascii_digit() || c == '.' || c == ':')
                }) {
                    line = after.trim_start();
                } else {
                    break;
                }
            }
            Some(line)
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}
fn local(path: &Path) -> Option<Info> {
    if let Ok(file) = lofty::read_from_path(path) {
        for tag in file.tags() {
            if let Some(s) = tag.get_string(&ItemKey::Lyrics) {
                let text = clean(s);
                if !text.is_empty() {
                    return Some(Info {
                        text,
                        source: "Из тегов файла".into(),
                        ..Default::default()
                    });
                }
            }
        }
    }
    for ext in ["lrc", "txt"] {
        let side = path.with_extension(ext);
        if !fs::metadata(&side).is_ok_and(|m| m.is_file() && m.len() <= 1024 * 1024) {
            continue;
        }
        let Ok(b) = fs::read(&side) else {
            continue;
        };
        let raw = if let Some((enc, n)) = encoding_rs::Encoding::for_bom(&b) {
            enc.decode_without_bom_handling(&b[n..]).0.into_owned()
        } else {
            std::str::from_utf8(&b)
                .map(str::to_owned)
                .unwrap_or_else(|_| encoding_rs::WINDOWS_1251.decode(&b).0.into_owned())
        };
        let text = clean(&raw);
        if !text.is_empty() {
            return Some(Info {
                text,
                source: side.file_name()?.to_string_lossy().into(),
                ..Default::default()
            });
        }
    }
    None
}
fn from_lrclib(
    rows: &[serde_json::Value],
    artist: &str,
    title: &str,
    album: &str,
    secs: u32,
) -> Option<Info> {
    let mut ranked = Vec::new();
    for row in rows {
        if !title_matches(title, field(row, "trackName")) {
            continue;
        }
        let s = [field(row, "plainLyrics"), field(row, "syncedLyrics")]
            .into_iter()
            .find(|t| !t.trim().is_empty());
        let Some(s) = s else { continue };
        let name = field(row, "artistName");
        let delta = (row["duration"].as_f64().unwrap_or_default() - secs as f64).abs() as u32;
        let album_match = !album.is_empty()
            && super::online::norm(album) == super::online::norm(field(row, "albumName"));
        if artist.is_empty() && !(album_match && delta < 5) {
            continue;
        }
        let exact = artist_matches(artist, name) || artist.is_empty();
        ranked.push(((!exact, !album_match, delta), row, s));
    }
    ranked.sort_by_key(|r| r.0);
    let (rank, v, s) = ranked.first()?;
    let id = v["id"].as_u64()?;
    Some(Info {
        text: clean(s),
        link: format!("https://lrclib.net/api/get/{id}"),
        source: "LRCLIB".into(),
        alternative: if rank.0 {
            field(v, "artistName").into()
        } else {
            String::new()
        },
        ..Default::default()
    })
}
pub fn find(
    http: &ureq::Agent,
    path: &Path,
    title: &str,
    artist: &str,
    album: &str,
    secs: u32,
) -> Result<Info> {
    if let Some(v) = local(path) {
        return Ok(v);
    }
    let mut alternative = None;
    let mut reachable = false;
    for broad in [false, true] {
        let mut req = http
            .get("https://lrclib.net/api/search")
            .query("track_name", title);
        if !broad && !artist.is_empty() {
            req = req.query("artist_name", artist);
        }
        if let Ok(v) = json(req) {
            if let Some(rows) = v.as_array() {
                reachable = true;
                if let Some(hit) = from_lrclib(rows, artist, title, album, secs) {
                    if hit.alternative.is_empty() {
                        return Ok(hit);
                    }
                    alternative = Some(hit);
                }
            }
        }
        if artist.is_empty() {
            break;
        }
    }
    if !artist.is_empty() {
        let mut url = url::Url::parse("https://api.lyrics.ovh/v1/")?;
        url.path_segments_mut()
            .ok()
            .context("Адрес каталога")?
            .pop_if_empty()
            .push(artist)
            .push(title);
        match http
            .get(url.as_str())
            .timeout(Duration::from_secs(3))
            .call()
        {
            Ok(resp) => {
                reachable = true;
                if let Ok(v) = serde_json::from_reader::<_, serde_json::Value>(std::io::Read::take(
                    resp.into_reader(),
                    1024 * 1024,
                )) {
                    let text = clean(field(&v, "lyrics"));
                    if !text.is_empty() {
                        return Ok(Info {
                            text,
                            source: "lyrics.ovh".into(),
                            link: url.into(),
                            ..Default::default()
                        });
                    }
                }
            }
            Err(ureq::Error::Status(404, _)) => reachable = true,
            _ => {}
        }
    }
    if let Some(v) = alternative {
        return Ok(v);
    }
    anyhow::ensure!(reachable, "Источники текста недоступны");
    Ok(Info {
        text: "Текст песни не найден.".into(),
        ..Default::default()
    })
}
#[test]
fn strips_time_and_keeps_stanzas() {
    assert_eq!(
        clean("[ar:Artist]\r\n[00:04.33][01:02.03]Один\n\n[00:08.00]Два"),
        "Один\n\nДва"
    );
}
