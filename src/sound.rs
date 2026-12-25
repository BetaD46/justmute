//! Built-in, synthesized audio cues. No bundled audio files or external codecs
//! are needed; each cue is a tiny 48 kHz mono PCM WAV generated at play time and
//! played asynchronously through the Windows default output endpoint.

use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_PURGE};

const SAMPLE_RATE: u32 = 48_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    /// Descending, lower "off" sound.
    Muted,
    /// Ascending, brighter "on" sound.
    Unmuted,
    /// Soft low double pulse when an action could not be completed.
    Error,
    /// Preview button in settings.
    PreviewMuted,
    PreviewUnmuted,
}

struct Note {
    freq_hz: f32,
    duration_ms: u32,
    gap_ms: u32,
    gain: f32,
}

pub fn build_cue(kind: Cue, volume_percent: u8) -> Vec<u8> {
    let volume = (volume_percent.min(100) as f32) / 100.0;
    // Cues stay gentle by design; this is the peak gain at 100 %.
    let master = 0.34 * volume;
    let notes: Vec<Note> = match kind {
        Cue::Muted => vec![
            Note {
                freq_hz: 659.25,
                duration_ms: 105,
                gap_ms: 36,
                gain: 0.80,
            },
            Note {
                freq_hz: 440.00,
                duration_ms: 165,
                gap_ms: 0,
                gain: 0.88,
            },
        ],
        Cue::Unmuted => vec![
            Note {
                freq_hz: 523.25,
                duration_ms: 95,
                gap_ms: 28,
                gain: 0.78,
            },
            Note {
                freq_hz: 783.99,
                duration_ms: 155,
                gap_ms: 0,
                gain: 0.84,
            },
        ],
        Cue::Error => vec![
            Note {
                freq_hz: 246.94,
                duration_ms: 90,
                gap_ms: 58,
                gain: 0.75,
            },
            Note {
                freq_hz: 207.65,
                duration_ms: 120,
                gap_ms: 0,
                gain: 0.72,
            },
        ],
        Cue::PreviewMuted => {
            let mut v = build_cue(Cue::Muted, volume_percent);
            // Preview uses the same synthesis path; kept separate so that the
            // UI can label it explicitly.
            v.shrink_to_fit();
            return v;
        }
        Cue::PreviewUnmuted => {
            return build_cue(Cue::Unmuted, volume_percent);
        }
    };

    let mut pcm: Vec<f32> = Vec::new();
    for note in &notes {
        let total = (SAMPLE_RATE as f32 * note.duration_ms as f32 / 1000.0) as usize;
        let gap = (SAMPLE_RATE as f32 * note.gap_ms as f32 / 1000.0) as usize;
        let attack = (SAMPLE_RATE as f32 * 0.006) as usize;
        let release = (SAMPLE_RATE as f32 * 0.030) as usize;
        let amp = master * note.gain;
        for i in 0..total {
            let t = i as f32 / SAMPLE_RATE as f32;
            let phase = 2.0 * std::f32::consts::PI * note.freq_hz * t;
            // A soft bell-ish timbre: fundamental plus quiet upper partials,
            // with the partials dying away faster than the fundamental.
            let decay = (-t * 8.5).exp();
            let tone = (phase.sin()
                + 0.18 * decay * (2.0 * phase).sin()
                + 0.045 * decay * decay * (3.0 * phase).sin())
                / 1.12;
            let env_attack = if i < attack {
                // smoothstep attack to avoid clicks
                let x = i as f32 / attack as f32;
                x * x * (3.0 - 2.0 * x)
            } else {
                1.0
            };
            let env_release = if i + release >= total {
                let x = (total - i) as f32 / release as f32;
                x * x * (3.0 - 2.0 * x)
            } else {
                1.0
            };
            let env = env_attack * env_release * (0.55 + 0.45 * decay);
            pcm.push((tone * amp * env).clamp(-1.0, 1.0));
        }
        pcm.extend(std::iter::repeat(0.0f32).take(gap));
    }

    encode_wav(&pcm)
}

fn encode_wav(samples: &[f32]) -> Vec<u8> {
    let data_len = samples.len() * 2;
    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Owns the WAV buffer that is currently being played asynchronously.
pub struct SoundPlayer {
    buffer: Vec<u8>,
}

impl SoundPlayer {
    pub fn new() -> Self {
        Self { buffer: Vec::new() }
    }

    pub fn play(&mut self, cue: Cue, volume_percent: u8) {
        self.stop();
        let mut wav = build_cue(cue, volume_percent);
        if wav.is_empty() {
            return;
        }
        // Keep the buffer alive for the whole asynchronous playback.
        std::mem::swap(&mut self.buffer, &mut wav);
        unsafe {
            let ok = PlaySoundW(
                PCWSTR(self.buffer.as_ptr() as *const u16),
                None,
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            );
            if !ok.as_bool() {
                crate::logging::warn("播放提示音失败（PlaySoundW 返回 FALSE）");
            }
        }
    }

    pub fn stop(&mut self) {
        unsafe {
            let _ = PlaySoundW(PCWSTR::null(), None, SND_PURGE);
        }
    }
}

impl Drop for SoundPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16_at(wav: &[u8], pos: usize) -> u16 {
        u16::from_le_bytes([wav[pos], wav[pos + 1]])
    }

    fn u32_at(wav: &[u8], pos: usize) -> u32 {
        u32::from_le_bytes([wav[pos], wav[pos + 1], wav[pos + 2], wav[pos + 3]])
    }

    fn peak(wav: &[u8]) -> i32 {
        wav[44..]
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs() as i32)
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn wav_is_well_formed_pcm() {
        let wav = build_cue(Cue::Muted, 55);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(u32_at(&wav, 16), 16);
        assert_eq!(u16_at(&wav, 20), 1, "PCM");
        assert_eq!(u16_at(&wav, 22), 1, "mono");
        assert_eq!(u32_at(&wav, 24), SAMPLE_RATE);
        assert_eq!(u16_at(&wav, 34), 16);
        assert_eq!(&wav[36..40], b"data");
        let data_len = u32_at(&wav, 40) as usize;
        assert_eq!(data_len + 44, wav.len());
        assert_eq!(data_len % 2, 0);
        assert!(u32_at(&wav, 4) as usize + 8 == wav.len());
    }

    #[test]
    fn cues_are_audible_distinct_and_not_clipped() {
        let mute = build_cue(Cue::Muted, 55);
        let unmute = build_cue(Cue::Unmuted, 55);
        let error = build_cue(Cue::Error, 55);
        assert!(peak(&mute) > 1500, "mute cue should have signal");
        assert!(peak(&unmute) > 1500, "unmute cue should have signal");
        assert!(peak(&error) > 500, "error cue should have signal");
        assert!(peak(&mute) < i16::MAX as i32, "must not clip");
        assert_ne!(mute, unmute);
        assert_ne!(mute, error);
        assert!(mute.len() > 20_000);
        assert!(unmute.len() > 20_000);
    }

    #[test]
    fn volume_scales_and_zero_is_silent() {
        let quiet = peak(&build_cue(Cue::Unmuted, 20));
        let loud = peak(&build_cue(Cue::Unmuted, 90));
        assert!(quiet > 0);
        assert!(loud > quiet * 2);
        assert_eq!(peak(&build_cue(Cue::Muted, 0)), 0);
    }
}
