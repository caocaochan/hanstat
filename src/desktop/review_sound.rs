//! Plays the sounds of flashcards, one after the other.

use crate::tts_engine::{
    CardAudioContext, decode_audio_mono, play_f32_samples_cancellable, resolve_card_tts_audio,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// No recording on a card is as large as this.
const LARGEST: u64 = 50_000_000;

pub enum Clip {
    File(PathBuf),
    /// Read by the user's voice for its language.
    Say(String, Box<CardAudioContext>),
}

impl Clip {
    fn samples(self) -> Result<(Vec<f32>, u32), String> {
        let (bytes, ending) = match self {
            Self::File(path) => {
                let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
                if size > LARGEST {
                    return Err("This sound is too large".to_owned());
                }
                let ending = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                let ending = ending.to_ascii_lowercase();
                (std::fs::read(&path).map_err(|e| e.to_string())?, ending)
            }
            Self::Say(text, ctx) => {
                let clip = resolve_card_tts_audio(&ctx, &text, false)?;
                let clip = clip.ok_or("No voice is set up for this language in Read aloud")?;
                let ending = clip.media_name.rsplit('.').next().unwrap_or("opus");
                (clip.bytes, ending.to_owned())
            }
        };
        // Ogg holds Opus or Vorbis, whatever the file is called.
        let start = &bytes[..bytes.len().min(256)];
        if start.windows(8).any(|w| w == b"OpusHead") {
            return hanstat::tts_core::opus::decode(bytes);
        }
        decode_audio_mono(bytes, &ending)
    }
}

/// Stops when it is dropped.
#[derive(Default)]
pub struct Player(Option<Arc<AtomicBool>>);

impl Player {
    /// Instead of what is playing. `failed` is told on the thread that plays.
    pub fn play(&mut self, clips: Vec<Clip>, failed: impl Fn(String) + Send + 'static) {
        self.stop();
        if clips.is_empty() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.0 = Some(stop.clone());
        let play = move || {
            for clip in clips {
                if stop.load(Relaxed) {
                    return;
                }
                let done = clip.samples().and_then(|(samples, rate)| {
                    if samples.is_empty() || stop.load(Relaxed) {
                        return Ok(());
                    }
                    play_f32_samples_cancellable(&samples, rate, &stop)
                });
                if let Err(e) = done
                    && !stop.load(Relaxed)
                {
                    failed(e);
                }
            }
        };
        let thread = std::thread::Builder::new().name("review-sound".into());
        let _ = thread.spawn(play);
    }

    pub fn stop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop.store(true, Relaxed);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
    }
}
