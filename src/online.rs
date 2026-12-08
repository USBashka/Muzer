use crate::library::{hash, now, thumbnail, Track};
use anyhow::{anyhow, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Query {
    Song {
        path: PathBuf,
        title: String,
        artist: String,
        album: String,
        secs: u32,
    },
    Artist(String),
}
pub(crate) fn norm(s: &str) -> String {
    s.to_lowercase()
        .replace('ё', "е")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
impl Query {
    pub fn track(t: &Track) -> Self {
        Self::Song {
            path: PathBuf::from(&t.path),
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: t.album.clone(),
            secs: t.secs.round() as u32,
        }
    }
    pub fn key(&self) -> String {
        match self {
            Self::Artist(a) => format!("artist/{}", a.trim().to_lowercase()),
            Self::Song {
                title,
                artist,
                album,
                secs,
                ..
            } => format!(
                "song/{}/{}/{}/{}",
                artist.to_lowercase(),
                title.to_lowercase(),
                album.to_lowercase(),
                secs
            ),
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    pub portrait: String,
    pub image_link: String,
    pub alternative: String,
    pub version: u8,
    pub text: String,
    pub link: String,
    pub source: String,
    pub cover: String,
    pub(crate) expires: i64,
}
fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent("Muzer/1.3 (local music player)")
        .try_proxy_from_env(true)
        .timeout(Duration::from_secs(8))
        .build()
}
pub(crate) fn json(req: ureq::Request) -> Result<Value> {
    Ok(serde_json::from_reader(
        req.call()?.into_reader().take(2 * 1024 * 1024),
    )?)
}
#[test]
#[ignore = "queries public music catalogues"]
fn live_catalogues() {
    let temp = std::env::temp_dir().join(format!("muzer-test-cover-{}.jpg", std::process::id()));
    let http = agent();
    let song =
        crate::catalogues::track(&http, "Numb", "Linkin Park", "Meteora", 187, &temp).unwrap();
    assert!(
        song.text.contains("Meteora") && song.link.starts_with("https://") && temp.exists(),
        "{}",
        song.text
    );
    std::fs::remove_file(&temp).unwrap();
    let artist = artist_data(&http, "Linkin Park", &temp).unwrap();
    assert!(Path::new(&artist.portrait).is_file());
    let _ = fs::remove_file(&temp);
    assert!(
        artist.source.contains("икипедия") || artist.source == "Wikipedia",
        "{}: {}",
        artist.source,
        artist.text
    );
}
pub(crate) fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
pub(super) fn deezer(
    http: &ureq::Agent,
    title: &str,
    artist: &str,
    album: &str,
    secs: u32,
    cover: &Path,
    broad: bool,
) -> Result<Info> {
    let clean = |s: &str| s.replace('"', " ");
    let query = if broad {
        title.to_owned()
    } else if artist.is_empty() {
        format!("track:\"{}\"", clean(title))
    } else {
        format!("artist:\"{}\" track:\"{}\"", clean(artist), clean(title))
    };
    let res = json(
        http.get("https://api.deezer.com/search")
            .query("q", &query)
            .query("limit", "15"),
    )?;
    let data = res["data"]
        .as_array()
        .context("Каталог временно недоступен")?;
    let candidates: Vec<_> = data
        .iter()
        .filter(|x| {
            (if artist.is_empty() {
                (!album.is_empty() && norm(field(&x["album"], "title")) == norm(album))
                    || (secs > 0
                        && x["duration"]
                            .as_u64()
                            .is_some_and(|d| d.abs_diff(u64::from(secs)) <= 2))
            } else {
                crate::catalogues::artist_matches(field(&x["artist"], "name"), artist)
            }) && crate::catalogues::title_matches(field(x, "title"), title)
        })
        .collect();
    let ambiguous = artist.is_empty()
        && candidates
            .iter()
            .map(|x| field(&x["artist"], "name"))
            .collect::<HashSet<_>>()
            .len()
            > 1;
    let best = candidates
        .into_iter()
        .filter(|_| !ambiguous)
        .min_by_key(|x| {
            (
                norm(field(&x["album"], "title")) != norm(album),
                x["duration"]
                    .as_u64()
                    .unwrap_or_default()
                    .abs_diff(secs as u64),
            )
        });
    let Some(song) = best else {
        return Ok(Info {
            text: "В каталоге Deezer такой трек не найден.".into(),
            ..Default::default()
        });
    };
    let mut lines = Vec::new();
    if artist.is_empty() {
        lines.push(format!("Исполнитель   {}", field(&song["artist"], "name")));
    }
    let album_name = field(&song["album"], "title");
    if !album_name.is_empty() {
        lines.push(format!("Альбом   {album_name}"));
    }
    let id = song["id"].as_u64().context("Нет идентификатора записи")?;
    let details = json(http.get(&format!("https://api.deezer.com/track/{id}"))).unwrap_or_default();
    for (key, label) in [("release_date", "Дата выпуска"), ("isrc", "ISRC")] {
        let v = field(&details, key);
        let v = if v.is_empty() { field(song, key) } else { v };
        if !v.is_empty() && v != "0000-00-00" {
            lines.push(format!("{label}   {v}"));
        }
    }
    if let Some(duration) = song["duration"].as_u64() {
        lines.push(format!(
            "Длительность   {}:{:02}",
            duration / 60,
            duration % 60
        ));
    }
    let cached = cached_image(http, field(&song["album"], "cover_big"), cover);
    Ok(Info {
        text: lines.join("\n\n"),
        link: field(song, "link").to_owned(),
        source: "Deezer".into(),
        cover: cached,
        ..Default::default()
    })
}
pub(super) fn cached_image(http: &ureq::Agent, url: &str, path: &Path) -> String {
    if !url.starts_with("https://") {
        return String::new();
    }
    if path.is_file()
        || (|| -> Result<()> {
            let mut bytes = Vec::new();
            http.get(url)
                .call()?
                .into_reader()
                .take(8 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= 8 * 1024 * 1024, "Изображение слишком велико");
            thumbnail(&bytes, path)
        })()
        .is_ok()
    {
        path.to_string_lossy().into()
    } else {
        String::new()
    }
}
fn deezer_artist(http: &ureq::Agent, name: &str) -> Result<Option<Value>> {
    let res = json(
        http.get("https://api.deezer.com/search/artist")
            .query("q", name)
            .query("limit", "8"),
    )?;
    Ok(res["data"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| crate::catalogues::artist_matches(field(x, "name"), name))
        .cloned())
}
fn artist_data(http: &ureq::Agent, name: &str, image: &Path) -> Result<Info> {
    let mut reachable = false;
    for lang in ["ru", "en"] {
        let titles = if lang == "ru" {
            format!("{name}|{name} (группа)|{name} (певец)|{name} (певица)|{name} (музыкант)")
        } else {
            format!("{name}|{name} (band)|{name} (singer)|{name} (musician)")
        };
        let Ok(res) = json(
            http.get(&format!("https://{lang}.wikipedia.org/w/api.php"))
                .query("action", "query")
                .query("format", "json")
                .query("prop", "extracts|pageprops|info|pageimages")
                .query("piprop", "thumbnail|name")
                .query("pithumbsize", "360")
                .query("pilicense", "free")
                .query("inprop", "url")
                .query("exintro", "1")
                .query("explaintext", "1")
                .query("redirects", "1")
                .query("titles", &titles),
        ) else {
            continue;
        };
        reachable = true;
        if let Some(pages) = res["query"]["pages"].as_object() {
            let mut candidates: Vec<_> = pages.values().collect();
            candidates.sort_by_key(|p| norm(field(p, "title")) != norm(name));
            for p in candidates {
                let body = field(p, "extract").trim();
                let lead = body.chars().take(400).collect::<String>().to_lowercase();
                if body.is_empty()
                    || p["pageprops"].get("disambiguation").is_some()
                    || ![
                        "групп",
                        "музык",
                        "пев",
                        "исполнител",
                        "рэп",
                        "композитор",
                        "дуэт",
                        "артист",
                        "продюсер",
                        "рок-",
                        "band",
                        "music",
                        "singer",
                        "rapper",
                        "duo",
                        "composer",
                        "songwriter",
                        "producer",
                        "disc jockey",
                    ]
                    .iter()
                    .any(|w| lead.contains(w))
                {
                    continue;
                }
                let mut portrait = cached_image(http, field(&p["thumbnail"], "source"), image);
                let mut image_link = String::new();
                if !portrait.is_empty() {
                    let mut url = url::Url::parse(&format!("https://{lang}.wikipedia.org/wiki/"))?;
                    url.path_segments_mut()
                        .unwrap()
                        .pop_if_empty()
                        .push(&format!("File:{}", field(p, "pageimage")));
                    image_link = url.into();
                } else if let Ok(Some(a)) = deezer_artist(http, name) {
                    portrait = cached_image(http, field(&a, "picture_medium"), image);
                    image_link = field(&a, "link").into();
                }
                return Ok(Info {
                    portrait,
                    image_link,
                    text: body.to_owned(),
                    link: field(p, "fullurl").into(),
                    source: if lang == "ru" {
                        "Википедия".into()
                    } else {
                        "Wikipedia".into()
                    },
                    ..Default::default()
                });
            }
        }
    }
    if let Ok(found) = deezer_artist(http, name) {
        reachable = true;
        if let Some(a) = found.as_ref() {
            let albums = a["nb_album"].as_u64().unwrap_or_default();
            let fans = a["nb_fan"].as_u64().unwrap_or_default();
            return Ok(Info {
                text: format!(
                    "Альбомов в каталоге Deezer   {albums}\n\nПоклонников на Deezer   {fans}"
                ),
                portrait: cached_image(http, field(a, "picture_medium"), image),
                image_link: field(a, "link").into(),
                link: field(a, "link").into(),
                source: "Deezer".into(),
                ..Default::default()
            });
        }
    }
    if reachable {
        Ok(Info {
            text: "Сведения об исполнителе не найдены.".into(),
            ..Default::default()
        })
    } else {
        Err(anyhow!("Нет соединения с каталогом"))
    }
}

enum Task {
    Card(Query),
    Lyrics(Query),
}
type Request = (String, Task);
pub struct Online {
    tx: Sender<Request>,
    lyric_tx: Sender<Request>,
    cover_tx: Sender<Request>,
    rx: Receiver<(String, Info)>,
    pending: HashSet<String>,
    pub entries: HashMap<String, Info>,
    background: Option<String>,
}
impl Online {
    pub fn new(dir: &Path) -> Result<Self> {
        let cache = dir.join("online");
        fs::create_dir_all(&cache)?;
        let (out, rx) = mpsc::channel();
        let launch = |name: &str| -> Result<Sender<Request>> {
            let (tx, jobs) = mpsc::channel::<Request>();
            let out = out.clone();
            let cache = cache.clone();
            std::thread::Builder::new()
                .name(name.into())
                .spawn(move || {
                    let http = agent();
                    for (key, task) in jobs {
                        let stem = format!("{:016x}", hash(&key));
                        let file = cache.join(format!("{stem}.json"));
                        let saved = fs::read(&file)
                            .ok()
                            .and_then(|b| serde_json::from_slice::<Info>(&b).ok());
                        let info = if let Some(v) = saved.as_ref().filter(|v| {
                            v.version == 2
                                && v.expires > now()
                                && (v.portrait.is_empty() || Path::new(&v.portrait).exists())
                                && (v.cover.is_empty() || Path::new(&v.cover).exists())
                        }) {
                            v.clone()
                        } else {
                            let image = cache.join(format!("{stem}.jpg"));
                            let result = match &task {
                                Task::Card(Query::Artist(a)) => artist_data(&http, a, &image),
                                Task::Card(Query::Song {
                                    title,
                                    artist,
                                    album,
                                    secs,
                                    ..
                                }) => crate::catalogues::track(
                                    &http, title, artist, album, *secs, &image,
                                ),
                                Task::Lyrics(Query::Song {
                                    title,
                                    artist,
                                    album,
                                    secs,
                                    path,
                                }) => crate::lyrics::find(&http, path, title, artist, album, *secs),
                                Task::Lyrics(Query::Artist(_)) => continue,
                            };
                            let mut v =
                                match result {
                                    Ok(v) => v,
                                    Err(_) => saved
                                        .filter(|v| !v.source.is_empty())
                                        .unwrap_or_else(|| Info {
                                            text: "Не удалось связаться с каталогом.".into(),
                                            ..Default::default()
                                        }),
                                };
                            v.version = 2;
                            v.expires = now()
                                + if v.source.is_empty() {
                                    300
                                } else if matches!(task, Task::Card(Query::Song { .. }))
                                    && v.cover.is_empty()
                                {
                                    3600
                                } else {
                                    30 * 86400
                                };
                            if let Ok(b) = serde_json::to_vec(&v) {
                                let tmp = file.with_extension("tmp");
                                if fs::write(&tmp, b).is_ok() {
                                    let _ = fs::rename(tmp, &file);
                                }
                            }
                            v
                        };
                        let _ = out.send((key, info));
                    }
                })?;
            Ok(tx)
        };
        Ok(Self {
            tx: launch("metadata")?,
            cover_tx: launch("covers")?,
            lyric_tx: launch("lyrics")?,
            rx,
            pending: HashSet::new(),
            entries: HashMap::new(),
            background: None,
        })
    }
    pub fn request(&mut self, q: Query, background: bool) {
        if background && self.background.is_some() {
            return;
        }
        let key = q.key();
        if self.entries.get(&key).is_some_and(|v| v.expires > now())
            || !self.pending.insert(key.clone())
        {
            return;
        }
        let tx = if background {
            self.background = Some(key.clone());
            &self.cover_tx
        } else {
            &self.tx
        };
        let _ = tx.send((key, Task::Card(q)));
    }
    pub fn request_lyrics(&mut self, q: &Query) -> Option<String> {
        let Query::Song { path, .. } = q else {
            return None;
        };
        let key = format!(
            "lyrics/{}/{}/{}",
            q.key(),
            path.display(),
            crate::lyrics::signature(path)
        );
        if self.entries.get(&key).is_none_or(|v| v.expires <= now())
            && self.pending.insert(key.clone())
        {
            let _ = self.lyric_tx.send((key.clone(), Task::Lyrics(q.clone())));
        }
        Some(key)
    }
    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }
    pub fn poll(&mut self) -> bool {
        let mut updated = false;
        while let Ok((k, v)) = self.rx.try_recv() {
            self.pending.remove(&k);
            if self.background.as_ref() == Some(&k) {
                self.background = None;
            }
            self.entries.insert(k, v);
            updated = true;
        }
        updated
    }
    pub fn cover<'a>(&'a self, t: &'a Track) -> &'a str {
        if !t.embedded {
            if let Some(info) = self
                .entries
                .get(&Query::track(t).key())
                .filter(|v| !v.cover.is_empty())
            {
                return &info.cover;
            }
        }
        &t.cover
    }
}
