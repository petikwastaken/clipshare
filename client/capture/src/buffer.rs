//! Ring buffer: encoded frames in short segment files on disk, only the index stays in memory.

use crate::codec::VideoFormat;
use crate::util::SEC;
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const SEGMENT: i64 = 2 * SEC;
/// Audio reaches the buffer later than video and a clip starts on the key frame before its range.
const MARGIN: i64 = 2 * SEC;
pub const OVERLAP: i64 = SEC / 20;
/// Key frames are a second apart, or a bit more when the graphics card is busy. An older one is from before the
/// computer slept or before pictures stopped coming, and a clip from it would last the whole gap.
const EARLIER: i64 = 5 * SEC;
pub const AUDIO_RATE: i64 = 48_000;
pub const AUDIO_FRAME: i64 = 1024;

/// Windows deletes the file when its last handle closes, so nothing is left behind after a crash either.
const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;

/// Sound tracks of a clip. The first one is the finished mix every player plays. The others have each kind of sound
/// alone at full volume, for mixing them again in the editor.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Track {
    Mix,
    Game,
    Voice,
    Other,
    Microphone,
}

impl Track {
    pub const ALL: [Track; 5] = [Track::Mix, Track::Game, Track::Voice, Track::Other, Track::Microphone];
}

/// One AAC packet of silence (48 kHz stereo). It is stored once in each segment, so a silent track costs nothing.
const SILENCE: [u8; 9] = [0x21, 0x00, 0x49, 0x90, 0x02, 0x19, 0x00, 0x23, 0x80];

#[derive(Clone)]
pub struct Sample {
    pub file: Arc<File>,
    pub offset: u64,
    pub size: u32,
    pub pts: i64,
    /// Video: can be decoded alone. Sound: there is something to hear.
    pub key: bool,
}

struct Segment {
    file: Arc<File>,
    len: u64,
    start: i64,
    video: Vec<Sample>,
    audio: [Vec<Sample>; Track::ALL.len()],
    silence: Option<Sample>,
}

impl Segment {
    fn append(&mut self, pts: i64, key: bool, data: &[u8]) -> io::Result<Sample> {
        let mut done = 0;
        while done < data.len() {
            done += self.file.seek_write(&data[done..], self.len + done as u64)?;
        }
        let sample = Sample { file: self.file.clone(), offset: self.len, size: data.len() as u32, pts, key };
        self.len += data.len() as u64;
        Ok(sample)
    }
}

/// Samples of one clip. They hold the segment files open, so recording may go on meanwhile.
pub struct Clip {
    pub format: VideoFormat,
    pub video: Vec<Sample>,
    /// The mix first; then only tracks that have something to hear.
    pub audio: Vec<Sound>,
    pub start: i64,
    pub end: i64,
}

pub struct Sound {
    pub track: Track,
    /// How loud it is in the mix, in percent.
    pub volume: u32,
    pub samples: Vec<Sample>,
}

#[derive(Default)]
struct Inner {
    segments: VecDeque<Segment>,
    format: Option<VideoFormat>,
    audio_ends: [i64; Track::ALL.len()],
    counter: u64,
}

pub struct Buffer {
    inner: Mutex<Inner>,
    audio_moved: Condvar,
    dir: PathBuf,
    keep: i64,
}

impl Buffer {
    pub fn new(dir: PathBuf, clip_len: i64) -> io::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        Ok(Self { inner: Mutex::default(), audio_moved: Condvar::new(), dir, keep: clip_len + MARGIN })
    }

    /// Forgets everything: after a gap older frames cannot be in one clip with the new ones.
    pub fn reset(&self) {
        let mut b = self.inner.lock().unwrap();
        b.segments.clear();
        b.format = None;
    }

    /// `format` comes with key frames.
    pub fn push_video(&self, pts: i64, key: bool, data: &[u8], format: Option<VideoFormat>) -> io::Result<()> {
        let mut b = self.inner.lock().unwrap();
        if let Some(f) = format {
            if b.format.as_ref() != Some(&f) {
                b.segments.clear();
                b.format = Some(f);
            }
        }
        let rotate = match b.segments.back() {
            // Nothing can be decoded before the first key frame.
            None if !key || b.format.is_none() => return Ok(()),
            None => true,
            Some(s) => key && pts - s.start >= SEGMENT,
        };
        if rotate {
            b.counter += 1;
            let path = self.dir.join(format!("{}-{}.seg", std::process::id(), b.counter));
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(true)
                .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
                .open(path)?;
            b.segments.push_back(Segment { file: Arc::new(file), len: 0, start: pts, video: vec![], audio: Default::default(), silence: None });
            while b.segments.get(1).is_some_and(|next| next.start <= pts - self.keep) {
                b.segments.pop_front();
            }
        }
        let segment = b.segments.back_mut().unwrap();
        let sample = segment.append(pts, key, data)?;
        segment.video.push(sample);
        Ok(())
    }

    /// Every track gets a packet for every moment. `None` = silence.
    pub fn push_audio(&self, track: Track, pts: i64, data: Option<&[u8]>, loud: bool) -> io::Result<()> {
        let mut b = self.inner.lock().unwrap();
        b.audio_ends[track as usize] = pts + AUDIO_FRAME * SEC / AUDIO_RATE;
        self.audio_moved.notify_all();
        if let Some(segment) = b.segments.back_mut() {
            let sample = match (data, &segment.silence) {
                (Some(data), _) => segment.append(pts, loud, data)?,
                (None, Some(silence)) => Sample { pts, ..silence.clone() },
                (None, None) => {
                    let silence = segment.append(pts, false, &SILENCE)?;
                    segment.silence = Some(silence.clone());
                    silence
                }
            };
            segment.audio[track as usize].push(sample);
        }
        Ok(())
    }

    /// Pictures or sound stopped coming long ago. A still screen has a picture every second and silence is written too.
    pub fn stalled(&self, at: i64) -> bool {
        let b = self.inner.lock().unwrap();
        let picture = b.segments.back().and_then(|s| s.video.last()).map(|v| v.pts);
        let sound = b.audio_ends.iter().min().copied().filter(|end| *end > 0);
        [picture, sound].into_iter().flatten().any(|last| last + 10 * SEC < at)
    }

    /// Last `len` ending at `end`. Starts on a key frame, so it is up to one key frame interval longer.
    /// Never before `after` (the end of the previous clip, which asked for a key frame there): the same moment is not
    /// saved twice. A key frame up to `OVERLAP` before it still counts, it may come from a picture taken just before.
    /// And never more than `EARLIER` before the asked start.
    pub fn clip(&self, end: i64, len: i64, after: i64, timeout: Duration) -> Option<Clip> {
        let mut b = self.inner.lock().unwrap();
        // Audio never stops (silence is written too) and it is the slower track: once it passes `end`, video is there.
        let deadline = Instant::now() + timeout;
        while b.audio_ends.iter().any(|at| *at < end) {
            let left = deadline.checked_duration_since(Instant::now())?;
            b = self.audio_moved.wait_timeout(b, left).unwrap().0;
        }
        let keys = || b.segments.iter().flat_map(|s| &s.video).filter(|v| v.key && v.pts < end);
        let floor = (after - OVERLAP).max(end - len - EARLIER);
        let start = keys().rfind(|v| v.pts <= end - len && v.pts >= floor).or_else(|| keys().find(|v| v.pts >= floor))?.pts;
        // One extra packet before the start: AAC needs the previous one to decode cleanly.
        let lead = 2 * AUDIO_FRAME * SEC / AUDIO_RATE;
        let pick = |v: &&Sample| v.pts >= start && v.pts < end;
        let hear = |a: &&Sample| a.pts + lead > start && a.pts < end;
        let sounds = Track::ALL.map(|track| Sound {
            track,
            volume: 100,
            samples: b.segments.iter().flat_map(|s| &s.audio[track as usize]).filter(hear).cloned().collect(),
        });
        let heard = |s: &Sound| s.track != Track::Mix && s.samples.iter().any(|a| a.key);
        // One kind of sound alone is the same as the mix.
        let apart = sounds.iter().filter(|s| heard(s)).count() > 1;
        Some(Clip {
            format: b.format.clone()?,
            video: b.segments.iter().flat_map(|s| &s.video).filter(pick).cloned().collect(),
            audio: sounds.into_iter().filter(|s| if s.track == Track::Mix { !s.samples.is_empty() } else { apart && heard(s) }).collect(),
            start,
            end,
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::codec::Codec;

    fn format() -> VideoFormat {
        VideoFormat { codec: Codec::Hevc, width: 1920, height: 1080, private: vec![1, 2, 3] }
    }

    /// With one key frame, so that sound can be written.
    pub fn empty(name: &str) -> Buffer {
        let b = Buffer::new(std::env::temp_dir().join(format!("clipshare-capture-test-{name}")), 60 * SEC).unwrap();
        b.push_video(0, true, &[0; 4], Some(format())).unwrap();
        b
    }

    impl Buffer {
        pub fn packets(&self, track: Track) -> Vec<Sample> {
            self.inner.lock().unwrap().segments.iter().flat_map(|s| &s.audio[track as usize]).cloned().collect()
        }
    }

    /// 60 fps with a key frame every second, audio alongside. Content of a video sample is its frame number, of a sound
    /// its track. Discord is silent all the time, the microphone only before the tenth second.
    pub fn filled(name: &str, clip: i64, seconds: i64) -> Buffer {
        let dir = std::env::temp_dir().join(format!("clipshare-capture-test-{name}"));
        let b = Buffer::new(dir, clip * SEC).unwrap();
        let mut audio = 0;
        for i in 0..seconds * 60 {
            let pts = i * SEC / 60;
            let key = i % 60 == 0;
            b.push_video(pts, key, &(i as u32).to_be_bytes(), key.then(format)).unwrap();
            while audio * 1024 * SEC / 48_000 < pts {
                for track in Track::ALL {
                    let at = audio * 1024 * SEC / 48_000;
                    let quiet = track == Track::Voice || (track == Track::Microphone && at < 10 * SEC);
                    b.push_audio(track, at, (!quiet).then_some(&[track as u8; 3]), !quiet).unwrap();
                }
                audio += 1;
            }
        }
        b
    }

    #[test]
    fn clip_starts_on_key_frame_and_ends_at_request() {
        let b = filled("range", 5, 20);
        let end = 18 * SEC + SEC / 2;
        let c = b.clip(end, 5 * SEC, 0, Duration::ZERO).unwrap();
        assert!(c.video[0].key);
        assert_eq!(c.start, 13 * SEC);
        let first = c.audio[0].samples[0].pts;
        assert!(first <= c.start && c.start - first < 2 * 1024 * SEC / 48_000);
        let mut raw = [0; 4];
        let last = c.video.last().unwrap();
        last.file.seek_read(&mut raw, last.offset).unwrap();
        assert_eq!(u32::from_be_bytes(raw), 18 * 60 + 29);
    }

    #[test]
    fn only_tracks_with_a_sound_are_in_the_clip() {
        let tracks = |end: i64| {
            let c = filled(&format!("tracks{end}"), 5, end + 2).clip(end * SEC, 5 * SEC, 0, Duration::ZERO).unwrap();
            assert!(c.audio.windows(2).all(|w| w[0].samples.len() == w[1].samples.len()), "all tracks are whole");
            c.audio.iter().map(|s| s.track).collect::<Vec<_>>()
        };
        assert_eq!(tracks(8), [Track::Mix, Track::Game, Track::Other]);
        assert_eq!(tracks(12), [Track::Mix, Track::Game, Track::Other, Track::Microphone]);
    }

    #[test]
    fn old_segments_disappear() {
        let b = filled("evict", 5, 60);
        let s = b.inner.lock().unwrap();
        assert!(s.segments.len() <= 6, "{}", s.segments.len());
        assert!(s.segments[0].start <= 52 * SEC);
        assert!(std::fs::read_dir(&b.dir).unwrap().count() <= 6);
    }

    #[test]
    fn short_history_gives_a_shorter_clip() {
        let c = filled("short", 30, 4).clip(3 * SEC, 30 * SEC, 0, Duration::ZERO).unwrap();
        assert_eq!(c.start, 0);
    }

    #[test]
    fn nothing_to_save_after_reset_until_next_key_frame() {
        let b = filled("reset", 5, 10);
        b.reset();
        b.push_video(10 * SEC, false, &[1], None).unwrap();
        assert!(b.clip(9 * SEC, 5 * SEC, 0, Duration::ZERO).is_none());
        b.push_video(11 * SEC, true, &[1], Some(format())).unwrap();
        Track::ALL.iter().for_each(|t| b.push_audio(*t, 12 * SEC, Some(&[1]), true).unwrap());
        assert_eq!(b.clip(12 * SEC, 5 * SEC, 0, Duration::ZERO).unwrap().video.len(), 1);
    }

    #[test]
    fn gives_up_when_audio_stops() {
        assert!(filled("stuck", 5, 3).clip(60 * SEC, 5 * SEC, 0, Duration::from_millis(20)).is_none());
    }

    #[test]
    fn next_clip_starts_where_the_last_one_ended() {
        let b = filled("after", 30, 40);
        // the buffer keeps the last 32 s, so a full clip ending at 39 s would start at 9 s
        assert_eq!(b.clip(39 * SEC, 30 * SEC, 0, Duration::ZERO).unwrap().start, 9 * SEC);
        // key frames are every second here, the recorder adds one at the end of each clip
        let second = b.clip(39 * SEC, 30 * SEC, 30 * SEC, Duration::ZERO).unwrap();
        assert_eq!(second.start, 30 * SEC);
        let third = b.clip(39 * SEC + SEC / 2, 30 * SEC, 39 * SEC + SEC / 3, Duration::ZERO);
        assert!(third.is_none(), "nothing new with a key frame since the last clip");
    }

    /// A clip once had 55 hours: pictures had stopped coming and its first one was the last that came.
    #[test]
    fn clip_is_never_longer_than_asked() {
        let hours = 55 * 3600 * SEC;
        let sound = |b: &Buffer, at: i64| Track::ALL.iter().for_each(|t| b.push_audio(*t, at, Some(&[1]), true).unwrap());
        // Pictures stopped coming, sound did not.
        let b = filled("stalled", 30, 40);
        sound(&b, hours);
        assert!(b.clip(hours, 30 * SEC, 0, Duration::ZERO).is_none());
        assert!(b.stalled(hours) && !filled("works", 5, 40).stalled(41 * SEC));
        // The computer slept and works again for 10 s.
        for i in 0..10 {
            b.push_video(hours + i * SEC, true, &[1], Some(format())).unwrap();
        }
        sound(&b, hours + 10 * SEC);
        let c = b.clip(hours + 10 * SEC, 30 * SEC, 0, Duration::ZERO).unwrap();
        assert_eq!((c.start, c.video.len()), (hours, 10));
    }
}
