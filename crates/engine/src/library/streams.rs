use rsmpeg::avcodec::AVCodecParameters;
use rsmpeg::avformat::{AVFormatContextInput, AVStreamRef};
use rsmpeg::avutil::AVRational;
use rsmpeg::ffi;

use crate::decode::seconds;
use crate::error::{EngineError, Result};
use crate::mux::MuxStream;

pub const UNKNOWN_FPS: f64 = 60.0;

#[derive(Debug, Clone)]
pub(crate) struct Stream {
    pub(crate) index: usize,
    pub(crate) parameters: AVCodecParameters,
    pub(crate) time_base: AVRational,
    pub(crate) rate: Option<AVRational>,
    pub(crate) title: Option<String>,
}

impl Stream {
    pub(crate) fn of(index: usize, stream: &AVStreamRef) -> Self {
        let rates = [stream.avg_frame_rate, stream.r_frame_rate];
        Self {
            index,
            parameters: stream.codecpar().clone(),
            time_base: stream.time_base,
            rate: rates.into_iter().find(|rate| rate.num > 0 && rate.den > 0),
            title: title_of(stream),
        }
    }

    fn fps(&self) -> Option<f64> {
        self.rate
            .map(|rate| f64::from(rate.num) / f64::from(rate.den))
    }

    pub(crate) fn copied(&self) -> MuxStream {
        MuxStream {
            codec_parameters: self.parameters.clone(),
            time_base: self.time_base,
            frame_rate: self.fps().map(|fps| fps.round().max(1.0) as u32),
            title: self.title.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Streams {
    pub(crate) duration_secs: f64,
    pub(crate) sounds: Vec<Stream>,
    video: Option<Stream>,
}

impl Streams {
    pub(crate) fn of(input: &AVFormatContextInput) -> Self {
        let mut video = None;
        let mut video_secs = 0.0;
        let mut sounds = Vec::new();
        for (index, stream) in input.streams().iter().enumerate() {
            match stream.codecpar().codec_type {
                ffi::AVMEDIA_TYPE_VIDEO if video.is_none() => {
                    video_secs = seconds(stream.duration.max(0), stream.time_base);
                    video = Some(Stream::of(index, stream));
                }
                ffi::AVMEDIA_TYPE_AUDIO => sounds.push(Stream::of(index, stream)),
                _ => {}
            }
        }
        let duration_secs = if input.duration > 0 {
            input.duration as f64 / f64::from(ffi::AV_TIME_BASE)
        } else {
            video_secs
        };
        Self {
            duration_secs,
            sounds,
            video,
        }
    }

    pub(crate) fn video(&self) -> Result<&Stream> {
        self.video.as_ref().ok_or(EngineError::NotAVideo)
    }

    #[cfg(test)]
    pub(crate) fn video_mut(&mut self) -> Option<&mut Stream> {
        self.video.as_mut()
    }

    pub(crate) fn fps(&self) -> Option<f64> {
        self.video.as_ref()?.fps()
    }

    pub(crate) fn titles(&self) -> Vec<String> {
        let titles = self.sounds.iter().map(|sound| sound.title.clone());
        titles.map(Option::unwrap_or_default).collect()
    }
}

fn title_of(stream: &AVStreamRef) -> Option<String> {
    let metadata = stream.metadata();
    [c"title", c"handler_name"]
        .into_iter()
        .find_map(|key| metadata.as_ref()?.get(key, None, 0))
        .map(|entry| entry.value().to_string_lossy().into_owned())
}
