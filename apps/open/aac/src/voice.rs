//! What a tile says. The voice is in the program (flite-rs: CMU Flite's "slt"), so a board speaks
//! with no network and nothing it says leaves the phone.
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RATE: u32 = 48000;
/// 20 ms of sound: how soon a tile touched while another is still being said is heard.
const CHUNK: usize = RATE as usize / 50;
/// The loudest sample of a word, so that every word is as loud as the next.
const PEAK: f32 = 29000.0;

pub struct Voice {
    say: Sender<(u64, String)>,
    /// The newest thing asked for, and the last one finished with.
    asked: Arc<AtomicU64>,
    done: Arc<AtomicU64>,
    failed: Arc<AtomicU64>,
    told: u64,
}

impl Voice {
    pub fn start() -> Self {
        let (say, words) = channel::<(u64, String)>();
        let (asked, done, failed) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let (newest, finished, broken) = (asked.clone(), done.clone(), failed.clone());
        std::thread::spawn(move || {
            let engine = engine();
            for (turn, text) in words {
                if newest.load(Ordering::Acquire) == turn {
                    if let Err(e) = play(&sound(&engine, &text), || newest.load(Ordering::Acquire) != turn) {
                        println!("aac: could not speak: {e}");
                        broken.fetch_add(1, Ordering::Release);
                    }
                }
                finished.store(turn, Ordering::Release);
            }
        });
        Voice { say, asked, done, failed, told: 0 }
    }

    /// Say this now. What is still being said is cut off: the newest touch is what is meant.
    pub fn say(&self, text: &str) {
        let turn = self.asked.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.say.send((turn, text.to_string()));
    }

    pub fn stop(&self) {
        let turn = self.asked.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.say.send((turn, String::new()));
    }

    pub fn speaking(&self) -> bool {
        self.done.load(Ordering::Acquire) < self.asked.load(Ordering::Acquire)
    }

    /// True once for each time the sound could not be played.
    pub fn take_failure(&mut self) -> bool {
        let now = self.failed.load(Ordering::Acquire);
        std::mem::replace(&mut self.told, now) != now
    }
}

fn engine() -> flite_rs::Engine {
    let mut engine = flite_rs::Engine::new();
    engine.select_voice("slt");
    engine
}

/// The words as 48 kHz samples, all as loud as each other.
fn sound(engine: &flite_rs::Engine, text: &str) -> Vec<i16> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let audio = engine.synthesize(text);
    let from = &audio.samples;
    let peak = from.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    if peak == 0 {
        return Vec::new();
    }
    let gain = PEAK / peak as f32;
    let step = audio.sample_rate as f32 / RATE as f32;
    let length = (from.len() as f32 / step) as usize;
    (0..length)
        .map(|i| {
            let at = i as f32 * step;
            let a = from[(at as usize).min(from.len() - 1)] as f32;
            let b = from[(at as usize + 1).min(from.len() - 1)] as f32;
            ((a + (b - a) * at.fract()) * gain) as i16
        })
        .collect()
}

fn play(samples: &[i16], cut: impl Fn() -> bool) -> io::Result<()> {
    if samples.is_empty() {
        return Ok(());
    }
    let mut out = OpenOptions::new().write(true).open("/dev/violet/audio")?;
    let config = [RATE, 1, 1, 0];
    if unsafe { libc::ioctl(out.as_raw_fd(), 0x5610, config.as_ptr()) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut due = Instant::now();
    for chunk in samples.chunks(CHUNK) {
        if cut() {
            break;
        }
        let bytes: Vec<u8> = chunk.iter().flat_map(|s| s.to_le_bytes()).collect();
        out.write_all(&bytes)?;
        due += Duration::from_secs_f64(chunk.len() as f64 / RATE as f64);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_of_the_bank_and_a_name_of_ones_own_are_heard() {
        let engine = engine();
        assert_eq!(engine.voice_name(), "slt");
        for word in crate::symbols::all().iter().map(|s| s.word).chain(["Parker", "I want to go home, please."]) {
            let pcm = sound(&engine, word);
            let seconds = pcm.len() as f32 / RATE as f32;
            assert!((0.1..6.0).contains(&seconds), "{word}: {seconds} s");
            let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap();
            assert!((28000..=29000).contains(&peak), "{word}: {peak}");
        }
        assert!(sound(&engine, "  ").is_empty());
        // nothing that can be typed stops the voice
        for odd in ["?!", "…", "ñandú", "12:30", "😀", "a\u{0}b"] {
            sound(&engine, odd);
        }
    }
}
