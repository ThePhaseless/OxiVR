//! Reading WAV files and turning sound into vibration samples.

use crate::abi::*;

const HEADER: usize = 44;

/// The format number of samples that are `f32`. 1 is whole numbers.
const FLOAT: u16 = 3;

/// Samples per second of the Touch vibration.
const HAPTICS_RATE: usize = 320;

/// The samples of one channel and their frequency. Like the original, it knows only files with
/// the plain header of 44 bytes.
pub fn read(file: &[u8], channel: i32) -> Result<(Vec<f32>, i32), OvrResult> {
    if file.len() <= HEADER {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let (header, data) = file.split_at(HEADER);
    let is = |at: usize, tag: &[u8; 4]| header[at..at + 4] == *tag;
    if !(is(0, b"RIFF") && is(8, b"WAVE") && is(12, b"fmt ") && is(36, b"data")) {
        return Err(ERROR_INVALID_OPERATION);
    }
    let short = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]);
    let long = |at: usize| u32::from(short(at)) | u32::from(short(at + 2)) << 16;
    let (format, channels, bits) = (short(20), short(22), short(34));
    if !matches!((format, channels, bits), (1 | FLOAT, 1 | 2, 8 | 16 | 32)) {
        return Err(ERROR_UNSUPPORTED);
    }

    // The size comes from the file. The original trusts it and reads beyond a cut file.
    let data = &data[..data.len().min(long(40) as usize)];
    let bytes = usize::from(bits / 8);
    let skipped = if channels == 2 && channel == 1 {
        bytes
    } else {
        0
    };
    let samples = data
        .chunks_exact(bytes * usize::from(channels))
        .map(|frame| sample(&frame[skipped..skipped + bytes], format))
        .collect();
    Ok((samples, long(24) as i32))
}

fn sample(bytes: &[u8], format: u16) -> f32 {
    match *bytes {
        [a] => f32::from(a) / 255.0 * 2.0 - 1.0,
        [a, b] => (f32::from(i16::from_le_bytes([a, b])) / 32767.0).max(-1.0),
        [a, b, c, d] if format == FLOAT => f32::from_le_bytes([a, b, c, d]),
        [a, b, c, d] => i32::from_le_bytes([a, b, c, d]) as f32 / 2_147_483_648.0,
        _ => unreachable!("`read` lets only 8, 16 and 32 bits through"),
    }
}

/// The vibration samples of a sound. `frequency` is at least 1.
pub fn haptics(samples: &[f32], frequency: u32) -> Vec<u8> {
    let frequency = frequency as usize;
    (0..(samples.len() * HAPTICS_RATE).div_ceil(frequency))
        // The conversion to `u8` limits the value to 255.
        .map(|i| (samples[i * frequency / HAPTICS_RATE].abs() * 255.0).round() as u8)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PCM: u16 = 1;

    fn wav(format: u16, channels: u16, bits: u16, data: &[u8]) -> Vec<u8> {
        let frame = channels * bits / 8;
        let mut file = Vec::new();
        file.extend(b"RIFF");
        file.extend((36 + data.len() as u32).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16u32.to_le_bytes());
        file.extend(format.to_le_bytes());
        file.extend(channels.to_le_bytes());
        file.extend(48_000u32.to_le_bytes());
        file.extend((48_000 * u32::from(frame)).to_le_bytes());
        file.extend(frame.to_le_bytes());
        file.extend(bits.to_le_bytes());
        file.extend(b"data");
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(data);
        file
    }

    #[test]
    fn every_format() {
        let shorts: Vec<u8> = [0i16, i16::MAX, i16::MIN]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let longs: Vec<u8> = [0i32, 1 << 30, i32::MIN]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let floats: Vec<u8> = [0.25f32, -1.5, 2.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        for (format, bits, data, samples) in [
            (PCM, 8, &[0u8, 51, 255][..], [-1.0, -0.6, 1.0]),
            (PCM, 16, &shorts, [0.0, 1.0, -1.0]),
            (PCM, 32, &longs, [0.0, 0.5, -1.0]),
            (FLOAT, 32, &floats, [0.25, -1.5, 2.0]),
        ] {
            // The channel does not matter for one channel.
            for channel in [0, 1] {
                let read = read(&wav(format, 1, bits, data), channel);
                assert_eq!(read, Ok((samples.to_vec(), 48_000)), "{format} {bits}");
            }
        }
    }

    #[test]
    fn channels() {
        let data: Vec<u8> = [0.1f32, 0.2, 0.3, 0.4]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let file = wav(FLOAT, 2, 32, &data);
        for (channel, samples) in [
            (0, [0.1, 0.3]),
            (1, [0.2, 0.4]),
            (2, [0.1, 0.3]),
            (-1, [0.1, 0.3]),
        ] {
            assert_eq!(read(&file, channel), Ok((samples.to_vec(), 48_000)));
        }
    }

    #[test]
    fn bad_headers() {
        let good = wav(PCM, 1, 8, &[0; 8]);
        for position in [0, 8, 12, 36] {
            let mut file = good.clone();
            file[position] = b'x';
            assert_eq!(read(&file, 0), Err(ERROR_INVALID_OPERATION), "{position}");
        }
        for (format, channels, bits) in [
            (0, 1, 16),
            (2, 1, 16),
            (0xFFFE, 1, 16),
            (PCM, 0, 16),
            (PCM, 3, 16),
            (PCM, 1, 0),
            (PCM, 1, 24),
            (FLOAT, 1, 64),
        ] {
            let file = wav(format, channels, bits, &[0; 8]);
            assert_eq!(read(&file, 0), Err(ERROR_UNSUPPORTED));
        }
    }

    #[test]
    fn short_and_cut_files() {
        assert_eq!(read(&[], 0), Err(ERROR_INVALID_PARAMETER));
        let file = wav(PCM, 1, 8, &[255]);
        assert_eq!(read(&file[..44], 0), Err(ERROR_INVALID_PARAMETER));
        assert_eq!(read(&file, 0), Ok((vec![1.0], 48_000)));

        // The header promises four samples. The buffer ends in the middle of the third.
        let file = wav(PCM, 1, 16, &[0; 8]);
        assert_eq!(read(&file[..44 + 5], 0), Ok((vec![0.0; 2], 48_000)));
        let mut file = file;
        file[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(read(&file, 0), Ok((vec![0.0; 4], 48_000)));
        // What follows the data is not sound.
        file[40..44].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(read(&file, 0), Ok((vec![0.0; 2], 48_000)));
    }

    #[test]
    fn haptics_take_320_samples_per_second() {
        let samples: Vec<f32> = (0..48_000)
            .map(|i| (i / 150 % 256) as f32 / 255.0)
            .collect();
        let clip = haptics(&samples, 48_000);
        let expected: Vec<u8> = (0..320).map(|i| (i % 256) as u8).collect();
        assert_eq!(clip, expected);

        assert_eq!(haptics(&[0.0; 44_100], 44_100).len(), 320);
        assert_eq!(haptics(&[0.0; 44_101], 44_100).len(), 321);
        // One step is 137.8 samples, and the position is rounded down.
        let mut samples = [0.0; 300];
        (samples[137], samples[275]) = (1.0, 1.0);
        assert_eq!(haptics(&samples, 44_100), [0, 255, 255]);
    }

    #[test]
    fn haptics_of_odd_samples() {
        assert_eq!(haptics(&[-0.5], 48_000), [128]);
        assert_eq!(haptics(&[7.0], 48_000), [255]);
        assert_eq!(haptics(&[f32::NAN], 48_000), [0]);
        assert_eq!(haptics(&[], 48_000), []);
        // Slower than the vibration: samples repeat.
        assert_eq!(haptics(&[0.0, 1.0], 160), [0, 0, 255, 255]);
    }
}
