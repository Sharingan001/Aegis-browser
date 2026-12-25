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
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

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
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, ISequentialStream_Impl, IStream,
    IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC, STGTY_STREAM, STREAM_SEEK, STREAM_SEEK_CUR,
    STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::core::{Error, GUID, HRESULT, HSTRING, Interface, Ref, Result, implement, w};

use crate::speaker::{FRAME, RATE};

/// How much of a file is kept in memory, before and behind the place that is being read.
const AHEAD: u64 = 32 << 20;
const BEHIND: u64 = 8 << 20;
/// It takes less time to wait for a download to get this far than to start another one.
const NEAR: u64 = 1 << 20;
const SOUND: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const PICTURE: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// Makes the engine of this page process use the player below. `asks` and `sound` lead to
/// `speaker::serve`. Call it before the engine starts: it keeps the first player it gets.
pub fn install(asks: fs::File, sound: fs::File) {
    std::thread::spawn(move || speak(asks, sound));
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
        .or_insert_with(|| {
            let category = if kind == MFMediaType_Video {
                MFT_CATEGORY_VIDEO_DECODER
            } else {
                MFT_CATEGORY_AUDIO_DECODER
            };
            let input = MFT_REGISTER_TYPE_INFO {
                guidMajorType: kind,
                guidSubtype: format,
            };
            let (mut found, mut count) = (std::ptr::null_mut(), 0);
            // SAFETY: the list of `count` objects belongs to the caller, who frees both.
            unsafe {
                let flags = MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER;
                if MFTEnumEx(category, flags, Some(&input), None, &mut found, &mut count).is_err() {
                    return false;
                }
                for n in 0..count as usize {
                    drop(found.add(n).read());
                }
                CoTaskMemFree(Some(found.cast()));
            }
            count > 0
        })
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
            bytes.idle = bytes.next > bytes.reading + AHEAD;
            !bytes.idle
        })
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

struct Source {
    reader: IMFSourceReader,
    sound: bool,
    picture: Option<Picture>,
    duration: Option<f64>,
}

/// Where the picture is in what the decoder gives.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Picture {
    /// Bytes from one row to the next.
    stride: u32,
    rows: u32,
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    /// Phones store upright films lying down. A quarter turn is 90.
    turn: u32,
    colors: Colors,
}

/// How to get red, green and blue from brightness and two color differences, times 65536.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Colors {
    black: i32,
    light: i32,
    red: i32,
    green: [i32; 2],
    blue: i32,
}

impl Colors {
    #[expect(non_upper_case_globals)]
    fn new(matrix: Option<u32>, range: Option<u32>, height: u32) -> Self {
        let (red, blue) = match matrix.map(|matrix| MFVideoTransferMatrix(matrix as i32)) {
            Some(MFVideoTransferMatrix_BT709) => (0.2126, 0.0722),
            Some(MFVideoTransferMatrix_BT601) => (0.299, 0.114),
            Some(MFVideoTransferMatrix_BT2020_10 | MFVideoTransferMatrix_BT2020_12) => {
                (0.2627, 0.0593)
            }
            // What films mean that do not say it.
            _ if height >= 720 => (0.2126, 0.0722),
            _ => (0.299, 0.114),
        };
        let full = range == Some(MFNominalRange_0_255.0 as u32);
        let (black, light, color) = if full {
            (0, 1.0, 1.0)
        } else {
            (16, 255.0 / 219.0, 255.0 / 224.0)
        };
        let green: f64 = 1.0 - red - blue;
        let whole = |number: f64| (number * 65536.0).round() as i32;
        Self {
            black,
            light: whole(light),
            red: whole(2.0 * (1.0 - red) * color),
            green: [
                whole(2.0 * (1.0 - blue) * blue / green * color),
                whole(2.0 * (1.0 - red) * red / green * color),
            ],
            blue: whole(2.0 * (1.0 - blue) * color),
        }
    }
}

impl Source {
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
            samples.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            samples.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
            let sound = reader.SetCurrentMediaType(SOUND, None, &samples).is_ok()
                && reader.SetStreamSelection(SOUND, true).is_ok();

            let pixels = MFCreateMediaType()?;
            pixels.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            // Windows can also give red, green and blue, but takes five times as long for it.
            pixels.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            let shown = reader.SetCurrentMediaType(PICTURE, None, &pixels).is_ok()
                && reader.SetStreamSelection(PICTURE, true).is_ok();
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
        // SAFETY: plain questions. The size of `area` is passed with it.
        unsafe {
            let format = self.reader.GetCurrentMediaType(PICTURE)?;
            let size = format.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (width, height) = ((size >> 32) as u32, size as u32);
            let mut area = MFVideoArea::default();
            let shown = format
                .GetBlob(
                    &MF_MT_MINIMUM_DISPLAY_APERTURE,
                    std::slice::from_raw_parts_mut(
                        (&raw mut area).cast(),
                        size_of::<MFVideoArea>(),
                    ),
                    None,
                )
                .is_ok();
            let native = self.reader.GetNativeMediaType(PICTURE, 0)?;
            let number = |key| {
                format
                    .GetUINT32(key)
                    .or_else(|_| native.GetUINT32(key))
                    .ok()
            };
            let whole = Picture {
                stride: format.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(width),
                rows: height,
                left: 0,
                top: 0,
                width,
                height,
                turn: number(&MF_MT_VIDEO_ROTATION).unwrap_or(0) % 360,
                colors: Colors::new(
                    number(&MF_MT_YUV_MATRIX),
                    number(&MF_MT_VIDEO_NOMINAL_RANGE),
                    height,
                ),
            };
            if !shown {
                return Ok(whole);
            }
            Ok(Picture {
                left: area.OffsetX.value.max(0) as u32,
                top: area.OffsetY.value.max(0) as u32,
                width: area.Area.cx.max(0) as u32,
                height: area.Area.cy.max(0) as u32,
                ..whole
            })
        }
    }

    /// The next piece of one stream with its time, or nothing at the end.
    fn next(&mut self, stream: u32) -> Result<Option<(f64, IMFSample)>> {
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
                return Ok(Some((time as f64 / 1e7, sample)));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
        }
    }

    fn go_to(&self, time: f64) -> Result<()> {
        let time = ((time * 1e7) as i64).into();
        // SAFETY: both values live longer than the call. The first means "in time units".
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &time) }
    }
}

fn with_data<T>(sample: &IMFSample, read: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
    // SAFETY: the bytes stay where they are until `Unlock`, and `read` cannot keep them.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut data, mut size) = (std::ptr::null_mut(), 0);
        buffer.Lock(&mut data, None, Some(&mut size))?;
        let result = read(std::slice::from_raw_parts(data, size as usize));
        buffer.Unlock()?;
        result
    }
}

fn samples_of(data: &[u8]) -> impl Iterator<Item = [f32; 2]> {
    data.as_chunks::<FRAME>().0.iter().map(|pair| {
        let [a, b, c, d, e, f, g, h] = *pair;
        [
            f32::from_le_bytes([a, b, c, d]),
            f32::from_le_bytes([e, f, g, h]),
        ]
    })
}

/// Cuts out the visible part of an NV12 picture, turns it upright and gives it its colors.
/// Returns its size too.
fn pixels_of(data: &[u8], picture: Picture) -> Option<(u32, u32, Vec<u8>)> {
    let Picture { width, height, .. } = picture;
    let [stride, rows, top, wide, high] =
        [picture.stride, picture.rows, picture.top, width, height].map(|n| n as usize);
    // Two pixels share their color.
    let left = picture.left as usize & !1;
    let (lights, tints) = data.split_at_checked(stride.checked_mul(rows)?)?;
    if left + wide > stride || top + high > rows {
        return None;
    }
    let colors = picture.colors;
    let mut out = vec![0; wide * high * 4];
    for (y, out) in out.chunks_exact_mut((wide * 4).max(1)).enumerate() {
        let lights = &lights[(top + y) * stride + left..][..wide];
        let tints = tints.get((top + y) / 2 * stride + left..)?;
        let tints = tints.get(..wide.next_multiple_of(2))?.as_chunks::<2>().0;
        for ((out, lights), tint) in out.chunks_mut(8).zip(lights.chunks(2)).zip(tints) {
            let [u, v] = tint.map(|tint| i32::from(tint) - 128);
            let add = [
                u * colors.blue,
                -u * colors.green[0] - v * colors.green[1],
                v * colors.red,
            ];
            for (out, light) in out.as_chunks_mut::<4>().0.iter_mut().zip(lights) {
                let light = (i32::from(*light) - colors.black) * colors.light + 32768;
                let [b, g, r] = add.map(|add| ((light + add) >> 16).clamp(0, 255) as u8);
                *out = [b, g, r, 255];
            }
        }
    }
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
    Some((width, height, turned.collect()))
}

struct Pixels(Arc<Vec<u8>>);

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
    sound: VecDeque<[f32; 2]>,
    /// The time of the first sample in `sound`, and how much of that one is over.
    sound_at: f64,
    step: f64,
    /// The decoder has no more. Also true for files without sound.
    sound_ended: bool,
    /// Seconds until a sample that was just taken can be heard.
    delay: f64,
    /// Where the clock was when it last changed its pace.
    base: f64,
    since: Instant,
    duration: Option<f64>,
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
            (self.sound_at - self.delay * self.rate).max(self.base)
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
    fn mix(&mut self, out: &mut [[f32; 2]], delay: f64) -> bool {
        if !self.runs() || !self.is_heard() {
            return false;
        }
        self.delay = delay;
        let gain = self.gain();
        for frame in out {
            let Some(&now) = self.sound.front() else {
                break;
            };
            let next = self.sound.get(1).copied().unwrap_or(now);
            // shortcut: another speed changes the pitch, a time stretcher would keep it.
            for (out, (now, next)) in frame.iter_mut().zip(now.into_iter().zip(next)) {
                *out += (now + (next - now) * self.step as f32) * gain;
            }
            self.step += self.rate;
            let whole = (self.step as usize).min(self.sound.len());
            self.step -= whole as f64;
            self.sound.drain(..whole);
            self.sound_at += whole as f64 / f64::from(RATE);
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
        if let Err(e) = result
            && !self.state.lock().unwrap().stopped
        {
            self.tell(PlayerEvent::Error(e.to_string()));
        }
    }

    fn play_file(self: &Arc<Self>) -> Result<()> {
        let mut source = Source::open(self)?;
        let (width, height) = match source.picture {
            Some(p) if p.turn % 180 == 90 => (p.height, p.width),
            Some(p) => (p.width, p.height),
            None => (0, 0),
        };
        {
            let mut state = self.state.lock().unwrap();
            state.sound_ended = !source.sound;
            state.duration = source.duration;
        }
        self.tell(PlayerEvent::MetadataUpdated(Metadata {
            duration: source.duration.map(Duration::from_secs_f64),
            width,
            height,
            format: String::new(),
            is_seekable: source.duration.is_some(),
            video_tracks: source.picture.iter().map(|_| "video".into()).collect(),
            audio_tracks: source.sound.then(|| "audio".into()).into_iter().collect(),
            is_live: source.duration.is_none(),
            title: None,
        }));

        let mut frames: VecDeque<(f64, VideoFrame)> = VecDeque::new();
        let mut frames_ended = source.picture.is_none();
        // Where to start showing. After a jump the decoder begins a little earlier.
        let mut target = 0.0;
        let mut seeking = false;
        let mut announced = false;
        // The time after the last piece so far, and whether the page knows that it was reached.
        let mut end: f64 = 0.0;
        let mut over = false;
        let mut told = Instant::now();
        loop {
            let mut state = self.state.lock().unwrap();
            if state.stopped {
                return Ok(());
            }
            if let Some(time) = state.seek.take() {
                state.ready = false;
                state.sound.clear();
                state.step = 0.0;
                state.sound_ended = !source.sound;
                drop(state);
                frames.clear();
                frames_ended = source.picture.is_none();
                (target, seeking) = (time, true);
                (end, over) = (time, false);
                source.go_to(time)?;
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
                if !announced {
                    announced = true;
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
                continue;
            }
            if runs && told.elapsed() > Duration::from_millis(50) {
                told = Instant::now();
                self.tell(PlayerEvent::PositionChanged(now.min(end)));
            }
            if runs && frames_ended && frames.is_empty() && state.sound_ended && now >= end - 0.01 {
                state.ready = false;
                let duration = state.duration;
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
            let wants_frame = !frames_ended && frames.len() < 3;
            if wants_sound && (!wants_frame || state.sound.len() < RATE as usize / 4) {
                drop(state);
                self.read_sound(&mut source, target, &mut end)?;
            } else if wants_frame {
                drop(state);
                let Some((time, sample)) = source.next(PICTURE)? else {
                    frames_ended = true;
                    continue;
                };
                // SAFETY: a plain question.
                let length = unsafe { sample.GetSampleDuration() }.unwrap_or(0) as f64 / 1e7;
                end = end.max(time + length);
                if time + length <= target && target > 0.0 {
                    continue;
                }
                let Some(picture) = source.picture else {
                    continue;
                };
                let (width, height, pixels) =
                    with_data(&sample, |data| Ok(pixels_of(data, picture)))?
                        .ok_or(Error::from(MF_E_INVALID_STREAM_DATA))?;
                let pixels = Arc::new(Pixels(Arc::new(pixels)));
                if let Some(frame) = VideoFrame::new(width as i32, height as i32, pixels) {
                    frames.push_back((time, frame));
                }
            } else if runs {
                drop(state);
                let next = frames.front().map_or(0.005, |(time, _)| time - now);
                std::thread::sleep(Duration::from_secs_f64(next.clamp(0.001, 0.005)));
            } else {
                drop(self.changed.wait(state).unwrap());
            }
        }
    }

    fn read_sound(&self, source: &mut Source, target: f64, end: &mut f64) -> Result<()> {
        let Some((time, sample)) = source.next(SOUND)? else {
            self.state.lock().unwrap().sound_ended = true;
            return Ok(());
        };
        with_data(&sample, |data| {
            let mut state = self.state.lock().unwrap();
            // Another place is wanted by now.
            if state.seek.is_some() {
                return Ok(());
            }
            if state.sound.is_empty() {
                state.sound_at = time;
            }
            state.sound.extend(samples_of(data));
            *end = end.max(time + (data.len() / FRAME) as f64 / f64::from(RATE));
            state.skip_sound_to(target);
            Ok(())
        })
    }

    fn show(&self, frame: VideoFrame) {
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
                step: 0.0,
                sound_ended: false,
                delay: 0.0,
                base: 0.0,
                since: Instant::now(),
                duration: None,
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
    fn set_seekable(&self, _: bool) -> Done {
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

    fn set_stream(&self, _: &MediaStreamId, _: bool) -> Done {
        Err(PlayerError::SetStreamFailed)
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
    let _players = PLAYERS.lock().unwrap();
    WAKE.notify_all();
}

fn mix(frames: usize, delay: f64) -> Option<Vec<[f32; 2]>> {
    let mut out = vec![[0.0; 2]; frames];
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
            let mut ask = [[0; 4]; 2];
            asks.read_exact(ask.as_flattened_mut())?;
            let [frames, waiting] = ask.map(u32::from_le_bytes);
            let mixed = mix(frames as usize, f64::from(waiting) / f64::from(RATE));
            // Short pauses do not close the speakers.
            quiet = if mixed.is_some() { 0 } else { quiet + frames };
            if quiet > RATE {
                sound.write_all(&[0])?;
                break;
            }
            let mut answer = vec![1];
            for frame in mixed.unwrap_or_else(|| vec![[0.0; 2]; frames as usize]) {
                answer.extend(frame.into_iter().flat_map(f32::to_le_bytes));
            }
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
            assert_eq!((frame.get_width(), frame.get_height()), (64, 64));
            self.0.lock().unwrap().push(frame.get_data()[..4].to_vec());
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
            let mut out = [[0.0; 2]; 480];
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
            let (_, _, pixels) = pixels_of(&data, Picture { turn, ..picture }).unwrap();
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
        let (width, height, pixels) = pixels_of(&data, Picture { turn: 90, ..wide }).unwrap();
        assert_eq!((width, height), (1, 3));
        assert_eq!([pixels[0], pixels[4], pixels[8]], [3, 4, 9]);
        // Sizes that do not fit the data.
        for (width, height, stride) in [(2, 3, 4), (5, 2, 4), (2, 2, 6), (2, 2, u32::MAX)] {
            let wrong = Picture {
                width,
                height,
                stride,
                ..picture
            };
            assert!(pixels_of(&data, wrong).is_none());
        }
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
            let (_, _, pixels) = pixels_of(&data, picture).unwrap();
            for (at, wanted) in [(0, [0, 0, 255]), (8, [255; 3])] {
                for (is, wanted) in pixels[at..at + 3].iter().zip(wanted) {
                    assert!(is.abs_diff(wanted) <= 2, "{matrix:?} {range:?}: {pixels:?}");
                }
            }
        }
    }
}
