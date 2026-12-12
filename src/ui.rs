use crate::{
    library,
    player::BANDS,
    search::{Filter, Search},
    App,
};
use rusterize::*;
use std::collections::HashMap;

const BG: Color = Color::hex(0x151716);
const SIDE: Color = Color::hex(0x1b1e1c);
const PANEL: Color = Color::hex(0x252925);
const LINE: Color = Color::hex(0x373c36);
const TEXT: Color = Color::hex(0xf1eee4);
const MUTED: Color = Color::hex(0xa6ada2);
const FAINT: Color = Color::hex(0x788377);
const ORANGE: Color = Color::hex(0xffa66d);
const MINT: Color = Color::hex(0xc2d6a5);
const SIDEBAR_BORDER: f32 = 1.;
const COVER_RADIUS: f32 = 4.;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    ForYou,
    All,
    Liked,
}
#[derive(Clone, PartialEq)]
pub enum Action {
    Add,
    Tab(Tab),
    Search,
    SearchField,
    ClearSearch,
    Filter(Filter),
    Row(usize),
    Title(usize),
    Info(usize),
    Artist(String),
    ArtistVote(i32),
    Source(String),
    Alternative,
    Back,
    Scrollbar,
    Like,
    Dislike,
    Play,
    Prev,
    Next,
    Seek,
    Volume,
    Mute,
}
#[derive(Default)]
pub struct Artwork(
    HashMap<(String, bool), Option<Image>>,
    Option<(String, Image)>,
);
impl Artwork {
    fn portrait(&mut self, path: &str) -> Option<&Image> {
        if self.1.as_ref().is_none_or(|(p, _)| p != path) {
            let bitmap = image::open(path).ok()?.thumbnail(320, 320).to_rgba8();
            self.1 = Some((
                path.to_owned(),
                Image::rgba(bitmap.width(), bitmap.height(), bitmap.into_raw()).ok()?,
            ));
        }
        self.1.as_ref().map(|(_, i)| i)
    }
    fn get(&mut self, path: &str, small: bool) -> Option<Image> {
        if path.is_empty() {
            return None;
        }
        let key = (path.to_owned(), small);
        if !self.0.contains_key(&key) {
            if self.0.len() > 160 {
                self.0.clear();
            }
            let img = image::open(path).ok().and_then(|i| {
                let s = if small { 80 } else { 480 };
                let crop = i
                    .resize_to_fill(s, s, image::imageops::FilterType::Triangle)
                    .into_rgba8();
                Image::rgba(s, s, crop.into_raw()).ok()
            });
            self.0.insert(key.clone(), img);
        }
        self.0.get(&key).cloned().flatten()
    }
}
pub struct Layout {
    pub split: f32,
    margin: f32,
    pub capacity: usize,
    pub foot: f32,
    pub start: f32,
}
pub fn layout(v: Viewport) -> Layout {
    let foot = (v.size.height - 82.0).max(400.0);
    let start = 163.0;
    let margin = if v.size.width < 850. { 18. } else { 29. };
    // Keep room below the cover for the title, controls and visualizer in short windows.
    let max_cover = foot - SIDEBAR_BORDER - margin - 192.;
    Layout {
        split: (v.size.width * 0.342)
            .clamp(245.0, 410.0)
            .round()
            .min(max_cover + 2. * margin),
        margin,
        capacity: ((foot - start - 27.0) / 57.0).floor().max(1.0) as usize,
        foot,
        start,
    }
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, w.max(0.0), h.max(0.0))
}
fn txt(c: &mut Canvas, s: &str, x: f32, baseline: f32, size: f32, color: Color, bold: bool) {
    let st = TextStyle::new(size, color).font("Segoe UI");
    c.text(s, (x, baseline), if bold { st.bold() } else { st });
}
fn clipped(c: &mut Canvas, s: &str, r: Rect, size: f32, color: Color, bold: bool) {
    if r.width > 0.0 {
        c.with_save(|c| {
            c.clip(r);
            txt(c, s, r.x, r.y + size + 2.0, size, color, bold);
        });
    }
}
fn path(c: &mut Canvas, pts: &[(f32, f32)], color: Color, width: f32, fill: bool) {
    if let Some((first, rest)) = pts.split_first() {
        let mut p = Path::builder().move_to(*first);
        for pt in rest {
            p = p.line_to(*pt);
        }
        if fill {
            c.fill(p.close().build(), color)
        } else {
            c.stroke(p.build(), color, width)
        }
    }
}
fn icon(c: &mut Canvas, kind: &str, x: f32, y: f32, s: f32, col: Color) {
    let sc = s / 24.0;
    let mut draw = |pts: &[(f32, f32)], fill: bool| {
        let pts: Vec<_> = pts.iter().map(|(a, b)| (x + a * sc, y + b * sc)).collect();
        path(c, &pts, col, 1.65 * sc, fill)
    };
    match kind {
        "add" => {
            draw(
                &[
                    (2., 7.),
                    (8., 7.),
                    (10., 10.),
                    (22., 10.),
                    (21., 21.),
                    (3., 21.),
                    (2., 7.),
                ],
                false,
            );
            draw(&[(15., 3.), (15., 9.)], false);
            draw(&[(12., 6.), (18., 6.)], false);
        }
        "folder" => {
            draw(
                &[
                    (2., 6.),
                    (9., 6.),
                    (11., 9.),
                    (22., 9.),
                    (21., 20.),
                    (3., 20.),
                    (2., 6.),
                ],
                false,
            );
        }
        "heart" | "heart-fill" => draw(
            &[
                (12., 21.),
                (3., 12.),
                (2., 9.),
                (3., 6.),
                (5., 4.),
                (8., 4.),
                (12., 7.),
                (16., 4.),
                (19., 4.),
                (21., 6.),
                (22., 9.),
                (21., 12.),
                (12., 21.),
            ],
            kind == "heart-fill",
        ),
        "hide" => {
            c.stroke(
                Shape::Ellipse(rect(x + 3. * sc, y + 3. * sc, 18. * sc, 18. * sc)),
                col,
                1.6 * sc,
            );
            c.line(
                (x + 7. * sc, y + 12. * sc),
                (x + 17. * sc, y + 12. * sc),
                col,
                1.6 * sc,
            );
        }
        "search" => {
            c.stroke(
                Shape::Ellipse(rect(x + 3. * sc, y + 3. * sc, 13. * sc, 13. * sc)),
                col,
                1.8 * sc,
            );
            c.line(
                (x + 15. * sc, y + 15. * sc),
                (x + 21. * sc, y + 21. * sc),
                col,
                1.8 * sc,
            );
        }
        "pause" => {
            c.rounded_rect(rect(x + 5. * sc, y + 3. * sc, 5. * sc, 18. * sc), sc, col);
            c.rounded_rect(rect(x + 14. * sc, y + 3. * sc, 5. * sc, 18. * sc), sc, col);
        }
        "play" => draw(&[(6., 3.), (21., 12.), (6., 21.)], true),
        "prev" => {
            draw(&[(18., 4.), (6., 12.), (18., 20.)], true);
            draw(&[(5., 4.), (5., 20.)], false);
        }
        "next" => {
            draw(&[(6., 4.), (18., 12.), (6., 20.)], true);
            draw(&[(19., 4.), (19., 20.)], false);
        }
        "volume" | "muted" => {
            draw(
                &[
                    (2., 9.),
                    (6., 9.),
                    (12., 4.),
                    (12., 20.),
                    (6., 15.),
                    (2., 15.),
                    (2., 9.),
                ],
                false,
            );
            if kind == "muted" {
                draw(&[(15., 9.), (22., 16.)], false);
                draw(&[(15., 16.), (22., 9.)], false);
            } else {
                draw(&[(15., 8.), (17., 10.), (17., 14.), (15., 16.)], false);
                draw(
                    &[(18., 4.), (21., 8.), (22., 12.), (21., 16.), (18., 20.)],
                    false,
                );
            }
        }
        "close" => {
            draw(&[(6., 6.), (18., 18.)], false);
            draw(&[(18., 6.), (6., 18.)], false);
        }
        _ => {}
    }
}
fn disc(c: &mut Canvas, r: Rect, seed: u64, small: bool) {
    let palettes = [
        (0xd68558, 0xffcb92),
        (0x7e9787, 0xc3d7ab),
        (0x9a8baf, 0xe6c6d4),
        (0x828d9d, 0xc6d8d8),
        (0xc5a775, 0xffdcab),
    ];
    let (a, b) = palettes[(seed % 5) as usize];
    let color = Color::hex(a);
    let light = Color::hex(b);
    c.with_save(|c| {
        c.clip(r);
        c.fill_rect(
            r,
            Paint::Linear {
                from: (r.x, r.y).into(),
                to: (r.x + r.width, r.y + r.height).into(),
                start: light,
                end: color,
            },
        );
        let s = r.width;
        // A cropped vinyl pressing and a paper sleeve, drawn at the destination size.
        let cx = r.x + s * 0.71;
        let cy = r.y + s * 0.44;
        let radius = s * 0.59;
        c.circle((cx, cy), radius, Color::hex(0x202323));
        let n = if small { 8 } else { 47 };
        for i in 0..n {
            let rad = radius * (0.39 + 0.60 * i as f32 / n as f32);
            c.stroke(
                Shape::Ellipse(rect(cx - rad, cy - rad, rad * 2.0, rad * 2.0)),
                if i % 4 == 0 {
                    Color::hex(0x50514a)
                } else {
                    Color::hex(0x383c37)
                },
                if small { 0.6 } else { 0.9 },
            );
        }
        c.circle((cx, cy), s * 0.193, light);
        c.circle((cx, cy), s * 0.14, color);
        c.circle((cx, cy), s * 0.014, BG);
        path(
            c,
            &[
                (r.x, r.y + s * 0.40),
                (r.x + s * 0.94, r.y + s),
                (r.x, r.y + s),
            ],
            light,
            1.0,
            true,
        );
        path(
            c,
            &[
                (r.x, r.y + s * 0.63),
                (r.x + s * 0.58, r.y + s),
                (r.x, r.y + s),
            ],
            color,
            1.0,
            true,
        );
    });
}
fn art(c: &mut Canvas, cache: &mut Artwork, path: &str, r: Rect, seed: u64, small: bool) {
    if let Some(img) = cache.get(path, small) {
        c.image(&img, r, 1.0);
    } else {
        disc(c, r, seed, small);
    }
}
fn showtime(t: f64) -> String {
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
fn line(c: &mut Canvas, x: f32, y: f32, end: f32) {
    c.fill_rect(rect(x, y, end - x, 1.0), LINE);
}
fn support_icon(c: &mut Canvas, r: Rect) {
    c.with_save(|c| {
        c.translate(r.x + (r.width - 28.) / 2., r.y + (r.height - 28.) / 2.);
        let heart = Path::builder()
            .move_to((14., 6.5))
            .cubic_to((9.5, 0.4), (1.7, 2.4), (1.7, 9.0))
            .cubic_to((1.7, 14.0), (7.5, 19.0), (14., 24.7))
            .cubic_to((20.5, 19.0), (26.3, 14.0), (26.3, 9.0))
            .cubic_to((26.3, 2.4), (18.5, 0.4), (14., 6.5))
            .close()
            .build();
        c.stroke(heart, ORANGE, 1.9);
        let dollar = Path::builder()
            .move_to((16.7, 10.7))
            .cubic_to((14.9, 8.6), (11.2, 9.7), (11.2, 11.6))
            .cubic_to((11.2, 14.4), (16.8, 12.9), (16.8, 15.8))
            .cubic_to((16.8, 18.), (13.0, 18.8), (10.9, 16.7))
            .move_to((14., 8.))
            .line_to((14., 19.5))
            .build();
        c.stroke(dollar, ORANGE, 1.35);
    });
}
fn button(
    c: &mut Canvas,
    buttons: &mut Vec<(Rect, Action)>,
    pointer: Point,
    r: Rect,
    a: Action,
    sel: bool,
) {
    if sel || r.contains(pointer) {
        c.rounded_rect(r, 6.0, if sel { Color::hex(0x3e4638) } else { PANEL });
    }
    buttons.push((r, a));
}
fn info_button(
    c: &mut Canvas,
    buttons: &mut Vec<(Rect, Action)>,
    pointer: Point,
    r: Rect,
    index: usize,
) {
    c.rounded_rect(
        r,
        r.height / 2.,
        if r.contains(pointer) { LINE } else { PANEL },
    );
    txt(
        c,
        "i",
        r.x + r.width / 2. - 2.,
        r.y + r.height * 0.76,
        r.height * 0.75,
        MINT,
        true,
    );
    buttons.push((r, Action::Info(index)));
}
fn scrollbar(
    app: &App,
    c: &mut Canvas,
    buttons: &mut Vec<(Rect, Action)>,
    top: f32,
    end: f32,
    w: f32,
) {
    let (y, h, max, _) = app.scroll_geometry();
    if max <= 0. {
        return;
    }
    let rail = rect(w - 18., top, 18., end - top);
    let active = rail.contains(app.pointer) || app.thumb_grab.is_some();
    c.rounded_rect(
        rect(
            w - if active { 10. } else { 8. },
            y,
            if active { 6. } else { 4. },
            h,
        ),
        3.,
        if active { MINT } else { FAINT },
    );
    buttons.push((rail, Action::Scrollbar));
}
fn list_field(
    selection: &mut crate::selection::Selection,
    key: (usize, u8),
    text: &str,
    bounds: Rect,
    style: TextStyle,
    vertical: std::ops::Range<f32>,
) {
    let top = bounds.y.max(vertical.start);
    let bottom = (bounds.y + bounds.height).min(vertical.end);
    if bottom > top {
        selection.fields.push(crate::selection::Field {
            key,
            text: text.to_owned(),
            bounds,
            clip: rect(bounds.x, top, bounds.width, bottom - top),
            style,
        });
    }
}
fn track_fields(
    selection: &mut crate::selection::Selection,
    index: usize,
    title: (&str, Rect),
    subtitle: (&str, Rect),
    vertical: std::ops::Range<f32>,
) {
    for (id, (text, bounds), style) in [
        (3, title, TextStyle::new(16., TEXT).font("Segoe UI").bold()),
        (4, subtitle, TextStyle::new(13., MUTED).font("Segoe UI")),
    ] {
        list_field(
            selection,
            (index, id),
            text,
            bounds,
            style,
            vertical.clone(),
        );
    }
}
fn query_style() -> TextStyle {
    TextStyle::new(15., TEXT).font("Segoe UI")
}
fn query_width(s: &str) -> f32 {
    measure_text(s, &query_style()).map_or(0., |m| m.width_including_trailing_whitespace)
}
fn query_origin(search: &Search, x: f32, right: f32) -> (f32, f32) {
    let caret = query_width(&search.text[..search.cursor]);
    let offset = (caret - (right - x - 74.)).max(0.);
    (x + 36. - offset, caret)
}
pub fn query_hit(search: &Search, v: Viewport, mouse_x: f32) -> usize {
    let l = layout(v);
    let (origin, _) = query_origin(search, l.split + l.margin, v.size.width - l.margin);
    let Ok(layout) = rusterize::windows::create_text_layout(
        &search.text,
        &query_style(),
        TextOptions::default(),
    ) else {
        return search.text.len();
    };
    let mut trailing = windows_core::BOOL::default();
    let mut inside = windows_core::BOOL::default();
    let mut hit =
        rusterize::windows::api::Win32::Graphics::DirectWrite::DWRITE_HIT_TEST_METRICS::default();
    unsafe {
        let _ = layout.HitTestPoint(mouse_x - origin, 5., &mut trailing, &mut inside, &mut hit);
    }
    let units = hit.textPosition + if trailing.as_bool() { hit.length } else { 0 };
    let mut pos = 0;
    for (i, c) in search.text.char_indices() {
        if pos >= units {
            return i;
        }
        pos += c.len_utf16() as u32;
    }
    search.text.len()
}
fn search_header(
    app: &App,
    c: &mut Canvas,
    buttons: &mut Vec<(Rect, Action)>,
    x: f32,
    right: f32,
    search: &Search,
) {
    let back = rect(x, 18., 36., 36.);
    button(c, buttons, app.pointer, back, Action::Back, false);
    path(
        c,
        &[(x + 21., 28.), (x + 13., 36.), (x + 21., 44.)],
        MINT,
        2.,
        false,
    );
    txt(
        c,
        "Поиск",
        x + 44.,
        48.,
        if app.view.size.width < 850. { 27. } else { 34. },
        TEXT,
        true,
    );
    let field = rect(x, 73., right - x, 37.);
    c.rounded_rect(field, 7., PANEL);
    c.stroke(
        Shape::RoundedRect(field, 7.),
        if search.focused { MINT } else { LINE },
        1.,
    );
    buttons.push((field, Action::SearchField));
    icon(c, "search", x + 9., 82., 19., MUTED);
    if !search.text.is_empty() {
        let clear = rect(right - 34., 76., 31., 31.);
        button(c, buttons, app.pointer, clear, Action::ClearSearch, false);
        icon(c, "close", right - 29., 81., 21., MUTED);
    }
    let (origin, caret) = query_origin(search, x, right);
    c.with_save(|c| {
        c.clip(rect(x + 35., 76., right - x - 70., 30.));
        if search.text.is_empty() {
            txt(c, "Трек или исполнитель", x + 38., 97., 15., MUTED, false);
        }
        if search.focused {
            let range = search.selection();
            if range.is_empty() {
                c.fill_rect(rect(origin + caret, 82., 1.5, 19.), MINT);
            } else {
                let a = query_width(&search.text[..range.start]);
                let b = query_width(&search.text[..range.end]);
                c.fill_rect(rect(origin + a, 81., b - a, 21.), Color::hex(0x506447));
            }
        }
        c.text(&search.text, (origin, 97.), query_style());
    });
    let mut tx = x;
    for (filter, label) in [
        (Filter::All, "Всё".to_owned()),
        (Filter::Songs, format!("Треки · {}", app.rows.len())),
        (
            Filter::Artists,
            format!("Исполнители · {}", app.search_artists.len()),
        ),
    ] {
        let active = search.filter == filter;
        let style = TextStyle::new(14., if active { MINT } else { MUTED }).font("Segoe UI");
        let width = c
            .measure_text(&label, &style.clone().bold())
            .map_or(100., |m| m.width.ceil() + 24.);
        let r = rect(tx, 120., width, 31.);
        button(c, buttons, app.pointer, r, Action::Filter(filter), active);
        c.text(
            label,
            (tx + 12., 141.),
            if active { style.bold() } else { style },
        );
        tx += width + 5.;
    }
    line(c, x, 158., right);
}
fn artist_result(
    c: &mut Canvas,
    buttons: &mut Vec<(Rect, Action)>,
    pointer: Point,
    artist: &crate::search::Artist,
    x: f32,
    y: f32,
    right: f32,
) -> Rect {
    let row = rect(x - 6., y, right - x + 12., 55.);
    button(
        c,
        buttons,
        pointer,
        row,
        Action::Artist(artist.name.clone()),
        false,
    );
    let cx = x + 20.;
    c.circle((cx, y + 27.), 20., Color::hex(0x384134));
    c.stroke(Shape::Ellipse(rect(cx - 4.5, y + 16., 9., 9.)), MINT, 1.6);
    let shoulders = Path::builder()
        .move_to((cx - 9., y + 37.))
        .cubic_to((cx - 9., y + 26.), (cx + 9., y + 26.), (cx + 9., y + 37.))
        .build();
    c.stroke(shoulders, MINT, 1.6);
    let name = rect(x + 53., y + 3., right - x - 90., 25.);
    clipped(c, &artist.name, name, 16., TEXT, true);
    let noun = match (artist.count % 100, artist.count % 10) {
        (11..=14, _) => "треков",
        (_, 1) => "трек",
        (_, 2..=4) => "трека",
        _ => "треков",
    };
    txt(
        c,
        &format!("Исполнитель · {} {noun}", artist.count),
        x + 53.,
        y + 44.,
        13.,
        MUTED,
        false,
    );
    let end = right - 10.;
    path(
        c,
        &[
            (end - 4., y + 22.),
            (end + 1., y + 27.),
            (end - 4., y + 32.),
        ],
        MINT,
        1.6,
        false,
    );
    line(c, x, y + 55., right);
    name
}
pub const PAGE_TOP: f32 = 205.;
fn page(
    app: &mut App,
    c: &mut Canvas,
    buttons: &mut Vec<(Rect, Action)>,
    x: f32,
    right: f32,
    split: f32,
    foot: f32,
) {
    use crate::online::Query;
    let Some(q) = app.page.as_ref() else { return };
    let w = app.view.size.width;
    c.fill_rect(rect(split + 1., 0., w - split - 1., foot), BG);
    let back = rect(x, 20., 93., 32.);
    button(c, buttons, app.pointer, back, Action::Back, false);
    txt(c, "‹  Назад", x + 8., 42., 16., MINT, false);
    let (title, eyebrow) = match q {
        Query::Song { title, .. } => (title, "О треке"),
        Query::Artist(a) => (a, "Исполнитель"),
    };
    txt(c, eyebrow, x, 82., 14., MUTED, false);
    use crate::selection::Part;
    let info = app.online.entries.get(&q.key());
    let mut title_right = right;
    if let Some(v) = info.filter(|v| !v.portrait.is_empty()) {
        if let Some(img) = app.art.portrait(&v.portrait) {
            let side = ((right - x) * 0.28).clamp(72., 122.);
            let scale = side / (img.width().max(img.height()) as f32);
            let iw = img.width() as f32 * scale;
            let ih = img.height() as f32 * scale;
            let r = rect(right - iw, 113. - ih / 2., iw, ih);
            c.image(img, r, 1.);
            if !v.image_link.is_empty() {
                buttons.push((r, Action::Source(v.image_link.clone())));
            }
            title_right = r.x - 13.;
        }
    }
    app.selection.prepare(
        Part::Title,
        title,
        TextStyle::new(30., TEXT).font("Segoe UI").bold(),
        title_right - x,
    );
    app.selection.draw(
        Part::Title,
        c,
        Point::new(x, 88.),
        rect(x, 87., title_right - x, 50.),
    );
    match q {
        Query::Song { artist, .. } if !artist.is_empty() => {
            let r = rect(x, 144., right - x, 34.);
            button(
                c,
                buttons,
                app.pointer,
                r,
                Action::Artist(artist.clone()),
                false,
            );
            let style = TextStyle::new(17., MINT).font("Segoe UI");
            let aw = c
                .measure_text(artist, &style)
                .map_or(80., |m| m.width)
                .min(right - x - 35.);
            app.selection
                .prepare(Part::Artist, artist, style, right - x - 18.);
            app.selection.draw(
                Part::Artist,
                c,
                Point::new(x + 7., 149.),
                rect(x + 7., 145., right - x - 14., 32.),
            );
            txt(c, "›", x + aw + 17., 166., 17., MINT, false);
        }
        Query::Artist(a) => {
            app.selection.reset_artist();
            let vote = app
                .artist_votes
                .get(&library::artist_key(a))
                .copied()
                .unwrap_or_default();
            for (offset, n, label) in [
                (
                    0.,
                    1,
                    if vote == 1 {
                        "В лайках"
                    } else {
                        "В лайки"
                    },
                ),
                (
                    118.,
                    -1,
                    if vote == -1 {
                        "Скрыто"
                    } else {
                        "Скрыть"
                    },
                ),
            ] {
                let r = rect(x + offset, 145., 110., 32.);
                c.stroke(Shape::RoundedRect(r, 6.), LINE, 1.);
                button(c, buttons, app.pointer, r, Action::ArtistVote(n), n == vote);
                icon(
                    c,
                    if n < 0 {
                        "hide"
                    } else if n == vote {
                        "heart-fill"
                    } else {
                        "heart"
                    },
                    r.x + 9.,
                    r.y + 7.,
                    17.,
                    if n == vote { ORANGE } else { MUTED },
                );
                txt(c, label, r.x + 34., r.y + 22., 14., TEXT, false);
            }
        }
        _ => {}
    }
    line(c, x, 190., right);
    let mut body = info
        .map_or("Поиск сведений…", |v| v.text.as_str())
        .to_owned();
    let mut links = Vec::new();
    if let Some(v) = info.filter(|v| !v.link.is_empty()) {
        links.push((v.source.clone(), Action::Source(v.link.clone())));
    }
    if let Query::Song { title, artist, .. } = q {
        let lyrics = app
            .lyric_key
            .as_ref()
            .and_then(|k| app.online.entries.get(k));
        body.push_str("\n\n");
        match lyrics {
            None => body.push_str("Поиск текста песни…"),
            Some(l) if !l.alternative.is_empty() && !app.show_alternative => {
                body.push_str("Текст этого исполнения не найден.");
                links.insert(
                    0,
                    (
                        format!("Текст одноимённой песни · {}", l.alternative),
                        Action::Alternative,
                    ),
                );
            }
            Some(l) if l.source.is_empty() => body.push_str(&l.text),
            Some(l) => {
                if !l.alternative.is_empty() {
                    body.push_str(&format!("Текст песни · {}", l.alternative));
                } else {
                    body.push_str("Текст песни");
                }
                if l.link.is_empty() {
                    body.push_str(&format!(" · {}", l.source));
                }
                body.push_str("\n\n");
                body.push_str(&l.text);
                if !l.link.is_empty() {
                    links.push((l.source.clone(), Action::Source(l.link.clone())));
                }
            }
        }
        if info.is_some_and(|v| v.source.is_empty())
            || lyrics.is_some_and(|v| v.source.is_empty() || !v.alternative.is_empty())
        {
            let mut url = url::Url::parse("https://www.google.com/search").unwrap();
            let words = if lyrics.is_some_and(|v| v.source.is_empty() || !v.alternative.is_empty())
            {
                " текст песни"
            } else {
                ""
            };
            url.query_pairs_mut()
                .append_pair("q", &format!("{artist} {title}{words}"));
            links.push(("Поиск в интернете".into(), Action::Source(url.into())));
        }
    }
    let available = (foot - PAGE_TOP - 19.).max(1.);
    let height = app.selection.prepare(
        Part::Body,
        &body,
        TextStyle::new(17., TEXT).font("Segoe UI"),
        right - x - 12.,
    );
    let after_links = height + 12. + links.len() as f32 * 34.;
    let has_tracks = !app.artist_rows.is_empty();
    let track_top = after_links + 49.;
    let total = if has_tracks {
        track_top + app.artist_rows.len() as f32 * 53.
    } else {
        after_links
    };
    app.page_max = (total - available).max(0.);
    app.page_scroll = app.page_scroll.min(app.page_max);
    app.page_target = app.page_target.min(app.page_max);
    let y = PAGE_TOP - app.page_scroll;
    let area = rect(x, PAGE_TOP, right - x, available);
    app.selection.draw(Part::Body, c, Point::new(x, y), area);
    c.save();
    c.clip(area);
    for (i, (label, action)) in links.into_iter().enumerate() {
        let r = rect(x, y + height + 10. + i as f32 * 34., right - x, 32.);
        clipped(
            c,
            &format!("{label}  ›"),
            rect(x + 2., r.y + 2., r.width - 4., 28.),
            15.,
            MINT,
            true,
        );
        let top = r.y.max(PAGE_TOP);
        let bottom = (r.y + r.height).min(PAGE_TOP + available);
        if bottom > top {
            buttons.push((rect(x, top, r.width, bottom - top), action));
        }
    }
    if has_tracks {
        let start = y + track_top;
        clipped(
            c,
            &format!("В медиатеке · {}", app.artist_rows.len()),
            rect(x, start - 37., right - x, 29.),
            18.,
            TEXT,
            true,
        );
        let first = ((PAGE_TOP - start) / 53.).floor().max(0.) as usize;
        let lo = buttons.len();
        for (n, &i) in app.artist_rows.iter().enumerate().skip(first) {
            let row = start + n as f32 * 53.;
            if row >= PAGE_TOP + available {
                break;
            }
            let t = &app.tracks[i];
            if !t.embedded {
                app.online.request(crate::online::Query::track(t), true);
            }
            let r = rect(x, row, right - x, 51.);
            button(
                c,
                buttons,
                app.pointer,
                r,
                Action::Row(i),
                app.current.as_ref() == Some(&t.path),
            );
            art(
                c,
                &mut app.art,
                app.online.cover(t),
                rect(x + 4., row + 6., 39., 39.),
                library::hash(&t.album),
                true,
            );
            let left = x + 54.;
            clipped(
                c,
                &t.title,
                rect(left, row + 2., right - left - 88., 25.),
                16.,
                TEXT,
                true,
            );
            let sub = if t.album.is_empty() {
                &t.artist
            } else {
                &t.album
            };
            track_fields(
                &mut app.selection,
                i,
                (&t.title, rect(left, row + 2., right - left - 88., 25.)),
                (sub, rect(left, row + 27., right - left - 88., 21.)),
                PAGE_TOP..PAGE_TOP + available,
            );
            clipped(
                c,
                sub,
                rect(left, row + 27., right - left - 88., 21.),
                13.,
                MUTED,
                false,
            );
            txt(
                c,
                &showtime(t.secs),
                right - 75.,
                row + 30.,
                13.,
                MUTED,
                false,
            );
            info_button(
                c,
                buttons,
                app.pointer,
                rect(right - 21., row + 8., 19., 18.),
                i,
            );
            line(c, x, row + 51., right);
        }
        for (r, _) in &mut buttons[lo..] {
            let bottom = (r.y + r.height).min(PAGE_TOP + available);
            r.y = r.y.max(PAGE_TOP);
            r.height = (bottom - r.y).max(0.);
        }
    }
    c.restore();
    scrollbar(app, c, buttons, PAGE_TOP, PAGE_TOP + available, w);
}
pub(super) fn draw(app: &mut App, c: &mut Canvas, v: Viewport) {
    let w = v.size.width;
    let h = v.size.height;
    if w < 400.0 || h < 360.0 {
        c.clear(BG);
        return;
    }
    let l = layout(v);
    let split = l.split;
    let foot = l.foot;
    let margin = l.margin;
    let x = split + margin;
    let right = w - margin;
    let mut buttons = Vec::new();
    let pointer = app.pointer;
    app.selection.fields.clear();
    c.clear(BG);
    // Clip the other three corners so only the top-right turn is visible.
    let radius = SIDEBAR_BORDER + margin + COVER_RADIUS;
    c.with_save(|c| {
        c.clip(rect(0., 0., split + SIDEBAR_BORDER, foot));
        c.rounded_rect(
            rect(-radius, 0., split + radius + SIDEBAR_BORDER, foot + radius),
            radius,
            LINE,
        );
        c.rounded_rect(
            rect(-radius, SIDEBAR_BORDER, split + radius, foot + radius),
            radius - SIDEBAR_BORDER,
            SIDE,
        );
    });
    let compact = w < 1000.;
    let add_w = if compact { 41. } else { 160. };
    let add = rect(w - add_w - margin, 18., add_w, 36.);
    let support = rect(add.x - 44., add.y, 36., add.height);
    button(
        c,
        &mut buttons,
        pointer,
        support,
        Action::Source("https://boosty.to/usbashka".into()),
        false,
    );
    support_icon(c, support);
    c.rounded_rect(
        add,
        7.,
        if add.contains(pointer) {
            Color::hex(0xffbd91)
        } else {
            ORANGE
        },
    );
    icon(c, "add", add.x + 12., add.y + 7., 21., BG);
    if !compact {
        txt(c, "Добавить папку", add.x + 40., add.y + 24., 14., BG, true);
    }
    buttons.push((add, Action::Add));
    if w >= 1230. && !app.roots.is_empty() {
        txt(
            c,
            &format!("Папок: {}", app.roots.len()),
            support.x - 88.,
            38.,
            13.,
            MUTED,
            false,
        );
    }
    let featured = app.featured();
    if let Some(q) = app.page.clone() {
        app.online.request(q, false);
    }
    let first = (app.scroll / 57.) as usize;
    let end = (first + l.capacity + 2).min(app.row_count());
    let artists = app.visible_artists().len();
    let tracks = first.saturating_sub(artists)..end.saturating_sub(artists);
    for i in featured
        .into_iter()
        .chain(app.rows[tracks.clone()].iter().copied())
    {
        let t = &app.tracks[i];
        if !t.embedded {
            app.online.request(crate::online::Query::track(t), true);
        }
    }
    if app.online.busy() && !app.timer {
        if let Some(hwnd) = rusterize::windows::current_window() {
            unsafe {
                app.timer = super::SetTimer(Some(hwnd), 73, 120, None) != 0;
            }
        }
    }
    let t = featured.map(|i| &app.tracks[i]);
    let side_s = split - 2. * margin;
    let art_r = rect(margin, SIDEBAR_BORDER + margin, side_s, side_s);
    c.with_save(|c| {
        c.clip(Shape::RoundedRect(art_r, COVER_RADIUS));
        art(
            c,
            &mut app.art,
            t.map_or("", |t| app.online.cover(t)),
            art_r,
            t.map_or(0, |t| library::hash(&t.album)),
            false,
        );
    });
    let ty = art_r.y + side_s + 17.;
    clipped(
        c,
        t.map_or("Трек не выбран", |t| &t.title),
        rect(
            art_r.x,
            ty,
            side_s - if t.is_some() { 34. } else { 0. },
            35.,
        ),
        if w < 850. { 22. } else { 26. },
        TEXT,
        true,
    );
    clipped(
        c,
        t.map_or("", |t| {
            if t.artist.is_empty() {
                &t.album
            } else {
                &t.artist
            }
        }),
        rect(art_r.x, ty + 35., side_s, 23.),
        15.,
        MUTED,
        false,
    );
    if let Some(t) = t {
        let i = featured.unwrap();
        let size = if w < 850. { 22. } else { 26. };
        let info_x = art_r.x + side_s - 25.;
        buttons.push((
            rect(art_r.x, ty, (info_x - art_r.x).max(5.), 35.),
            Action::Title(i),
        ));
        info_button(c, &mut buttons, pointer, rect(info_x, ty + 8., 25., 24.), i);
        if !t.artist.is_empty() {
            buttons.push((
                rect(art_r.x, ty + 35., side_s, 23.),
                Action::Artist(t.artist.clone()),
            ));
        }
        let detail = [t.style.rsplit(" / ").next().unwrap_or(""), &t.lang]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ");
        {
            for (id, text, bounds, style) in [
                (
                    0,
                    &t.title,
                    rect(art_r.x, ty, (info_x - art_r.x).max(5.), 35.),
                    TextStyle::new(size, TEXT).font("Segoe UI").bold(),
                ),
                (
                    1,
                    if t.artist.is_empty() {
                        &t.album
                    } else {
                        &t.artist
                    },
                    rect(art_r.x, ty + 35., side_s, 23.),
                    TextStyle::new(15., MUTED).font("Segoe UI"),
                ),
                (
                    2,
                    &detail,
                    rect(art_r.x, ty + 59., side_s, 21.),
                    TextStyle::new(12., MINT).font("Segoe UI"),
                ),
            ] {
                app.selection.fields.push(crate::selection::Field {
                    key: (i, id),
                    text: text.clone(),
                    bounds,
                    clip: bounds,
                    style,
                });
            }
        }
        clipped(
            c,
            &detail,
            rect(art_r.x, ty + 59., side_s, 21.),
            12.,
            MINT,
            false,
        );
        for (off, ww, a, k, label, on) in [
            (
                0.,
                (side_s - 8.) / 2.,
                Action::Like,
                if t.vote == 1 { "heart-fill" } else { "heart" },
                if t.vote == 1 {
                    "В лайках"
                } else {
                    "В лайки"
                },
                t.vote == 1,
            ),
            (
                (side_s + 8.) / 2.,
                (side_s - 8.) / 2.,
                Action::Dislike,
                "hide",
                if t.vote < 0 {
                    "Скрыто"
                } else {
                    "Скрыть"
                },
                t.vote < 0,
            ),
        ] {
            let r = rect(art_r.x + off, ty + 86., ww, 33.);
            c.stroke(Shape::RoundedRect(r, 6.), LINE, 1.);
            button(c, &mut buttons, pointer, r, a, on);
            icon(
                c,
                k,
                r.x + ww / 2. - 35.,
                r.y + 8.,
                17.,
                if on { ORANGE } else { MUTED },
            );
            txt(
                c,
                label,
                r.x + ww / 2. - 11.,
                r.y + 22.,
                13.,
                if on { TEXT } else { MUTED },
                false,
            );
        }
    }
    let spec_bottom = foot - 19.;
    let spec_top = (ty + 126.).max(spec_bottom - 80.);
    let available = (spec_bottom - spec_top).max(7.);
    let stride = side_s / BANDS as f32;
    if available > 19. {
        line(c, margin, spec_top + available * 0.33, split - margin);
        line(c, margin, spec_top + available * 0.66, split - margin);
    }
    for i in 0..BANDS {
        let band = app.player.as_ref().map_or(0., |p| p.bands[i]);
        let bh = (band * available).max(2.0);
        c.rounded_rect(
            rect(
                margin + i as f32 * stride,
                spec_bottom - bh,
                (stride - 2.).max(1.),
                bh,
            ),
            1.,
            if band > 0.02 { ORANGE } else { FAINT },
        );
    }

    if let Some(search) = &app.search {
        search_header(app, c, &mut buttons, x, right, search);
    } else {
        txt(
            c,
            match app.tab {
                Tab::ForYou => "Рекомендации",
                Tab::All => "Медиатека",
                Tab::Liked => "Любимые треки",
            },
            x,
            48.,
            if w < 850. { 27. } else { 34. },
            TEXT,
            true,
        );
        let mut tx = x;
        for (tab, label, bw) in [
            (Tab::ForYou, "Для вас", 76.),
            (Tab::All, "Все треки", 89.),
            (Tab::Liked, "Лайки", 69.),
        ] {
            let r = rect(tx, 76., bw, 33.);
            button(
                c,
                &mut buttons,
                pointer,
                r,
                Action::Tab(tab),
                app.tab == tab,
            );
            txt(
                c,
                label,
                tx + 12.,
                98.,
                14.,
                if app.tab == tab { MINT } else { MUTED },
                app.tab == tab,
            );
            tx += bw + 5.;
        }
        let sx = (right - 244.).max(tx + 10.);
        let sr = rect(sx, 76., right - sx, 33.);
        c.rounded_rect(sr, 6., PANEL);
        if sr.contains(pointer) {
            c.stroke(Shape::RoundedRect(sr, 6.), FAINT, 1.);
        }
        buttons.push((sr, Action::Search));
        icon(c, "search", sx + 9., 83., 19., MUTED);
        txt(
            c,
            if sr.width < 190. {
                "Поиск"
            } else {
                "Трек или исполнитель"
            },
            sx + 35.,
            98.,
            14.,
            MUTED,
            false,
        );
        line(c, x, 122., right);
        txt(
            c,
            &format!("Треки · {}", app.rows.len()),
            x,
            147.,
            13.,
            MUTED,
            false,
        );
        txt(
            c,
            if app.tab == Tab::ForYou {
                "Баллы"
            } else {
                "Время"
            },
            right - 77.,
            147.,
            13.,
            MUTED,
            false,
        );
    }
    if app.row_count() == 0 {
        let mid = (l.start + (foot - 40. - l.start) * 0.43).max(l.start + 28.);
        let (head, sub) = if app.search.is_some() && !app.tracks.is_empty() {
            (
                "Ничего не найдено",
                "Попробуйте другое название или исполнителя.",
            )
        } else if app.tracks.is_empty() {
            (
                "Перетащите папку с музыкой",
                "Подпапки тоже попадут в медиатеку.",
            )
        } else if app.tab == Tab::Liked {
            (
                "Пока нет лайков",
                "Нажмите сердечко у понравившегося трека.",
            )
        } else {
            ("Пока нет рекомендаций", "Можно выбрать трек в медиатеке.")
        };
        c.rounded_rect(rect(x, mid - 52., 43., 41.), 9., PANEL);
        icon(
            c,
            if app.search.is_some() && !app.tracks.is_empty() {
                "search"
            } else if app.tab == Tab::Liked {
                "heart"
            } else {
                "folder"
            },
            x + 9.,
            mid - 45.,
            25.,
            ORANGE,
        );
        clipped(
            c,
            head,
            rect(x, mid, right - x, 35.),
            if w < 850. { 18. } else { 24. },
            TEXT,
            true,
        );
        clipped(
            c,
            sub,
            rect(x, mid + 36., right - x, 25.),
            14.,
            MUTED,
            false,
        );
    }
    let list_end = foot - 27.;
    c.save();
    c.clip(rect(split, l.start, w - split, list_end - l.start));
    let row_buttons = buttons.len();
    let mut row_y = l.start - app.scroll % 57.;
    for &id in &app.search_artists[first.min(artists)..end.min(artists)] {
        let artist = &app.search_index.artists[id];
        let bounds = artist_result(c, &mut buttons, pointer, artist, x, row_y, right);
        if app.page.is_none() {
            list_field(
                &mut app.selection,
                (id, 5),
                &artist.name,
                bounds,
                TextStyle::new(16., TEXT).font("Segoe UI").bold(),
                l.start..list_end,
            );
        }
        row_y += 57.;
    }
    for &i in &app.rows[tracks] {
        if row_y >= list_end {
            break;
        }
        let t = &app.tracks[i];
        let r = rect(x - 6., row_y, right - x + 12., 55.);
        let selected = app.current.as_ref() == Some(&t.path);
        button(c, &mut buttons, pointer, r, Action::Row(i), selected);
        let image = rect(x, row_y + 7., 40., 40.);
        art(
            c,
            &mut app.art,
            app.online.cover(t),
            image,
            library::hash(if t.album.is_empty() {
                &t.path
            } else {
                &t.album
            }),
            true,
        );
        let left = x + 53.;
        let vote_gap = if t.vote != 0 { 27. } else { 0. };
        let usable = (right - left - 86. - vote_gap).max(10.);
        info_button(
            c,
            &mut buttons,
            pointer,
            rect(right - 21., row_y + 8., 19., 18.),
            i,
        );
        if !t.artist.is_empty() {
            buttons.push((
                rect(left, row_y + 28., (right - left - 55.).max(5.), 23.),
                Action::Artist(t.artist.clone()),
            ));
        }
        clipped(
            c,
            &t.title,
            rect(left, row_y + 3., usable - 2., 25.),
            16.,
            TEXT,
            true,
        );
        let sub = if t.artist.is_empty() {
            t.style.rsplit(" / ").next().unwrap_or("")
        } else {
            &t.artist
        };
        if app.page.is_none() {
            track_fields(
                &mut app.selection,
                i,
                (&t.title, rect(left, row_y + 3., usable - 2., 25.)),
                (sub, rect(left, row_y + 29., right - left - 58., 21.)),
                l.start..list_end,
            );
        }
        clipped(
            c,
            sub,
            rect(left, row_y + 29., right - left - 58., 21.),
            13.,
            MUTED,
            false,
        );
        if t.vote != 0 {
            icon(
                c,
                if t.vote > 0 { "heart-fill" } else { "hide" },
                right - 104.,
                row_y + 17.,
                15.,
                if t.vote > 0 { ORANGE } else { FAINT },
            );
        }
        if app.tab == Tab::ForYou {
            let tag = rect(right - 77., row_y + 14., 42., 25.);
            c.rounded_rect(tag, 5., PANEL);
            txt(
                c,
                &format!("{:.0}", t.score),
                tag.x + 8.,
                tag.y + 17.,
                13.,
                MINT,
                true,
            );
        } else {
            txt(
                c,
                &showtime(t.secs),
                right - 75.,
                row_y + 31.,
                13.,
                MUTED,
                false,
            );
        }
        line(c, x, row_y + 55., right);
        row_y += 57.;
    }
    c.restore();
    for (r, _) in &mut buttons[row_buttons..] {
        let end = (r.y + r.height).min(list_end);
        r.y = r.y.max(l.start);
        r.height = (end - r.y).max(0.);
    }
    if app.page.is_none() {
        scrollbar(app, c, &mut buttons, l.start, list_end, w);
    }
    if !app.status.is_empty() {
        clipped(
            c,
            &app.status,
            rect(x, foot - 25., right - x, 23.),
            12.,
            if app.busy { MINT } else { ORANGE },
            false,
        );
    }
    line(c, 0., foot, w);
    c.fill_rect(rect(0., foot + 1., w, h - foot - 1.), Color::hex(0x1e211f));
    let cy = foot + 41.;
    let ctl_x = margin;
    for (off, sz, a, k) in [
        (0., 28., Action::Prev, "prev"),
        (
            42.,
            44.,
            Action::Play,
            if app.playing() { "pause" } else { "play" },
        ),
        (101., 28., Action::Next, "next"),
    ] {
        let r = rect(ctl_x + off, cy - sz / 2., sz, sz);
        let active = t.is_some();
        if a == Action::Play {
            c.circle(
                (r.x + sz / 2., cy),
                sz / 2.,
                if active { ORANGE } else { FAINT },
            );
        } else if r.contains(pointer) && active {
            c.rounded_rect(r, 5., PANEL);
        }
        icon(
            c,
            k,
            r.x + (sz - 20.) / 2.,
            cy - 10.,
            20.,
            if a == Action::Play {
                BG
            } else if active {
                TEXT
            } else {
                FAINT
            },
        );
        if active {
            buttons.push((r, a));
        }
    }
    let px = ctl_x + 161.;
    let vol_x = w - margin - 90.;
    let end = vol_x - 99.;
    let duration = app
        .player
        .as_ref()
        .map_or_else(|| t.map_or(0., |t| t.secs), |p| p.duration);
    let pos = app.player.as_ref().map_or(0., |p| p.position());
    let timeline = rect(px + 45., cy - 13., end - px - 45., 26.);
    let frac = if app.pressed == Some(Action::Seek) {
        ((pointer.x - timeline.x) / timeline.width).clamp(0., 1.)
    } else if duration > 0. {
        (pos / duration).clamp(0., 1.) as f32
    } else {
        0.
    };
    txt(
        c,
        &showtime(if app.pressed == Some(Action::Seek) {
            duration * frac as f64
        } else {
            pos
        }),
        px,
        cy + 5.,
        13.,
        MUTED,
        false,
    );
    c.rounded_rect(rect(timeline.x, cy - 2., timeline.width, 4.), 2., LINE);
    if frac > 0. {
        c.rounded_rect(
            rect(timeline.x, cy - 2., timeline.width * frac, 4.),
            2.,
            ORANGE,
        );
    }
    if app.player.is_some() {
        buttons.push((timeline, Action::Seek));
        c.circle((timeline.x + timeline.width * frac, cy), 4., ORANGE);
    }
    txt(
        c,
        &showtime(duration),
        end + 10.,
        cy + 5.,
        13.,
        MUTED,
        false,
    );
    let speaker = rect(vol_x - 36., cy - 18., 32., 36.);
    button(c, &mut buttons, pointer, speaker, Action::Mute, false);
    icon(
        c,
        if app.muted { "muted" } else { "volume" },
        vol_x - 28.,
        cy - 10.,
        19.,
        if app.muted { ORANGE } else { MUTED },
    );
    let level = app.output_volume();
    c.rounded_rect(rect(vol_x, cy - 2., 90., 4.), 2., LINE);
    if level > 0. {
        c.rounded_rect(rect(vol_x, cy - 2., 90. * level, 4.), 2., MUTED);
    }
    c.circle((vol_x + 90. * level, cy), 4., TEXT);
    buttons.push((rect(vol_x, cy - 13., 90., 26.), Action::Volume));
    if app.page.is_some() {
        buttons.retain(|(r, _)| r.x < split || r.y >= foot);
        page(app, c, &mut buttons, x, right, split, foot);
    }
    app.selection.paint_field(c);
    app.buttons = buttons;
}
