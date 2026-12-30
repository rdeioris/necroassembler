//! The YM2610's two sample formats, with their encoders, and the WAV files they are made from.
//!
//! Both keep 4 bits a sample: a sign and a size in steps, the step growing and shrinking with the
//! signal. A byte holds two samples, the first in its high half. The tables are the NeoGeo Development
//! Wiki's (ADPCM codecs) and the YM2608 manual's.

/// A mono WAV file.
pub struct Wav {
    /// Samples per second.
    pub rate: u32,
    pub samples: Vec<i16>,
}

/// Reads a WAV file, which must be 16-bit mono PCM.
pub fn read_wav(d: &[u8]) -> Result<Wav, String> {
    if d.len() < 12 || &d[..4] != b"RIFF" || &d[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let u16at = |o: usize| u16::from_le_bytes([d[o], d[o + 1]]);
    let u32at = |o: usize| u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    let mut rate = None;
    let mut at = 12;
    while at + 8 <= d.len() {
        let len = u32at(at + 4) as usize;
        let body = at + 8;
        match &d[at..at + 4] {
            b"fmt " if len >= 16 && body + len <= d.len() => {
                let (tag, channels, bits) = (u16at(body), u16at(body + 2), u16at(body + 14));
                // $FFFE: the format is in the extension's first word
                let tag = if tag == 0xFFFE && len >= 26 { u16at(body + 24) } else { tag };
                if tag != 1 {
                    return Err(format!("a WAV of format {tag}: only plain PCM can be encoded"));
                }
                if channels != 1 || bits != 16 {
                    return Err(format!("a WAV of {channels} channel(s) of {bits} bits: a sample is mono, 16 bits"));
                }
                rate = Some(u32at(body + 4));
            }
            b"data" => {
                let rate = rate.ok_or("a WAV with no format before its data")?;
                // a file still being written, or cut, has less than it says
                let end = body.saturating_add(len).min(d.len());
                let samples = d[body..end].as_chunks().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
                return Ok(Wav { rate, samples });
            }
            _ => {}
        }
        at = body.saturating_add(len).saturating_add(len & 1);
    }
    Err("a WAV with no data".into())
}

/// ADPCM-A's steps: 16 x 1.1^n.
pub const STEPS_A: [i32; 49] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190,
    209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552,
];

/// How far each size moves ADPCM-A's place in the step table.
const MOVES_A: [i32; 8] = [-1, -1, -1, -1, 2, 5, 7, 9];

/// What each size multiplies ADPCM-B's step by, in 64ths.
const SCALES_B: [i32; 8] = [57, 57, 57, 57, 77, 102, 128, 153];

/// A decoder's state: where the signal is, and the step (ADPCM-B's own, or ADPCM-A's place in the table).
#[derive(Clone, Copy)]
struct State {
    level: i32,
    step: i32,
}

fn change(code: u8, step: i32) -> i32 {
    let size = (2 * (code as i32 & 7) + 1) * step / 8;
    if code & 8 != 0 {
        -size
    } else {
        size
    }
}

/// One ADPCM-A sample, its level 12 bits. The chip lets the level wrap; the encoder never asks for it.
fn next_a(s: State, code: u8) -> State {
    let level = s.level + change(code, STEPS_A[s.step as usize]);
    State { level, step: (s.step + MOVES_A[code as usize & 7]).clamp(0, 48) }
}

/// One ADPCM-B sample, its level 16 bits.
fn next_b(s: State, code: u8) -> State {
    let level = (s.level + change(code, s.step)).clamp(-32768, 32767);
    State { level, step: (s.step * SCALES_B[code as usize & 7] / 64).clamp(127, 24576) }
}

/// The codes that keep nearest the signal, one sample at a time, among those that stay in range.
fn encode(
    samples: impl Iterator<Item = i32>,
    mut s: State,
    next: fn(State, u8) -> State,
    range: std::ops::RangeInclusive<i32>,
) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, want) in samples.enumerate() {
        let code = (0..16u8)
            .filter(|&c| range.contains(&next(s, c).level))
            .min_by_key(|&c| (next(s, c).level - want).abs())
            .expect("one of the two signs stays in range");
        s = next(s, code);
        if i % 2 == 0 {
            out.push(code << 4);
        } else {
            *out.last_mut().unwrap() |= code;
        }
    }
    out
}

/// The samples, and the silence that fills their last 256 bytes (512 samples).
fn padded(samples: &[i16]) -> impl Iterator<Item = i32> + '_ {
    samples.iter().map(|&s| s as i32).chain(std::iter::repeat(0)).take(samples.len().next_multiple_of(512))
}

/// Encodes to ADPCM-A, filled with silence to a multiple of 256 bytes.
pub fn encode_a(samples: &[i16]) -> Vec<u8> {
    let twelve = padded(samples).map(|s| ((s + 8) >> 4).min(2047));
    encode(twelve, State { level: 0, step: 0 }, next_a, -2048..=2047)
}

/// Encodes to ADPCM-B, filled with silence to a multiple of 256 bytes.
pub fn encode_b(samples: &[i16]) -> Vec<u8> {
    encode(padded(samples), State { level: 0, step: 127 }, next_b, -32768..=32767)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn decode(data: &[u8], mut s: State, next: fn(State, u8) -> State) -> Vec<i32> {
        data.iter()
            .flat_map(|b| [b >> 4, b & 15])
            .map(|c| {
                s = next(s, c);
                s.level
            })
            .collect()
    }

    fn decode_a(d: &[u8]) -> Vec<i32> {
        decode(d, State { level: 0, step: 0 }, next_a).into_iter().map(|v| v * 16).collect()
    }

    fn decode_b(d: &[u8]) -> Vec<i32> {
        decode(d, State { level: 0, step: 127 }, next_b)
    }

    /// The error's level against the signal's, in decibels.
    fn noise(samples: &[i16], decoded: &[i32]) -> f64 {
        let power = |i: &mut dyn Iterator<Item = f64>| i.map(|v| v * v).sum::<f64>();
        let signal = power(&mut samples.iter().map(|&s| s as f64));
        let error = power(&mut samples.iter().zip(decoded).map(|(&s, &d)| s as f64 - d as f64));
        10.0 * (error / signal).log10()
    }

    /// A WAV file of the given shape, as other modules' tests want it.
    pub(crate) fn wav(tag: u16, channels: u16, bits: u16, rate: u32, samples: &[i16]) -> Vec<u8> {
        let mut d = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x10\0\0\0".to_vec();
        d.extend(tag.to_le_bytes());
        d.extend(channels.to_le_bytes());
        d.extend(rate.to_le_bytes());
        d.extend((rate * 2).to_le_bytes());
        d.extend(2u16.to_le_bytes());
        d.extend(bits.to_le_bytes());
        d.extend(b"data");
        d.extend((samples.len() as u32 * 2).to_le_bytes());
        d.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        d
    }

    #[test]
    fn the_steps_grow_by_a_tenth() {
        for (n, &s) in STEPS_A.iter().enumerate() {
            let formula = 16.0 * 1.1f64.powi(n as i32);
            assert!((s as f64 - formula).abs() < 1.0, "step {n}: {s}, {formula}");
        }
    }

    #[test]
    fn a_signal_survives() {
        let sine: Vec<i16> = (0..4096).map(|i| ((i as f64 * 0.1).sin() * 20000.0) as i16).collect();
        let square: Vec<i16> = (0..4096).map(|i| if i / 64 % 2 == 0 { 12000 } else { -12000 }).collect();
        let loud: Vec<i16> = (0..4096).map(|i| if i / 200 % 2 == 0 { 32767 } else { -32768 }).collect();
        for (name, s, limit) in [("sine", &sine, -25.0), ("square", &square, -6.0), ("loud", &loud, -6.0)] {
            let (a, b) = (noise(s, &decode_a(&encode_a(s))), noise(s, &decode_b(&encode_b(s))));
            assert!(a < limit && b < limit, "{name}: {a:.1} dB, {b:.1} dB");
        }
        // silence stays within ADPCM-A's smallest step, and ADPCM-B's
        assert!(decode_a(&encode_a(&[0; 512])).iter().all(|v| v.abs() <= 32));
        assert!(decode_b(&encode_b(&[0; 512])).iter().all(|v| v.abs() <= 15));
    }

    #[test]
    fn the_first_codes() {
        // 1600 is 100 in 12 bits: the largest first step is 15 x 16 / 8 = 30, then 15 x 37 / 8 = 69
        assert_eq!(encode_a(&[1600; 2])[0], 0x77);
        let b = encode_b(&[1000; 2]);
        assert_eq!(b[0] >> 4, 7); // 15 x 127 / 8 = 238
        assert_eq!(b[0] & 15, 7); // the step is 303: 568
        assert_eq!((b.len(), encode_a(&[0; 513]).len(), encode_a(&[]).len()), (256, 512, 0));
    }

    #[test]
    fn wav_files() {
        let w = read_wav(&wav(1, 1, 16, 18500, &[1, -2, 3])).unwrap();
        assert_eq!((w.rate, w.samples), (18500, vec![1, -2, 3]));
        let e = |d: &[u8]| read_wav(d).err().unwrap();
        assert!(e(b"MThd").contains("not a WAV"));
        assert!(e(&wav(3, 1, 32, 44100, &[])).contains("format 3"));
        assert!(e(&wav(1, 2, 16, 44100, &[])).contains("2 channel(s) of 16 bits"));
        assert!(e(&wav(1, 1, 8, 44100, &[])).contains("1 channel(s) of 8 bits"));
        assert!(e(b"RIFF\0\0\0\0WAVE").contains("no data"));
    }
}
