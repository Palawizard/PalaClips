use std::collections::VecDeque;

use rsmpeg::avcodec::AVPacket;
use rsmpeg::avformat::AVFormatContextInput;
use rsmpeg::avutil::AVRational;
use rsmpeg::ffi;

use crate::decode::{ffmpeg_error, seconds, timestamp};
use crate::error::Result;

const MOST_JUMPS_BACK: usize = 4;

pub(crate) struct Packets {
    input: AVFormatContextInput,
    video: usize,
    video_base: AVRational,
    pending: VecDeque<AVPacket>,
}

impl Packets {
    pub(crate) fn new(input: AVFormatContextInput, video: usize, video_base: AVRational) -> Self {
        Self {
            input,
            video,
            video_base,
            pending: VecDeque::new(),
        }
    }

    pub(crate) fn input(&self) -> &AVFormatContextInput {
        &self.input
    }

    pub(crate) fn read(&mut self) -> Result<Option<AVPacket>> {
        match self.pending.pop_front() {
            Some(packet) => Ok(Some(packet)),
            None => self.input.read_packet().map_err(ffmpeg_error),
        }
    }

    // Gives back when the first image to be read is shown.
    pub(crate) fn seek_before(&mut self, secs: f64) -> Result<Option<f64>> {
        let target = timestamp(secs.max(0.0), self.video_base);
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
        let shown = landed.filter(|(pts, _)| *pts != ffi::AV_NOPTS_VALUE);
        Ok(shown.map(|(pts, _)| seconds(pts, self.video_base)))
    }

    fn jump(&mut self, to: i64) -> Result<()> {
        self.pending.clear();
        let flags = ffi::AVSEEK_FLAG_BACKWARD as i32;
        self.input
            .seek(self.video as i32, to, flags)
            .map_err(ffmpeg_error)
    }

    fn next_image(&mut self) -> Result<Option<(i64, i64)>> {
        while let Some(packet) = self.input.read_packet().map_err(ffmpeg_error)? {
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
