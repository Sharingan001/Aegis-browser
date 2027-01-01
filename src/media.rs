//! Plays sound and video files with the decoders of Windows (D-052).
//!
//! All of this runs in the sandbox of a page, because a file from the web may attack whoever
//! reads it. The sandbox has no speakers. `speaker` plays the finished sound in another
//! process, and asks for it when it needs some. That also sets the pace for the picture.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::c_void;
use std::fs;
use std::io::{self, Read, Write};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use aegis_pieces::live::{Live, Look, Seen};
use aegis_pieces::planes;
use aegis_pieces::{Codec, Film, Kind};
use servo_base::generic_channel::{self, GenericCallback};
use servo_malloc_size_of::{MallocSizeOf, MallocSizeOfOps};
use servo_media::audio::context::{AudioContext, AudioContextOptions};
use servo_media::audio::sink::AudioSinkError;
use servo_media::player::audio::AudioRenderer;
use servo_media::player::context::PlayerGLContext;
use servo_media::player::metadata::Metadata;
use servo_media::player::video::{Buffer, VideoFrame, VideoFrameData, VideoFrameRenderer};
use servo_media::player::{
    PlaybackState, Player, PlayerError, PlayerEvent, SeekLock, SeekLockMsg, StreamType,
};
use servo_media::streams::capture::MediaTrackConstraintSet;
use servo_media::streams::device_monitor::MediaDeviceMonitor;
use servo_media::streams::registry::MediaStreamId;
use servo_media::streams::{MediaOutput, MediaSocket, MediaStreamType};
use servo_media::webrtc::{WebRtcController, WebRtcSignaller};
use servo_media::{
    Backend, ClientContextId, MediaInstance, MediaInstanceError, ServoMedia, SupportsMediaType,
};
use servo_media_dummy::DummyBackend;
use windows::Win32::Foundation::{E_ABORT, E_NOTIMPL, S_FALSE, S_OK, STG_E_ACCESSDENIED};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplaySettingsW,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE,
    STATFLAG, STATSTG, STGC, STGTY_STREAM, STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_END,
    STREAM_SEEK_SET,
};
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::core::{Error, GUID, HRESULT, HSTRING, Interface, PCWSTR, Ref, Result, implement, w};

use crate::decoder::{
    Colors, Data, Got, Picture, Pieces, channels_of, has_card, known_as, leave_card, limit_threads,
    open,
};
use crate::sound::{ALL, Frame, LEAST, Limiter, SILENCE, Stretcher, fold, spread};
use crate::speaker::{RATE, hurry};

/// How much of a file is kept in memory, before and behind the place that is being read.
const AHEAD: u64 = 32 << 20;
const BEHIND: u64 = 8 << 20;
/// What is kept of a file while its player rests, at the start and around its place.
const RESTING: u64 = 1 << 20;
/// A film that stands still for so long gives its decoder back. A feed has dozens of them.
const REST_AFTER: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 3 });
/// The same for one that has not played yet, whose first picture is there.
const WAITS_FOR: Duration = Duration::from_millis(500);
/// A page that nobody has seen or heard for so long takes less power.
const HIDDEN_FOR: Duration = Duration::from_secs(2);
/// It takes less time to wait for a download to get this far than to start another one.
const NEAR: u64 = 1 << 20;
/// So many pictures wait to be shown at most, and at least so many also of a film in 4K.
const MOST_PICTURES: usize = 8;
const LEAST_PICTURES: usize = 3;
/// What they may take together, as much as the most of them in Full HD.
const ROOM_FOR_PICTURES: usize = MOST_PICTURES * 1920 * 1088 * 4;
/// Nor does it help to have more seconds than this in advance.
const PICTURES_AHEAD: f64 = 0.3;
const SOUND: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const PICTURE: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// Makes the engine of this page process use the player below. `asks` and `sound` lead to
/// `speaker::serve`. Call it before the engine starts: it keeps the first player it gets.
pub fn install(asks: fs::File, sound: fs::File) {
    let _ = aegis_pieces::CAN_DECODE.set(|codec, large| {
        let (kind, format) = known_as(codec);
        // Where the largest films would be too slow, sites send smaller ones. In 4K one processor
        // needs 46 ms for a picture in VP9, and AV1 keeps four busy.
        let is_fast = match codec {
            Codec::Vp9 => !large || has_card(),
            Codec::Av1 => {
                !large || std::thread::available_parallelism().is_ok_and(|n| n.get() >= 8)
            }
            _ => true,
        };
        windows_can_play() && is_fast && has_decoder(kind, format)
    });
    std::thread::spawn(move || speak(asks, sound));
    let _ = aegis_pieces::quiet::WATCH.set(save_power);
    let _ = planes::IN_COLORS.set(in_colors);
    ServoMedia::init_with_backend(|| Box::new(Media));
    // Waits until it is there.
    ServoMedia::get();
}

/// Whether Windows has its media parts. The "N" editions come without them, and then the first
/// call would end the process, because `build.rs` has these libraries loaded on first use.
fn windows_can_play() -> bool {
    static CAN: OnceLock<bool> = OnceLock::new();
    // SAFETY: loading a library of Windows, and starting it once.
    *CAN.get_or_init(|| unsafe {
        LoadLibraryW(w!("mfplat.dll")).is_ok()
            && LoadLibraryW(w!("mfreadwrite.dll")).is_ok()
            && CoInitializeEx(None, COINIT_MULTITHREADED).is_ok()
            && MFStartup(MF_VERSION, MFSTARTUP_FULL).is_ok()
    })
}

// ---- What the engine asks for -------------------------------------------------------------

struct Media;

/// Everything but players of files stays as it was: Web Audio and calls do nothing.
impl Backend for Media {
    fn create_player(
        &self,
        id: &ClientContextId,
        _: StreamType,
        events: GenericCallback<PlayerEvent>,
        renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
        // Web Audio would get the sound here, and is silent. So it is always played.
        _: Option<Arc<Mutex<dyn AudioRenderer>>>,
        _: Box<dyn PlayerGLContext>,
    ) -> Arc<Mutex<dyn Player>> {
        Arc::new(Mutex::new(FilePlayer::new(*id, events, renderer)))
    }

    fn can_play_type(&self, media_type: &str) -> SupportsMediaType {
        if windows_can_play() {
            can_play(media_type, has_decoder)
        } else {
            SupportsMediaType::No
        }
    }

    fn mute(&self, id: &ClientContextId, val: bool) {
        for player in players_of(id) {
            player.change(|state| state.silenced = val);
        }
    }

    fn suspend(&self, id: &ClientContextId) {
        for player in players_of(id) {
            player.change(|state| state.suspended = true);
        }
    }

    fn resume(&self, id: &ClientContextId) {
        for player in players_of(id) {
            player.change(|state| state.suspended = false);
        }
    }

    fn create_audiostream(&self) -> MediaStreamId {
        DummyBackend.create_audiostream()
    }
    fn create_videostream(&self) -> MediaStreamId {
        DummyBackend.create_videostream()
    }
    fn create_stream_output(&self) -> Box<dyn MediaOutput> {
        DummyBackend.create_stream_output()
    }
    fn create_stream_and_socket(
        &self,
        ty: MediaStreamType,
    ) -> (Box<dyn MediaSocket>, MediaStreamId) {
        DummyBackend.create_stream_and_socket(ty)
    }
    fn create_audioinput_stream(&self, set: MediaTrackConstraintSet) -> Option<MediaStreamId> {
        DummyBackend.create_audioinput_stream(set)
    }
    fn create_videoinput_stream(&self, set: MediaTrackConstraintSet) -> Option<MediaStreamId> {
        DummyBackend.create_videoinput_stream(set)
    }
    fn create_audio_context(
        &self,
        id: &ClientContextId,
        options: AudioContextOptions,
    ) -> std::result::Result<Arc<Mutex<AudioContext>>, AudioSinkError> {
        DummyBackend.create_audio_context(id, options)
    }
    fn create_webrtc(&self, signaller: Box<dyn WebRtcSignaller>) -> WebRtcController {
        DummyBackend.create_webrtc(signaller)
    }
    fn get_device_monitor(&self) -> Box<dyn MediaDeviceMonitor> {
        DummyBackend.get_device_monitor()
    }
}

/// Answers `canPlayType`. A site picks its file by this, so it must not promise too much.
fn can_play(media_type: &str, has_decoder: impl Fn(GUID, GUID) -> bool) -> SupportsMediaType {
    let mut parts = media_type.split(';').map(str::trim);
    let container = parts.next().unwrap_or("").to_ascii_lowercase();
    let known = matches!(
        container.as_str(),
        "video/mp4"
            | "audio/mp4"
            | "video/x-m4v"
            | "audio/x-m4a"
            | "audio/mpeg"
            | "audio/mp3"
            | "audio/aac"
            | "audio/wav"
            | "audio/x-wav"
            | "audio/wave"
            | "audio/flac"
            | "audio/x-flac"
    );
    if !known {
        return SupportsMediaType::No;
    }
    let codecs = parts.find_map(|part| {
        let (name, value) = part.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case("codecs")
            .then(|| value.trim().trim_matches('"').to_owned())
    });
    let Some(codecs) = codecs else {
        return SupportsMediaType::Maybe;
    };
    let playable = |codec: &str| {
        let codec = codec.trim().to_ascii_lowercase();
        let (kind, format) = match codec.split('.').next().unwrap_or("") {
            "avc1" | "avc3" => (MFMediaType_Video, MFVideoFormat_H264),
            "hvc1" | "hev1" => (MFMediaType_Video, MFVideoFormat_HEVC),
            "av01" => (MFMediaType_Video, MFVideoFormat_AV1),
            "vp09" => (MFMediaType_Video, MFVideoFormat_VP90),
            "mp4a" if codec.starts_with("mp4a.40") => (MFMediaType_Audio, MFAudioFormat_AAC),
            "mp4a" | "mp3" => (MFMediaType_Audio, MFAudioFormat_MP3),
            "flac" => (MFMediaType_Audio, MFAudioFormat_FLAC),
            "1" => return true,
            _ => return false,
        };
        has_decoder(kind, format)
    };
    if codecs.split(',').all(playable) {
        SupportsMediaType::Probably
    } else {
        SupportsMediaType::No
    }
}

fn has_decoder(kind: GUID, format: GUID) -> bool {
    static KNOWN: Mutex<BTreeMap<u128, bool>> = Mutex::new(BTreeMap::new());
    *KNOWN
        .lock()
        .unwrap()
        .entry(format.to_u128())
        .or_insert_with(|| open(kind, format).is_ok())
}

/// The kinds of files that Windows gets to see, by their first bytes. It knows many more, old
/// and seldom checked ones among them, and would take whatever a server claims.
fn kind_of(start: &[u8]) -> Option<&'static str> {
    match start {
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("video/mp4"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'A',
            b'V',
            b'E',
            ..,
        ] => Some("audio/wav"),
        [b'f', b'L', b'a', b'C', ..] => Some("audio/flac"),
        [b'I', b'D', b'3', ..] => Some("audio/mpeg"),
        [0xff, second, ..] if second & 0xf6 == 0xf0 => Some("audio/aac"),
        [0xff, second, ..] if second & 0xe0 == 0xe0 && second & 0x06 != 0 => Some("audio/mpeg"),
        _ => None,
    }
}

// ---- The file, as far as it has arrived ---------------------------------------------------

#[derive(Default)]
struct Bytes {
    chunks: BTreeMap<u64, Vec<u8>>,
    /// Where the next chunk of the download belongs.
    next: u64,
    /// Where the decoder reads.
    reading: u64,
    length: Option<u64>,
    /// The download is over, or was told to stop.
    idle: bool,
    asking: bool,
    closed: bool,
    /// The server can send any part again.
    parts: bool,
    /// The player rests, and needs no more for now.
    resting: bool,
}

struct Download {
    bytes: Mutex<Bytes>,
    changed: Condvar,
    events: GenericCallback<PlayerEvent>,
}

impl Download {
    fn change<T>(&self, change: impl FnOnce(&mut Bytes) -> T) -> T {
        let result = change(&mut self.bytes.lock().unwrap());
        self.changed.notify_all();
        result
    }

    /// Takes a chunk. False when that is enough for now and the download may stop.
    fn add(&self, data: Vec<u8>) -> bool {
        self.change(|bytes| {
            let at = bytes.next;
            bytes.next += data.len() as u64;
            if !data.is_empty() {
                bytes.chunks.insert(at, data);
            }
            let kept: u64 = bytes.chunks.values().map(|c| c.len() as u64).sum();
            if kept > AHEAD + BEHIND {
                let from = bytes.reading.saturating_sub(BEHIND);
                let to = bytes.reading + 2 * AHEAD;
                bytes
                    .chunks
                    .retain(|at, chunk| at + chunk.len() as u64 > from && *at < to);
            }
            let enough = if bytes.resting { RESTING } else { AHEAD };
            bytes.idle = bytes.next > bytes.reading + enough;
            !bytes.idle
        })
    }

    /// Forgets what the server can send again. The start says how the file is made.
    fn rest(&self) {
        self.change(|bytes| {
            if bytes.parts {
                bytes.resting = true;
                let near = bytes.reading.saturating_sub(RESTING)..bytes.reading + RESTING;
                bytes.chunks.retain(|at, chunk| {
                    let end = at + chunk.len() as u64;
                    *at < RESTING || (end > near.start && *at < near.end)
                });
            }
        });
    }

    /// Fills `out` from `at` on, or up to the end of the file. Waits for the download, or has
    /// another one start there. `None` when the player was closed.
    fn read(&self, at: u64, out: &mut [u8]) -> Option<usize> {
        let mut done = 0;
        let mut bytes = self.bytes.lock().unwrap();
        while done < out.len() {
            let at = at + done as u64;
            if bytes.closed {
                return None;
            }
            if bytes.length.is_some_and(|length| at >= length) {
                break;
            }
            bytes.reading = at;
            if let Some((start, chunk)) = bytes.chunks.range(..=at).next_back()
                && let Some(part) = chunk.get((at - start) as usize..)
                && !part.is_empty()
            {
                let n = part.len().min(out.len() - done);
                out[done..done + n].copy_from_slice(&part[..n]);
                done += n;
                continue;
            }
            let coming = !bytes.idle && at >= bytes.next && at - bytes.next < NEAR;
            bytes = if coming || bytes.asking {
                self.changed.wait(bytes).unwrap()
            } else {
                self.download_from(at, bytes)
            };
        }
        Some(done)
    }

    fn download_from<'a>(
        &'a self,
        at: u64,
        mut bytes: MutexGuard<'a, Bytes>,
    ) -> MutexGuard<'a, Bytes> {
        bytes.asking = true;
        drop(bytes);
        let answer =
            generic_channel::channel::<SeekLockMsg>().and_then(|(lock_channel, answer)| {
                let ask = PlayerEvent::SeekData(at, SeekLock { lock_channel });
                self.events.send(ask).ok()?;
                // Fails when the page dropped the question, because the element is gone.
                answer.recv().ok()
            });
        let mut bytes = self.bytes.lock().unwrap();
        bytes.asking = false;
        match answer {
            Some((true, go_on)) => {
                // The page waits for this, so that no chunk arrives before its place is known.
                bytes.next = at;
                bytes.idle = false;
                let _ = go_on.send(());
            }
            Some((false, go_on)) => {
                bytes.closed = true;
                let _ = go_on.send(());
            }
            None => bytes.closed = true,
        }
        self.changed.notify_all();
        bytes
    }
}

/// The same file, the way Windows wants to read it.
#[implement(IStream)]
struct Reading {
    player: Arc<Shared>,
    at: Mutex<u64>,
}

impl ISequentialStream_Impl for Reading_Impl {
    fn Read(&self, out: *mut c_void, size: u32, read: *mut u32) -> HRESULT {
        let mut at = self.at.lock().unwrap();
        // SAFETY: Windows gives room for `size` bytes.
        let room = unsafe { std::slice::from_raw_parts_mut(out.cast::<u8>(), size as usize) };
        let Some(n) = self.player.download.read(*at, room) else {
            return E_ABORT;
        };
        *at += n as u64;
        if !read.is_null() {
            // SAFETY: not null, so it is a place for the number.
            unsafe { read.write(n as u32) };
        }
        if n < room.len() { S_FALSE } else { S_OK }
    }

    fn Write(&self, _: *const c_void, _: u32, _: *mut u32) -> HRESULT {
        STG_E_ACCESSDENIED
    }
}

impl IStream_Impl for Reading_Impl {
    fn Seek(&self, by: i64, from: STREAM_SEEK, now: *mut u64) -> Result<()> {
        let mut at = self.at.lock().unwrap();
        let from = match from {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => *at,
            STREAM_SEEK_END => self.player.length(),
            _ => return Err(E_NOTIMPL.into()),
        };
        *at = from.checked_add_signed(by).ok_or(Error::from(E_ABORT))?;
        if !now.is_null() {
            // SAFETY: not null, so it is a place for the number.
            unsafe { now.write(*at) };
        }
        Ok(())
    }

    fn Stat(&self, about: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        let about_this = STATSTG {
            r#type: STGTY_STREAM.0 as u32,
            cbSize: self.player.length(),
            ..Default::default()
        };
        // SAFETY: Windows gives room for the answer.
        unsafe { about.write(about_this) };
        Ok(())
    }

    fn SetSize(&self, _: u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Commit(&self, _: &STGC) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Revert(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Clone(&self) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}

// ---- The decoder --------------------------------------------------------------------------

/// A film from the web: one file, or pieces that the page hands over.
enum Source {
    File(File),
    Pieces(Box<Pieces>),
}

struct File {
    reader: IMFSourceReader,
    sound: bool,
    picture: Option<Picture>,
    duration: Option<f64>,
}

impl File {
    fn open(player: &Arc<Shared>) -> Result<Self> {
        let mut start = [0; 12];
        let read = player.download.read(0, &mut start);
        let kind = read
            .and_then(|n| kind_of(&start[..n]))
            .ok_or(Error::from(MF_E_UNSUPPORTED_BYTESTREAM_TYPE))?;
        let stream: IStream = Reading {
            player: player.clone(),
            at: Mutex::new(0),
        }
        .into();
        // SAFETY: plain calls with values that outlive them.
        unsafe {
            let stream = MFCreateMFByteStreamOnStream(&stream)?;
            stream
                .cast::<IMFAttributes>()?
                .SetString(&MF_BYTESTREAM_CONTENT_TYPE, &HSTRING::from(kind))?;
            let mut wishes = None;
            MFCreateAttributes(&mut wishes, 1)?;
            let wishes = wishes.ok_or(Error::from(E_ABORT))?;
            wishes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromByteStream(&stream, &wishes)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;

            let samples = MFCreateMediaType()?;
            samples.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            samples.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            samples.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            let own = reader.GetNativeMediaType(SOUND, 0);
            let own = own.and_then(|own| own.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS));
            // Files in stereo or mono come as stereo.
            let own = own.map_or(2, |own| own.clamp(2, ALL as u32));
            samples.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, own)?;
            samples.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
            let sound = reader.SetCurrentMediaType(SOUND, None, &samples).is_ok()
                && reader.SetStreamSelection(SOUND, true).is_ok();

            let pixels = MFCreateMediaType()?;
            pixels.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            // Windows can also give red, green and blue, but takes five times as long for it.
            pixels.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            let shown = reader.SetCurrentMediaType(PICTURE, None, &pixels).is_ok()
                && reader.SetStreamSelection(PICTURE, true).is_ok();
            let mut settings = None;
            if shown
                && reader
                    .GetServiceForStream(
                        PICTURE,
                        &GUID::zeroed(),
                        &ICodecAPI::IID,
                        (&raw mut settings).cast(),
                    )
                    .is_ok()
                && let Some(settings) = settings
                && let Ok(size) = reader
                    .GetNativeMediaType(PICTURE, 0)
                    .and_then(|own| own.GetUINT64(&MF_MT_FRAME_SIZE))
            {
                limit_threads(&settings, ((size >> 32) as u32, size as u32));
            }
            if !sound && !shown {
                return Err(MF_E_TOPO_CODEC_NOT_FOUND.into());
            }
            let duration = reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
                .and_then(|value| u64::try_from(&value))
                .ok()
                .filter(|_| player.knows_length())
                .map(|time| time as f64 / 1e7);
            let mut source = Self {
                reader,
                sound,
                picture: None,
                duration,
            };
            if shown {
                source.picture = Some(source.look()?);
            }
            Ok(source)
        }
    }

    fn look(&self) -> Result<Picture> {
        // SAFETY: plain questions.
        unsafe {
            let format = self.reader.GetCurrentMediaType(PICTURE)?;
            Picture::look(&format, &self.reader.GetNativeMediaType(PICTURE, 0)?)
        }
    }

    /// The next piece of one stream.
    fn next(&mut self, stream: u32) -> Result<Got> {
        loop {
            let (mut flags, mut time, mut sample) = (0, 0, None);
            // SAFETY: the three places live longer than the call.
            unsafe {
                self.reader.ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )?;
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 && stream == PICTURE
            {
                self.picture = Some(self.look()?);
            }
            if let Some(sample) = sample {
                // SAFETY: a plain call. The reader says the time beside the sample.
                unsafe { sample.SetSampleTime(time)? };
                return Ok(Got::Sample(Data::Sample(sample)));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(Got::End);
            }
        }
    }

    fn go_to(&self, time: f64) -> Result<()> {
        let time = ((time * 1e7) as i64).into();
        // SAFETY: both values live longer than the call. The first means "in time units".
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &time) }
    }
}

impl Source {
    fn next(&mut self, kind: Kind) -> Result<Got> {
        match self {
            Self::File(file) => file.next(match kind {
                Kind::Picture => PICTURE,
                Kind::Sound => SOUND,
            }),
            Self::Pieces(pieces) => pieces.next(kind),
        }
    }

    fn go_to(&mut self, time: f64) -> Result<()> {
        match self {
            Self::File(file) => file.go_to(time),
            Self::Pieces(pieces) => {
                pieces.go_to(time);
                Ok(())
            }
        }
    }

    fn has_sound(&self) -> bool {
        match self {
            Self::File(file) => file.sound,
            Self::Pieces(pieces) => pieces.formats[1].is_some(),
        }
    }

    /// Width and height, if there is a picture.
    fn size(&self) -> Option<(u32, u32)> {
        match self {
            Self::File(file) => file.picture.map(|p| match p.turn % 180 {
                90 => (p.height, p.width),
                _ => (p.width, p.height),
            }),
            Self::Pieces(pieces) => pieces.formats[0].as_ref().map(|f| (f.width, f.height)),
        }
    }

    /// How many channels the last sound had, and which.
    fn channels(&self) -> Result<(u32, u32)> {
        // SAFETY: plain questions.
        let format = match self {
            Self::File(file) => unsafe { file.reader.GetCurrentMediaType(SOUND)? },
            Self::Pieces(pieces) => return pieces.channels(),
        };
        channels_of(&format)
    }

    /// Where the picture is in the last sample.
    fn picture(&self) -> Result<Picture> {
        match self {
            Self::File(file) => file.picture.ok_or(MF_E_INVALID_STREAM_DATA.into()),
            Self::Pieces(pieces) => pieces.look(),
        }
    }

    fn duration(&self) -> Option<f64> {
        match self {
            Self::File(file) => file.duration,
            Self::Pieces(_) => None,
        }
    }
}

/// Whether every screen is so small that a picture is shown at half its size at most. Then the
/// rest of its pixels are not worth the time to carry them there.
/// shortcut: also when the user makes a part of the page larger, until somebody misses it there.
fn is_twice_the_screen(width: u32, height: u32) -> bool {
    let mut screens = Vec::new();
    for n in 0.. {
        let mut device = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: both places say how large they are, and live longer than the calls.
        unsafe {
            if !EnumDisplayDevicesW(None, n, &mut device, 0).as_bool() {
                break;
            }
            let name = PCWSTR(device.DeviceName.as_ptr());
            if EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode).as_bool() {
                screens.push((mode.dmPelsWidth, mode.dmPelsHeight));
            }
        }
    }
    let small = |(w, h): &(u32, u32)| width >= 2 * w || height >= 2 * h;
    !screens.is_empty() && screens.iter().all(small)
}

/// Memory of pictures that nobody needs any more. A picture in 4K takes 33 MB, and Windows needs
/// 6 ms to give so much anew, for each of 60 in a second (D-078).
#[derive(Clone, Default)]
struct Spare(Arc<Mutex<Vec<Vec<u8>>>>);

/// So many pictures can be on their way back.
const MOST_SPARE: usize = 2;

impl Spare {
    /// Has the last picture in it, or zeros.
    fn take(&self, size: usize) -> Vec<u8> {
        let mut spare = self.0.lock().unwrap();
        // Others are from before the film changed its size.
        spare.retain(|one| one.len() == size);
        spare.pop().unwrap_or_else(|| vec![0; size])
    }

    fn give(&self, pixels: Vec<u8>) {
        let mut spare = self.0.lock().unwrap();
        if spare.len() < MOST_SPARE {
            spare.push(pixels);
        }
    }
}

/// One row of a picture, with the rows for brightness and color that it is made of. The second
/// row for brightness is there if four pixels become one.
struct Row<'a> {
    out: &'a mut [[u8; 4]],
    lights: &'a [u8],
    below: Option<&'a [u8]>,
    tints: &'a [[u8; 2]],
}

impl Row<'_> {
    /// Always pairs of pixels, which share their color: the compiler then does many at once.
    #[inline(always)]
    fn paint(self, colors: Colors) {
        let color = |light: i32, add: [i32; 3]| {
            let light = (light - colors.black) * colors.light + 32768;
            let [b, g, r] = add.map(|add| ((light + add) >> 16).clamp(0, 255) as u8);
            [b, g, r, 255]
        };
        let tint = |tint: [u8; 2]| {
            let [u, v] = tint.map(|tint| i32::from(tint) - 128);
            [
                u * colors.blue,
                -u * colors.green[0] - v * colors.green[1],
                v * colors.red,
            ]
        };
        let (lights, last) = self.lights.as_chunks::<2>();
        if let Some(below) = self.below {
            let pairs = lights.iter().zip(below.as_chunks::<2>().0).zip(self.tints);
            for (out, (([a, b], [c, d]), tints)) in self.out.iter_mut().zip(pairs) {
                let light = i32::from(*a) + i32::from(*b) + i32::from(*c) + i32::from(*d);
                *out = color((light + 2) / 4, tint(*tints));
            }
            return;
        }
        let (out, end) = self.out.as_chunks_mut::<2>();
        for ((out, [a, b]), tints) in out.iter_mut().zip(lights).zip(self.tints) {
            let add = tint(*tints);
            *out = [color(i32::from(*a), add), color(i32::from(*b), add)];
        }
        if let ([out], [light], Some(tints)) = (end, last, self.tints.get(lights.len())) {
            *out = color(i32::from(*light), tint(*tints));
        }
    }

    /// The same for processors since about 2013, which is four times faster.
    #[target_feature(enable = "avx2")]
    fn paint_wide(self, colors: Colors) {
        self.paint(colors);
    }
}

/// Cuts out the visible part of an NV12 picture, turns it upright and gives it its colors.
/// Returns its size too.
fn pixels_of(
    data: &[u8],
    picture: Picture,
    half: bool,
    spare: &Spare,
) -> Option<(u32, u32, Vec<u8>)> {
    let Picture { width, height, .. } = picture;
    let [stride, rows, top, mut wide, mut high] =
        [picture.stride, picture.rows, picture.top, width, height].map(|n| n as usize);
    // Two pixels share their color.
    let left = picture.left as usize & !1;
    let (lights, tints) = data.split_at_checked(stride.checked_mul(rows)?)?;
    if left + wide > stride || top + high > rows {
        return None;
    }
    let colors = picture.colors;
    let half = half && wide > 1 && high > 1;
    if half {
        (wide, high) = (wide / 2, high / 2);
    }
    let mut out = spare.take(wide * high * 4);
    let tints_of = |y: usize, wide: usize| {
        let tints = tints.get(y * stride + left..)?;
        Some(tints.get(..wide.next_multiple_of(2))?.as_chunks::<2>().0)
    };
    let is_wide = is_x86_feature_detected!("avx2");
    let paint = |y: usize, out: &mut [u8]| {
        let line = |y: usize, wide: usize| &lights[(top + y) * stride + left..][..wide];
        let (row, tints) = if half {
            ((2 * y, 2 * wide), top / 2 + y)
        } else {
            ((y, wide), (top + y) / 2)
        };
        let tints = tints_of(tints, row.1)?;
        let row = Row {
            out: out.as_chunks_mut().0,
            lights: line(row.0, row.1),
            below: half.then(|| line(row.0 + 1, row.1)),
            tints,
        };
        if is_wide {
            // SAFETY: the processor was asked.
            unsafe { row.paint_wide(colors) }
        } else {
            row.paint(colors);
        }
        Some(())
    };
    // One core is not enough for 4K. Small pictures are done before the others have started.
    let part = high
        .div_ceil(if wide * high > 1 << 20 { 6 } else { 1 })
        .max(1);
    let row = (wide * 4).max(1);
    let done = std::thread::scope(|cores| {
        let parts = out.chunks_mut(part * row).enumerate().map(|(n, out)| {
            let paint = &paint;
            cores.spawn(move || {
                let mut rows = out.chunks_exact_mut(row).enumerate();
                rows.try_for_each(|(y, out)| paint(n * part + y, out))
            })
        });
        let parts: Vec<_> = parts.collect();
        parts
            .into_iter()
            .all(|part| matches!(part.join(), Ok(Some(()))))
    });
    if !done {
        return None;
    }
    let (width, height) = (wide as u32, high as u32);
    if picture.turn == 0 {
        return Some((width, height, out));
    }
    let pixels = out.as_chunks::<4>().0;
    let (width, height) = match picture.turn {
        180 => (width, height),
        _ => (height, width),
    };
    let turned = (0..height as usize).flat_map(|y| {
        (0..width as usize).flat_map(move |x| match picture.turn {
            90 => pixels[(high - 1 - x) * wide + y],
            180 => pixels[(high - 1 - y) * wide + wide - 1 - x],
            _ => pixels[x * wide + wide - 1 - y],
        })
    });
    let turned = turned.collect();
    spare.give(out);
    Some((width, height, turned))
}

/// The same picture without what lies around it, in the form that the decoder gives. The graphics
/// card then makes the colors. `None` if it cannot, or if the picture lies on its side.
fn planes_of(data: &[u8], picture: Picture, spare: &Spare) -> Option<(u32, u32, Vec<u8>)> {
    let Picture { width, height, .. } = picture;
    let size = planes::size(width, height)?;
    let meaning = picture.colors.meaning().filter(|_| picture.turn == 0)?;
    let [stride, rows, top, wide, high] =
        [picture.stride, picture.rows, picture.top, width, height].map(|n| n as usize);
    let left = picture.left as usize & !1;
    let (lights, tints) = data.split_at_checked(stride.checked_mul(rows)?)?;
    if left + wide > stride || top + high > rows {
        return None;
    }
    let mut out = spare.take(size);
    let (own_lights, own_tints) = out.split_at_mut(wide * high);
    let lines = own_lights.chunks_exact_mut(wide).zip(top..);
    let lines = lines.map(|(out, y)| (out, lights, y));
    let tint_lines = own_tints.chunks_exact_mut(wide).zip(top / 2..);
    let tint_lines = tint_lines.map(|(out, y)| (out, tints, y));
    for (out, from, y) in lines.chain(tint_lines) {
        out.copy_from_slice(from.get(y * stride + left..)?.get(..wide)?);
    }
    planes::seal(&mut out, meaning);
    Some((width, height, out))
}

/// For scripts that draw with a film. `None` if it has its colors already.
fn in_colors(data: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let parts = planes::split(data, width, height)?;
    let picture = Picture {
        stride: width,
        rows: height,
        left: 0,
        top: 0,
        width,
        height,
        turn: 0,
        colors: Colors::of(parts.meaning),
    };
    Some(pixels_of(data, picture, false, &Spare::default())?.2)
}

/// A picture of the camera as the page draws it, or a black one of the same size.
fn picture_of(look: &Look, dark: bool, spare: &Spare) -> Option<VideoFrame> {
    let picture = Picture {
        stride: look.width,
        rows: look.height,
        left: 0,
        top: 0,
        width: look.width,
        height: look.height,
        turn: 0,
        colors: Colors::new(None, None, look.height),
    };
    let planes = planes_of(&look.data, picture, spare).filter(|_| !dark);
    let (width, height, mut pixels) =
        planes.or_else(|| pixels_of(&look.data, picture, false, spare))?;
    if dark {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            *pixel = [0, 0, 0, 255];
        }
    }
    let pixels = Arc::new(Pixels(Arc::new(pixels), spare.clone()));
    VideoFrame::new(width as i32, height as i32, pixels)
}

struct Pixels(Arc<Vec<u8>>, Spare);

impl Drop for Pixels {
    fn drop(&mut self) {
        // Otherwise somebody still looks at it.
        if let Some(pixels) = Arc::get_mut(&mut self.0) {
            self.1.give(std::mem::take(pixels));
        }
    }
}

impl MallocSizeOf for Pixels {
    fn size_of(&self, _: &mut MallocSizeOfOps) -> usize {
        self.0.len()
    }
}

impl Buffer for Pixels {
    fn to_vec(&self) -> Option<VideoFrameData> {
        Some(VideoFrameData::Raw(self.0.clone()))
    }
}

/// Whether to decode another picture in advance. More of them bridge a moment in which the computer
/// is busy. A film that stands still needs only a few.
fn wants_picture(waiting: &VecDeque<(f64, VideoFrame)>, runs: bool) -> bool {
    let (Some((first, _)), Some((last, frame))) = (waiting.front(), waiting.back()) else {
        return true;
    };
    let size = |frame: &VideoFrame| frame.get_width() as usize * frame.get_height() as usize * 4;
    let all: usize = waiting.iter().map(|(_, frame)| size(frame)).sum();
    waiting.len() < LEAST_PICTURES
        || (runs
            && waiting.len() < MOST_PICTURES
            && all + size(frame) <= ROOM_FOR_PICTURES
            && last - first < PICTURES_AHEAD)
}

// ---- One player ---------------------------------------------------------------------------

struct State {
    playing: bool,
    /// The page is in the background history, or its tab is muted.
    suspended: bool,
    silenced: bool,
    stopped: bool,
    muted: bool,
    volume: f64,
    rate: f64,
    seek: Option<f64>,
    /// There is a picture and sound for the current place.
    ready: bool,
    sound: VecDeque<Frame>,
    /// For another speed than the usual one.
    stretcher: Stretcher,
    /// The time of the first sample in `sound`.
    sound_at: f64,
    /// The decoder has no more. Also true for files without sound.
    sound_ended: bool,
    /// Seconds until a sample that was just taken can be heard.
    delay: f64,
    /// Where the clock was when it last changed its pace.
    base: f64,
    since: Instant,
    duration: Option<f64>,
    /// The decoder was given back until the film goes on.
    resting: bool,
}

impl State {
    fn runs(&self) -> bool {
        self.playing && !self.suspended && self.ready && self.rate > 0.0
    }

    fn gain(&self) -> f32 {
        if self.muted || self.silenced {
            0.0
        } else {
            self.volume as f32
        }
    }

    /// The speakers set the pace only while there is something to hear. A silent film must not
    /// keep them open, which would also keep the computer awake.
    fn is_heard(&self) -> bool {
        self.gain() > 0.0 && !(self.sound_ended && self.sound.is_empty())
    }

    fn clock(&self) -> f64 {
        if !self.runs() {
            self.base
        } else if self.is_heard() {
            let ready = self.stretcher.ready.len() as f64 / f64::from(RATE);
            (self.sound_at - (self.delay + ready) * self.rate).max(self.base)
        } else {
            self.base + self.since.elapsed().as_secs_f64() * self.rate
        }
    }

    /// Changes something that the clock depends on, without a jump in time.
    fn change(&mut self, change: impl FnOnce(&mut Self)) {
        let now = self.clock();
        change(self);
        self.base = now;
        self.since = Instant::now();
        if !self.sound.is_empty() {
            self.skip_sound_to(now);
        }
    }

    fn skip_sound_to(&mut self, time: f64) {
        let late = ((time - self.sound_at) * f64::from(RATE)).max(0.0) as usize;
        let late = late.min(self.sound.len());
        self.sound.drain(..late);
        self.sound_at += late as f64 / f64::from(RATE);
    }

    /// Adds this player's sound to `out`. False when it has nothing to say.
    fn mix(&mut self, out: &mut [Frame], delay: f64) -> bool {
        if !self.runs() || !self.is_heard() {
            return false;
        }
        self.delay = delay;
        let gain = self.gain();
        for frame in out {
            let over = if self.rate == 1.0 {
                self.stretcher.clear();
                1
            } else if !self.stretcher.ready.is_empty() {
                0
            } else if let Some(over) = self.stretcher.fill(&self.sound, self.rate) {
                over
            } else if self.sound_ended {
                // The last moment of a film, at its own pace.
                1
            } else {
                break;
            };
            let next = self.stretcher.ready.pop_front();
            let Some(next) = next.or_else(|| self.sound.front().copied()) else {
                break;
            };
            for (out, next) in frame.iter_mut().zip(next) {
                *out += next * gain;
            }
            let over = over.min(self.sound.len());
            self.sound.drain(..over);
            self.sound_at += over as f64 / f64::from(RATE);
        }
        if !self.is_heard() {
            // From here on the picture goes on alone.
            self.base = self.sound_at - delay * self.rate;
            self.since = Instant::now();
        }
        true
    }
}

struct Shared {
    /// Set when the page brings the film itself.
    film: OnceLock<Arc<Film>>,
    id: usize,
    context: ClientContextId,
    download: Download,
    state: Mutex<State>,
    changed: Condvar,
    events: GenericCallback<PlayerEvent>,
    renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
}

impl Shared {
    fn change(&self, change: impl FnOnce(&mut State)) {
        self.state.lock().unwrap().change(change);
        self.changed.notify_all();
        wake_speakers();
    }

    fn tell(&self, event: PlayerEvent) {
        // Nobody listens any more when the element is gone. `stop` follows.
        let _ = self.events.send(event);
    }

    fn knows_length(&self) -> bool {
        self.download.bytes.lock().unwrap().length.is_some()
    }

    /// A stream without an end gets one that is never reached.
    fn length(&self) -> u64 {
        let length = self.download.bytes.lock().unwrap().length;
        length.unwrap_or(1 << 40)
    }

    fn run(self: Arc<Self>) {
        // SAFETY: once for this thread, before any other use of COM on it.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let result = if windows_can_play() {
            self.play_file()
        } else {
            Err(MF_E_TOPO_CODEC_NOT_FOUND.into())
        };
        // Decoder and film are gone. Otherwise the graphics card is given back only while Windows
        // ends the thread, and holds up others that begin or end.
        leave_card();
        if let Err(e) = result
            && !self.state.lock().unwrap().stopped
        {
            self.tell(PlayerEvent::Error(e.to_string()));
        }
    }

    /// `None` if the player was stopped.
    fn open(self: &Arc<Self>) -> Result<Option<Source>> {
        Ok(match self.film.get() {
            None => Some(Source::File(File::open(self)?)),
            Some(film) => {
                let pieces = self.wait_for_start(film);
                pieces.map(|pieces| Source::Pieces(Box::new(pieces)))
            }
        })
    }

    /// Waits until the film goes on or jumps. After its end, only a jump counts. False when the
    /// player was stopped.
    fn rest(&self, over: bool) -> bool {
        leave_card();
        self.download.rest();
        let mut state = self.state.lock().unwrap();
        while !state.stopped && state.seek.is_none() && (over || !state.runs()) {
            if !state.resting {
                state.resting = true;
                drop(state);
                save_power();
                state = self.state.lock().unwrap();
                continue;
            }
            state = self.changed.wait(state).unwrap();
        }
        state.resting = false;
        state.ready = false;
        let stopped = state.stopped;
        drop(state);
        save_power();
        self.download.change(|bytes| bytes.resting = false);
        !stopped
    }

    fn play_file(self: &Arc<Self>) -> Result<()> {
        let Some(mut source) = self.open()? else {
            return Ok(());
        };
        let size = source.size();
        let (width, height) = size.unwrap_or((0, 0));
        {
            let mut state = self.state.lock().unwrap();
            state.sound_ended = !source.has_sound();
            state.duration = source.duration();
        }
        let duration = source.duration();
        self.tell(PlayerEvent::MetadataUpdated(Metadata {
            duration: duration.map(Duration::from_secs_f64),
            width,
            height,
            format: String::new(),
            is_seekable: duration.is_some(),
            video_tracks: size.iter().map(|_| "video".into()).collect(),
            audio_tracks: source
                .has_sound()
                .then(|| "audio".into())
                .into_iter()
                .collect(),
            is_live: duration.is_none(),
            title: None,
        }));

        let mut frames: VecDeque<(f64, VideoFrame)> = VecDeque::new();
        let mut film_size = (0, 0);
        let mut half = false;
        let spare = Spare::default();
        // The time after the last picture that was shown, or waits to be.
        let mut pictures_until: f64 = 0.0;
        // The time of the last picture that was decoded.
        let mut newest = f64::NEG_INFINITY;
        let mut frames_ended = size.is_none();
        // Where to start showing. After a jump the decoder begins a little earlier.
        let mut target = 0.0;
        let mut seeking = false;
        let mut announced = false;
        let mut stalled = false;
        let mut shown = Instant::now();
        // The time after the last piece so far, and whether the page knows that it was reached.
        let mut end: f64 = 0.0;
        let mut over = false;
        let mut told = Instant::now();
        let mut still_since: Option<Instant> = None;
        let mut rest_after = WAITS_FOR;
        loop {
            let mut state = self.state.lock().unwrap();
            if state.stopped {
                return Ok(());
            }
            if let Some(time) = state.seek.take() {
                state.ready = false;
                state.sound.clear();
                state.stretcher.clear();
                state.sound_ended = !source.has_sound();
                drop(state);
                frames.clear();
                frames_ended = size.is_none();
                (target, seeking) = (time, true);
                (end, over) = (time, false);
                pictures_until = time;
                newest = f64::NEG_INFINITY;
                source.go_to(time)?;
                continue;
            }

            if state.runs() || !(state.ready || over) {
                still_since = None;
                if state.runs() {
                    rest_after = REST_AFTER;
                }
            } else if still_since.get_or_insert_with(Instant::now).elapsed() >= rest_after {
                still_since = None;
                let time = state.base;
                state.sound.clear();
                state.stretcher.clear();
                (state.sound_at, state.delay) = (time, 0.0);
                drop(state);
                drop(source);
                frames.clear();
                if !self.rest(over) {
                    return Ok(());
                }
                source = match self.open()? {
                    Some(source) => source,
                    None => return Ok(()),
                };
                // Goes on where it was, without telling the page. A jump is done above.
                let mut state = self.state.lock().unwrap();
                state.base = time;
                state.sound_ended = !source.has_sound();
                drop(state);
                frames_ended = size.is_none();
                (target, pictures_until) = (time, time);
                newest = f64::NEG_INFINITY;
                if time > 0.0 {
                    source.go_to(time)?;
                }
                continue;
            }

            let has_sound = state.sound_ended || state.sound.len() >= RATE as usize / 10;
            if !state.ready && has_sound && (frames_ended || !frames.is_empty()) && !over {
                state.ready = true;
                state.base = target;
                state.since = Instant::now();
                if state.sound.is_empty() {
                    state.sound_at = target;
                }
                let playing = state.playing;
                drop(state);
                if let Some((_, frame)) = frames.pop_front() {
                    self.show(frame);
                }
                if seeking {
                    self.tell(PlayerEvent::SeekDone(target));
                    seeking = false;
                }
                if !announced || stalled {
                    (announced, stalled) = (true, false);
                    self.tell(PlayerEvent::StateChanged(if playing {
                        PlaybackState::Playing
                    } else {
                        PlaybackState::Paused
                    }));
                }
                wake_speakers();
                continue;
            }

            let runs = state.runs();
            let now = state.clock();
            if runs && !state.is_heard() {
                state.skip_sound_to(now);
            }
            let mut due = None;
            while runs && frames.front().is_some_and(|(time, _)| *time <= now) {
                if due.is_some() {
                    self.dropped();
                }
                due = frames.pop_front();
            }
            if let Some((time, frame)) = due {
                if !state.is_heard() && now - time > 0.25 {
                    // Waited for the network. Go on from here instead of skipping.
                    state.base = time;
                    state.since = Instant::now();
                }
                drop(state);
                self.show(frame);
                shown = Instant::now();
                continue;
            }
            if runs && told.elapsed() > Duration::from_millis(50) {
                told = Instant::now();
                self.tell(PlayerEvent::PositionChanged(now.min(end)));
            }
            if runs && frames_ended && frames.is_empty() && state.sound_ended && now >= end - 0.01 {
                state.ready = false;
                // For a film in pieces the page says how long it is.
                let film_end = |film: &Arc<Film>| film.end() as f64 / aegis_pieces::SECOND as f64;
                let duration = state.duration.or_else(|| self.film.get().map(film_end));
                state.base = duration.unwrap_or(end);
                drop(state);
                if duration.is_none() {
                    let end = Duration::from_secs_f64(end);
                    self.tell(PlayerEvent::DurationChanged(Some(end)));
                }
                // The page compares this with the duration to see that it is over.
                self.tell(PlayerEvent::PositionChanged(duration.unwrap_or(end)));
                self.tell(PlayerEvent::EndOfStream);
                over = true;
                continue;
            }

            let wants_sound = !state.sound_ended && state.sound.len() < RATE as usize / 2;
            let wants_frame = !frames_ended && wants_picture(&frames, runs);
            // What is not there yet: sound, a picture.
            let mut missing = [false; 2];
            if wants_sound && (!wants_frame || state.sound.len() < RATE as usize / 4) {
                drop(state);
                missing[0] = !self.read_sound(&mut source, target, &mut end)?;
                if !missing[0] {
                    continue;
                }
                state = self.state.lock().unwrap();
            }
            if wants_frame {
                drop(state);
                let data = match source.next(Kind::Picture)? {
                    Got::Sample(data) => data,
                    Got::End => {
                        frames_ended = true;
                        continue;
                    }
                    Got::Wait => {
                        missing[1] = true;
                        self.wait_for_pieces(
                            missing,
                            pictures_until,
                            &frames,
                            &mut stalled,
                            &mut target,
                        );
                        continue;
                    }
                };
                let (time, length) = (data.time(), data.length());
                // Another quality begins with pictures that were there already in the one before.
                if self.film.get().is_some() && time <= newest {
                    continue;
                }
                newest = time;
                end = end.max(time + length);
                pictures_until = time + length;
                if time + length <= target && target > 0.0 {
                    continue;
                }
                // Too slow for this film: decode it all, but draw only some of it.
                if runs
                    && time + length < now - 0.05
                    && shown.elapsed() < Duration::from_millis(200)
                {
                    self.dropped();
                    continue;
                }
                let picture = source.picture()?;
                if film_size != (picture.width, picture.height) {
                    film_size = (picture.width, picture.height);
                    half =
                        self.film.get().is_some() && is_twice_the_screen(film_size.0, film_size.1);
                    if let Some(film) = self.film.get() {
                        film.see(|seen| seen.size = film_size);
                    }
                }
                let (width, height, pixels) = data
                    .read(|data, place| {
                        let picture = picture.at(place);
                        let planes = (!half).then(|| planes_of(data, picture, &spare));
                        let colors = || pixels_of(data, picture, half, &spare);
                        Ok(planes.flatten().or_else(colors))
                    })?
                    .ok_or(Error::from(MF_E_INVALID_STREAM_DATA))?;
                let pixels = Arc::new(Pixels(Arc::new(pixels), spare.clone()));
                if let Some(frame) = VideoFrame::new(width as i32, height as i32, pixels) {
                    frames.push_back((time, frame));
                }
            } else if missing[0] {
                drop(state);
                self.wait_for_pieces(missing, pictures_until, &frames, &mut stalled, &mut target);
            } else if runs {
                drop(state);
                let next = frames.front().map_or(0.005, |(time, _)| time - now);
                std::thread::sleep(Duration::from_secs_f64(next.clamp(0.001, 0.005)));
            } else {
                let rest = still_since.map_or(rest_after, |since| {
                    rest_after.saturating_sub(since.elapsed())
                });
                drop(self.changed.wait_timeout(state, rest).unwrap());
            }
        }
    }

    /// Until the page brought the start of each of its tracks. `None` if the player was stopped.
    fn wait_for_start(self: &Arc<Self>, film: &Arc<Film>) -> Option<Pieces> {
        let me = Arc::downgrade(self);
        film.watch(Some(Box::new(move || {
            if let Some(me) = me.upgrade() {
                // With the lock, so that the player cannot miss it between looking and waiting.
                let _state = me.state.lock().unwrap();
                me.changed.notify_all();
            }
        })));
        let mut state = self.state.lock().unwrap();
        loop {
            if state.stopped {
                return None;
            }
            if let Some(formats) = film.formats() {
                return Some(Pieces::new(film.clone(), formats));
            }
            state = self.changed.wait(state).unwrap();
        }
    }

    /// Nothing more to decode at the moment. Stops the clock when what is there is over.
    fn wait_for_pieces(
        &self,
        missing: [bool; 2],
        pictures_until: f64,
        frames: &VecDeque<(f64, VideoFrame)>,
        stalled: &mut bool,
        target: &mut f64,
    ) {
        let mut state = self.state.lock().unwrap();
        let now = state.clock();
        // At another speed the last bit cannot be used until more comes.
        let least = if state.rate == 1.0 { 1 } else { LEAST };
        let silent = missing[0] && state.sound.len() < least;
        let still = missing[1] && frames.is_empty() && now >= pictures_until;
        if state.runs() && (silent || still) {
            state.change(|state| state.ready = false);
            *target = state.base;
            *stalled = true;
            drop(state);
            self.tell(PlayerEvent::StateChanged(PlaybackState::Buffering));
            return;
        }
        let mut pause = Duration::from_millis(if state.runs() { 5 } else { 500 });
        if let (true, Some((time, _))) = (state.runs(), frames.front()) {
            pause = pause.min(Duration::from_secs_f64((time - now).clamp(0.0, 1.0)));
        }
        drop(self.changed.wait_timeout(state, pause).unwrap());
    }

    /// False when the page has not brought it yet.
    fn read_sound(&self, source: &mut Source, target: f64, end: &mut f64) -> Result<bool> {
        let sample = match source.next(Kind::Sound)? {
            Got::Sample(sample) => sample,
            Got::Wait => return Ok(false),
            Got::End => {
                self.state.lock().unwrap().sound_ended = true;
                return Ok(true);
            }
        };
        let channels = source.channels()?;
        let time = sample.time();
        sample.read(|data, _| {
            let mut state = self.state.lock().unwrap();
            // Another place is wanted by now.
            if state.seek.is_some() {
                return Ok(true);
            }
            if state.sound.is_empty() {
                state.sound_at = time;
            }
            let (channels, mask) = channels;
            let samples = data
                .as_chunks()
                .0
                .iter()
                .map(|sample| f32::from_le_bytes(*sample));
            let samples: Vec<f32> = samples.collect();
            let frames = samples.chunks_exact(channels.max(1) as usize);
            *end = end.max(time + frames.len() as f64 / f64::from(RATE));
            state.sound.extend(frames.map(|frame| spread(frame, mask)));
            state.skip_sound_to(target);
            Ok(true)
        })
    }

    fn dropped(&self) {
        if let Some(film) = self.film.get() {
            film.see(|seen| seen.dropped += 1);
        }
    }

    /// Shows what a camera sees, always the newest picture. There is nothing to go back to.
    fn show_live(&self, live: &Live) {
        const A_WHILE: Duration = Duration::from_millis(250);
        let spare = Spare::default();
        let since = Instant::now();
        let mut told = Instant::now();
        let mut last = 0;
        self.state.lock().unwrap().sound_ended = true;
        loop {
            let seen = live.next(last, A_WHILE);
            let mut state = self.state.lock().unwrap();
            if state.stopped {
                return;
            }
            let runs = state.playing && !state.suspended;
            let (jumped, first) = (state.seek.take(), last == 0);
            let playing = state.playing;
            state.ready |= matches!(seen, Seen::New(..));
            drop(state);
            if jumped.is_some() {
                self.change(|state| state.ready = true);
                self.tell(PlayerEvent::SeekDone(since.elapsed().as_secs_f64()));
            }
            match seen {
                Seen::Ended => return self.tell(PlayerEvent::EndOfStream),
                Seen::New(number, look) if runs || first => {
                    let Some(frame) = picture_of(&look, live.is_dark(), &spare) else {
                        return self.tell(PlayerEvent::Error("not a picture".into()));
                    };
                    last = number;
                    if first {
                        self.tell(PlayerEvent::MetadataUpdated(Metadata {
                            duration: None,
                            width: look.width,
                            height: look.height,
                            format: String::new(),
                            is_seekable: false,
                            video_tracks: vec!["video".into()],
                            audio_tracks: Vec::new(),
                            is_live: true,
                            title: None,
                        }));
                    }
                    self.show(frame);
                    if first {
                        self.tell(PlayerEvent::StateChanged(if playing {
                            PlaybackState::Playing
                        } else {
                            PlaybackState::Paused
                        }));
                    }
                }
                // Paused: it stays at the picture that it shows.
                Seen::New(number, _) => last = number,
                Seen::Nothing => {}
            }
            if runs && told.elapsed() >= A_WHILE {
                told = Instant::now();
                self.tell(PlayerEvent::PositionChanged(since.elapsed().as_secs_f64()));
            }
        }
    }

    fn show(&self, frame: VideoFrame) {
        if let Some(film) = self.film.get() {
            film.see(|seen| seen.shown += 1);
        }
        if let Some(renderer) = &self.renderer {
            renderer.lock().unwrap().render(frame);
        }
        self.tell(PlayerEvent::VideoFrameUpdated);
    }
}

struct FilePlayer {
    shared: Arc<Shared>,
    started: OnceLock<()>,
}

impl FilePlayer {
    fn new(
        context: ClientContextId,
        events: GenericCallback<PlayerEvent>,
        renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
    ) -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(1);
        let shared = Arc::new(Shared {
            film: OnceLock::new(),
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            context,
            download: Download {
                bytes: Mutex::default(),
                changed: Condvar::new(),
                events: events.clone(),
            },
            state: Mutex::new(State {
                playing: false,
                suspended: false,
                silenced: false,
                stopped: false,
                muted: false,
                volume: 1.0,
                rate: 1.0,
                seek: None,
                ready: false,
                sound: VecDeque::new(),
                sound_at: 0.0,
                stretcher: Stretcher::default(),
                sound_ended: false,
                delay: 0.0,
                base: 0.0,
                since: Instant::now(),
                duration: None,
                resting: false,
            }),
            changed: Condvar::new(),
            events,
            renderer,
        });
        let mut players = PLAYERS.lock().unwrap();
        players.retain(|player| player.strong_count() > 0);
        players.push(Arc::downgrade(&shared));
        Self {
            shared,
            started: OnceLock::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.shared.state.lock().unwrap()
    }
}

impl Drop for FilePlayer {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

impl MallocSizeOf for FilePlayer {
    fn size_of(&self, _: &mut MallocSizeOfOps) -> usize {
        let bytes = self.shared.download.bytes.lock().unwrap();
        bytes.chunks.values().map(Vec::len).sum()
    }
}

type Done = std::result::Result<(), PlayerError>;

impl Player for FilePlayer {
    fn play(&self) -> Done {
        self.shared.change(|state| state.playing = true);
        if self.state().ready {
            self.shared
                .tell(PlayerEvent::StateChanged(PlaybackState::Playing));
        }
        Ok(())
    }

    fn pause(&self) -> Done {
        self.shared.change(|state| state.playing = false);
        if self.state().ready {
            self.shared
                .tell(PlayerEvent::StateChanged(PlaybackState::Paused));
        }
        Ok(())
    }

    fn paused(&self) -> bool {
        !self.state().playing
    }

    fn can_resume(&self) -> bool {
        true
    }

    fn stop(&self) -> Done {
        self.shared.change(|state| state.stopped = true);
        self.shared.download.change(|bytes| bytes.closed = true);
        Ok(())
    }

    fn seek(&self, time: f64) -> Done {
        self.shared.change(|state| {
            state.seek = Some(time.max(0.0));
            state.ready = false;
        });
        Ok(())
    }

    fn seekable(&self) -> Vec<Range<f64>> {
        self.state()
            .duration
            .map(|duration| 0.0..duration)
            .into_iter()
            .collect()
    }

    fn set_mute(&self, muted: bool) -> Done {
        self.shared.change(|state| state.muted = muted);
        Ok(())
    }

    fn muted(&self) -> bool {
        self.state().muted
    }

    fn set_volume(&self, volume: f64) -> Done {
        self.shared
            .change(|state| state.volume = volume.clamp(0.0, 1.0));
        Ok(())
    }

    fn volume(&self) -> f64 {
        self.state().volume
    }

    fn set_input_size(&self, size: u64) -> Done {
        self.shared.download.change(|bytes| {
            // After a jump without ranges the engine counts only what it kept.
            bytes.length.get_or_insert(size);
        });
        Ok(())
    }

    /// The engine calls this for each answer of the server, before the data.
    fn set_seekable(&self, parts: bool) -> Done {
        self.shared.download.change(|bytes| bytes.parts = parts);
        self.started.get_or_init(|| {
            let shared = self.shared.clone();
            std::thread::spawn(move || shared.run());
        });
        self.shared.tell(PlayerEvent::NeedData);
        Ok(())
    }

    fn set_download_buffering_enabled(&self, _: bool) -> Done {
        Ok(())
    }

    fn set_playback_rate(&self, rate: f64) -> Done {
        self.shared.change(|state| state.rate = rate);
        Ok(())
    }

    fn playback_rate(&self) -> f64 {
        self.state().rate
    }

    fn push_data(&self, data: Vec<u8>) -> Done {
        if self.shared.download.add(data) {
            Ok(())
        } else {
            Err(PlayerError::EnoughData)
        }
    }

    fn end_of_stream(&self) -> Done {
        self.shared.download.change(|bytes| {
            bytes.idle = true;
            bytes.length.get_or_insert(bytes.next);
        });
        Ok(())
    }

    /// Only an estimate: it takes each second for the same number of bytes.
    fn buffered(&self) -> Vec<Range<f64>> {
        let Some(duration) = self.state().duration else {
            return Vec::new();
        };
        let bytes = self.shared.download.bytes.lock().unwrap();
        let Some(length) = bytes.length.filter(|length| *length > 0) else {
            return Vec::new();
        };
        let mut parts: Vec<Range<u64>> = Vec::new();
        for (at, chunk) in &bytes.chunks {
            let end = at + chunk.len() as u64;
            match parts.last_mut() {
                Some(last) if *at <= last.end => last.end = last.end.max(end),
                _ => parts.push(*at..end),
            }
        }
        let time = |at: u64| (at as f64 / length as f64).min(1.0) * duration;
        parts
            .into_iter()
            .map(|part| time(part.start)..time(part.end))
            .collect()
    }

    /// The page brings the film itself, piece by piece, or it is a camera.
    fn set_stream(&self, id: &MediaStreamId, _: bool) -> Done {
        if let Some(live) = aegis_pieces::live::find(id.id().as_u128()) {
            self.started.get_or_init(|| {
                let shared = self.shared.clone();
                std::thread::spawn(move || shared.show_live(&live));
            });
            return Ok(());
        }
        let film = aegis_pieces::find(id.id().as_u128()).ok_or(PlayerError::SetStreamFailed)?;
        let _ = self.shared.film.set(film);
        self.started.get_or_init(|| {
            let shared = self.shared.clone();
            std::thread::spawn(move || shared.run());
        });
        Ok(())
    }

    fn render_use_gl(&self) -> bool {
        false
    }

    // shortcut: only the first track of each kind plays, choosing needs the reader's thread.
    fn set_audio_track(&self, _: i32, _: bool) -> Done {
        Ok(())
    }

    fn set_video_track(&self, _: i32, _: bool) -> Done {
        Ok(())
    }
}

impl MediaInstance for FilePlayer {
    fn get_id(&self) -> usize {
        self.shared.id
    }

    fn mute(&self, val: bool) -> std::result::Result<(), MediaInstanceError> {
        self.shared.change(|state| state.silenced = val);
        Ok(())
    }

    fn suspend(&self) -> std::result::Result<(), MediaInstanceError> {
        self.shared.change(|state| state.suspended = true);
        Ok(())
    }

    fn resume(&self) -> std::result::Result<(), MediaInstanceError> {
        self.shared.change(|state| state.suspended = false);
        Ok(())
    }
}

// ---- All players of this process together -------------------------------------------------

static PLAYERS: Mutex<Vec<Weak<Shared>>> = Mutex::new(Vec::new());
static WAKE: Condvar = Condvar::new();

fn players_of(id: &ClientContextId) -> Vec<Arc<Shared>> {
    let players = PLAYERS.lock().unwrap();
    let players = players.iter().filter_map(Weak::upgrade);
    players.filter(|player| player.context == *id).collect()
}

/// Call it without holding the state of a player.
fn wake_speakers() {
    // With the lock, so that `speak` cannot miss it between looking and waiting.
    let players = PLAYERS.lock().unwrap();
    WAKE.notify_all();
    drop(players);
    save_power();
}

/// A page that nobody sees or hears takes less power (D-094). Call it after each change, and without
/// holding the state of a player. A page that loads is not shown yet, for the engine, and must not
/// be slower for that. So only what stays hidden is slowed, and what is seen is quick at once.
fn save_power() {
    static WAITS: AtomicBool = AtomicBool::new(false);
    if settle_power(false) && !WAITS.swap(true, Ordering::Relaxed) {
        std::thread::spawn(|| {
            std::thread::sleep(HIDDEN_FOR);
            WAITS.store(false, Ordering::Relaxed);
            settle_power(true);
        });
    }
}

/// Returns whether the page should take less power and does not yet. Only `may_slow` changes that.
fn settle_power(may_slow: bool) -> bool {
    static SAVES: Mutex<bool> = Mutex::new(false);
    let is_heard = |player: Arc<Shared>| {
        let state = player.state.lock().unwrap();
        state.runs() && !state.resting && state.gain() > 0.0
    };
    let mut saves = SAVES.lock().unwrap();
    let hidden = aegis_pieces::quiet::is_hidden();
    let wanted = hidden && {
        let players = PLAYERS.lock().unwrap();
        let players: Vec<_> = players.iter().filter_map(Weak::upgrade).collect();
        !players.into_iter().any(is_heard)
    };
    if wanted == *saves {
        return false;
    }
    if wanted && !may_slow {
        return true;
    }
    *saves = wanted;
    crate::system::less_power(wanted);
    false
}

fn mix(frames: usize, delay: f64) -> Option<Vec<Frame>> {
    let mut out = vec![SILENCE; frames];
    let players: Vec<_> = PLAYERS
        .lock()
        .unwrap()
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    let mut any = false;
    for player in players {
        any |= player.state.lock().unwrap().mix(&mut out, delay);
    }
    any.then_some(out)
}

/// The page's side of `speaker::serve`.
fn speak(mut asks: impl Read, mut sound: impl Write) -> io::Result<()> {
    hurry();
    let mut limiter = Limiter::new();
    let is_heard = |player: &Weak<Shared>| {
        player.upgrade().is_some_and(|player| {
            let state = player.state.lock().unwrap();
            state.runs() && state.is_heard()
        })
    };
    loop {
        let mut players = PLAYERS.lock().unwrap();
        while !players.iter().any(is_heard) {
            players = WAKE.wait(players).unwrap();
        }
        drop(players);
        sound.write_all(&[1])?;
        let mut quiet = 0;
        loop {
            let mut ask = [[0; 4]; 3];
            asks.read_exact(ask.as_flattened_mut())?;
            let [frames, waiting, channels] = ask.map(u32::from_le_bytes);
            let mixed = mix(frames as usize, f64::from(waiting) / f64::from(RATE));
            // Short pauses do not close the speakers.
            quiet = if mixed.is_some() { 0 } else { quiet + frames };
            if quiet > RATE {
                sound.write_all(&[0])?;
                break;
            }
            let mut samples = Vec::new();
            for frame in mixed.unwrap_or_else(|| vec![SILENCE; frames as usize]) {
                fold(&frame, channels as usize, &mut samples);
            }
            limiter.apply(&mut samples, channels.max(1) as usize);
            let mut answer = vec![1];
            answer.extend(samples.into_iter().flat_map(f32::to_le_bytes));
            sound.write_all(&answer)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};

    use super::*;

    /// Made for this test: three seconds of a tone of 440 Hz, first red, then blue.
    const CLIP: &[u8] = include_bytes!("../tests/media/clip.mp4");

    #[derive(Clone, Default)]
    struct Screen(Arc<Mutex<Vec<Vec<u8>>>>);

    impl MallocSizeOf for Screen {
        fn size_of(&self, _: &mut MallocSizeOfOps) -> usize {
            0
        }
    }

    impl VideoFrameRenderer for Screen {
        fn render(&mut self, frame: VideoFrame) {
            assert!(matches!(
                (frame.get_width(), frame.get_height()),
                (64, 64) | (320, 240)
            ));
            let data = frame.get_data();
            let size = (frame.get_width() as u32, frame.get_height() as u32);
            let pixels = in_colors(&data, size.0, size.1);
            let pixels = pixels.unwrap_or_else(|| data.to_vec());
            self.0.lock().unwrap().push(pixels[..4].to_vec());
        }
    }

    fn events() -> (GenericCallback<PlayerEvent>, Receiver<PlayerEvent>) {
        let (sender, events) = channel();
        let callback = GenericCallback::new(move |event| {
            let _ = sender.send(event.unwrap());
        });
        (callback.unwrap(), events)
    }

    fn wait<T>(events: &Receiver<PlayerEvent>, find: impl Fn(PlayerEvent) -> Option<T>) -> T {
        loop {
            let event = events.recv_timeout(Duration::from_secs(20)).unwrap();
            if let Some(found) = find(event) {
                return found;
            }
        }
    }

    #[test]
    fn a_film_plays_from_start_to_end() {
        let (callback, events) = events();
        let screen = Screen::default();
        let renderer = Arc::new(Mutex::new(screen.clone()));
        let player = FilePlayer::new(ClientContextId::build(1, 1), callback, Some(renderer));
        player.set_input_size(CLIP.len() as u64).unwrap();
        player.set_seekable(true).unwrap();
        for chunk in CLIP.chunks(1000) {
            player.push_data(chunk.to_vec()).unwrap();
        }
        player.end_of_stream().unwrap();
        let about = wait(&events, |event| match event {
            PlayerEvent::MetadataUpdated(about) => Some(about),
            _ => None,
        });
        assert_eq!((about.width, about.height), (64, 64));
        assert_eq!((about.video_tracks.len(), about.audio_tracks.len()), (1, 1));
        let duration = about.duration.unwrap().as_secs_f64();
        assert!((2.9..3.2).contains(&duration), "{duration}");
        wait(&events, |event| {
            matches!(event, PlayerEvent::StateChanged(PlaybackState::Paused)).then_some(())
        });
        // The first picture is there before it plays, and stays until then.
        assert_eq!(screen.0.lock().unwrap().len(), 1);

        // Takes the sound as the speakers would, only faster.
        player.play().unwrap();
        let mut heard = Vec::new();
        let mut ended = false;
        let started = Instant::now();
        while !ended {
            assert!(started.elapsed() < Duration::from_secs(30));
            let mut out = [SILENCE; 480];
            let taken = {
                let mut state = player.state();
                let before = state.sound_at;
                state.mix(&mut out, 0.0);
                (state.sound_at - before) * f64::from(RATE)
            };
            heard.extend(
                out.iter()
                    .take(taken.round() as usize)
                    .map(|frame| frame[0]),
            );
            std::thread::sleep(Duration::from_millis(3));
            ended = events
                .try_iter()
                .any(|event| matches!(event, PlayerEvent::EndOfStream));
        }
        let peak = heard.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!((0.2..0.3).contains(&peak), "{peak}");
        let waves = heard.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0);
        let tone = waves.count() as f64 / (heard.len() as f64 / f64::from(RATE));
        assert!((425.0..445.0).contains(&tone), "{tone} Hz");
        let shown = screen.0.lock().unwrap().clone();
        assert!(shown.len() >= 20, "{} pictures", shown.len());
        let is_red = |pixel: &[u8]| pixel[2] > 200 && pixel[0] < 60 && pixel[3] == 255;
        let is_blue = |pixel: &[u8]| pixel[0] > 200 && pixel[2] < 60 && pixel[3] == 255;
        assert!(is_red(&shown[0]), "{:?}", shown[0]);
        assert!(is_blue(shown.last().unwrap()), "{:?}", shown.last());

        // Back to a place in the red half.
        player.seek(0.5).unwrap();
        let at = wait(&events, |event| match event {
            PlayerEvent::SeekDone(at) => Some(at),
            _ => None,
        });
        assert_eq!(at, 0.5);
        assert!(is_red(screen.0.lock().unwrap().last().unwrap()));

        // The very end, where there is no picture.
        player.seek(duration).unwrap();
        wait(&events, |event| {
            matches!(event, PlayerEvent::EndOfStream).then_some(())
        });
    }

    /// Four seconds each. The top of the picture is brighter in each second: 40, 55, 70, 85.
    const PICTURES: &[u8] = include_bytes!("../tests/media/pieces-h264.mp4");
    const PICTURES_VP9: &[u8] = include_bytes!("../tests/media/pieces-vp9.webm");
    const PICTURES_AV1: &[u8] = include_bytes!("../tests/media/pieces-av1.mp4");
    const TONE: &[u8] = include_bytes!("../tests/media/pieces-aac.mp4");

    /// The start of a film, and its pieces of about one second each.
    fn cut(data: &[u8]) -> Vec<&[u8]> {
        let is_piece = |n: &usize| &data[*n..n + 4] == b"moof";
        let places = (4..data.len() - 4).filter(is_piece).map(|n| n - 4);
        let places: Vec<usize> = [0].into_iter().chain(places).chain([data.len()]).collect();
        places.windows(2).map(|w| &data[w[0]..w[1]]).collect()
    }

    fn as_it_is() -> aegis_pieces::Placing {
        aegis_pieces::Placing {
            offset: 0,
            window: 0..i64::MAX,
            in_a_row: false,
        }
    }

    /// Which second of the test film a picture is from.
    fn second_of(pixel: &[u8]) -> usize {
        let light = |second: i32| ((40 + 15 * second - 16) * 255 / 219) as u8;
        (0..4)
            .find(|n| pixel[..3].iter().all(|p| p.abs_diff(light(*n as i32)) < 8))
            .unwrap_or_else(|| panic!("{pixel:?}"))
    }

    #[test]
    fn a_film_in_pieces_plays_waits_and_jumps() {
        let (callback, events) = events();
        let screen = Screen::default();
        let renderer = Arc::new(Mutex::new(screen.clone()));
        let player = FilePlayer::new(ClientContextId::build(1, 1), callback, Some(renderer));
        let id = MediaStreamId::new();
        assert!(
            player.set_stream(&id, true).is_err(),
            "nobody brings this one"
        );
        let film = Film::new(id.id().as_u128());
        player.set_stream(&id, true).unwrap();
        let (picture, sound) = (
            film.add_buffer(aegis_pieces::Container::Mp4),
            film.add_buffer(aegis_pieces::Container::Mp4),
        );
        let (pictures, tones) = (cut(PICTURES), cut(TONE));
        let bring = |buffer, data: &[u8]| film.add(buffer, data, &mut as_it_is()).unwrap();
        for part in &pictures[..3] {
            bring(picture, part);
        }
        for part in &tones[..3] {
            bring(sound, part);
        }
        let about = wait(&events, |event| match event {
            PlayerEvent::MetadataUpdated(about) => Some(about),
            _ => None,
        });
        assert_eq!((about.width, about.height), (320, 240));
        assert_eq!((about.video_tracks.len(), about.audio_tracks.len()), (1, 1));
        let paused =
            |event| matches!(event, PlayerEvent::StateChanged(PlaybackState::Paused)).then_some(());
        wait(&events, paused);
        player.play().unwrap();

        // The speakers, but faster, until the film stops by itself.
        let listen = |until: &dyn Fn(PlayerEvent) -> bool| {
            let (mut heard, started) = (Vec::new(), Instant::now());
            loop {
                assert!(started.elapsed() < Duration::from_secs(20));
                let mut out = [SILENCE; 480];
                let before = player.state().sound_at;
                player.state().mix(&mut out, 0.0);
                let taken = (player.state().sound_at - before) * f64::from(RATE);
                heard.extend(
                    out.iter()
                        .take(taken.round().max(0.0) as usize)
                        .map(|f| f[0]),
                );
                std::thread::sleep(Duration::from_millis(3));
                if events.try_iter().any(until) {
                    return heard;
                }
            }
        };
        let mut heard =
            listen(&|e| matches!(e, PlayerEvent::StateChanged(PlaybackState::Buffering)));
        let at = player.state().base;
        assert!((1.6..2.1).contains(&at), "it stopped at {at}");
        let seconds = |from: usize| -> Vec<usize> {
            let shown = screen.0.lock().unwrap();
            let mut all: Vec<_> = shown[from..].iter().map(|p| second_of(p)).collect();
            all.dedup();
            all
        };
        assert_eq!(seconds(0), [0, 1]);
        assert!(
            events.recv_timeout(Duration::from_millis(100)).is_err(),
            "it must wait"
        );

        // The rest comes, and it goes on by itself up to the end.
        for part in &pictures[3..] {
            bring(picture, part);
        }
        for part in &tones[3..] {
            bring(sound, part);
        }
        film.set_ended(true);
        heard.extend(listen(&|e| matches!(e, PlayerEvent::EndOfStream)));
        assert_eq!(seconds(0), [0, 1, 2, 3]);
        assert!(
            (3.8..4.2).contains(&(heard.len() as f64 / f64::from(RATE))),
            "{}",
            heard.len()
        );
        let waves = heard
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        assert!((425..450).contains(&(waves / 4)), "{waves} waves");

        // Back, and to a place that is not there yet.
        let shown = screen.0.lock().unwrap().len();
        player.pause().unwrap();
        player.seek(1.5).unwrap();
        let sought = |event| match event {
            PlayerEvent::SeekDone(at) => Some(at),
            _ => None,
        };
        assert_eq!(wait(&events, sought), 1.5);
        assert_eq!(seconds(shown), [1]);
        film.remove(picture, 0..i64::MAX);
        film.set_ended(false);
        player.seek(2.5).unwrap();
        assert!(events.recv_timeout(Duration::from_millis(200)).is_err());
        bring(picture, pictures[3]);
        assert_eq!(wait(&events, sought), 2.5);
        assert_eq!(second_of(screen.0.lock().unwrap().last().unwrap()), 2);
        player.stop().unwrap();
    }

    #[test]
    fn another_quality_shows_no_picture_twice() {
        let (callback, events) = events();
        let screen = Screen::default();
        let renderer = Arc::new(Mutex::new(screen.clone()));
        let player = FilePlayer::new(ClientContextId::build(1, 1), callback, Some(renderer));
        let id = MediaStreamId::new();
        let film = Film::new(id.id().as_u128());
        player.set_stream(&id, true).unwrap();
        let picture = film.add_buffer(aegis_pieces::Container::Mp4);
        film.add(picture, PICTURES, &mut as_it_is()).unwrap();
        film.set_ended(true);
        player.play().unwrap();
        wait(&events, |event| {
            matches!(event, PlayerEvent::PositionChanged(at) if at > 1.4).then_some(())
        });
        // The second that is being shown and all later ones come once more, with a new start.
        let parts = cut(PICTURES);
        let again = [parts[0], parts[2], parts[3], parts[4]].concat();
        film.add(picture, &again, &mut as_it_is()).unwrap();
        film.set_ended(true);
        wait(&events, |event| {
            matches!(event, PlayerEvent::EndOfStream).then_some(())
        });
        let seen = film.seen();
        assert!(seen.shown + seen.dropped <= 120, "{seen:?}");
        let shown = screen.0.lock().unwrap().clone();
        let mut seconds: Vec<_> = shown.iter().map(|pixel| second_of(pixel)).collect();
        seconds.dedup();
        assert_eq!(seconds, [0, 1, 2, 3]);

        // The user may go back.
        player.seek(0.5).unwrap();
        wait(&events, |event| {
            matches!(event, PlayerEvent::SeekDone(_)).then_some(())
        });
        assert_eq!(second_of(screen.0.lock().unwrap().last().unwrap()), 0);
        player.stop().unwrap();
    }

    #[test]
    fn large_pictures_wait_in_smaller_numbers() {
        let waiting = |(width, height), rate: f64, runs| {
            let mut waiting = VecDeque::new();
            while wants_picture(&waiting, runs) {
                let pixels = Pixels(Arc::default(), Spare::default());
                let frame = VideoFrame::new(width, height, Arc::new(pixels)).unwrap();
                waiting.push_back((waiting.len() as f64 / rate, frame));
            }
            waiting.len()
        };
        assert_eq!(waiting((640, 360), 60.0, true), 8);
        assert_eq!(waiting((1920, 1080), 60.0, true), 8);
        assert_eq!(waiting((1920, 1080), 24.0, true), 8);
        assert_eq!(waiting((2560, 1440), 60.0, true), 4);
        assert_eq!(waiting((3840, 2160), 60.0, true), 3);
        assert_eq!(waiting((640, 360), 5.0, true), 3, "enough seconds");
        assert_eq!(waiting((640, 360), 60.0, false), 3, "it stands still");
    }

    /// Waits until the player has given back its decoder.
    fn wait_for_rest(player: &FilePlayer) {
        let started = Instant::now();
        while !player.state().resting {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "it never rests"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_film_that_stands_still_gives_back_its_decoder() {
        // Twice: from a server that can send parts of a file, and from one that cannot.
        for parts in [true, false] {
            let (callback, events) = events();
            let screen = Screen::default();
            let renderer = Arc::new(Mutex::new(screen.clone()));
            let player = FilePlayer::new(ClientContextId::build(1, 1), callback, Some(renderer));
            player.set_mute(true).unwrap();
            // As long as a real one, so that something can be forgotten.
            let mut file = CLIP.to_vec();
            file.extend((3u32 << 20).to_be_bytes());
            file.extend(b"free");
            file.resize(CLIP.len() + (3 << 20), 0);
            player.set_input_size(file.len() as u64).unwrap();
            player.set_seekable(parts).unwrap();
            for chunk in file.chunks(100_000) {
                player.push_data(chunk.to_vec()).unwrap();
            }
            player.end_of_stream().unwrap();
            wait(&events, |event| {
                matches!(event, PlayerEvent::StateChanged(PlaybackState::Paused)).then_some(())
            });
            wait_for_rest(&player);
            let kept = || -> usize {
                let bytes = player.shared.download.bytes.lock().unwrap();
                bytes.chunks.values().map(Vec::len).sum()
            };
            assert_eq!(kept() < 2 << 20, parts, "{} bytes", kept());
            assert_eq!(screen.0.lock().unwrap().len(), 1, "the picture stays");

            // It goes on where it was, up to a pause in the middle.
            player.play().unwrap();
            let middle = wait(&events, |event| match event {
                PlayerEvent::PositionChanged(at) if at > 1.0 => Some(at),
                _ => None,
            });
            assert!(middle < 1.5, "{middle}");
            player.pause().unwrap();
            let at = player.state().base;
            wait_for_rest(&player);
            assert_eq!(player.state().base, at);
            // Changes that are no reason to wake up.
            player.set_volume(0.5).unwrap();
            std::thread::sleep(Duration::from_millis(50));
            assert!(player.state().resting);
            while events.try_recv().is_ok() {}
            player.play().unwrap();
            let next = wait(&events, |event| match event {
                PlayerEvent::PositionChanged(at) => Some(at),
                PlayerEvent::SeekDone(_) => panic!("the page did not ask for a jump"),
                _ => None,
            });
            assert!((at - 0.01..at + 0.5).contains(&next), "{at}, then {next}");
            wait(&events, |e| {
                matches!(e, PlayerEvent::EndOfStream).then_some(())
            });

            // After the end it rests although it was never paused, and only a jump wakes it.
            wait_for_rest(&player);
            player.seek(0.5).unwrap();
            let sought =
                |event| matches!(event, PlayerEvent::SeekDone(at) if at == 0.5).then_some(());
            wait(&events, sought);
            wait_for_rest(&player);
            player.stop().unwrap();
            let started = Instant::now();
            while Arc::strong_count(&player.shared) > 1 {
                assert!(
                    started.elapsed() < Duration::from_secs(5),
                    "its thread stays"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    #[test]
    fn a_film_in_pieces_goes_on_after_a_rest() {
        let (callback, events) = events();
        let screen = Screen::default();
        let renderer = Arc::new(Mutex::new(screen.clone()));
        let player = FilePlayer::new(ClientContextId::build(1, 1), callback, Some(renderer));
        let id = MediaStreamId::new();
        let film = Film::new(id.id().as_u128());
        player.set_stream(&id, true).unwrap();
        let picture = film.add_buffer(aegis_pieces::Container::Mp4);
        for part in cut(PICTURES) {
            film.add(picture, part, &mut as_it_is()).unwrap();
        }
        film.set_ended(true);
        player.seek(1.5).unwrap();
        wait(&events, |event| {
            matches!(event, PlayerEvent::SeekDone(_)).then_some(())
        });
        wait_for_rest(&player);
        let before = screen.0.lock().unwrap().len();
        player.play().unwrap();
        wait(&events, |event| {
            matches!(event, PlayerEvent::EndOfStream).then_some(())
        });
        let shown = screen.0.lock().unwrap();
        let mut seconds: Vec<_> = shown[before..].iter().map(|p| second_of(p)).collect();
        seconds.dedup();
        assert_eq!(seconds, [1, 2, 3]);
    }

    /// Only where Windows has these decoders, which it gets from its store.
    #[test]
    fn films_of_other_kinds_are_decoded() {
        for (name, format, container, data) in [
            (
                "H.264",
                MFVideoFormat_H264,
                aegis_pieces::Container::Mp4,
                PICTURES,
            ),
            (
                "VP9",
                MFVideoFormat_VP90,
                aegis_pieces::Container::WebM,
                PICTURES_VP9,
            ),
            (
                "AV1",
                MFVideoFormat_AV1,
                aegis_pieces::Container::Mp4,
                PICTURES_AV1,
            ),
        ] {
            assert!(windows_can_play());
            if !has_decoder(MFMediaType_Video, format) {
                assert_ne!(name, "H.264");
                println!("{name}: not on this computer");
                continue;
            }
            let film = Film::new(MediaStreamId::new().id().as_u128());
            let buffer = film.add_buffer(container);
            film.add(buffer, data, &mut as_it_is()).unwrap();
            film.set_ended(true);
            let mut pieces = Pieces::new(film.clone(), film.formats().unwrap());
            let mut times = Vec::new();
            let spare = Spare::default();
            while let Got::Sample(sample) = pieces.next(Kind::Picture).unwrap() {
                let time = sample.time();
                let picture = pieces.look().unwrap();
                let (width, height, pixels) = sample
                    .read(|data, place| Ok(pixels_of(data, picture.at(place), false, &spare)))
                    .unwrap()
                    .unwrap();
                assert_eq!((width, height), (320, 240), "{name}");
                assert_eq!(
                    second_of(&pixels),
                    (time + 0.001) as usize,
                    "{name} at {time}"
                );
                times.push(time);
            }
            assert_eq!(times.len(), 120, "{name}");
            assert!(times.windows(2).all(|t| t[0] < t[1]), "{name}");
        }
        // Ten seconds, stored in another order than they are shown.
        let film = Film::new(MediaStreamId::new().id().as_u128());
        let buffer = film.add_buffer(aegis_pieces::Container::Mp4);
        let data = include_bytes!("../tests/media/pieces-order.mp4");
        film.add(buffer, data, &mut as_it_is()).unwrap();
        film.set_ended(true);
        let mut pieces = Pieces::new(film.clone(), film.formats().unwrap());
        let mut times = Vec::new();
        while let Got::Sample(sample) = pieces.next(Kind::Picture).unwrap() {
            let time = sample.time();
            times.push(time);
        }
        assert_eq!(times.len(), 300);
        assert!(times.windows(2).all(|t| t[0] < t[1]), "{times:?}");
    }

    /// A film for six speakers, each with its own tone.
    #[test]
    fn surround_sound_comes_from_the_right_speakers() {
        assert!(windows_can_play());
        let film = Film::new(MediaStreamId::new().id().as_u128());
        let buffer = film.add_buffer(aegis_pieces::Container::Mp4);
        let data = include_bytes!("../tests/media/pieces-surround.mp4");
        film.add(buffer, data, &mut as_it_is()).unwrap();
        film.set_ended(true);
        let mut pieces = Pieces::new(film.clone(), film.formats().unwrap());
        let mut heard = Vec::new();
        while let Got::Sample(sample) = pieces.next(Kind::Sound).unwrap() {
            let (channels, mask) = pieces.channels().unwrap();
            assert_eq!(channels, 6);
            let read = |data: &[u8], _| {
                let samples = data.as_chunks().0.iter().map(|s| f32::from_le_bytes(*s));
                let samples: Vec<f32> = samples.collect();
                let frames = samples.as_chunks::<6>().0.iter();
                heard.extend(frames.map(|frame| spread(frame, mask)));
                Ok(())
            };
            sample.read(read).unwrap();
        }
        // The first and the last moment have the start and the end of the tones.
        let second = &heard[4800..][..RATE as usize / 2];
        let tones: [f64; ALL] = std::array::from_fn(|place| {
            let waves = second
                .windows(2)
                .filter(|w| w[0][place] < 0.0 && w[1][place] >= 0.0);
            waves.count() as f64 * 2.0
        });
        let right = [440.0, 660.0, 880.0, 55.0, 0.0, 0.0, 1320.0, 1540.0];
        for (tone, right) in tones.iter().zip(right) {
            assert!((tone - right).abs() <= 4.0, "{tones:?}");
        }
    }

    /// How long one picture takes. Run it by hand, with a film in pieces:
    /// `AEGIS_FILM=<file> cargo test --release --lib -- measure_a_film --ignored --nocapture`.
    #[test]
    #[ignore = "needs a film"]
    fn measure_a_film() {
        assert!(windows_can_play());
        let spare = Spare::default();
        let path = std::env::var("AEGIS_FILM").unwrap();
        let container = if path.ends_with("webm") {
            aegis_pieces::Container::WebM
        } else {
            aegis_pieces::Container::Mp4
        };
        let film = Film::new(MediaStreamId::new().id().as_u128());
        let buffer = film.add_buffer(container);
        let data = std::fs::read(&path).unwrap();
        film.add(buffer, &data, &mut as_it_is()).unwrap();
        film.set_ended(true);
        let mut pieces = Pieces::new(film.clone(), film.formats().unwrap());
        let (mut decode, mut paint, mut worst) = (Vec::new(), Vec::new(), 0.0f64);
        let mut fetch = Vec::new();
        loop {
            let start = Instant::now();
            let Got::Sample(sample) = pieces.next(Kind::Picture).unwrap() else {
                break;
            };
            let decoded = start.elapsed().as_secs_f64() * 1e3;
            let picture = pieces.look().unwrap();
            let start = Instant::now();
            sample
                .read(|data, place| {
                    let picture = picture.at(place);
                    fetch.push(start.elapsed().as_secs_f64() * 1e3);
                    Ok(pixels_of(
                        data,
                        picture,
                        is_twice_the_screen(picture.width, picture.height),
                        &spare,
                    ))
                })
                .unwrap();
            decode.push(decoded);
            paint.push(start.elapsed().as_secs_f64() * 1e3);
            worst = worst.max(decoded);
        }
        let mean = |all: &[f64]| all.iter().sum::<f64>() / all.len() as f64;
        println!(
            "MEASURED {path}: {} pictures, decoding {:.1} ms (worst {worst:.1}), getting it {:.1} ms, all with colors {:.1} ms",
            decode.len(),
            mean(&decode),
            mean(&fetch),
            mean(&paint)
        );
    }

    #[test]
    fn other_files_are_refused() {
        let (callback, events) = events();
        let player = FilePlayer::new(ClientContextId::build(1, 1), callback, None);
        player.set_seekable(false).unwrap();
        player
            .push_data(b"<html>not a film</html>".to_vec())
            .unwrap();
        player.end_of_stream().unwrap();
        wait(&events, |event| {
            matches!(event, PlayerEvent::Error(_)).then_some(())
        });
        assert_eq!(kind_of(b"\0\0\0\x20ftypisom"), Some("video/mp4"));
        assert_eq!(kind_of(b"\xff\xfb\x90\x64"), Some("audio/mpeg"));
        assert_eq!(kind_of(b"\xff\xf1\x50\x80"), Some("audio/aac"));
        // A playlist, which could name other addresses, and Windows Media.
        assert_eq!(kind_of(b"#EXTM3U\n"), None);
        assert_eq!(kind_of(b"\x30\x26\xb2\x75\x8e\x66\xcf\x11"), None);
        assert_eq!(kind_of(b""), None);
    }

    #[test]
    fn a_download_continues_where_the_decoder_reads() {
        let file: Arc<Vec<u8>> = Arc::new((0..6 << 20).map(|n: u32| (n / 7) as u8).collect());
        let (callback, events) = events();
        let download = Arc::new(Download {
            bytes: Mutex::default(),
            changed: Condvar::new(),
            events: callback,
        });
        download.change(|bytes| bytes.length = Some(file.len() as u64));
        let (page, data) = (download.clone(), file.clone());
        let (sender, asked) = channel();
        std::thread::spawn(move || {
            while let Ok(PlayerEvent::SeekData(at, lock)) = events.recv() {
                lock.unlock(true);
                sender.send(at).unwrap();
                page.add(data[at as usize..][..1 << 20].to_vec());
            }
        });
        let read = |at: usize, size: usize| {
            let mut out = vec![0; size];
            let n = download.read(at as u64, &mut out).unwrap();
            assert_eq!(out[..n], file[at..at + n]);
            n
        };
        download.add(file[..1 << 20].to_vec());
        assert_eq!(read(10, 100), 100);
        // The index at the end of a film, then back to its start, which is still there.
        assert_eq!(read(5 << 20, 1 << 20), 1 << 20);
        assert_eq!(read((6 << 20) - 5, 100), 5);
        assert_eq!(read(500, 1000), 1000);
        // Far away again.
        assert_eq!(read(3 << 20, 10), 10);
        assert_eq!(asked.try_iter().collect::<Vec<_>>(), [5 << 20, 3 << 20]);
        // Enough for now.
        assert!(!download.add(vec![0; AHEAD as usize + 1]));
        download.change(|bytes| bytes.closed = true);
        assert!(download.read(0, &mut [0; 10]).is_none());
    }

    #[test]
    fn sites_hear_only_what_is_true() {
        let decoder = |_, format| format == MFVideoFormat_H264 || format == MFAudioFormat_AAC;
        let ask = |kind| can_play(kind, decoder);
        assert_eq!(
            ask("video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\""),
            SupportsMediaType::Probably
        );
        assert_eq!(ask("Video/MP4"), SupportsMediaType::Maybe);
        assert_eq!(ask("audio/wav; codecs=1"), SupportsMediaType::Probably);
        for no in [
            "video/mp4; codecs=\"avc1.42E01E, ec-3\"",
            "video/mp4; codecs=hvc1",
            "video/webm",
            "application/vnd.apple.mpegurl",
            "",
        ] {
            assert_eq!(ask(no), SupportsMediaType::No, "{no}");
        }
    }

    #[test]
    fn pictures_are_cut_and_turned() {
        // Three gray columns and two rows, of which the last column is not shown.
        let data = [1, 2, 9, 0, 3, 4, 9, 0, 128, 128, 128, 128];
        let picture = Picture {
            stride: 4,
            rows: 2,
            left: 0,
            top: 0,
            width: 2,
            height: 2,
            turn: 0,
            colors: Colors::new(None, Some(1), 2),
        };
        let shown = |turn| {
            let (_, _, pixels) =
                pixels_of(&data, Picture { turn, ..picture }, false, &Spare::default()).unwrap();
            assert!(pixels.iter().skip(3).step_by(4).all(|alpha| *alpha == 255));
            pixels.iter().step_by(4).copied().collect::<Vec<_>>()
        };
        assert_eq!(shown(0), [1, 2, 3, 4]);
        assert_eq!(shown(90), [3, 1, 4, 2]);
        assert_eq!(shown(180), [4, 3, 2, 1]);
        assert_eq!(shown(270), [2, 4, 1, 3]);
        let wide = Picture {
            width: 3,
            height: 1,
            top: 1,
            ..picture
        };
        let (width, height, pixels) = pixels_of(
            &data,
            Picture { turn: 90, ..wide },
            false,
            &Spare::default(),
        )
        .unwrap();
        assert_eq!((width, height), (1, 3));
        assert_eq!([pixels[0], pixels[4], pixels[8]], [3, 4, 9]);
        // Half the size: four pixels become one, and a color that two of them share stays.
        let data = [10, 20, 0, 0, 30, 41, 0, 200, 128, 128, 128, 255];
        let (width, height, pixels) = pixels_of(
            &data,
            Picture {
                width: 4,
                ..picture
            },
            true,
            &Spare::default(),
        )
        .unwrap();
        assert_eq!((width, height, pixels.len()), (2, 1, 8));
        assert_eq!(pixels[..4], [25, 25, 25, 255]);
        assert!(pixels[6] > 200 && pixels[4] == 50, "{pixels:?}");
        assert!(!is_twice_the_screen(64, 64) && is_twice_the_screen(100_000, 100_000));
        // Sizes that do not fit the data.
        for (width, height, stride) in [(2, 3, 4), (5, 2, 4), (2, 2, 6), (2, 2, u32::MAX)] {
            let wrong = Picture {
                width,
                height,
                stride,
                ..picture
            };
            assert!(pixels_of(&data, wrong, false, &Spare::default()).is_none());
        }
    }

    /// The way for newer processors gives the same as the plain one, for even and odd widths.
    #[test]
    fn both_ways_to_color_agree() {
        if !is_x86_feature_detected!("avx2") {
            return println!("this processor has only one");
        }
        let bytes: Vec<u8> = (0..4096u32)
            .map(|n| (((n * n) >> 5) ^ (n * 7)) as u8)
            .collect();
        let (rows, tints) = bytes.split_at(2048);
        for (wide, half) in [
            (1, false),
            (2, false),
            (333, false),
            (640, false),
            (320, true),
        ] {
            let from = if half { wide * 2 } else { wide };
            let row = |out| Row {
                out,
                lights: &rows[..from],
                below: half.then(|| &rows[1000..][..from]),
                tints: &tints.as_chunks().0[..from.div_ceil(2)],
            };
            let (mut plain, mut fast) = (vec![[0; 4]; wide], vec![[1; 4]; wide]);
            let colors = Colors::new(None, None, 1080);
            row(&mut plain).paint(colors);
            // SAFETY: the processor was asked.
            unsafe { row(&mut fast).paint_wide(colors) };
            assert!(plain == fast && plain[wide - 1][3] == 255, "{wide} {half}");
        }
    }

    #[test]
    fn memory_of_pictures_is_used_again() {
        let spare = Spare::default();
        let pixels = Pixels(Arc::new(spare.take(64)), spare.clone());
        let shown = pixels.to_vec();
        drop(pixels);
        assert_eq!(spare.0.lock().unwrap().len(), 0, "somebody still has it");
        drop(shown);
        for _ in 0..5 {
            let two = [spare.take(64), spare.take(64), spare.take(64)];
            drop(two.map(|one| Pixels(Arc::new(one), spare.clone())));
            assert_eq!(spare.0.lock().unwrap().len(), MOST_SPARE);
        }
        assert_eq!(spare.take(32).len(), 32);
        assert_eq!(spare.0.lock().unwrap().len(), 0, "of another size");
    }

    #[test]
    fn pictures_have_the_right_colors() {
        // Full red, and white, as the standards for small, large and full-range films write them.
        for (matrix, range, height, red, white) in [
            (None, None, 480, [81, 90, 240], 235),
            (Some(2), Some(2), 1080, [81, 90, 240], 235),
            (None, None, 1080, [63, 102, 240], 235),
            (Some(1), None, 480, [63, 102, 240], 235),
            (Some(2), Some(1), 480, [76, 85, 255], 255),
        ] {
            let picture = Picture {
                stride: 4,
                rows: 2,
                left: 0,
                top: 0,
                width: 4,
                height: 2,
                turn: 0,
                colors: Colors::new(matrix, range, height),
            };
            let [y, u, v] = red;
            let data = [y, y, white, white, y, y, white, white, u, v, 128, 128];
            let (_, _, pixels) = pixels_of(&data, picture, false, &Spare::default()).unwrap();
            for (at, wanted) in [(0, [0, 0, 255]), (8, [255; 3])] {
                for (is, wanted) in pixels[at..at + 3].iter().zip(wanted) {
                    assert!(is.abs_diff(wanted) <= 2, "{matrix:?} {range:?}: {pixels:?}");
                }
            }
        }
    }
}
