//! Аудиовыход через cpal: стерео-очередь f32, которую наполняет декодер,
//! а callback устройства забирает по кадрам. Позиция воспроизведения считается
//! по реально отданным в устройство кадрам — это и есть мастер-часы A/V.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};

struct Shared {
    queue: Mutex<VecDeque<f32>>,
    played: AtomicU64,
    volume: AtomicU32,
    playing: AtomicBool,
    channels: usize,
}

pub struct AudioOut {
    _stream: Stream,
    shared: Arc<Shared>,
    pub rate: u32,
    pub channels: usize,
}

impl AudioOut {
    pub fn new() -> Result<AudioOut, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "нет устройства вывода звука".to_string())?;
        let default_cfg = device
            .default_output_config()
            .map_err(|e| format!("конфигурация вывода: {e}"))?;

        let mut chosen = default_cfg;
        if chosen.channels() != 2 {
            if let Ok(configs) = device.supported_output_configs() {
                if let Some(alt) = configs
                    .filter(|c| c.channels() == 2)
                    .find(|c| {
                        matches!(
                            c.sample_format(),
                            SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16
                        )
                    })
                    .map(|c| c.with_max_sample_rate())
                {
                    chosen = alt;
                }
            }
        }

        let sample_format = chosen.sample_format();
        let config: StreamConfig = chosen.config();
        let rate = config.sample_rate.0;
        let channels = config.channels as usize;

        let shared = Arc::new(Shared {
            queue: Mutex::new(VecDeque::with_capacity(rate as usize)),
            played: AtomicU64::new(0),
            volume: AtomicU32::new(1.0f32.to_bits()),
            playing: AtomicBool::new(false),
            channels,
        });

        let stream = match sample_format {
            SampleFormat::F32 => build::<f32>(&device, &config, shared.clone())?,
            SampleFormat::I16 => build::<i16>(&device, &config, shared.clone())?,
            SampleFormat::U16 => build::<u16>(&device, &config, shared.clone())?,
            other => return Err(format!("неподдерживаемый формат вывода {other:?}")),
        };
        stream
            .play()
            .map_err(|e| format!("запуск аудиопотока: {e}"))?;

        Ok(AudioOut {
            _stream: stream,
            shared,
            rate,
            channels,
        })
    }

    pub fn push(&self, samples: &[f32]) {
        let mut q = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() < self.rate as usize * 4 {
            q.extend(samples.iter().copied());
        }
    }

    pub fn buffered_secs(&self) -> f64 {
        let q = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        q.len() as f64 / 2.0 / self.rate as f64
    }

    pub fn played_secs(&self) -> f64 {
        self.shared.played.load(Ordering::Relaxed) as f64 / self.rate as f64
    }

    pub fn reset(&self) {
        self.shared
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.shared.played.store(0, Ordering::Relaxed);
    }

    pub fn set_playing(&self, playing: bool) {
        self.shared.playing.store(playing, Ordering::Relaxed);
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared
            .volume
            .store(volume.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    }
}

fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    shared: Arc<Shared>,
) -> Result<Stream, String>
where
    T: SizedSample + FromSample<f32> + 'static,
{
    let s = shared.clone();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| fill(data, &s),
            move |err| crate::log::warn(&format!("аудиопоток: {err}")),
            None,
        )
        .map_err(|e| format!("создание аудиопотока: {e}"))
}

fn fill<T>(data: &mut [T], shared: &Shared)
where
    T: SizedSample + FromSample<f32>,
{
    let ch = shared.channels.max(1);
    let zero = <T as Sample>::from_sample(0.0f32);

    if !shared.playing.load(Ordering::Relaxed) {
        for s in data.iter_mut() {
            *s = zero;
        }
        return;
    }

    let vol = f32::from_bits(shared.volume.load(Ordering::Relaxed));
    let mut q = shared.queue.lock().unwrap_or_else(|e| e.into_inner());
    let mut played: u64 = 0;
    let mut pos = 0usize;

    for _ in 0..(data.len() / ch) {
        let l = q.pop_front();
        let r = q.pop_front();
        match (l, r) {
            (Some(l), Some(r)) => {
                played += 1;
                let l = l * vol;
                let r = r * vol;
                if ch == 1 {
                    data[pos] = <T as Sample>::from_sample((l + r) * 0.5);
                    pos += 1;
                } else {
                    data[pos] = <T as Sample>::from_sample(l);
                    pos += 1;
                    data[pos] = <T as Sample>::from_sample(r);
                    pos += 1;
                    for _ in 2..ch {
                        data[pos] = zero;
                        pos += 1;
                    }
                }
            }
            _ => {
                for _ in 0..ch {
                    data[pos] = zero;
                    pos += 1;
                }
            }
        }
    }
    drop(q);
    if played > 0 {
        shared.played.fetch_add(played, Ordering::Relaxed);
    }
}
