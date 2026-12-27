// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! The length and bitrate of music files, read by Arke itself (`lofty`) rather than by whatever
//! property handlers the PC happens to have.
//!
//! Windows has none for Monkey's Audio and WavPack unless some program brings one, and for Ogg its
//! own gives the bitrate of the unpacked sound. What isn't read here, or can't be, is left to the
//! system (`thumb_host.rs`, which also runs this: a damaged file stays out of Arke's process).
//! Only headers are read: no tags, no cover pictures, nothing is decoded.

use std::path::Path;

use arke_core::media_info::MediaDetails;
use lofty::config::ParseOptions;
use lofty::file::AudioFile as _;
use lofty::probe::Probe;

/// Extensions (lowercase) read here.
const READ_HERE: [&str; 12] = [
    "mp3", "flac", "m4a", "aac", "wav", "aif", "aiff", "ogg", "oga", "opus", "ape", "wv",
];

/// The length and bitrate of the music file at `path`; `None` when it isn't one read here, or has
/// no length to be found.
pub(crate) fn details(path: &Path) -> Option<MediaDetails> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !READ_HERE.contains(&ext.as_str()) {
        return None;
    }
    let options = ParseOptions::new().read_tags(false).read_cover_art(false);
    // By its content, else by its extension.
    let probe = Probe::open(path).ok()?.options(options);
    let file = probe.guess_file_type().ok()?.read().ok()?;
    let properties = file.properties();
    let millis = u64::try_from(properties.duration().as_millis()).ok()?;
    (millis > 0).then(|| MediaDetails {
        duration_ms: Some(millis),
        // In kilobits.
        bitrate: properties
            .audio_bitrate()
            .filter(|&kbps| kbps > 0)
            .map(|kbps| kbps.saturating_mul(1000)),
        ..MediaDetails::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of 1,000,000 bytes that starts with `head`.
    fn million(head: &[u8]) -> Vec<u8> {
        let mut bytes = head.to_vec();
        bytes.resize(1_000_000, 0);
        bytes
    }

    fn words(numbers: &[u32]) -> Vec<u8> {
        numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    /// What is read of a file `name` with these bytes: milliseconds and bits per second.
    fn read(name: &str, bytes: &[u8]) -> Option<(u64, u32)> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        let found = details(&path)?;
        assert_eq!(found.resolution(), None);
        Some((found.duration_ms?, found.bitrate?))
    }

    /// 10 seconds of Monkey's Audio 3.97 in stereo at 44.1 kHz, one frame.
    fn monkeys_audio() -> Vec<u8> {
        let mut head = b"MAC ".to_vec();
        for half in [3970_u16, 2000, 0, 2] {
            head.extend(half.to_le_bytes());
        }
        // Rate, header and tail bytes, frames, samples in the last one.
        head.extend(words(&[44_100, 44, 0, 1, 441_000]));
        million(&head)
    }

    /// 10 seconds of 16-bit stereo WavPack at 44.1 kHz.
    fn wavpack() -> Vec<u8> {
        const FIRST_AND_LAST: u32 = 0x1800;
        let mut head = b"wvpk".to_vec();
        head.extend(words(&[1000]));
        head.extend([0x10, 0x04, 0, 0]);
        // Samples in the file, this block's place and samples, flags, checksum.
        head.extend(words(&[
            441_000,
            0,
            22_050,
            FIRST_AND_LAST | (9 << 23) | 1,
            0,
        ]));
        million(&head)
    }

    /// The formats Windows has no handler for need no program that brings one.
    #[test]
    fn monkeys_audio_and_wavpack_need_nothing_installed() {
        assert_eq!(read("a.ape", &monkeys_audio()), Some((10_000, 800_000)));
        assert_eq!(read("a.WV", &wavpack()), Some((10_000, 800_000)));
    }

    #[test]
    fn a_wav_has_a_length_and_a_bitrate() {
        // 8-bit mono at 8 kHz, 2 seconds.
        let mut bytes = b"RIFF".to_vec();
        bytes.extend(words(&[36 + 16_000]));
        bytes.extend(b"WAVEfmt ");
        bytes.extend(words(&[16, 0x0001_0001, 8000, 8000, 0x0008_0001]));
        bytes.extend(b"data");
        bytes.extend(words(&[16_000]));
        bytes.resize(44 + 16_000, 128);
        assert_eq!(read("a.wav", &bytes), Some((2000, 64_000)));
    }

    /// Left to the system: other types, whatever is in them, and files that can't be read.
    #[test]
    fn other_and_damaged_files_are_left_to_the_system() {
        assert_eq!(read("a.mkv", &wavpack()), None);
        assert_eq!(read("a", &wavpack()), None);
        for ext in READ_HERE {
            let name = format!("a.{ext}");
            assert_eq!(read(&name, b""), None, "{name}");
            assert_eq!(read(&name, &million(b"")), None, "{name}");
        }
        assert_eq!(details(Path::new(r"C:\no\such\song.mp3")), None);
    }
}
