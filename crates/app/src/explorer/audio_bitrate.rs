// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! The bitrate of compressed music, where the one read is higher than the file can hold.
//!
//! Arke reads these formats itself (`audio_file.rs`), but an Ogg file's header names the bitrate it
//! was meant to have, not the one it got. For a file Arke can't read, the system is asked, and for
//! Ogg (Vorbis, Opus), Monkey's Audio and WavPack the property handlers of Windows 10 and of
//! dBpoweramp say what the unpacked sound takes ("1,411 kbps" for CD quality), as File Explorer
//! shows. No file holds more bits per second than its size over its length, so for these formats a
//! higher number is replaced by that average.
//!
//! The average counts everything in the file, so a large cover picture raises it a little. Other
//! formats keep what the system says.

use arke_core::Entry;
use arke_core::media_info::MediaDetails;

/// Extensions (lowercase) whose bitrate may be too high.
const TOO_HIGH: [&str; 5] = ["ogg", "oga", "opus", "ape", "wv"];

/// `details` as read from the file `entry`, with a bitrate the file can hold.
pub(super) fn corrected(mut details: MediaDetails, entry: &Entry) -> MediaDetails {
    if TOO_HIGH.contains(&entry.extension())
        && let (Some(said), Some(ms)) = (details.bitrate, details.duration_ms)
        && let Some(average) = average(entry.size, ms)
        && said > average
    {
        details.bitrate = Some(average);
    }
    details
}

/// Bits per second of a file of `bytes` that plays for `ms` milliseconds; `None` when that says
/// nothing (no length, or less than a bit a second).
fn average(bytes: u64, ms: u64) -> Option<u32> {
    let rate = (u128::from(bytes) * 8 * 1000).checked_div(u128::from(ms))?;
    u32::try_from(rate).ok().filter(|&rate| rate > 0)
}

#[cfg(test)]
mod tests {
    use arke_core::EntryKind;

    use super::*;

    /// The bitrate shown for a file of `bytes` that plays for `ms`, when the system says `said`.
    fn shown(name: &str, bytes: u64, ms: u64, said: u32) -> Option<u32> {
        let entry = Entry::new(name, EntryKind::File, bytes, None, 0);
        let details = MediaDetails::from_raw(0, 0, ms * 10_000, said, 0);
        let fixed = corrected(details, &entry);
        assert_eq!(fixed.duration_ms, details.duration_ms);
        fixed.bitrate
    }

    #[test]
    fn the_unpacked_sounds_bitrate_becomes_the_files_average() {
        // 100 s in 1.6 MB: 128 kbps.
        for name in ["a.ogg", "a.oga", "a.opus", "a.APE", "a.wv"] {
            assert_eq!(
                shown(name, 1_600_000, 100_000, 1_411_200),
                Some(128_000),
                "{name}"
            );
        }
    }

    #[test]
    fn a_bitrate_the_file_can_hold_stays() {
        // A cover picture makes the file bigger than its sound.
        assert_eq!(shown("a.opus", 1_600_000, 100_000, 96_000), Some(96_000));
        // Formats whose bitrate the system knows.
        for name in ["a.mp3", "a.flac", "a.m4a", "a.wav", "a.aif", "clip.mkv"] {
            assert_eq!(
                shown(name, 1_600_000, 100_000, 320_000),
                Some(320_000),
                "{name}"
            );
        }
    }

    #[test]
    fn without_a_length_or_a_bitrate_nothing_is_made_up() {
        assert_eq!(shown("a.ape", 1_600_000, 0, 1_411_200), Some(1_411_200));
        assert_eq!(shown("a.ape", 1_600_000, 100_000, 0), None);
        assert_eq!(average(1, u64::MAX), None);
        // More than fits: not a bitrate.
        assert_eq!(average(u64::MAX, 1), None);
    }
}
