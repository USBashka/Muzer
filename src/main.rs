#![windows_subsystem = "windows"]
mod analysis;
mod catalogues;
mod drop_target;
mod duplicates;
mod library;
mod lyrics;
mod online;
mod player;
mod search;
mod selection;
mod shell_drag;
#[cfg(test)]
mod tests;
mod textfix;
mod ui;
use anyhow::{Context as _, Result};
use library::{Job, Notice, Track};
use player::Player;
use rusqlite::{params, Connection};
use rusterize::{
    native::{FileDialog, NativeResponse},
    windows::{
        api::{
            core::HSTRING,
            Win32::{
                Foundation::LRESULT,
                Graphics::Gdi::InvalidateRect,
                UI::{
                    Shell::{DragAcceptFiles, DragFinish, HDROP},
                    WindowsAndMessaging::*,
                },
            },
        },
        WindowMessage,
    },
    *,
};
use search::{Filter, Search};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
};
use ui::{Action, Tab};

struct Location {
    page: Option<online::Query>,
    tab: Tab,
    search: Option<Search>,
    scroll: f32,
    page_scroll: f32,
    alternative: bool,
}

struct App {
    dir: PathBuf,
    db: Connection,
    roots: Vec<PathBuf>,
    tracks: Vec<Track>,
    artist_votes: HashMap<String, i32>,
    lookup: HashMap<String, usize>,
    worker: Sender<Job>,
    messages: Receiver<(u64, Notice)>,
    generation: Arc<AtomicU64>,
    busy: bool,
    status: String,
    profile: Vec<f32>,
    animate: bool,
    playlist: bool,
    current: Option<String>,
    history: Vec<String>,
    player: Option<Player>,
    volume: f32,
    muted: bool,
    failed: HashSet<String>,
    tab: Tab,
    rows: Vec<usize>,
    scroll: f32,
    target_scroll: f32,
    thumb_grab: Option<f32>,
    drag_origin: Point,
    online: online::Online,
    page: Option<online::Query>,
    back_stack: Vec<Location>,
    forward_stack: Vec<Location>,
    artist_rows: Vec<usize>,
    queue_artist: Option<String>,
    page_scroll: f32,
    page_target: f32,
    page_max: f32,
    lyric_key: Option<String>,
    show_alternative: bool,
    selection: selection::Selection,
    mouse_shift: bool,
    search: Option<Search>,
    search_index: search::Index,
    search_artists: Vec<usize>,
    view: Viewport,
    buttons: Vec<(Rect, Action)>,
    pressed: Option<Action>,
    pointer: Point,
    art: ui::Artwork,
    drop_ready: bool,
    drop_target: Option<drop_target::Registration>,
    timer: bool,
    last_tick: std::time::Instant,
}
impl App {
    fn new(dir: PathBuf, initial: Vec<PathBuf>) -> Result<Self> {
        let db = library::open(&dir)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value REAL)")?;
        let volume = db
            .query_row("SELECT value FROM settings WHERE key='volume'", [], |r| {
                r.get::<_, f32>(0)
            })
            .unwrap_or(0.75)
            .clamp(0.0, 1.0);
        let muted = db
            .query_row("SELECT value!=0 FROM settings WHERE key='muted'", [], |r| {
                r.get::<_, bool>(0)
            })
            .unwrap_or(volume <= 0.);
        let volume = if volume > 0. { volume } else { 0.75 };
        let roots = library::roots(&db)?;
        let generation = Arc::new(AtomicU64::new(0));
        let (worker, jobs) = mpsc::channel();
        let (tx, messages) = mpsc::channel();
        let flag = generation.clone();
        std::thread::Builder::new()
            .name("music-index".into())
            .spawn(move || library::worker(jobs, flag, tx))?;
        let mut app = Self {
            online: online::Online::new(&dir)?,
            dir,
            db,
            roots,
            tracks: vec![],
            artist_votes: HashMap::new(),
            lookup: HashMap::new(),
            worker,
            messages,
            generation,
            busy: false,
            status: String::new(),
            profile: vec![],
            animate: false,
            playlist: false,
            current: None,
            history: vec![],
            player: None,
            volume,
            muted,
            failed: HashSet::new(),
            tab: Tab::ForYou,
            rows: vec![],
            scroll: 0.,
            target_scroll: 0.,
            thumb_grab: None,
            drag_origin: Point::new(0., 0.),
            page: None,
            back_stack: vec![],
            forward_stack: vec![],
            artist_rows: vec![],
            queue_artist: None,
            page_scroll: 0.,
            page_target: 0.,
            page_max: 0.,
            lyric_key: None,
            show_alternative: false,
            selection: Default::default(),
            mouse_shift: false,
            search: None,
            search_index: Default::default(),
            search_artists: vec![],
            view: Viewport::default(),
            buttons: vec![],
            pressed: None,
            pointer: Point::new(-1.0, -1.0),
            art: ui::Artwork::default(),
            drop_ready: false,
            drop_target: None,
            timer: false,
            last_tick: std::time::Instant::now(),
        };
        app.reload()?;
        library::write_likes(&app.db, &app.dir)?;
        if initial.is_empty() {
            if !app.roots.is_empty() {
                app.scan();
            }
        } else {
            app.add(initial)?;
        }
        Ok(app)
    }
    fn reload(&mut self) -> Result<()> {
        let votes = library::artist_votes(&self.db)?;
        self.tracks = library::tracks(&self.db, &votes)?;
        self.artist_votes = votes;
        self.search_index = search::Index::new(&self.tracks);
        self.lookup = self
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.path.clone(), i))
            .collect();
        if let Some(path) = self
            .current
            .as_ref()
            .filter(|p| !self.lookup.contains_key(*p))
        {
            if let Ok(rep)=self.db.query_row("SELECT path FROM catalogue WHERE k=(SELECT grp FROM identities WHERE path=?1) AND present=1",[path],|r|r.get::<_,String>(0)){
                self.current=Some(rep);
            }
        }
        self.refresh_artist();
        self.rank();
        Ok(())
    }
    fn rank(&mut self) {
        self.profile = library::profile(&self.tracks);
        let stamp = library::now();
        for t in &mut self.tracks {
            library::score(t, &self.profile, stamp);
        }
        self.list();
    }
    fn list(&mut self) {
        if let Some(search) = &self.search {
            (self.rows, self.search_artists) = self.search_index.find(&search.text);
            self.limit_scroll();
            return;
        }
        self.search_artists.clear();
        let mut ids = match self.tab {
            Tab::ForYou => library::recommended(&self.tracks, self.current.as_deref()),
            Tab::All => (0..self.tracks.len()).collect(),
            Tab::Liked => (0..self.tracks.len())
                .filter(|&i| self.tracks[i].vote == 1)
                .collect(),
        };
        if self.tab == Tab::All {
            ids.sort_by_cached_key(|&i| {
                (
                    self.tracks[i].title.to_lowercase(),
                    self.tracks[i].artist.to_lowercase(),
                )
            });
        }
        if self.tab == Tab::Liked {
            ids.sort_by_key(|&i| std::cmp::Reverse(self.tracks[i].voted));
        }
        self.rows = ids;
        self.limit_scroll();
    }
    fn visible_artists(&self) -> &[usize] {
        let Some(search) = &self.search else {
            return &[];
        };
        match search.filter {
            Filter::Artists => &self.search_artists,
            Filter::All if !search.text.trim().is_empty() => {
                &self.search_artists[..self.search_artists.len().min(2)]
            }
            _ => &[],
        }
    }
    fn row_count(&self) -> usize {
        if self
            .search
            .as_ref()
            .is_some_and(|s| s.filter == Filter::Artists)
        {
            self.search_artists.len()
        } else {
            self.visible_artists().len() + self.rows.len()
        }
    }
    fn reset_results(&mut self) {
        self.scroll = 0.;
        self.target_scroll = 0.;
        self.list();
    }
    fn start_search(&mut self) {
        if self.page.is_some() || self.search.is_none() {
            self.remember_location();
            self.enter_page(None, 0., false);
            self.tab = Tab::All;
            self.search = Some(Search::default());
            self.reset_results();
        }
        self.selection.clear();
        if let Some(search) = &mut self.search {
            search.focused = true;
            search.select_all();
        }
    }
    fn typing(&self) -> bool {
        self.page.is_none() && self.search.as_ref().is_some_and(|s| s.focused)
    }
    fn limit_scroll(&mut self) {
        let max = self.list_max_scroll();
        self.scroll = self.scroll.clamp(0., max);
        self.target_scroll = self.target_scroll.clamp(0., max);
    }
    fn list_max_scroll(&self) -> f32 {
        let l = ui::layout(self.view);
        (self.row_count() as f32 * 57. - (l.foot - l.start - 27.).max(1.)).max(0.)
    }
    fn scroll_geometry(&self) -> (f32, f32, f32, f32) {
        let l = ui::layout(self.view);
        let (top, height, max, pos) = if self.page.is_some() {
            (
                ui::PAGE_TOP,
                (l.foot - ui::PAGE_TOP - 19.).max(1.),
                self.page_max,
                self.page_scroll,
            )
        } else {
            let height = (l.foot - l.start - 27.).max(1.);
            (l.start, height, self.list_max_scroll(), self.scroll)
        };
        let thumb = (height * height / (height + max)).clamp(22.0_f32.min(height), height);
        (
            top + (height - thumb) * pos / max.max(1.),
            thumb,
            max,
            (height - thumb).max(1.),
        )
    }
    fn move_scrollbar(&mut self, y: f32) {
        let Some(grab) = self.thumb_grab else { return };
        let (_, _, max, travel) = self.scroll_geometry();
        let top = if self.page.is_some() {
            ui::PAGE_TOP
        } else {
            ui::layout(self.view).start
        };
        let offset = ((y - grab - top) / travel).clamp(0., 1.) * max;
        if self.page.is_some() {
            self.page_scroll = offset;
            self.page_target = offset;
        } else {
            self.scroll = offset;
            self.target_scroll = offset;
        }
    }
    fn location(&self) -> Location {
        Location {
            page: self.page.clone(),
            tab: self.tab,
            search: self.search.clone(),
            scroll: self.scroll,
            page_scroll: self.page_scroll,
            alternative: self.show_alternative,
        }
    }
    fn remember_location(&mut self) {
        self.back_stack.push(self.location());
        self.forward_stack.clear();
    }
    fn artist_tracks(&self, artist: &str) -> Vec<usize> {
        let artist = library::artist_key(artist);
        let mut rows: Vec<_> = self
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.credited_to(&artist))
            .map(|(i, _)| i)
            .collect();
        rows.sort_by_cached_key(|&i| {
            (
                self.tracks[i].title.to_lowercase(),
                self.tracks[i].album.to_lowercase(),
            )
        });
        rows
    }
    fn refresh_artist(&mut self) {
        self.artist_rows = match &self.page {
            Some(online::Query::Artist(a)) => self.artist_tracks(a),
            _ => vec![],
        };
    }
    fn enter_page(&mut self, page: Option<online::Query>, scroll: f32, alternative: bool) {
        self.lyric_key = page.as_ref().and_then(|q| {
            self.online.request(q.clone(), false);
            self.online.request_lyrics(q)
        });
        self.page = page;
        self.refresh_artist();
        self.selection.clear();
        self.pressed = None;
        self.thumb_grab = None;
        self.show_alternative = alternative;
        self.page_max = 0.;
        self.page_scroll = scroll;
        self.page_target = scroll;
    }
    fn show(&mut self, q: online::Query) {
        if self.page.as_ref() == Some(&q) {
            return;
        }
        self.remember_location();
        self.enter_page(Some(q), 0., false);
    }
    fn navigate(&mut self, forward: bool) {
        let page = if forward {
            self.forward_stack.pop()
        } else {
            self.back_stack.pop()
        };
        let Some(loc) = page else {
            return;
        };
        let current = self.location();
        if forward {
            self.back_stack.push(current);
        } else {
            self.forward_stack.push(current);
        }
        self.tab = loc.tab;
        self.search = loc.search;
        self.scroll = loc.scroll;
        self.target_scroll = loc.scroll;
        self.enter_page(loc.page, loc.page_scroll, loc.alternative);
        self.list();
    }
    fn output_volume(&self) -> f32 {
        if self.muted {
            0.
        } else {
            self.volume
        }
    }
    fn apply_volume(&self, save: bool) -> Result<()> {
        if let Some(p) = &self.player {
            p.volume(self.output_volume());
        }
        if save {
            self.db.execute(
                "INSERT OR REPLACE INTO settings(key,value) VALUES ('volume',?1),('muted',?2)",
                params![self.volume, self.muted],
            )?;
        }
        Ok(())
    }
    fn set_volume(&mut self, value: f32, save: bool) -> Result<()> {
        let level = value.clamp(0., 1.);
        self.muted = level <= f32::EPSILON;
        if !self.muted {
            self.volume = level;
        }
        self.apply_volume(save)
    }
    fn artist_vote(&mut self, value: i32) -> Result<()> {
        if let Some(online::Query::Artist(name)) = &self.page {
            let key = library::artist_key(name);
            let old = self.artist_votes.get(&key).copied().unwrap_or_default();
            let vote = if value == old { 0 } else { value };
            self.db.execute(
                "INSERT OR REPLACE INTO artists(name,vote) VALUES (?1,?2)",
                params![key, vote],
            )?;
            self.artist_votes.insert(key, vote);
            let skip = self
                .current
                .as_ref()
                .and_then(|p| self.lookup.get(p))
                .is_some_and(|i| self.artist_rows.contains(i) && vote < 0);
            for &i in &self.artist_rows {
                self.tracks[i].update_artist_vote(&self.artist_votes);
            }
            self.rank();
            if skip {
                if self.playing() {
                    self.next()?;
                } else {
                    self.player = None;
                }
                if self.player.is_none() {
                    self.current = None;
                    self.list();
                }
            }
        }
        Ok(())
    }
    fn scan(&mut self) {
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.busy = true;
        self.status = "Поиск музыки…".into();
        if let Some(hwnd) = rusterize::windows::current_window() {
            unsafe {
                self.timer = SetTimer(Some(hwnd), 73, 120, None) != 0;
            }
        }
        if self
            .worker
            .send(Job {
                dir: self.dir.clone(),
                roots: self.roots.clone(),
                generation,
            })
            .is_err()
        {
            self.busy = false;
            self.status = "Не удалось запустить индексатор".into();
        }
    }
    fn add(&mut self, paths: Vec<PathBuf>) -> Result<()> {
        let mut accepted = false;
        for path in paths.into_iter().filter(|p| p.is_dir()) {
            let p = std::fs::canonicalize(path)?;
            self.db.execute(
                "INSERT OR IGNORE INTO roots VALUES (?1)",
                [p.to_string_lossy()],
            )?;
            accepted = true;
        }
        if accepted {
            self.roots = library::roots(&self.db)?;
            self.scan();
        } else {
            self.status = "Перетащите папку с музыкой".into();
        }
        Ok(())
    }
    fn poll(&mut self) -> bool {
        let mut changed = self.online.poll();
        let mut reload = false;
        let mut rerank = false;
        let mut reorder = false;
        while let Ok((generation, msg)) = self.messages.try_recv() {
            if generation != self.generation.load(Ordering::Acquire) {
                continue;
            }
            changed = true;
            match msg {
                Notice::Catalog => reload = true,
                Notice::Progress(s) => self.status = s,
                Notice::Vector(path, v, s) => {
                    if let Some(&i) = self.lookup.get(&path) {
                        let t = &mut self.tracks[i];
                        t.vector = v;
                        t.style = s;
                        self.search_index.update_metadata(i, t);
                        library::score(t, &self.profile, library::now());
                        rerank |= t.vote != 0;
                        reorder = true;
                    }
                }
                Notice::Done(s) => {
                    self.busy = false;
                    self.status = s;
                    let _ = library::write_likes(&self.db, &self.dir);
                    reload = true;
                }
            }
        }
        if reload {
            if let Err(e) = self.reload() {
                self.status = e.to_string();
            }
        } else if rerank {
            self.rank();
        } else if reorder {
            self.list();
        }
        changed
    }
    fn featured(&self) -> Option<usize> {
        self.current
            .as_ref()
            .and_then(|p| self.lookup.get(p))
            .copied()
            .or_else(|| self.rows.first().copied())
    }
    fn playing(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|p| !p.paused() && !p.ended())
    }
    fn play(&mut self, i: usize, remember: bool) -> Result<()> {
        let track = &self.tracks[i];
        let path = track.path.clone();
        let voice = Player::open(Path::new(&path), self.output_volume(), track.secs)
            .with_context(|| format!("Не удалось воспроизвести «{}»", track.title))?;
        let stamp = library::now();
        self.db.execute(
            "UPDATE tracks SET plays=plays+1,last=?2 WHERE path=?1",
            params![path, stamp],
        )?;
        if remember {
            if let Some(prev) = self.current.as_ref().filter(|p| **p != path) {
                self.history.push(prev.clone());
            }
        }
        self.current = Some(path.clone());
        self.tracks[i].plays += 1;
        self.tracks[i].last = stamp;
        self.tracks[i].secs = voice.duration;
        self.player = Some(voice);
        self.failed.remove(&path);
        if !self.busy {
            self.status.clear();
        }
        library::score(&mut self.tracks[i], &self.profile, stamp);
        self.list();
        Ok(())
    }
    fn sequential_queue(&self) -> Option<Vec<usize>> {
        if let Some(name) = &self.queue_artist {
            let ids = self.artist_tracks(name);
            let start = ids
                .iter()
                .position(|&i| Some(&self.tracks[i].path) == self.current.as_ref())
                .map_or(0, |p| p + 1);
            Some(
                ids.into_iter()
                    .skip(start)
                    .filter(|&i| self.tracks[i].vote >= 0 && self.tracks[i].artist_vote >= 0)
                    .collect(),
            )
        } else if self.playlist
            && self
                .current
                .as_ref()
                .and_then(|p| self.lookup.get(p))
                .is_some_and(|&i| self.tracks[i].vote == 1)
        {
            let mut ids: Vec<_> = (0..self.tracks.len())
                .filter(|&i| self.tracks[i].vote == 1)
                .collect();
            ids.sort_by_key(|&i| std::cmp::Reverse(self.tracks[i].voted));
            let pos = ids
                .iter()
                .position(|&i| Some(&self.tracks[i].path) == self.current.as_ref())
                .unwrap_or(0);
            Some(ids.into_iter().skip(pos + 1).collect())
        } else {
            None
        }
    }
    fn next(&mut self) -> Result<()> {
        let mut queue = self.sequential_queue().map(Vec::into_iter);
        let mut last = None;
        loop {
            let next = match &mut queue {
                Some(queue) => queue.find(|&i| !self.failed.contains(&self.tracks[i].path)),
                None => library::pick_recommendation(
                    &self.tracks,
                    self.current.as_deref(),
                    &self.failed,
                    fastrand::f64(),
                ),
            };
            let Some(i) = next else { break };
            match self.play(i, true) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    self.failed.insert(self.tracks[i].path.clone());
                    last = Some(e);
                }
            }
        }
        self.player = None;
        if let Some(e) = last {
            return Err(e);
        }
        Ok(())
    }
    fn vote(&mut self, value: i32) -> Result<()> {
        let Some(i) = self.featured() else {
            return Ok(());
        };
        let t = &mut self.tracks[i];
        let vote = if t.vote == value { 0 } else { value };
        let stamp = library::now();
        self.db.execute(
            "UPDATE tracks SET vote=?2,voted=?3 WHERE path=?1 OR path IN (SELECT path FROM identities WHERE grp=(SELECT grp FROM identities WHERE path=?1))",
            params![t.path, vote, stamp],
        )?;
        t.vote = vote;
        t.voted = stamp;
        let skip = vote == -1 && Some(&t.path) == self.current.as_ref();
        self.rank();
        let playlist_result = library::write_likes(&self.db, &self.dir);
        if skip {
            if self.playing() {
                self.next()?;
            } else {
                self.player = None;
            }
            if self.player.is_none() {
                self.current = None;
                self.list();
            }
        }
        playlist_result
    }
    fn action(&mut self, a: Action, ctx: &mut rusterize::Context) -> Result<()> {
        match a {
            Action::Info(i) => {
                if let Some(t) = self.tracks.get(i) {
                    self.show(online::Query::track(t));
                }
            }
            Action::Artist(name) => {
                self.show(online::Query::Artist(name));
            }
            Action::ArtistVote(value) => self.artist_vote(value)?,
            Action::Back => self.navigate(false),
            Action::Mute => {
                self.muted = !self.muted;
                self.apply_volume(true)?;
            }
            Action::Source(url) => {
                if url.starts_with("https://") {
                    ctx.open_uri(url);
                }
            }
            Action::Alternative => {
                self.show_alternative = true;
                self.selection.clear();
            }
            Action::Title(_) | Action::Scrollbar => {}
            Action::Add => {
                ctx.file_dialog(FileDialog {
                    directory: true,
                    title: "Добавить папку с музыкой".into(),
                    ..Default::default()
                });
            }
            Action::Tab(t) => {
                if self.tab != t || self.search.is_some() || self.page.is_some() {
                    self.remember_location();
                }
                self.enter_page(None, 0., false);
                self.tab = t;
                self.search = None;
                self.reset_results();
            }
            Action::Search => self.start_search(),
            Action::SearchField => {}
            Action::ClearSearch => {
                if let Some(search) = &mut self.search {
                    search.focused = true;
                    search.select_all();
                    search.insert("");
                    self.reset_results();
                }
            }
            Action::Filter(filter) => {
                if let Some(search) = &mut self.search {
                    search.filter = filter;
                    self.scroll = 0.;
                    self.target_scroll = 0.;
                }
            }
            Action::Row(i) => {
                self.play(i, true)?;
                self.queue_artist = match &self.page {
                    Some(online::Query::Artist(a)) => Some(a.clone()),
                    _ => None,
                };
                self.playlist = self.queue_artist.is_none() && self.tab == Tab::Liked;
            }
            Action::Like => self.vote(1)?,
            Action::Dislike => self.vote(-1)?,
            Action::Play => {
                if let Some(p) = &self.player {
                    p.toggle()
                } else if let Some(i) = self.featured() {
                    self.queue_artist = None;
                    self.playlist = self.tab == Tab::Liked;
                    self.play(i, false)?;
                }
            }
            Action::Next => self.next()?,
            Action::Prev => {
                if self.player.as_ref().is_some_and(|p| p.position() > 3.0) {
                    self.player.as_ref().unwrap().seek(0.0)?;
                } else if let Some(i) = self
                    .history
                    .pop()
                    .and_then(|p| self.lookup.get(&p).copied())
                {
                    self.play(i, false)?;
                } else if let Some(p) = &self.player {
                    p.seek(0.0)?;
                }
            }
            Action::Seek | Action::Volume => self.slide(&a, self.pointer.x, true)?,
        }
        Ok(())
    }
    fn slide(&mut self, a: &Action, x: f32, commit: bool) -> Result<()> {
        if let Some((r, _)) = self.buttons.iter().find(|(_, item)| item == a) {
            let f = ((x - r.x) / r.width).clamp(0.0, 1.0);
            if *a == Action::Seek {
                if commit {
                    if let Some(p) = &self.player {
                        p.seek(f)?;
                    }
                }
            } else {
                self.set_volume(f, commit)?;
            }
        }
        Ok(())
    }
    fn hit(&self, p: Point) -> Option<Action> {
        self.buttons
            .iter()
            .rev()
            .find(|(r, _)| r.contains(p))
            .map(|(_, a)| a.clone())
    }
    fn interact(&mut self, event: Event, ctx: &mut rusterize::Context) -> Result<()> {
        match event {
            Event::Resize(v) => {
                self.view = v;
                self.limit_scroll();
            }
            Event::Frame { .. } => {
                if self.last_tick.elapsed().as_millis() < 32 {
                    return Ok(());
                }
                let dt = self.last_tick.elapsed().as_secs_f32();
                self.last_tick = std::time::Instant::now();
                if self.selection.body_drag() {
                    let bottom = ui::layout(self.view).foot - 19.;
                    let speed = if self.pointer.y < ui::PAGE_TOP + 12. {
                        -360.
                    } else if self.pointer.y > bottom - 12. {
                        360.
                    } else {
                        0.
                    };
                    self.page_target = (self.page_target + speed * dt).clamp(0., self.page_max);
                    if speed != 0. {
                        self.selection.drag(self.pointer);
                    }
                }
                let a = 1. - (-15. * dt).exp();
                for (pos, target) in [
                    (&mut self.scroll, self.target_scroll),
                    (&mut self.page_scroll, self.page_target),
                ] {
                    *pos += (target - *pos) * a;
                    if (*pos - target).abs() < 0.45 {
                        *pos = target;
                    }
                }
                if let Some(p) = self.player.as_mut() {
                    p.update();
                    if p.ended() {
                        self.next()?;
                    }
                }
            }
            Event::Pointer {
                phase,
                position,
                buttons,
                ..
            } => {
                self.pointer = position;
                let hit = self.hit(position);
                if matches!(phase, PointerPhase::Move) {
                    self.selection
                        .cursor(position, hit == Some(Action::SearchField), ctx);
                }

                match phase {
                    PointerPhase::Down if buttons & 1 != 0 => {
                        if let Some(search) = &mut self.search {
                            match hit {
                                Some(Action::SearchField) => {
                                    let pos = ui::query_hit(search, self.view, position.x);
                                    search.focused = true;
                                    search.move_to(pos, self.mouse_shift);
                                }
                                Some(
                                    Action::Filter(_) | Action::ClearSearch | Action::Scrollbar,
                                ) => {}
                                _ => search.focused = false,
                            }
                        }
                        if self.mouse_shift && self.selection.start_field(position) {
                            self.pressed = None;
                            return Ok(());
                        }
                        self.selection.leave_field();
                        if self.page.is_some()
                            && !matches!(
                                hit,
                                Some(Action::Source(_) | Action::Alternative | Action::Scrollbar)
                            )
                        {
                            self.selection.begin(position);
                        }
                        self.drag_origin = position;
                        self.pressed = hit;
                        if self.pressed == Some(Action::Scrollbar) {
                            let (top, height, _, _) = self.scroll_geometry();
                            self.thumb_grab =
                                Some(if position.y >= top && position.y <= top + height {
                                    position.y - top
                                } else {
                                    height / 2.
                                });
                            self.move_scrollbar(position.y);
                        }
                    }
                    PointerPhase::Move
                        if self.pressed == Some(Action::SearchField) && buttons & 1 != 0 =>
                    {
                        if let Some(search) = &mut self.search {
                            search.move_to(ui::query_hit(search, self.view, position.x), true);
                        }
                    }
                    PointerPhase::Move if self.selection.dragging && buttons & 1 != 0 => {
                        self.selection.drag(position);
                        if self.selection.moved() {
                            self.pressed = None;
                        }
                    }
                    PointerPhase::Move if self.thumb_grab.is_some() => {
                        self.move_scrollbar(position.y)
                    }
                    PointerPhase::Move
                        if matches!(self.pressed, Some(Action::Title(_) | Action::Row(_)))
                            && buttons & 1 != 0 =>
                    {
                        if (position.x - self.drag_origin.x)
                            .abs()
                            .max((position.y - self.drag_origin.y).abs())
                            >= 6.
                        {
                            if let Some(Action::Title(i) | Action::Row(i)) = self.pressed.take() {
                                if let Some(t) = self.tracks.get(i) {
                                    shell_drag::queue(&t.path)?;
                                }
                            }
                        }
                    }
                    PointerPhase::Move if self.pressed == Some(Action::Volume) => {
                        self.slide(&Action::Volume, position.x, false)?
                    }
                    PointerPhase::Up => {
                        self.selection.dragging = false;
                        self.thumb_grab = None;
                        if let Some(a) = self.pressed.take() {
                            if matches!(a, Action::Seek | Action::Volume)
                                || Some(&a) == hit.as_ref()
                            {
                                self.action(a, ctx)?;
                            }
                        }
                    }
                    PointerPhase::Cancel => {
                        self.selection.dragging = false;
                        self.pressed = None;
                        self.thumb_grab = None;
                    }
                    _ => {}
                }
            }
            Event::Scroll { position, delta } => {
                if position.x >= ui::layout(self.view).split {
                    let distance = delta.y * if delta.y.abs() <= 4. { 49. } else { 1.15 };
                    if self.page.is_some() {
                        self.page_target = (self.page_target + distance).clamp(0., self.page_max);
                    } else {
                        self.target_scroll += distance;
                        self.limit_scroll();
                    }
                }
            }
            Event::Key {
                key: key @ (Key::Up | Key::Down),
                pressed: true,
                modifiers,
                ..
            } if !modifiers.control && !modifiers.alt && !modifiers.meta => {
                let delta = if key == Key::Up { 0.05 } else { -0.05 };
                self.set_volume((self.output_volume() + delta).clamp(0., 1.), true)?;
            }
            Event::Key {
                key: Key::Unknown(70),
                pressed: true,
                repeat: false,
                modifiers,
            } if modifiers.control => self.start_search(),
            Event::Key {
                key: Key::Escape,
                pressed: true,
                repeat: false,
                ..
            } if self.page.is_some() || self.search.is_some() => self.navigate(false),
            Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
            } if self.typing() => {
                if key == Key::Enter && !repeat {
                    if self
                        .search
                        .as_ref()
                        .is_some_and(|s| s.filter == Filter::Artists)
                    {
                        if let Some(&id) = self.search_artists.first() {
                            self.action(
                                Action::Artist(self.search_index.artists[id].name.clone()),
                                ctx,
                            )?;
                        }
                    } else if let Some(&i) = self.rows.first() {
                        self.action(Action::Row(i), ctx)?;
                        if let Some(search) = &mut self.search {
                            search.focused = false;
                        }
                    }
                } else if self
                    .search
                    .as_mut()
                    .is_some_and(|s| s.edit(key, modifiers, ctx))
                {
                    self.reset_results();
                }
            }
            Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
            } => {
                if (self.page.is_some() || self.selection.active_field.is_some())
                    && modifiers.control
                    && key == Key::Unknown(65)
                {
                    self.selection.all();
                } else if (self.page.is_some() || self.selection.active_field.is_some())
                    && modifiers.control
                    && key == Key::Unknown(67)
                {
                    if let Some(text) = self.selection.copied() {
                        ctx.write_clipboard(text);
                    }
                } else {
                    match key {
                        Key::Unknown(77)
                            if !modifiers.alt && !modifiers.control && !modifiers.meta =>
                        {
                            self.action(Action::Mute, ctx)?
                        }
                        Key::Space => self.action(Action::Play, ctx)?,
                        Key::Right => self.next()?,
                        Key::Left => self.action(Action::Prev, ctx)?,
                        Key::Unknown(79) if modifiers.control => self.action(Action::Add, ctx)?,
                        _ => {}
                    }
                }
            }
            Event::Text(text)
            | Event::NativeResult {
                result: Ok(NativeResponse::Text(text)),
                ..
            } if self.typing() => {
                if let Some(search) = &mut self.search {
                    search.insert(&text);
                    self.reset_results();
                }
            }
            Event::NativeResult { result, .. } => match result {
                Ok(NativeResponse::Paths(paths)) if !paths.is_empty() => self.add(paths)?,
                Err(e) => self.status = e.to_string(),
                _ => {}
            },
            Event::Focus(false) | Event::Suspend => {
                self.selection.dragging = false;
                self.pressed = None;
                self.thumb_grab = None;
            }
            _ => {}
        }
        Ok(())
    }
}
impl Application for App {
    fn window_options(&self) -> WindowOptions {
        WindowOptions {
            title: "Muzer".into(),
            size: Size::new(1120.0, 760.0),
            min_size: Size::new(720.0, 570.0),
            title_bar: TitleBarStyle::colors(Color::hex(0x151716), Color::hex(0xf6f2e9)),
            ..Default::default()
        }
    }
    fn native_event(&mut self, m: WindowMessage) -> Option<LRESULT> {
        unsafe {
            let direction = match m.message {
                WM_XBUTTONDOWN | WM_XBUTTONDBLCLK | WM_XBUTTONUP => {
                    match (m.wparam.0 >> 16) as u16 {
                        XBUTTON1 | XBUTTON2 if m.message == WM_XBUTTONUP => {
                            return Some(LRESULT(1))
                        }
                        XBUTTON1 => Some(false),
                        XBUTTON2 => Some(true),
                        _ => None,
                    }
                }
                WM_APPCOMMAND => match (m.lparam.0 >> 16) & 0x0fff {
                    1 => Some(false),
                    2 => Some(true),
                    _ => None,
                },
                _ => None,
            };
            if let Some(forward) = direction {
                self.navigate(forward);
                let _ = InvalidateRect(Some(m.hwnd), None, false);
                return Some(LRESULT(1));
            }
            if m.message == WM_LBUTTONDOWN {
                self.mouse_shift = m.wparam.0 & 4 != 0;
            }
            if !self.drop_ready {
                shell_drag::install(m.hwnd);
                DragAcceptFiles(m.hwnd, true);
                self.drop_target = drop_target::Registration::new(m.hwnd).ok();
                self.drop_ready = true;
            }
            if m.message == WM_CLOSE {
                self.drop_target.take();
            }
            if m.message == WM_DROPFILES || m.message == drop_target::DROPPED {
                let paths = if m.message == WM_DROPFILES {
                    let drop = HDROP(m.wparam.0 as _);
                    let paths = drop_target::paths(drop);
                    DragFinish(drop);
                    paths
                } else {
                    self.drop_target
                        .as_ref()
                        .and_then(|d| d.queue.try_recv().ok())
                        .unwrap_or_default()
                };
                if let Err(e) = self.add(paths) {
                    self.status = e.to_string();
                }
                let _ = InvalidateRect(Some(m.hwnd), None, false);
            }
            if m.message == WM_TIMER && m.wparam.0 == 73 && self.poll() {
                let _ = InvalidateRect(Some(m.hwnd), None, false);
            }
            let needs_timer = self.busy || self.online.busy();
            if self.timer != needs_timer {
                if needs_timer {
                    self.timer = SetTimer(Some(m.hwnd), 73, 120, None) != 0;
                } else {
                    let _ = KillTimer(Some(m.hwnd), 73);
                    self.timer = false;
                }
            }
            if m.message == WM_DROPFILES
                || m.message == drop_target::DROPPED
                || (m.message == WM_TIMER && m.wparam.0 == 73)
            {
                return Some(LRESULT(0));
            }
        }
        None
    }
    fn event(&mut self, e: Event, c: &mut rusterize::Context) {
        let frame = matches!(e, Event::Frame { .. });
        if let Err(err) = self.interact(e, c) {
            self.status = format!("{err:#}");
        }
        let animate = self.player.as_ref().is_some_and(|p| !p.paused())
            || self.scroll != self.target_scroll
            || self.page_scroll != self.page_target
            || self.selection.body_drag();
        if animate != self.animate {
            self.animate = animate;
            c.set_animation(animate);
        }
        if !frame {
            c.request_redraw();
        }
    }
    fn draw(&mut self, c: &mut Canvas<'_>, v: Viewport) {
        ui::draw(self, c, v)
    }
}
fn start() -> Result<()> {
    let dir = std::env::var_os("MUZER_DATA")
        .or_else(|| std::env::var_os("VOLNA_DATA"))
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default());
            let old = base.join("Volna");
            if old.join("library.sqlite").exists() {
                old
            } else {
                base.join("Muzer")
            }
        });
    let app = App::new(
        dir,
        std::env::args_os().skip(1).map(PathBuf::from).collect(),
    )?;
    rusterize::run_app(app)?;
    Ok(())
}
fn main() {
    if let Err(e) = start() {
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(format!("{e:#}")),
                &HSTRING::from("Muzer"),
                MB_ICONERROR,
            );
        }
    }
}
