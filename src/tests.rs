use super::*;
use std::{
    fs,
    time::{Duration, Instant},
};

#[test]
fn support_button_opens_boosty_at_each_header_width() {
    let dir = std::env::temp_dir().join(format!(
        "muzer-support-{}-{}",
        std::process::id(),
        library::now()
    ));
    let mut engine = Engine::new(App::new(dir.clone(), vec![]).unwrap());
    for (width, center_x) in [(720., 635.), (1120., 905.), (1280., 1065.)] {
        engine.dispatch(Event::Resize(Viewport::new(width, 760., 1.)));
        engine.frame(0.).unwrap();
        for (phase, buttons) in [(PointerPhase::Down, 1), (PointerPhase::Up, 0)] {
            engine.dispatch(Event::Pointer {
                id: 0,
                phase,
                position: Point::new(center_x, 36.),
                buttons,
            });
        }
        assert!(
            matches!(engine.pop_native_request(), Some((_, native::NativeRequest::OpenUri(url))) if url == "https://boosty.to/usbashka")
        );
        assert!(engine.pop_native_request().is_none());
    }
    drop(engine);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn copy_selection_from_a_rendered_card() {
    let dir = std::env::temp_dir().join(format!(
        "muzer-selection-{}-{}",
        std::process::id(),
        library::now()
    ));
    let mut app = App::new(dir.clone(), vec![]).unwrap();
    let page = online::Query::Artist("Проверка".into());
    let body = "Линия со знаком 🎵 и буквой Ё.\n\nВторой абзац с текстом.";
    app.online.entries.insert(
        page.key(),
        online::Info {
            text: body.into(),
            expires: i64::MAX,
            ..Default::default()
        },
    );
    app.page = Some(page);
    let mut engine = Engine::new(app);
    engine.dispatch(Event::Resize(Viewport::new(1120., 760., 1.)));
    engine.frame(0.).unwrap();
    let send = |engine: &mut Engine<App>, key| {
        engine.dispatch(Event::Key {
            key: Key::Unknown(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers {
                control: true,
                ..Default::default()
            },
        })
    };
    let clipboard = |engine: &mut Engine<App>| {
        while let Some((_, r)) = engine.pop_native_request() {
            if let native::NativeRequest::WriteClipboard(s) = r {
                return s;
            }
        }
        panic!("No clipboard write from Ctrl+C")
    };
    for (phase, x, y, buttons) in [
        (PointerPhase::Down, 413., 215., 1),
        (PointerPhase::Move, 539., 215., 1),
        (PointerPhase::Up, 539., 215., 0),
    ] {
        engine.dispatch(Event::Pointer {
            id: 0,
            phase,
            position: Point::new(x, y),
            buttons,
        });
    }
    send(&mut engine, 67);
    let copied = clipboard(&mut engine);
    assert!(
        copied.starts_with("Линия") && body.starts_with(&copied) && copied.len() < body.len(),
        "{copied}"
    );
    send(&mut engine, 65);
    send(&mut engine, 67);
    assert_eq!(clipboard(&mut engine), format!("Проверка\n\n{body}"));
    drop(engine);
    for name in ["library.sqlite", "Лайки.m3u8"] {
        fs::remove_file(dir.join(name)).unwrap();
    }
    for name in ["covers", "online"] {
        fs::remove_dir(dir.join(name)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

fn test_track(name: &str, index: usize, vote: i32) -> Track {
    let mut vector = vec![0.0; analysis::DIM];
    vector[index] = 1.0;
    Track {
        path: name.into(),
        title: name.into(),
        artist: String::new(),
        credits: Vec::new(),
        album: String::new(),
        secs: 10.,
        cover: String::new(),
        embedded: false,
        artist_vote: 0,
        lang: String::new(),
        style: String::new(),
        vector,
        vote,
        plays: 0,
        last: 0,
        voted: 0,
        score: 0.0,
    }
}
#[test]
fn global_search_restores_the_query_and_finds_guest_artists() {
    let dir = std::env::temp_dir().join(format!("muzer-search-{}", fastrand::u64(..)));
    let mut app = App::new(dir.clone(), vec![]).unwrap();
    app.db
        .execute_batch(
            "
        INSERT INTO tracks(path,stamp,title,artist,album,secs,cover,embedded,vote) VALUES
          ('a','1','Прованс','Ёлка','Поп',5,'','a',0),
          ('b','1','Звёзды','Север (Feat. Ёлка)','',5,'','b',0),
          ('c','1','Прованс Live','Юг','',5,'','c',1);
        INSERT INTO file_credits VALUES('a','1','[\"Ёлка\",\"Гость\"]');",
        )
        .unwrap();
    app.reload().unwrap();
    app.current = Some("a".into());
    app.tab = Tab::Liked;
    app.list();
    assert_eq!(app.rows, [2]);
    let mut ctx = rusterize::Context::default();
    let ctrl = |key| Event::Key {
        key: Key::Unknown(key),
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            control: true,
            ..Default::default()
        },
    };
    app.interact(ctrl(70), &mut ctx).unwrap();
    app.interact(Event::Text("проВАНС".into()), &mut ctx)
        .unwrap();
    assert_eq!(app.rows, [0, 2]);
    app.interact(ctrl(65), &mut ctx).unwrap();
    app.interact(Event::Text("елка   звез".into()), &mut ctx)
        .unwrap();
    assert_eq!(app.rows, [1]);
    assert!(app.search_artists.is_empty());
    app.interact(ctrl(70), &mut ctx).unwrap();
    app.interact(Event::Text("елка".into()), &mut ctx).unwrap();
    assert_eq!(app.row_count(), 3);
    assert_eq!(app.search_artists.len(), 1);
    let artist = &app.search_index.artists[app.search_artists[0]];
    assert_eq!((&*artist.name, artist.count), ("Ёлка", 2));
    app.action(Action::Filter(Filter::Artists), &mut ctx)
        .unwrap();
    assert_eq!(app.row_count(), 1);
    app.interact(ctrl(70), &mut ctx).unwrap();
    app.interact(Event::Text("гост".into()), &mut ctx).unwrap();
    let guest = online::Query::Artist("Гость".into());
    app.online.entries.insert(
        guest.key(),
        online::Info {
            expires: i64::MAX,
            ..Default::default()
        },
    );
    app.interact(
        Event::Key {
            key: Key::Enter,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        },
        &mut ctx,
    )
    .unwrap();
    assert_eq!(app.page.as_ref(), Some(&guest));
    assert_eq!(app.artist_rows, [0]);
    app.artist_vote(-1).unwrap();
    app.reload().unwrap();
    assert_eq!(app.tracks[0].artist_vote, -1);
    assert!(!library::recommended(&app.tracks, None).contains(&0));
    app.navigate(false);
    assert_eq!(app.search.as_ref().unwrap().text, "гост");
    assert_eq!(app.row_count(), 1);
    app.navigate(false);
    assert!(app.search.is_none() && app.tab == Tab::Liked);
    assert_eq!(app.rows, [2]);
    drop(app);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn votes_and_history_change_the_recommendation_order() {
    let mut tracks = vec![
        test_track("liked", 0, 1),
        test_track("similar", 0, 0),
        test_track("hidden", 1, -1),
        test_track("similar to hidden", 1, 0),
        test_track("unrelated", 2, 0),
        test_track("heard", 0, 0),
    ];
    let now = library::now();
    tracks[5].plays = 3;
    tracks[5].last = now;
    let p = library::profile(&tracks);
    for t in &mut tracks {
        library::score(t, &p, now);
    }
    assert!(tracks[1].score > tracks[4].score && tracks[4].score > tracks[3].score);
    assert!(tracks[1].score > tracks[5].score);
    let ids = library::recommended(&tracks, Some("liked"));
    assert_eq!(ids[0], 1);
    assert!(!ids.contains(&2));
    assert!(!ids.contains(&0));
    tracks[4].artist_vote = 1;
    let before = tracks[4].score;
    library::score(&mut tracks[4], &p, now);
    assert_eq!(tracks[4].score, before + 20.);
    tracks[4].artist_vote = -1;
    assert!(!library::recommended(&tracks, None).contains(&4));
    assert_eq!(library::language("Моя весна"), "Русский");
    assert_eq!(library::language("The Quiet Night"), "Английский");
    assert_eq!(library::language("02"), "");
}

#[test]
fn next_recommendation_draws_only_playable_tracks_in_proportion_to_scores() {
    let mut tracks: Vec<_> = [
        "low",
        "high",
        "current",
        "hidden track",
        "hidden artist",
        "broken",
    ]
    .into_iter()
    .map(|name| test_track(name, 0, 0))
    .collect();
    for (t, score) in tracks.iter_mut().zip([20., 80., 200., -500., 200., 200.]) {
        t.score = score;
    }
    tracks[3].vote = -1;
    tracks[4].artist_vote = -1;
    let failed = HashSet::from(["broken".to_owned()]);
    let draw = |tracks: &[Track], roll| {
        library::pick_recommendation(tracks, Some("current"), &failed, roll)
    };
    let mut counts = [0; 6];
    for ticket in 0..100 {
        counts[draw(&tracks, (ticket as f64 + 0.5) / 100.).unwrap()] += 1;
    }
    assert_eq!(counts, [20, 80, 0, 0, 0, 0]);

    tracks[0].score = -2.;
    tracks[1].score = 0.;
    assert_eq!(draw(&tracks, 0.249), Some(0));
    assert_eq!(draw(&tracks, 0.25), Some(1));
    tracks[1].score = -2.;
    assert_eq!(draw(&tracks, 0.499), Some(0));
    assert_eq!(draw(&tracks, 0.5), Some(1));
    tracks[0].vote = -1;
    assert_eq!(draw(&tracks, 0.), Some(1));
    tracks[1].vote = -1;
    assert_eq!(draw(&tracks, 0.5), None);
    assert_eq!(draw(&[], 0.), None);
}

#[test]
fn legacy_profile_keeps_ratings_and_uses_the_available_copy() {
    let dir = std::env::temp_dir().join(format!(
        "muzer-migration-{}-{}",
        std::process::id(),
        library::now()
    ));
    fs::create_dir_all(&dir).unwrap();
    let old = Connection::open(dir.join("library.sqlite")).unwrap();
    old.execute_batch("CREATE TABLE roots(path TEXT PRIMARY KEY COLLATE NOCASE);
        INSERT INTO roots VALUES('Music');
        CREATE TABLE tracks(path TEXT PRIMARY KEY COLLATE NOCASE, stamp TEXT NOT NULL, title TEXT NOT NULL, artist TEXT, album TEXT, secs REAL, cover TEXT, embedded TEXT, style TEXT DEFAULT '', vector BLOB, vote INTEGER DEFAULT 0, plays INTEGER DEFAULT 0, last INTEGER DEFAULT 0, voted INTEGER DEFAULT 0, present INTEGER DEFAULT 1);
        INSERT INTO tracks(path,stamp,title,artist,album,secs,cover,embedded,vote,plays,last,voted,present) VALUES
        ('old.flac','a','ß äî ñë¸ç','Artist','Album',40,'','',1,5,20,30,0),
        ('copy.flac','b','ß äî ñë¸ç','Artist','Album',40,'sidecar','embedded',0,2,40,0,1);").unwrap();
    drop(old);
    let db = library::open(&dir).unwrap();
    db.execute_batch("INSERT INTO identities(path,stamp,grp) VALUES('old.flac','a','group'),('copy.flac','b','group');").unwrap();
    let tracks = library::tracks(&db, &library::artist_votes(&db).unwrap()).unwrap();
    assert_eq!(library::roots(&db).unwrap(), [PathBuf::from("Music")]);
    assert_eq!(tracks.len(), 1);
    let t = &tracks[0];
    assert_eq!(
        (&*t.title, &*t.cover, t.vote, t.plays, t.last),
        ("Я до слёз", "embedded", 1, 7, 40)
    );
    library::write_likes(&db, &dir).unwrap();
    let list = fs::read_to_string(dir.join("Лайки.m3u8")).unwrap();
    assert!(list.contains("Я до слёз") && list.contains("copy.flac") && !list.contains("old.flac"));
    drop(db);
    for file in [dir.join("library.sqlite"), dir.join("Лайки.m3u8")] {
        fs::remove_file(file).unwrap();
    }
    fs::remove_dir(dir.join("covers")).unwrap();
    fs::remove_dir(dir).unwrap();
}

// Exercises Windows' real HDROP ownership and window-message dispatch on the UI thread.
#[test]
#[ignore = "opens a native Windows test window"]
fn windows_folder_drop() {
    use rusterize::windows::api::{
        core::HSTRING,
        Win32::{
            Foundation::{LPARAM, WPARAM},
            System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        },
    };
    use std::os::windows::ffi::OsStrExt;
    let data = std::env::temp_dir().join(format!(
        "volna-drop-test-{}-{}",
        std::process::id(),
        library::now()
    ));
    let root = data.join("Музыка");
    let album = root.join("Альбом");
    fs::create_dir_all(&album).unwrap();
    fs::write(
        album.join("Fixture.mp3"),
        include_bytes!("../vendor/rusterize/examples/media/assets/demo.mp3"),
    )
    .unwrap();
    let dir = data.join("profile");
    let app = App::new(dir.clone(), vec![]).unwrap();
    struct DropTestApp(App, String);
    impl Application for DropTestApp {
        fn window_options(&self) -> WindowOptions {
            self.0.window_options().with_title(&self.1)
        }
        fn native_event(&mut self, m: WindowMessage) -> Option<LRESULT> {
            self.0.native_event(m)
        }
        fn event(&mut self, e: Event, c: &mut rusterize::Context) {
            self.0.event(e, c)
        }
        fn draw(&mut self, c: &mut Canvas, v: Viewport) {
            self.0.draw(c, v)
        }
    }
    let title = format!("Volna test {}", std::process::id());
    let thread_title = title.clone();
    let test = std::thread::spawn(move || unsafe {
        let deadline = Instant::now() + Duration::from_secs(30);
        let hwnd = loop {
            if let Ok(hwnd) = FindWindowW(None, &HSTRING::from(&thread_title)) {
                break hwnd;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(40));
        };
        let units: Vec<_> = root.as_os_str().encode_wide().chain([0, 0]).collect();
        let mut bytes = Vec::new();
        for n in [20u32, 0, 0, 0, 1] {
            bytes.extend(n.to_le_bytes());
        }
        for n in units {
            bytes.extend(n.to_le_bytes());
        }
        let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
        let target = GlobalLock(mem) as *mut u8;
        assert!(!target.is_null());
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
        let _ = GlobalUnlock(mem);
        PostMessageW(Some(hwnd), WM_DROPFILES, WPARAM(mem.0 as usize), LPARAM(0)).unwrap();
        let db = library::open(&dir).unwrap();
        let mut passed = false;
        while Instant::now() < deadline {
            if db
                .query_row(
                    "SELECT count(*) FROM tracks WHERE length(vector)=5120 AND style<>''",
                    [],
                    |r| r.get::<_, usize>(0),
                )
                .unwrap_or(0)
                == 1
            {
                passed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
        assert!(passed, "folder drop / analysis did not finish");
    });
    rusterize::run_app(DropTestApp(app, title)).unwrap();
    test.join().unwrap();
}
