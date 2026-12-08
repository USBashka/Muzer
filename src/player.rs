use anyhow::Result;
use rodio::{source::SeekError, Decoder, OutputStream, OutputStreamBuilder, Sink, Source};
use rustfft::{num_complex::Complex32, Fft, FftPlanner};
use std::{
    fs::File,
    path::Path,
    sync::{
        mpsc::{self, Receiver, SyncSender},
        Arc,
    },
    time::Duration,
};

const N: usize = 2048;
pub const BANDS: usize = 40;
struct Tap<S> {
    inner: S,
    tx: SyncSender<Box<[f32; N]>>,
    block: [f32; N],
    frame: usize,
    channel: u16,
    sum: f32,
}
impl<S: Source> Iterator for Tap<S> {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let value = self.inner.next()?;
        self.sum += value;
        self.channel += 1;
        if self.channel == self.inner.channels() {
            self.block[self.frame] = self.sum / self.channel as f32;
            self.channel = 0;
            self.sum = 0.0;
            self.frame += 1;
            if self.frame == N {
                let _ = self.tx.try_send(Box::new(self.block));
                self.frame = 0;
            }
        }
        Some(value)
    }
}
impl<S: Source> Source for Tap<S> {
    fn channels(&self) -> u16 {
        self.inner.channels()
    }
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.frame = 0;
        self.channel = 0;
        self.sum = 0.0;
        self.inner.try_seek(pos)
    }
}
pub struct Player {
    sink: Sink,
    _stream: OutputStream,
    rx: Receiver<Box<[f32; N]>>,
    rate: u32,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    pub bands: [f32; BANDS],
    pub duration: f64,
}
#[cfg(test)]
#[test]
#[ignore = "opens the default Windows audio device"]
fn muted_track_starts_silent_and_live_volume_reaches_the_sink() {
    let dir = std::env::temp_dir().join(format!("muzer-gain-{}", std::process::id()));
    let track = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("vendor/rusterize/examples/media/assets/demo.mp3");
    let mut app = crate::App::new(dir.clone(), vec![]).unwrap();
    app.db.execute(
        "INSERT INTO tracks(path,stamp,title,artist,album,secs,cover,embedded) VALUES(?1,'test','Test','','',10,'','')",
        [track.to_str().unwrap()],
    ).unwrap();
    app.reload().unwrap();
    app.set_volume(0.65, true).unwrap();
    app.set_volume(0., true).unwrap();
    app.play(0, false).unwrap();
    assert_eq!(app.player.as_ref().unwrap().sink.volume(), 0.);
    app.player.as_ref().unwrap().toggle();
    app.muted = false;
    app.apply_volume(true).unwrap();
    assert_eq!(app.player.as_ref().unwrap().sink.volume(), 0.65);
    app.set_volume(0.7, true).unwrap();
    assert_eq!(app.player.as_ref().unwrap().sink.volume(), 0.7);
    drop(app);
    for file in ["library.sqlite", "Лайки.m3u8"] {
        std::fs::remove_file(dir.join(file)).unwrap();
    }
    for subdir in ["covers", "online"] {
        std::fs::remove_dir(dir.join(subdir)).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
}
impl Player {
    pub fn open(path: &Path, volume: f32, duration: f64) -> Result<Self> {
        let decoder = Decoder::try_from(File::open(path)?)?;
        let rate = decoder.sample_rate();
        let duration = decoder
            .total_duration()
            .map(|d| d.as_secs_f64())
            .unwrap_or(duration);
        let mut stream = OutputStreamBuilder::open_default_stream()?;
        stream.log_on_drop(false);
        let sink = Sink::connect_new(stream.mixer());
        let (tx, rx) = mpsc::sync_channel(8);
        sink.set_volume(volume);
        sink.append(Tap {
            inner: decoder,
            tx,
            block: [0.0; N],
            frame: 0,
            channel: 0,
            sum: 0.0,
        });
        Ok(Self {
            sink,
            _stream: stream,
            rx,
            rate,
            fft: FftPlanner::new().plan_fft_forward(N),
            window: (0..N)
                .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (N - 1) as f32).cos())
                .collect(),
            bands: [0.0; BANDS],
            duration,
        })
    }
    pub fn paused(&self) -> bool {
        self.sink.is_paused()
    }
    pub fn toggle(&self) {
        if self.paused() {
            self.sink.play()
        } else {
            self.sink.pause()
        }
    }
    pub fn ended(&self) -> bool {
        self.sink.empty()
    }
    pub fn position(&self) -> f64 {
        self.sink.get_pos().as_secs_f64()
    }
    pub fn seek(&self, f: f32) -> Result<()> {
        self.sink
            .try_seek(Duration::from_secs_f64(
                self.duration * f.clamp(0.0, 1.0) as f64,
            ))
            .map_err(|e| anyhow::anyhow!(e.to_string()))
    }
    pub fn volume(&self, v: f32) {
        self.sink.set_volume(v)
    }
    pub fn update(&mut self) {
        if self.paused() {
            return;
        }
        let Some(block) = self.rx.try_iter().last() else {
            return;
        };
        let mut bins: Vec<_> = block
            .iter()
            .zip(&self.window)
            .map(|(x, w)| Complex32::new(x * w, 0.0))
            .collect();
        self.fft.process(&mut bins);
        let hz_to_bin = |hz: f32| (hz * N as f32 / self.rate as f32).round() as usize;
        let hi = 16000.0f32.min(self.rate as f32 * 0.49);
        for (i, b) in self.bands.iter_mut().enumerate() {
            let edge = |j: usize| {
                hz_to_bin(36.0 * (hi / 36.0).powf(j as f32 / BANDS as f32)).clamp(1, N / 2 - 1)
            };
            let start = edge(i);
            let end = edge(i + 1).max(start + 1);
            let peak = bins[start..end]
                .iter()
                .map(|z| z.norm())
                .fold(0.0, f32::max)
                * 4.0
                / N as f32;
            let level = ((20.0 * peak.max(1e-6).log10() + 66.0) / 66.0).clamp(0.0, 1.0);
            *b = level.max(*b * 0.73);
        }
    }
}
