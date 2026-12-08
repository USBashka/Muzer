use anyhow::{ensure, Context, Result};
use ort::{session::Session, value::Tensor};
use rodio::{Decoder, Source};
use rustfft::{num_complex::Complex32, Fft, FftPlanner};
use std::{f32::consts::PI, fs::File, path::Path, sync::Arc, time::Duration};

const RATE: usize = 16000;
const FFT: usize = 512;
const FRAMES: usize = 128;
const HOP: usize = 256;
const SAMPLES: usize = (FRAMES - 1) * HOP + FFT;
pub const DIM: usize = 1280;

pub struct Analyzer {
    session: Session,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    filters: Vec<Vec<(usize, f32)>>,
    labels: Vec<String>,
}

fn mel(hz: f32) -> f32 {
    if hz < 1000.0 {
        hz * 0.015
    } else {
        15.0 + (hz / 1000.0).ln() * 27.0 / 6.4_f32.ln()
    }
}
fn hz(mel: f32) -> f32 {
    if mel < 15.0 {
        mel / 0.015
    } else {
        1000.0 * ((mel - 15.0) * 6.4_f32.ln() / 27.0).exp()
    }
}

impl Analyzer {
    pub fn new() -> Result<Self> {
        let dll = std::env::current_exe()?.with_file_name("onnxruntime.dll");
        ensure!(dll.is_file(), "Рядом с плеером отсутствует onnxruntime.dll");
        ort::init_from(dll.to_string_lossy())
            .with_name("Muzer")
            .commit()?;
        let session = Session::builder()?
            .with_intra_threads(2)?
            .with_inter_threads(1)?
            .commit_from_memory(include_bytes!("../assets/discogs.onnx"))?;
        let metadata: serde_json::Value =
            serde_json::from_str(include_str!("../assets/discogs.json"))?;
        let labels = metadata["classes"]
            .as_array()
            .context("Нет списка стилей")?
            .iter()
            .map(|v| v.as_str().unwrap_or_default().to_owned())
            .collect();
        let edges: Vec<_> = (0..98).map(|i| hz(mel(8000.0) * i as f32 / 97.0)).collect();
        let filters = edges
            .windows(3)
            .map(|e| {
                (0..=FFT / 2)
                    .filter_map(|i| {
                        let f = i as f32 * RATE as f32 / FFT as f32;
                        let w = ((f - e[0]) / (e[1] - e[0])).min((e[2] - f) / (e[2] - e[1]));
                        (w > 0.0).then_some((i, 2.0 * w / (e[2] - e[0])))
                    })
                    .collect()
            })
            .collect();
        Ok(Self {
            session,
            fft: FftPlanner::new().plan_fft_forward(FFT),
            window: (0..FFT)
                .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / (FFT - 1) as f32).cos())
                .collect(),
            filters,
            labels,
        })
    }

    fn patch(&self, pcm: &[f32], out: &mut Vec<f32>) {
        let mut frame = vec![Complex32::default(); FFT];
        let mut power = [0.0; FFT / 2 + 1];
        for i in 0..FRAMES {
            for (j, z) in frame.iter_mut().enumerate() {
                *z = Complex32::new(pcm[i * HOP + j] * self.window[j], 0.0);
            }
            self.fft.process(&mut frame);
            for (p, z) in power.iter_mut().zip(&frame) {
                *p = z.norm_sqr();
            }
            for filter in &self.filters {
                let e: f32 = filter.iter().map(|(k, w)| power[*k] * w).sum();
                out.push((1.0 + 10000.0 * e).log10());
            }
        }
    }

    pub fn track(&mut self, path: &Path, duration: f64) -> Result<(Vec<f32>, String)> {
        let mut decoder = Decoder::try_from(File::open(path)?)?;
        let rate = decoder.sample_rate() as usize;
        let channels = decoder.channels() as usize;
        ensure!(rate > 0 && channels > 0, "Некорректный формат аудио");
        let length = decoder
            .total_duration()
            .map(|d| d.as_secs_f64())
            .unwrap_or(duration);
        let span = SAMPLES as f64 / RATE as f64;
        let count = ((length / span).floor() as usize).clamp(1, 8);
        let mut input = Vec::with_capacity(count * FRAMES * 96);
        let kernel = Resampler::new(rate);
        let mut actual = 0;
        for i in 0..count {
            let start = ((i as f64 + 0.5) * length / count as f64 - span / 2.0).max(0.0);
            if start > 0.0 && decoder.try_seek(Duration::from_secs_f64(start)).is_err() && i > 0 {
                break;
            }
            let frames = (SAMPLES * rate).div_ceil(RATE) + 32;
            let mut mono = Vec::with_capacity(frames);
            for _ in 0..frames {
                let Some(first) = decoder.next() else { break };
                let sum = first + (1..channels).filter_map(|_| decoder.next()).sum::<f32>();
                mono.push(sum / channels as f32);
            }
            if mono.is_empty() {
                continue;
            }
            self.patch(&kernel.convert(&mono), &mut input);
            actual += 1;
        }
        ensure!(actual > 0, "Нет декодируемого звука");
        let outputs = self.session.run(ort::inputs![Tensor::from_array((
            [actual, FRAMES, 96],
            input
        ))?])?;
        let (_, vectors) = outputs["embeddings"].try_extract_tensor::<f32>()?;
        let (_, styles) = outputs["activations"].try_extract_tensor::<f32>()?;
        let mut vector = vec![0.0; DIM];
        for row in vectors.chunks_exact(DIM) {
            for (a, b) in vector.iter_mut().zip(row) {
                *a += b;
            }
        }
        let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
        ensure!(norm.is_finite() && norm > 0.0, "Некорректный эмбеддинг");
        for x in &mut vector {
            *x /= norm;
        }
        let mut scores = vec![0.0f32; self.labels.len()];
        for row in styles.chunks_exact(scores.len()) {
            for (a, b) in scores.iter_mut().zip(row) {
                *a += b;
            }
        }
        let best = scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        Ok((vector, self.labels[best].replace("---", " / ")))
    }
}

// Windowed sinc low-pass before downsampling. Fractional phases are shared by all excerpts.
struct Resampler {
    rate: usize,
    phases: Vec<[f32; 48]>,
}
impl Resampler {
    fn new(rate: usize) -> Self {
        let cutoff = (RATE as f32 / rate as f32).min(1.0);
        let phases = (0..256)
            .map(|p| {
                let mut taps = [0.0; 48];
                for (i, w) in taps.iter_mut().enumerate() {
                    let x = i as f32 - 23.0 - p as f32 / 256.0;
                    let a = PI * x * cutoff;
                    let sinc = if a.abs() < 1e-6 { 1.0 } else { a.sin() / a };
                    *w = sinc * (0.5 + 0.5 * (PI * x / 24.0).cos()) * cutoff;
                }
                let sum: f32 = taps.iter().sum();
                for w in &mut taps {
                    *w /= sum;
                }
                taps
            })
            .collect();
        Self { rate, phases }
    }
    fn convert(&self, samples: &[f32]) -> Vec<f32> {
        (0..SAMPLES)
            .map(|i| {
                let t = i * self.rate;
                if self.rate == RATE {
                    return samples.get(i).copied().unwrap_or(0.0);
                }
                let center = (t / RATE) as isize;
                self.phases[(t % RATE) * 256 / RATE]
                    .iter()
                    .enumerate()
                    .map(|(j, w)| {
                        samples
                            .get((center + j as isize - 23) as usize)
                            .copied()
                            .unwrap_or(0.0)
                            * w
                    })
                    .sum()
            })
            .collect()
    }
}
