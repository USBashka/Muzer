use rusterize::{
    windows::{
        api::Win32::Graphics::DirectWrite::{IDWriteTextLayout, DWRITE_HIT_TEST_METRICS},
        create_text_layout,
    },
    Canvas, Color, Point, Rect, TextLayout, TextOptions, TextStyle,
};
use windows_core::BOOL;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Title,
    Artist,
    Body,
    Field,
}
#[derive(Clone, Copy, PartialEq, PartialOrd, Eq, Ord)]
struct Mark(Part, u32);
struct Block {
    part: Part,
    layout: TextLayout,
    native: IDWriteTextLayout,
    origin: Point,
    clip: Rect,
}
impl Block {
    fn len(&self) -> u32 {
        self.layout.text().encode_utf16().count() as u32
    }
    fn hit(&self, p: Point) -> Mark {
        let mut trailing = BOOL::default();
        let mut inside = BOOL::default();
        let mut h = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            let _ = self.native.HitTestPoint(
                p.x - self.origin.x,
                p.y - self.origin.y,
                &mut trailing,
                &mut inside,
                &mut h,
            );
        }
        Mark(
            self.part,
            (h.textPosition + if trailing.as_bool() { h.length } else { 0 }).min(self.len()),
        )
    }
    fn contains(&self, p: Point) -> bool {
        self.clip.contains(p)
            && p.y >= self.origin.y
            && p.y < self.origin.y + self.layout.metrics().height
    }
}
#[derive(Clone)]
pub struct Field {
    pub key: (usize, u8),
    pub text: String,
    pub bounds: Rect,
    pub clip: Rect,
    pub style: TextStyle,
}
#[derive(Default)]
pub struct Selection {
    blocks: Vec<Block>,
    pub fields: Vec<Field>,
    pub active_field: Option<((usize, u8), String)>,
    anchor: Option<Mark>,
    end: Option<Mark>,
    pub dragging: bool,
    text_cursor: bool,
}
impl Selection {
    pub fn clear(&mut self) {
        self.anchor = None;
        self.end = None;
        self.dragging = false;
        self.blocks.clear();
        self.active_field = None;
    }
    pub fn leave_field(&mut self) {
        if self.active_field.take().is_some() {
            self.blocks.retain(|b| b.part != Part::Field);
            self.anchor = None;
            self.end = None;
            self.dragging = false;
        }
    }
    fn targets(&self) -> impl DoubleEndedIterator<Item = &Block> + Clone {
        self.blocks
            .iter()
            .filter(|b| (b.part == Part::Field) == self.active_field.is_some())
    }
    pub fn start_field(&mut self, p: Point) -> bool {
        let Some(f) = self.fields.iter().find(|f| f.clip.contains(p)).cloned() else {
            return false;
        };
        self.leave_field();
        self.active_field = Some((f.key, f.text.clone()));
        self.prepare(Part::Field, &f.text, f.style.clone(), 1_000_000.);
        if let Some(b) = self.blocks.iter_mut().find(|b| b.part == Part::Field) {
            b.origin = Point::new(
                f.bounds.x,
                f.bounds.y + f.style.size + 2. - b.layout.metrics().baseline,
            );
            b.clip = f.clip;
        }
        self.begin(p);
        self.dragging
    }
    pub fn paint_field(&mut self, c: &mut Canvas) {
        let Some((key, text)) = &self.active_field else {
            return;
        };
        if let Some(f) = self
            .fields
            .iter()
            .find(|f| f.key == *key && f.text == *text)
        {
            let Some(b) = self.blocks.iter().find(|b| b.part == Part::Field) else {
                return;
            };
            let origin = Point::new(
                f.bounds.x,
                f.bounds.y + f.style.size + 2. - b.layout.metrics().baseline,
            );
            self.draw(Part::Field, c, origin, f.clip);
        } else {
            self.leave_field();
        }
    }
    pub fn reset_artist(&mut self) {
        self.blocks.retain(|b| b.part != Part::Artist);
    }
    pub fn prepare(&mut self, part: Part, text: &str, style: TextStyle, width: f32) -> f32 {
        let options = TextOptions::wrap(width.max(1.));
        if let Some(b) = self.blocks.iter().find(|b| {
            b.part == part
                && b.layout.text() == text
                && b.layout.style() == &style
                && b.layout.options() == options
        }) {
            return b.layout.metrics().height;
        }
        self.blocks.retain(|b| b.part != part);
        let (Ok(layout), Ok(native)) = (
            TextLayout::new(text, style.clone(), options),
            create_text_layout(text, &style, options),
        ) else {
            return 0.;
        };
        let h = layout.metrics().height;
        self.blocks.push(Block {
            part,
            layout,
            native,
            origin: Point::new(0., 0.),
            clip: Rect::new(0., 0., 0., 0.),
        });
        self.blocks.sort_by_key(|b| b.part);
        h
    }
    pub fn draw(&mut self, part: Part, c: &mut Canvas, origin: Point, clip: Rect) {
        let range = self.range();
        let Some(b) = self.blocks.iter_mut().find(|b| b.part == part) else {
            return;
        };
        b.origin = origin;
        b.clip = clip;
        c.with_save(|c| {
            c.clip(clip);
            if let Some((a, z)) = range.filter(|(a, z)| a.0 <= part && part <= z.0) {
                let start = if part == a.0 { a.1 } else { 0 };
                let end = if part == z.0 {
                    z.1.min(b.len())
                } else {
                    b.len()
                };
                if end > start {
                    unsafe {
                        let mut n = 0;
                        let _ = b.native.HitTestTextRange(
                            start,
                            end - start,
                            origin.x,
                            origin.y,
                            None,
                            &mut n,
                        );
                        let mut spans = vec![DWRITE_HIT_TEST_METRICS::default(); n as usize];
                        if n > 0
                            && b.native
                                .HitTestTextRange(
                                    start,
                                    end - start,
                                    origin.x,
                                    origin.y,
                                    Some(&mut spans),
                                    &mut n,
                                )
                                .is_ok()
                        {
                            for r in spans.iter().take(n as usize) {
                                c.fill_rect(
                                    Rect::new(r.left, r.top, r.width.max(2.), r.height),
                                    Color::hex(0x506447),
                                );
                            }
                        }
                    }
                }
            }
            c.text_layout(&b.layout, origin);
        });
    }
    fn range(&self) -> Option<(Mark, Mark)> {
        let a = self.anchor?;
        let z = self.end?;
        Some((a.min(z), a.max(z)))
    }
    pub fn begin(&mut self, p: Point) {
        let anchor = self.targets().find(|b| b.contains(p)).map(|b| b.hit(p));
        self.anchor = anchor;
        self.end = self.anchor;
        self.dragging = self.anchor.is_some();
    }
    pub fn moved(&self) -> bool {
        self.anchor != self.end
    }
    pub fn drag(&mut self, p: Point) {
        if !self.dragging {
            return;
        }
        let b = self.targets().find(|b| b.contains(p)).or_else(|| {
            self.targets().min_by(|a, b| {
                let distance = |v: &Block| {
                    let top = v.origin.y.max(v.clip.y);
                    let bottom =
                        (v.origin.y + v.layout.metrics().height).min(v.clip.y + v.clip.height);
                    (top - p.y).max(p.y - bottom).max(0.)
                };
                distance(a).total_cmp(&distance(b))
            })
        });
        if let Some(b) = b {
            self.end = Some(b.hit(p));
        }
    }
    pub fn body_drag(&self) -> bool {
        self.dragging && self.anchor.is_some_and(|a| a.0 == Part::Body)
    }
    pub fn cursor(&mut self, p: Point, editing: bool, ctx: &mut rusterize::Context) {
        let active = editing || self.blocks.iter().any(|b| b.contains(p));
        if active != self.text_cursor {
            self.text_cursor = active;
            ctx.set_cursor(if active {
                rusterize::native::Cursor::Text
            } else {
                rusterize::native::Cursor::Arrow
            });
        }
    }
    pub fn all(&mut self) {
        let first = self.targets().next().map(|b| Mark(b.part, 0));
        let last = self.targets().next_back().map(|b| Mark(b.part, b.len()));
        if first.is_some() {
            self.anchor = first;
            self.end = last;
        }
    }
    pub fn copied(&self) -> Option<String> {
        let (a, z) = self.range()?;
        if a == z {
            return None;
        }
        let mut parts = vec![];
        for b in self
            .blocks
            .iter()
            .filter(|b| a.0 <= b.part && b.part <= z.0)
        {
            let start = if b.part == a.0 { a.1 } else { 0 };
            let end = if b.part == z.0 { z.1 } else { b.len() };
            let units = b
                .layout
                .text()
                .encode_utf16()
                .skip(start as usize)
                .take(end.saturating_sub(start) as usize)
                .collect::<Vec<_>>();
            if !units.is_empty() {
                parts.push(String::from_utf16_lossy(&units));
            }
        }
        Some(parts.join("\n\n"))
    }
}
