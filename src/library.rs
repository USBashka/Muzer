use crate::analysis::{Analyzer, DIM};
use anyhow::{Context, Result};
use lofty::{
    config::ParseOptions,
    file::{AudioFile, TaggedFile, TaggedFileExt},
    picture::PictureType,
    probe::Probe,
    tag::{Accessor, ItemKey},
};
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    collections::{HashMap, HashSet},
    fs,
    hash::{Hash, Hasher},
    io::Cursor,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::Sender,
        Arc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use walkdir::WalkDir;

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
pub fn hash(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}
pub fn open(dir: &Path) -> Result<Connection> {
    fs::create_dir_all(dir.join("covers"))?;
    let c = Connection::open(dir.join("library.sqlite"))?;
    c.busy_timeout(Duration::from_secs(8))?;
    c.execute_batch("PRAGMA journal_mode=WAL;
        CREATE TABLE IF NOT EXISTS identities(path TEXT PRIMARY KEY COLLATE NOCASE, stamp TEXT, digest TEXT, pcm TEXT, fp BLOB, secs REAL, grp TEXT);
        CREATE INDEX IF NOT EXISTS identity_digest ON identities(digest);
        CREATE INDEX IF NOT EXISTS identity_seconds ON identities(secs);
        CREATE INDEX IF NOT EXISTS identity_group ON identities(grp);
        CREATE TABLE IF NOT EXISTS file_credits(path TEXT PRIMARY KEY COLLATE NOCASE, stamp TEXT NOT NULL, names TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS artists(name TEXT PRIMARY KEY, vote INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS roots(path TEXT PRIMARY KEY COLLATE NOCASE);
        CREATE TABLE IF NOT EXISTS tracks(path TEXT PRIMARY KEY COLLATE NOCASE, stamp TEXT NOT NULL, title TEXT NOT NULL, artist TEXT, album TEXT, secs REAL, cover TEXT, embedded TEXT, style TEXT DEFAULT '', vector BLOB, vote INTEGER DEFAULT 0, plays INTEGER DEFAULT 0, last INTEGER DEFAULT 0, voted INTEGER DEFAULT 0, present INTEGER DEFAULT 1);
        CREATE VIEW IF NOT EXISTS catalogue AS
        WITH grouped AS (SELECT t.path,t.present,length(t.embedded)>0 AS has_cover,t.vector IS NOT NULL AS analysed,t.vote,t.voted,t.plays,t.last,coalesce(i.grp,t.path) AS k FROM tracks t LEFT JOIN identities i ON i.path=t.path AND i.stamp=t.stamp),
        ranked AS (SELECT *, row_number() OVER (PARTITION BY k ORDER BY present DESC,has_cover DESC,analysed DESC,path) AS choice,
        first_value(vote) OVER (PARTITION BY k ORDER BY voted DESC, abs(vote) DESC, path) AS rating,
        max(voted) OVER (PARTITION BY k) AS rated_at, sum(plays) OVER (PARTITION BY k) AS played,
        max(last) OVER (PARTITION BY k) AS played_at FROM grouped)
        SELECT t.*,r.k,r.rating,r.rated_at,r.played,r.played_at FROM ranked r JOIN tracks t ON t.path=r.path WHERE r.choice=1;")?;
    Ok(c)
}
#[derive(Clone, Debug)]
pub struct Track {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub credits: Vec<String>,
    pub album: String,
    pub secs: f64,
    pub cover: String,
    pub embedded: bool,
    pub artist_vote: i32,
    pub lang: String,
    pub style: String,
    pub vector: Vec<f32>,
    pub vote: i32,
    pub plays: i64,
    pub last: i64,
    pub voted: i64,
    pub score: f32,
}
pub fn artist_votes(c: &Connection) -> Result<HashMap<String, i32>> {
    let mut prefs = c.prepare("SELECT name,vote FROM artists ORDER BY rowid")?;
    let votes = prefs
        .query_map([], |r| {
            Ok((artist_key(&r.get::<_, String>(0)?), r.get::<_, i32>(1)?))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(votes)
}
pub fn tracks(c: &Connection, votes: &HashMap<String, i32>) -> Result<Vec<Track>> {
    let mut q=c.prepare("SELECT path,title,artist,album,secs,cover,style,vector,rating,played,played_at,rated_at,embedded,(SELECT names FROM file_credits f WHERE f.path=catalogue.path AND f.stamp=catalogue.stamp) FROM catalogue WHERE present=1 ORDER BY path")?;
    let rows = q
        .query_map([], |r| {
            let title = crate::textfix::repair(&r.get::<_, String>(1)?);
            let artist = crate::textfix::repair(&r.get::<_, String>(2)?);
            let embedded: String = r.get(12)?;
            let blob: Option<Vec<u8>> = r.get(7)?;
            let mut track = Track {
                path: r.get(0)?,
                lang: language(&title),
                title,
                artist_vote: 0,
                artist,
                credits: r
                    .get::<_, Option<String>>(13)?
                    .and_then(|v| serde_json::from_str(&v).ok())
                    .unwrap_or_default(),
                album: crate::textfix::repair(&r.get::<_, String>(3)?),
                secs: r.get(4)?,
                embedded: !embedded.is_empty(),
                cover: if embedded.is_empty() {
                    r.get(5)?
                } else {
                    embedded
                },
                style: r.get(6)?,
                vector: blob
                    .unwrap_or_default()
                    .chunks_exact(4)
                    .map(|p| f32::from_le_bytes(p.try_into().unwrap()))
                    .collect(),
                vote: r.get(8)?,
                plays: r.get(9)?,
                last: r.get(10)?,
                voted: r.get(11)?,
                score: 0.0,
            };
            track.update_artist_vote(votes);
            Ok(track)
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}
pub fn artist_key(name: &str) -> String {
    name.trim().to_lowercase().replace('ё', "е")
}
fn credit_parts(credit: &str) -> Vec<&str> {
    // ASCII markers keep byte offsets valid for names in any script.
    let lower = credit.to_ascii_lowercase();
    let mut parts = Vec::new();
    let mut start = 0;
    for (pos, _) in lower.match_indices([' ', ';']) {
        if pos < start {
            continue;
        }
        let Some(separator) = [
            ";",
            " (feat. ",
            " [feat. ",
            " featuring ",
            " feat. ",
            " ft. ",
            " feat ",
            " ft ",
        ]
        .into_iter()
        .find(|s| lower[pos..].starts_with(s)) else {
            continue;
        };
        parts.push(credit[start..pos].trim());
        start = pos + separator.len();
    }
    let last = credit[start..].trim();
    parts.push(if start == 0 {
        last
    } else {
        last.trim_end_matches([')', ']']).trim()
    });
    parts
}
impl Track {
    pub fn update_artist_vote(&mut self, votes: &HashMap<String, i32>) {
        let mut vote = 0;
        if !votes.is_empty() {
            for name in std::iter::once(self.artist.as_str()).chain(self.artists()) {
                match votes.get(&artist_key(name)) {
                    Some(-1) => {
                        vote = -1;
                        break;
                    }
                    Some(1) => vote = 1,
                    _ => {}
                }
            }
        }
        self.artist_vote = vote;
    }
    pub fn artists(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.artist.as_str())
            .chain(self.credits.iter().map(String::as_str))
            .flat_map(credit_parts)
            .filter(|s| !s.is_empty())
    }
    pub fn credited_to(&self, normalized_name: &str) -> bool {
        !normalized_name.is_empty()
            && (artist_key(&self.artist) == normalized_name
                || self
                    .credits
                    .iter()
                    .any(|a| artist_key(a) == normalized_name)
                || self.artists().any(|a| artist_key(a) == normalized_name))
    }
}
pub fn roots(c: &Connection) -> Result<Vec<PathBuf>> {
    let mut q = c.prepare("SELECT path FROM roots ORDER BY path")?;
    let paths = q
        .query_map([], |r| r.get::<_, String>(0).map(PathBuf::from))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(paths)
}
pub fn write_likes(c: &Connection, dir: &Path) -> Result<()> {
    let mut list = String::from("#EXTM3U\r\n");
    let mut q = c.prepare(
        "SELECT path,title,artist,secs FROM catalogue WHERE rating=1 ORDER BY rated_at DESC,path",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let path: String = r.get(0)?;
        let title = crate::textfix::repair(&r.get::<_, String>(1)?);
        let artist = crate::textfix::repair(&r.get::<_, String>(2)?);
        let secs: f64 = r.get(3)?;
        let path = if let Some(s) = path.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{s}")
        } else {
            path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned()
        };
        let display = if artist.is_empty() {
            title
        } else {
            format!("{artist} — {title}")
        };
        list.push_str(&format!(
            "#EXTINF:{},{}\r\n{}\r\n",
            secs.round() as i64,
            display,
            path
        ));
    }
    let tmp = dir.join(format!("likes-{}.tmp", std::process::id()));
    fs::write(&tmp, list)?;
    fs::rename(tmp, dir.join("Лайки.m3u8"))?;
    Ok(())
}
pub fn profile(tracks: &[Track]) -> Vec<f32> {
    let mut profile = vec![0.0f32; DIM];
    for (vote, weight) in [(1, 42.0), (-1, -55.0)] {
        let count = tracks
            .iter()
            .filter(|t| t.vote == vote && t.vector.len() == DIM)
            .count()
            .max(1) as f32;
        for t in tracks
            .iter()
            .filter(|t| t.vote == vote && t.vector.len() == DIM)
        {
            for (p, x) in profile.iter_mut().zip(&t.vector) {
                *p += x * (weight / count);
            }
        }
    }
    profile
}
pub fn score(t: &mut Track, profile: &[f32], stamp: i64) {
    let affinity: f32 = t.vector.iter().zip(profile).map(|(a, b)| a * b).sum();
    let recent = if t.last > 0 {
        24.0 * (-((stamp - t.last).max(0) as f32) / 129600.0).exp()
    } else {
        0.0
    };
    t.score = 50.0 + 20.0 * t.artist_vote.max(0) as f32 + affinity
        - 12.0 * (t.plays as f32).ln_1p()
        - recent;
}
fn recommendation_ids<'a>(
    tracks: &'a [Track],
    except: Option<&'a str>,
) -> impl Iterator<Item = usize> + Clone + 'a {
    (0..tracks.len()).filter(move |&i| {
        tracks[i].vote >= 0 && tracks[i].artist_vote >= 0 && Some(tracks[i].path.as_str()) != except
    })
}
pub fn recommended(tracks: &[Track], except: Option<&str>) -> Vec<usize> {
    let mut ids: Vec<_> = recommendation_ids(tracks, except).collect();
    ids.sort_by(|&a, &b| {
        tracks[b]
            .score
            .total_cmp(&tracks[a].score)
            .then_with(|| hash(&tracks[a].path).cmp(&hash(&tracks[b].path)))
    });
    ids
}
pub fn pick_recommendation(
    tracks: &[Track],
    except: Option<&str>,
    failed: &HashSet<String>,
    roll: f64,
) -> Option<usize> {
    let candidates = recommendation_ids(tracks, except)
        .filter(|&i| !failed.contains(&tracks[i].path))
        .map(|i| (i, f64::from(tracks[i].score)));
    let minimum = candidates
        .clone()
        .map(|(_, score)| score)
        .reduce(f64::min)?;
    let offset = if minimum <= 0.0 { 1.0 - minimum } else { 0.0 };
    let weighted = candidates.map(|(i, score)| (i, score + offset));
    let total: f64 = weighted.clone().map(|(_, weight)| weight).sum();
    let mut ticket = roll * total;
    let mut last = None;
    for (i, weight) in weighted {
        if ticket < weight {
            return Some(i);
        }
        ticket -= weight;
        last = Some(i);
    }
    last
}
pub fn language(title: &str) -> String {
    let clean = title
        .split(['(', '['])
        .next()
        .unwrap_or(title)
        .trim()
        .to_lowercase();
    if clean.chars().filter(|c| c.is_alphabetic()).count() < 2 {
        return String::new();
    }
    if clean.chars().any(|c| ('ぁ'..='ヿ').contains(&c)) {
        return "Японский".into();
    }
    if clean.chars().any(|c| ('가'..='힣').contains(&c)) {
        return "Корейский".into();
    }
    if clean.contains(['ї', 'є', 'ґ']) {
        return "Украинский".into();
    }
    if clean.contains('ў') {
        return "Белорусский".into();
    }
    let words: Vec<_> = clean
        .split(|c: char| !c.is_alphabetic())
        .filter(|s| !s.is_empty())
        .collect();
    for (language,hints) in [
        ("Русский","ты тебя я это мой моя мы ночь дождь лето весна зима сердце привет рассвет звёзды любовь"),
        ("Английский","the you your love night my heart dream dreaming this with sunshine summer goodbye hello"),
        ("Французский","mon amour une avec étoile toujours bonjour nuit"),
        ("Испанский","corazón contigo sueños quiero siempre noche"),
        ("Немецкий","ich dich liebe träume mein nacht"),
    ] { if words.iter().any(|w|hints.split_whitespace().any(|h|h==*w)){return language.into();} }
    let Some(info) = whatlang::detect(&clean) else {
        return String::new();
    };
    if !info.is_reliable() && info.confidence() < 0.45 {
        return String::new();
    }
    match info.lang().code() {
        "rus" => "Русский",
        "eng" => "Английский",
        "ukr" => "Украинский",
        "bel" => "Белорусский",
        "fra" => "Французский",
        "spa" => "Испанский",
        "deu" => "Немецкий",
        "ita" => "Итальянский",
        "por" => "Португальский",
        "pol" => "Польский",
        "kor" => "Корейский",
        "jpn" => "Японский",
        "cmn" => "Китайский",
        "ara" => "Арабский",
        "tur" => "Турецкий",
        "swe" => "Шведский",
        "fin" => "Финский",
        "nld" => "Нидерландский",
        "ell" => "Греческий",
        "heb" => "Иврит",
        "hin" => "Хинди",
        "bul" => "Болгарский",
        _ => info.lang().name(),
    }
    .into()
}

fn ext(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
fn sound(p: &Path) -> bool {
    matches!(
        ext(p).as_str(),
        "mp3" | "flac" | "wav" | "ogg" | "oga" | "m4a" | "aac" | "aif" | "aiff" | "alac"
    )
}
fn stamp(p: &Path) -> Option<String> {
    let m = p.metadata().ok()?;
    Some(format!(
        "{}-{}",
        m.len(),
        m.modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos()
    ))
}
fn clean(s: &str) -> String {
    crate::textfix::repair(s)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn art_candidates(dir: &Path) -> Vec<(usize, String, PathBuf)> {
    let mut list = Vec::new();
    for e in WalkDir::new(dir)
        .min_depth(1)
        .max_depth(2)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if e.file_type().is_file()
            && matches!(
                ext(e.path()).as_str(),
                "jpg" | "jpeg" | "png" | "webp" | "bmp"
            )
        {
            list.push((
                e.depth(),
                e.path()
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase(),
                e.into_path(),
            ));
        }
    }
    list
}
pub fn thumbnail(data: &[u8], target: &Path) -> Result<()> {
    let reader = image::ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let (w, h) = reader.into_dimensions()?;
    anyhow::ensure!(
        u64::from(w) * u64::from(h) <= 40_000_000,
        "Слишком большое изображение"
    );
    let thumb = image::load_from_memory(data)?.thumbnail(512, 512).to_rgb8();
    let tmp = target.with_extension(format!("{}.tmp", std::process::id()));
    thumb.save_with_format(&tmp, image::ImageFormat::Jpeg)?;
    if let Err(e) = fs::rename(&tmp, target) {
        let _ = fs::remove_file(tmp);
        if !target.exists() {
            return Err(e.into());
        }
    }
    Ok(())
}
fn read_cover(p: &Path, cache: &Path) -> Option<String> {
    let stamp = stamp(p)?;
    let dest = cache.join(format!(
        "{:016x}.jpg",
        hash(&format!("{}|{stamp}", p.display()))
    ));
    if !dest.is_file() {
        if p.metadata().ok()?.len() > 48 * 1024 * 1024 {
            return None;
        }
        thumbnail(&fs::read(p).ok()?, &dest).ok()?;
    }
    Some(dest.to_string_lossy().into())
}
fn credit_names(file: &TaggedFile) -> Vec<String> {
    file.primary_tag()
        .or_else(|| file.first_tag())
        .into_iter()
        .flat_map(|tag| tag.get_strings(&ItemKey::TrackArtist))
        .map(clean)
        .filter(|v| !v.is_empty())
        .collect()
}
struct Tags {
    credits: Vec<String>,
    title: String,
    artist: String,
    album: String,
    secs: f64,
    embedded: String,
}
fn tags(path: &Path, signature: &str, cache: &Path) -> Tags {
    let stem = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let (artist, title) = stem.split_once(" - ").unwrap_or(("", &stem));
    let mut t = Tags {
        credits: Vec::new(),
        title: clean(title),
        artist: clean(artist),
        album: String::new(),
        secs: 0.0,
        embedded: String::new(),
    };
    if let Ok(file) = lofty::read_from_path(path) {
        t.credits = credit_names(&file);
        t.secs = file.properties().duration().as_secs_f64();
        if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
            if let Some(s) = tag.title().filter(|s| !s.trim().is_empty()) {
                t.title = clean(&s);
            }
            if let Some(s) = tag.artist() {
                t.artist = clean(&s);
            }
            if let Some(s) = tag.album() {
                t.album = clean(&s);
            }
        }
        let mut pics: Vec<_> = file.tags().iter().flat_map(|tag| tag.pictures()).collect();
        pics.sort_by_key(|p| p.pic_type() != PictureType::CoverFront);
        let dest = cache.join(format!(
            "e{:016x}.jpg",
            hash(&format!("{}|{signature}", path.display()))
        ));
        if pics
            .into_iter()
            .any(|p| dest.is_file() || thumbnail(p.data(), &dest).is_ok())
        {
            t.embedded = dest.to_string_lossy().into();
        }
    }
    t
}
pub enum Notice {
    Catalog,
    Progress(String),
    Vector(String, Vec<f32>, String),
    Done(String),
}
pub struct Job {
    pub dir: PathBuf,
    pub roots: Vec<PathBuf>,
    pub generation: u64,
}
struct IndexedFile {
    stamp: String,
    embedded: String,
    analysed: bool,
    cover: String,
    present: bool,
    secs: f64,
    credits_read: bool,
}
pub fn worker(
    jobs: std::sync::mpsc::Receiver<Job>,
    generation: Arc<AtomicU64>,
    tx: Sender<(u64, Notice)>,
) {
    let mut analyzer = None;
    for job in jobs {
        if generation.load(Ordering::Acquire) != job.generation {
            continue;
        }
        let report = |notice| {
            let _ = tx.send((job.generation, notice));
        };
        let status = scan(&job, &generation, &report, &mut analyzer)
            .unwrap_or_else(|e| format!("Ошибка индексации · {e:#}"));
        if generation.load(Ordering::Acquire) == job.generation {
            report(Notice::Done(status));
        }
    }
}
fn scan(
    job: &Job,
    generation: &AtomicU64,
    report: &impl Fn(Notice),
    analyzer: &mut Option<Analyzer>,
) -> Result<String> {
    let db = open(&job.dir)?;
    let cache = job.dir.join("covers");
    let current = || generation.load(Ordering::Acquire) == job.generation;
    let mut seen = HashSet::new();
    let mut todo = Vec::new();
    let mut failures = 0usize;
    let mut changed = 0usize;
    let mut last_parent = PathBuf::new();
    let mut images = Vec::new();
    let mut artwork = HashMap::new();
    for root in &job.roots {
        for entry in WalkDir::new(root).sort_by_file_name().follow_links(false) {
            if !current() {
                return Ok(String::new());
            }
            let e = match entry {
                Ok(e) => e,
                Err(_) => {
                    failures += 1;
                    continue;
                }
            };
            if !e.file_type().is_file() || !sound(e.path()) {
                continue;
            }
            let p = e.path();
            let key = p.to_string_lossy().into_owned();
            if !seen.insert(key.to_lowercase()) {
                continue;
            }
            let Some(sig) = stamp(p) else {
                failures += 1;
                continue;
            };
            let old = db.query_row(
                "SELECT stamp,embedded,vector IS NOT NULL,cover,present,secs,
                 EXISTS(SELECT 1 FROM file_credits f WHERE f.path=tracks.path AND f.stamp=tracks.stamp)
                 FROM tracks WHERE path=?1", [&key], |r| Ok(IndexedFile {
                    stamp: r.get(0)?, embedded: r.get(1)?, analysed: r.get(2)?,
                    cover: r.get(3)?, present: r.get(4)?, secs: r.get(5)?, credits_read: r.get(6)?,
                }),
            ).optional()?;
            let fresh = old.as_ref().is_some_and(|o| {
                o.stamp == sig && (o.embedded.is_empty() || Path::new(&o.embedded).exists())
            });
            let meta = (!fresh).then(|| tags(p, &sig, &cache));
            // Existing libraries only need a tag refresh; their audio analysis stays valid.
            if let Some(credits) = meta.as_ref().map(|m| m.credits.clone()).or_else(|| {
                if old.as_ref().is_some_and(|o| o.credits_read) {
                    return None;
                }
                let opts = ParseOptions::new()
                    .read_cover_art(false)
                    .read_properties(false);
                Probe::open(p)
                    .ok()?
                    .options(opts)
                    .read()
                    .ok()
                    .map(|f| credit_names(&f))
            }) {
                db.execute(
                    "INSERT OR REPLACE INTO file_credits(path,stamp,names) VALUES(?1,?2,?3)",
                    params![key, sig, serde_json::to_string(&credits)?],
                )?;
            }
            let embedded = meta
                .as_ref()
                .map(|m| m.embedded.as_str())
                .or_else(|| old.as_ref().map(|o| o.embedded.as_str()))
                .unwrap_or("");
            let parent = p.parent().unwrap_or(root);
            if parent != last_parent {
                images = art_candidates(parent);
                last_parent = parent.into();
            }
            let stem = p
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            images.sort_by_key(|(depth, name, path)| {
                (
                    *depth,
                    if *name == stem {
                        0
                    } else if ["cover", "front", "folder", "album", "обложка"]
                        .contains(&name.as_str())
                    {
                        1
                    } else {
                        2
                    },
                    path.clone(),
                )
            });
            let cover = images
                .iter()
                .find_map(|(_, _, path)| {
                    artwork
                        .entry(path.clone())
                        .or_insert_with(|| read_cover(path, &cache))
                        .clone()
                })
                .unwrap_or_else(|| embedded.to_owned());
            let secs = meta
                .as_ref()
                .map(|m| m.secs)
                .or_else(|| old.as_ref().map(|o| o.secs))
                .unwrap_or_default();
            let before = changed;
            if let Some(m) = meta {
                db.execute("INSERT INTO tracks(path,stamp,title,artist,album,secs,cover,embedded) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
                ON CONFLICT(path) DO UPDATE SET stamp=excluded.stamp,title=excluded.title,artist=excluded.artist,album=excluded.album,secs=excluded.secs,cover=excluded.cover,embedded=excluded.embedded,style='',vector=NULL,present=1",
                params![key,sig,m.title,m.artist,m.album,secs,cover,m.embedded])?;
                changed += 1;
            } else if old.as_ref().is_some_and(|o| o.cover != cover || !o.present) {
                db.execute(
                    "UPDATE tracks SET cover=?2,present=1 WHERE path=?1",
                    params![key, cover],
                )?;
                changed += 1;
            }
            if !fresh || !old.is_some_and(|o| o.analysed) {
                todo.push((key, secs, sig));
            }
            if changed != before && (changed == 1 || changed.is_power_of_two() && changed >= 64) {
                report(Notice::Catalog);
            }
        }
    }
    let mut q = db.prepare("SELECT path FROM tracks WHERE present=1")?;
    let saved = q
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for path in saved {
        if !seen.contains(&path.to_lowercase()) && !Path::new(&path).is_file() {
            db.execute("UPDATE tracks SET present=0 WHERE path=?1", [path])?;
        }
    }
    report(Notice::Catalog);
    let missing=db.prepare("SELECT t.path,t.stamp,t.secs FROM tracks t LEFT JOIN identities i ON i.path=t.path AND i.stamp=t.stamp WHERE t.present=1 AND i.path IS NULL ORDER BY t.path")?.query_map([],|r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,f64>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for (n, (path, stamp, secs)) in missing.iter().enumerate() {
        if !current() {
            return Ok(String::new());
        }
        report(Notice::Progress(format!(
            "Поиск дубликатов · {} из {}",
            n + 1,
            missing.len()
        )));
        if crate::duplicates::index(&db, path, stamp, *secs).is_err() {
            failures += 1;
        }
        if n % 25 == 24 {
            report(Notice::Catalog);
        }
    }
    if !missing.is_empty() {
        report(Notice::Catalog);
    }
    if !todo.is_empty() && analyzer.is_none() {
        *analyzer = Some(Analyzer::new().context("Discogs-EffNet")?);
    }
    let total = todo.len();
    let mut first_error = String::new();
    for (i, (path, secs, sig)) in todo.into_iter().enumerate() {
        if !current() {
            return Ok(String::new());
        }
        report(Notice::Progress(format!(
            "Анализ музыки · {} из {total}",
            i + 1
        )));
        match analyzer.as_mut().unwrap().track(Path::new(&path), secs) {
            Ok((v, style)) => {
                let blob: Vec<_> = v.iter().flat_map(|f| f.to_le_bytes()).collect();
                if db.execute(
                    "UPDATE tracks SET vector=?2,style=?3 WHERE path=?1 AND stamp=?4",
                    params![path, blob, style, sig],
                )? > 0
                {
                    report(Notice::Vector(path, v, style));
                }
            }
            Err(e) => {
                failures += 1;
                if first_error.is_empty() {
                    first_error = format!(
                        " · {}: {e}",
                        Path::new(&path)
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                    );
                }
            }
        }
    }
    Ok(if failures > 0 {
        format!("Недоступно файлов или папок: {failures}{first_error}")
    } else {
        String::new()
    })
}
