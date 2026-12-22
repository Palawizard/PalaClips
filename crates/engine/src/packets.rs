use std::collections::VecDeque;

use rsmpeg::avcodec::AVPacket;
use rsmpeg::avformat::AVFormatContextInput;
use rsmpeg::avutil::AVRational;
use rsmpeg::ffi;

use crate::decode::{ffmpeg_error, seconds, timestamp};
use crate::error::Result;

const MOST_JUMPS_BACK: usize = 4;
const NOTICED_SECS: f64 = 0.5;

// A gap that someone would see, not a detail of how images are dated.
pub(crate) fn noticed(gap_secs: f64) -> Option<f64> {
    (gap_secs > NOTICED_SECS).then_some(gap_secs)
}

pub(crate) fn late_by(first_image: Option<f64>, asked: f64) -> Option<f64> {
    noticed(first_image? - asked.max(0.0))
}

// Some formats only date the decoding of their packets.
pub(crate) fn shown_at(packet: &AVPacket) -> i64 {
    if packet.pts == ffi::AV_NOPTS_VALUE {
        packet.dts
    } else {
        packet.pts
    }
}

pub(crate) fn shift_back(packet: &mut AVPacket, by: i64) {
    if packet.pts != ffi::AV_NOPTS_VALUE {
        packet.set_pts(packet.pts - by);
    }
    if packet.dts != ffi::AV_NOPTS_VALUE {
        packet.set_dts(packet.dts - by);
    }
}

// Dates start at zero whatever the format, as the length of the file supposes.
pub(crate) struct Packets {
    input: AVFormatContextInput,
    video: usize,
    video_base: AVRational,
    origin_secs: f64,
    pending: VecDeque<AVPacket>,
    untouched: bool,
}

// A broadcast format such as MPEG-TS starts its clock anywhere: elsewhere a late start is a real hole.
fn origin_secs(input: &AVFormatContextInput) -> f64 {
    let free_clock = input.iformat().flags & ffi::AVFMT_TS_DISCONT as i32 != 0;
    if !free_clock || input.start_time == ffi::AV_NOPTS_VALUE {
        return 0.0;
    }
    input.start_time as f64 / f64::from(ffi::AV_TIME_BASE)
}

impl Packets {
    pub(crate) fn new(input: AVFormatContextInput, video: usize, video_base: AVRational) -> Self {
        Self {
            origin_secs: origin_secs(&input),
            input,
            video,
            video_base,
            pending: VecDeque::new(),
            untouched: true,
        }
    }

    pub(crate) fn input(&self) -> &AVFormatContextInput {
        &self.input
    }

    pub(crate) fn read(&mut self) -> Result<Option<AVPacket>> {
        match self.pending.pop_front() {
            Some(packet) => Ok(Some(packet)),
            None => self.next_packet(),
        }
    }

    fn next_packet(&mut self) -> Result<Option<AVPacket>> {
        self.untouched = false;
        let Some(mut packet) = self.input.read_packet().map_err(ffmpeg_error)? else {
            return Ok(None);
        };
        if self.origin_secs != 0.0
            && let Some(stream) = self.input.streams().get(packet.stream_index as usize)
        {
            shift_back(&mut packet, timestamp(self.origin_secs, stream.time_base));
        }
        Ok(Some(packet))
    }

    // Gives back when the first image to be read is shown.
    pub(crate) fn seek_before(&mut self, secs: f64) -> Result<Option<f64>> {
        let target = timestamp(secs.max(0.0), self.video_base);
        // Some formats jump to the first image, past the sound that comes before it.
        if self.untouched && target == 0 {
            return Ok(self.next_image()?.and_then(|image| self.shown_secs(image)));
        }
        self.jump(target)?;
        let mut landed = self.next_image()?;
        for _ in 0..MOST_JUMPS_BACK {
            // A jump follows the dts: with reordered images, this keyframe may come after the target.
            let Some((pts, dts)) = landed else {
                break;
            };
            if pts <= target || dts == ffi::AV_NOPTS_VALUE {
                break;
            }
            if let Err(error) = self.jump(dts - 1) {
                let target_secs = seconds(target, self.video_base);
                let found_secs = seconds(pts, self.video_base);
                tracing::warn!(%error, target_secs, found_secs, "image clé précédente introuvable");
                self.jump(target)?;
                landed = self.next_image()?;
                break;
            }
            landed = self.next_image()?;
            if landed.is_none_or(|(_, earlier)| earlier >= dts) {
                break;
            }
        }
        Ok(landed.and_then(|image| self.shown_secs(image)))
    }

    fn shown_secs(&self, (pts, _): (i64, i64)) -> Option<f64> {
        (pts != ffi::AV_NOPTS_VALUE).then(|| seconds(pts, self.video_base))
    }

    fn jump(&mut self, to: i64) -> Result<()> {
        self.pending.clear();
        let flags = ffi::AVSEEK_FLAG_BACKWARD as i32;
        let origin = timestamp(self.origin_secs, self.video_base);
        self.input
            .seek(self.video as i32, to.saturating_add(origin), flags)
            .map_err(ffmpeg_error)
    }

    fn next_image(&mut self) -> Result<Option<(i64, i64)>> {
        while let Some(packet) = self.next_packet()? {
            let image =
                (packet.stream_index as usize == self.video).then_some((packet.pts, packet.dts));
            self.pending.push_back(packet);
            if image.is_some() {
                return Ok(image);
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::open_input;
    use crate::library::{Source, scratch};

    fn packets(name: &str, source: &Source) -> (Packets, std::path::PathBuf) {
        packets_of(name, "source.mp4", source)
    }

    fn packets_of(name: &str, file: &str, source: &Source) -> (Packets, std::path::PathBuf) {
        let dir = scratch("packets", name);
        let path = dir.join(file);
        source.write(&path);
        let input = open_input(&path).expect("input");
        let base = input.streams()[0].time_base;
        (Packets::new(input, 0, base), dir)
    }

    #[test]
    fn a_jump_between_reordered_images_lands_on_a_keyframe_at_or_before_the_target() {
        let source = Source {
            reordered: 2,
            ..Source::lasting(4)
        };
        let (mut packets, dir) = packets("reordered", &source);
        for tenth in 0..40 {
            let target = f64::from(tenth) / 10.0;
            let first = packets.seek_before(target).expect("jump").expect("image");
            assert!(first <= target + 0.07, "{first} for {target}");
            assert!(target - first < 1.1, "{first} for {target}");
            let packet = loop {
                let packet = packets.read().expect("read").expect("packet");
                if packet.stream_index == 0 {
                    break packet;
                }
            };
            assert_ne!(packet.flags & ffi::AV_PKT_FLAG_KEY as i32, 0, "{target}");
            assert!((seconds(packet.pts, packets.video_base) - first).abs() < 1e-9);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_file_read_from_its_beginning_gives_the_sound_before_its_first_image() {
        let source = Source {
            image_pts: |pts| pts + 1,
            ..Source::lasting(1)
        };
        for file in ["source.mkv", "source.mp4", "source.ts"] {
            let (mut all, dir) = packets_of(&format!("beginning-{file}"), file, &source);
            let mut from_zero = Packets::new(
                open_input(&dir.join(file)).expect("input"),
                0,
                all.video_base,
            );
            let image = from_zero.seek_before(0.0).expect("jump").expect("image");
            assert!(image > 0.03 && image < 0.06, "{file}: {image}");
            for _ in 0..10 {
                let [expected, read] = [&mut all, &mut from_zero].map(|packets| {
                    let packet = packets.read().expect("read").expect("packet");
                    (packet.stream_index, packet.pts)
                });
                assert_eq!(read, expected, "{file}");
            }
            drop((all, from_zero));
            std::fs::remove_dir_all(&dir).ok();
        }
    }

    #[test]
    fn a_jump_outside_the_clip_lands_on_its_first_or_last_keyframe() {
        let (mut packets, dir) = packets("outside", &Source::lasting(3));
        let before = packets.seek_before(-2.0).expect("jump").expect("image");
        assert!(before.abs() < 0.05, "{before}");
        let after = packets.seek_before(30.0).expect("jump").expect("image");
        assert!((after - 2.0).abs() < 0.05, "{after}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_clip_whose_images_all_come_after_the_target_says_how_late_it_starts() {
        let source = Source {
            image_pts: |pts| pts + 60,
            ..Source::lasting(3)
        };
        let (mut packets, dir) = packets("late", &source);
        let first = packets.seek_before(0.5).expect("jump");
        let late = late_by(first, 0.5).expect("late");
        assert!((late - 1.5).abs() < 0.05, "{late}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_format_whose_clock_starts_anywhere_is_read_from_zero() {
        let source = Source {
            clock_starts_at_secs: 1.4,
            ..Source::lasting(3)
        };
        let (mut packets, dir) = packets_of("origin", "source.ts", &source);
        let start = packets.input().start_time as f64 / f64::from(ffi::AV_TIME_BASE);
        assert!(start > 1.0, "the file itself starts at {start}");
        let first = packets.seek_before(0.0).expect("jump").expect("image");
        assert!(first.abs() < 0.1, "{first}");
        let mut last: f64 = 0.0;
        while let Some(packet) = packets.read().expect("read") {
            if packet.stream_index == 0 {
                last = last.max(seconds(packet.pts, packets.video_base));
            }
        }
        assert!((last - 3.0).abs() < 0.1, "{last}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_start_is_late_only_past_half_a_second() {
        assert_eq!(late_by(None, 1.0), None);
        assert_eq!(late_by(Some(1.4), 1.0), None);
        assert_eq!(late_by(Some(0.9), 1.0), None);
        assert_eq!(late_by(Some(2.0), 1.0), Some(1.0));
        assert_eq!(late_by(Some(0.75), -3.0), Some(0.75));
    }
}
