//! Films that a page hands over in pieces (D-058).
//!
//! This is Aegis's own library, not a changed copy. It is in `vendor/` because the engine
//! needs it too, and GitHub compiles the engine again when a library outside of it is new.
//!
//! `MediaSource` in `servo-script` puts pieces in, and the player in Aegis's `media.rs` takes
//! single pictures and sound out. Both run in the sandbox of the page. The pieces come from the
//! web: every size and place is checked, and what does not fit is refused.

pub mod live;
mod mp4;
pub mod planes;
pub mod quiet;
mod webm;

use std::collections::{BTreeMap, HashMap};
use std::ops::{Bound, Range};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, Weak};

/// In millionths of a second.
pub type Time = i64;
pub const SECOND: Time = 1_000_000;
/// Pieces with less between them count as joined. Films are seldom exact to the last digit.
const JOINED: Time = SECOND / 10;
/// A film may begin a little after the place that was asked for.
const NEAR: Time = SECOND / 2;
/// What one buffer may hold, as in other browsers. 4K needs about 3 MB for each second.
const ROOM_FOR_PICTURES: usize = 150 << 20;
const ROOM_FOR_SOUND: usize = 16 << 20;
/// From here on, a buffer forgets what was over `OVER` ago. Sites load it again if somebody jumps
/// back. Otherwise a long film would fill all of the room above (D-075).
const TIDY_PICTURES: usize = 32 << 20;
const TIDY_SOUND: usize = 4 << 20;
const OVER: Time = 30 * SECOND;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Codec {
    H264,
    Av1,
    Vp9,
    Aac,
    Ac3,
    Eac3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Sound,
}

impl Codec {
    pub fn kind(self) -> Kind {
        match self {
            Self::H264 | Self::Av1 | Self::Vp9 => Kind::Picture,
            Self::Aac | Self::Ac3 | Self::Eac3 => Kind::Sound,
        }
    }
}

/// Whether this computer has a decoder, and is fast enough if the film `is_large`. Set by the
/// player, before the first page runs.
pub static CAN_DECODE: OnceLock<fn(Codec, bool) -> bool> = OnceLock::new();

/// Whether a type asks for more than Full HD with 60 pictures a second.
pub fn is_large(kind: &str) -> bool {
    let number = |wanted: &str, otherwise: f64| {
        kind.split(';')
            .filter_map(|part| part.split_once('='))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case(wanted))
            .and_then(|(_, value)| value.trim().trim_matches('"').parse().ok())
            .unwrap_or(otherwise)
    };
    number("width", 0.0) * number("height", 0.0) * number("framerate", 30.0)
        > 1920.0 * 1088.0 * 60.0
}

/// Reads a type such as `video/webm; codecs="vp9"`. `None` for all that cannot be played here.
/// YouTube also asks with sizes that nobody has, to see whether it can trust the answers.
pub fn understands(kind: &str) -> Option<(Container, Vec<Codec>)> {
    let mut parts = kind.split(';').map(str::trim);
    let name = parts.next()?.to_ascii_lowercase();
    let container = match name.as_str() {
        "video/mp4" | "audio/mp4" => Container::Mp4,
        "video/webm" => Container::WebM,
        _ => return None,
    };
    let mut codecs = Vec::new();
    for part in parts.filter(|part| !part.is_empty()) {
        let (name, value) = part.split_once('=')?;
        let value = value.trim().trim_matches('"').to_ascii_lowercase();
        let up_to = |most: f64| value.parse::<f64>().is_ok_and(|n| n > 0.0 && n <= most);
        let fits = match name.trim().to_ascii_lowercase().as_str() {
            "codecs" => {
                for codec in value.split(',') {
                    codecs.push(codec_of(codec.trim(), container)?);
                }
                true
            }
            "width" => up_to(4096.0),
            "height" => up_to(2304.0),
            "framerate" => up_to(60.0),
            "channels" => up_to(8.0),
            // Brighter pictures than usual are not shown.
            "eotf" => value == "bt709",
            // Films with a lock.
            "cryptoblockformat" => false,
            _ => true,
        };
        if !fits {
            return None;
        }
    }
    Some((container, codecs))
}

/// Pictures with eight bits for each color, as the player shows them.
fn codec_of(name: &str, container: Container) -> Option<Codec> {
    let parts: Vec<&str> = name.split('.').collect();
    let mp4 = container == Container::Mp4;
    match parts[..] {
        ["avc1" | "avc3", about] if mp4 && about.len() == 6 => {
            let about = u32::from_str_radix(about, 16).ok()?.to_be_bytes();
            let known = matches!(about[1], 66 | 77 | 88 | 100) && about[3] <= 52;
            known.then_some(Codec::H264)
        }
        ["av01", "0", _, "08", ..] => Some(Codec::Av1),
        ["vp09", "00", _, "08", ..] => Some(Codec::Vp9),
        ["vp9"] | ["vp9", "0"] if !mp4 => Some(Codec::Vp9),
        ["mp4a", "40", "2" | "02" | "5" | "05" | "29"] if mp4 => Some(Codec::Aac),
        ["ac-3"] if mp4 => Some(Codec::Ac3),
        ["ec-3"] if mp4 => Some(Codec::Eac3),
        _ => None,
    }
}

/// What a decoder must know before the first sample.
#[derive(Clone, Debug, PartialEq)]
pub struct Format {
    pub codec: Codec,
    /// As it is in the film: `avcC`, `av1C`, or the settings of the sound.
    pub config: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub rate: u32,
    pub channels: u32,
}

/// One picture, or a short piece of sound.
#[derive(Clone, Debug)]
pub struct Sample {
    /// When it is shown.
    pub time: Time,
    /// Its place in the order of decoding, which can differ.
    pub decode: Time,
    pub length: Time,
    /// It needs no other sample before it.
    pub key: bool,
    pub format: Arc<Format>,
    pub data: Arc<Vec<u8>>,
}

impl Sample {
    pub fn end(&self) -> Time {
        self.time.saturating_add(self.length)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Mp4,
    WebM,
}

/// Why pieces were refused. For the console of the page, not for the user.
pub type Wrong = &'static str;
type Result<T> = std::result::Result<T, Wrong>;

/// A sample as it is in the file, before it has a place in the film.
struct Raw {
    track: usize,
    time: Time,
    decode: Time,
    length: Time,
    key: bool,
    data: Vec<u8>,
}

enum Found {
    /// The start of a film, with all its tracks and its length, if it says so.
    Start(Vec<Format>, Option<Time>),
    Sample(Raw),
}

enum Reader {
    Mp4(mp4::Reader),
    WebM(webm::Reader),
}

impl Reader {
    fn new(container: Container) -> Self {
        match container {
            Container::Mp4 => Self::Mp4(mp4::Reader::default()),
            Container::WebM => Self::WebM(webm::Reader::default()),
        }
    }

    fn read(&mut self, data: &[u8], found: &mut Vec<Found>) -> Result<()> {
        match self {
            Self::Mp4(reader) => reader.read(data, found),
            Self::WebM(reader) => reader.read(data, found),
        }
    }

    /// Forgets a piece that has begun, but not the start of the film.
    fn reset(&mut self) {
        match self {
            Self::Mp4(reader) => reader.reset(),
            Self::WebM(reader) => reader.reset(),
        }
    }
}

struct Track {
    format: Arc<Format>,
    samples: BTreeMap<Time, Sample>,
    bytes: usize,
    /// The parts of the film that are there, in order, with gaps between them.
    ranges: Vec<Range<Time>>,
    /// Something went, so the parts have to be counted anew.
    recount: bool,
    /// The end of the last sample of this run of pieces, in the order of decoding and of showing.
    run: Option<(Time, Time)>,
    needs_key: bool,
}

impl Track {
    fn new(format: Arc<Format>) -> Self {
        Self {
            format,
            samples: BTreeMap::new(),
            bytes: 0,
            ranges: Vec::new(),
            recount: false,
            run: None,
            needs_key: true,
        }
    }

    fn take(&mut self, decode: Time) {
        if let Some(sample) = self.samples.remove(&decode) {
            self.bytes -= sample.data.len();
            self.recount = true;
        }
    }

    /// Removes what is over before `limit`, up to a sample that needs no other, so that the rest
    /// can still be decoded.
    fn forget(&mut self, limit: Time) {
        let keep = self.samples.values().rev();
        let keep = keep.filter(|s| s.key).find(|s| s.time <= limit);
        if let Some(keep) = keep.map(|s| s.decode) {
            let rest = self.samples.split_off(&keep);
            let gone = std::mem::replace(&mut self.samples, rest);
            self.bytes -= gone.values().map(|s| s.data.len()).sum::<usize>();
            self.recount = true;
            self.look();
        }
    }

    /// Removes these and all that cannot be decoded without them.
    fn take_with_followers(&mut self, places: Vec<Time>) {
        for place in places {
            if !self.samples.contains_key(&place) {
                continue;
            }
            let after = (Bound::Excluded(place), Bound::Unbounded);
            let followers: Vec<Time> = self
                .samples
                .range(after)
                .take_while(|(_, sample)| !sample.key)
                .map(|(place, _)| *place)
                .collect();
            self.take(place);
            for place in followers {
                self.take(place);
            }
        }
    }

    fn put(&mut self, sample: Sample) {
        let gap = |end: Time| (sample.decode - end).abs() > (2 * sample.length).max(JOINED);
        if self.run.is_some_and(|(end, _)| gap(end)) {
            self.run = None;
            self.needs_key = true;
        }
        if self.needs_key && !sample.key {
            return;
        }
        self.needs_key = false;
        // Newer pieces replace older ones, such as when the page changes the quality.
        let from = self
            .run
            .map_or(sample.time, |(_, shown)| shown.min(sample.end()));
        let near = sample.decode - 5 * SECOND..sample.decode + 5 * SECOND;
        let old = self.samples.range(near);
        let old = old.filter(|(_, s)| s.time >= from && s.time < sample.end());
        self.take_with_followers(old.map(|(place, _)| *place).collect());
        let shown = self
            .run
            .map_or(sample.end(), |(_, end)| end.max(sample.end()));
        self.run = Some((sample.decode + sample.length, shown));
        self.take(sample.decode);
        self.bytes += sample.data.len();
        if !self.recount {
            self.add_range(sample.time..sample.end());
        }
        self.samples.insert(sample.decode, sample);
    }

    /// One more sample is there. Pieces nearly always follow each other, and counting all samples
    /// for each of them took four times as long for a film of twice the length (D-098).
    fn add_range(&mut self, part: Range<Time>) {
        let near = |end: Time| end.saturating_add(JOINED);
        let first = self.ranges.partition_point(|r| near(r.end) < part.start);
        let touched = self.ranges[first..].partition_point(|r| r.start <= near(part.end));
        let touched = first..first + touched;
        let whole = self.ranges[touched.clone()]
            .iter()
            .fold(part, |a, b| a.start.min(b.start)..a.end.max(b.end));
        self.ranges.splice(touched, [whole]);
    }

    /// Brings the parts up to date after something went.
    fn look(&mut self) {
        if std::mem::take(&mut self.recount) {
            self.ranges = self.counted();
        }
    }

    fn counted(&self) -> Vec<Range<Time>> {
        let mut parts: Vec<Range<Time>> = self.samples.values().map(|s| s.time..s.end()).collect();
        parts.sort_unstable_by_key(|part| part.start);
        let mut ranges: Vec<Range<Time>> = Vec::new();
        for part in parts {
            match ranges.last_mut() {
                Some(last) if part.start <= last.end.saturating_add(JOINED) => {
                    last.end = last.end.max(part.end);
                }
                _ => ranges.push(part),
            }
        }
        ranges
    }

    fn remove(&mut self, part: Range<Time>) {
        let gone = self.samples.iter();
        let gone = gone.filter(|(_, s)| part.contains(&s.time));
        self.take_with_followers(gone.map(|(place, _)| *place).collect());
        self.run = None;
        self.needs_key = true;
    }

    fn end(&self) -> Time {
        self.ranges.last().map_or(0, |last| last.end)
    }
}

struct Buffer {
    reader: Reader,
    tracks: Vec<Track>,
}

#[derive(Default)]
struct State {
    buffers: BTreeMap<usize, Buffer>,
    next: usize,
    ended: bool,
}

type Watcher = Box<dyn Fn() + Send + Sync>;

/// What the player made of the pictures.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    pub shown: u32,
    /// The computer was too slow for them.
    pub dropped: u32,
    /// The size of the last one in the film. The player may give a smaller one to the screen.
    pub size: (u32, u32),
}

/// One `MediaSource`.
pub struct Film {
    seen: Mutex<Seen>,
    state: Mutex<State>,
    watcher: Mutex<Option<Watcher>>,
}

/// How the page wants the next pieces to be placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Placing {
    pub offset: Time,
    pub window: Range<Time>,
    /// One after the other, whatever times they have.
    pub in_a_row: bool,
}

/// What a page learns after it handed over a piece.
#[derive(Debug, Default)]
pub struct Added {
    /// The tracks of a new start, and the length of the film.
    pub start: Option<(Vec<Format>, Option<Time>)>,
}

/// Where the player is in one track.
#[derive(Clone, Default)]
pub struct Place {
    /// Where to begin, unless there was a sample already.
    pub from: Time,
    last: Option<(Time, Time, Arc<Format>)>,
}

impl Place {
    pub fn new(from: Time) -> Self {
        Self { from, last: None }
    }
}

pub enum Next {
    Sample(Sample),
    /// The page has not brought it yet.
    Wait,
    End,
}

/// The films of this process, by a number that nobody can guess.
static FILMS: LazyLock<Mutex<HashMap<u128, Weak<Film>>>> = LazyLock::new(Mutex::default);

pub fn find(id: u128) -> Option<Arc<Film>> {
    FILMS.lock().unwrap().get(&id)?.upgrade()
}

fn common(a: &[Range<Time>], b: &[Range<Time>]) -> Vec<Range<Time>> {
    let mut both = Vec::new();
    for a in a {
        for b in b {
            let part = a.start.max(b.start)..a.end.min(b.end);
            if !part.is_empty() {
                both.push(part);
            }
        }
    }
    both
}

impl Buffer {
    fn ranges(&self, ended: bool) -> Vec<Range<Time>> {
        let ranges = self.tracks.iter().map(|track| track.ranges.clone());
        join(ranges, ended)
    }
}

/// What all of them have. At the end of a film the sound may be a little longer than the picture.
fn join(all: impl Iterator<Item = Vec<Range<Time>>>, ended: bool) -> Vec<Range<Time>> {
    let mut all: Vec<_> = all.collect();
    let end = all.iter().filter_map(|r| Some(r.last()?.end)).max();
    if let (true, Some(end)) = (ended, end) {
        for ranges in &mut all {
            if let Some(last) = ranges.last_mut() {
                last.end = end;
            }
        }
    }
    all.into_iter()
        .reduce(|a, b| common(&a, &b))
        .unwrap_or_default()
}

impl Film {
    pub fn new(id: u128) -> Arc<Self> {
        let film = Arc::new(Self {
            seen: Mutex::default(),
            state: Mutex::default(),
            watcher: Mutex::default(),
        });
        let mut films = FILMS.lock().unwrap();
        films.retain(|_, film| film.strong_count() > 0);
        films.insert(id, Arc::downgrade(&film));
        film
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let result = change(&mut self.state());
        if let Some(watcher) = &*self.watcher.lock().unwrap() {
            watcher();
        }
        result
    }

    /// Calls this after every change, instead of the one before.
    pub fn watch(&self, watcher: Option<Watcher>) {
        *self.watcher.lock().unwrap() = watcher;
    }

    pub fn seen(&self) -> Seen {
        *self.seen.lock().unwrap()
    }

    pub fn see(&self, change: impl FnOnce(&mut Seen)) {
        change(&mut self.seen.lock().unwrap());
    }

    pub fn add_buffer(&self, container: Container) -> usize {
        self.change(|state| {
            state.next += 1;
            let buffer = Buffer {
                reader: Reader::new(container),
                tracks: Vec::new(),
            };
            state.buffers.insert(state.next, buffer);
            state.next
        })
    }

    pub fn remove_buffer(&self, buffer: usize) {
        self.change(|state| state.buffers.remove(&buffer));
    }

    /// Takes a piece, which may end anywhere. After an error, the film cannot go on.
    pub fn add(&self, buffer: usize, data: &[u8], placing: &mut Placing) -> Result<Added> {
        self.change(|state| {
            state.ended = false;
            let buffer = state.buffers.get_mut(&buffer).ok_or("no such buffer")?;
            let mut found = Vec::new();
            let result = buffer.reader.read(data, &mut found);
            let mut added = Added::default();
            for found in found {
                match found {
                    Found::Start(formats, length) => {
                        buffer.start(&formats)?;
                        added.start = Some((formats, length));
                    }
                    Found::Sample(raw) => buffer.place(raw, placing)?,
                }
            }
            buffer.tracks.iter_mut().for_each(Track::look);
            result.map(|()| added)
        })
    }

    /// The next piece starts anew.
    pub fn reset(&self, buffer: usize) {
        self.change(|state| {
            if let Some(buffer) = state.buffers.get_mut(&buffer) {
                buffer.reader.reset();
                for track in &mut buffer.tracks {
                    track.run = None;
                    track.needs_key = true;
                }
            }
        });
    }

    pub fn change_container(&self, buffer: usize, container: Container) {
        self.change(|state| {
            if let Some(buffer) = state.buffers.get_mut(&buffer) {
                buffer.reader = Reader::new(container);
            }
        });
    }

    pub fn remove(&self, buffer: usize, part: Range<Time>) {
        self.change(|state| {
            if let Some(buffer) = state.buffers.get_mut(&buffer) {
                for track in &mut buffer.tracks {
                    track.remove(part.clone());
                    track.look();
                }
            }
        });
    }

    /// Whether `more` bytes fit. Removes what lies well behind `now` before there is too much, and
    /// also what lies a little behind it if they do not fit.
    pub fn make_room(&self, buffer: usize, more: usize, now: Time) -> bool {
        self.change(|state| {
            let Some(buffer) = state.buffers.get_mut(&buffer) else {
                return false;
            };
            let pictures = buffer
                .tracks
                .iter()
                .any(|t| t.format.codec.kind() == Kind::Picture);
            let (tidy, room) = if pictures {
                (TIDY_PICTURES, ROOM_FOR_PICTURES)
            } else {
                (TIDY_SOUND, ROOM_FOR_SOUND)
            };
            let fits = |buffer: &Buffer, room| {
                buffer.tracks.iter().map(|t| t.bytes).sum::<usize>() + more <= room
            };
            for (room, over) in [(tidy, OVER), (room, 10 * SECOND)] {
                if !fits(buffer, room) {
                    for track in &mut buffer.tracks {
                        track.forget(now - over);
                    }
                }
            }
            fits(buffer, room)
        })
    }

    pub fn set_ended(&self, ended: bool) {
        self.change(|state| state.ended = ended);
    }

    pub fn buffered(&self, buffer: usize) -> Vec<Range<Time>> {
        let state = self.state();
        let buffer = state.buffers.get(&buffer);
        buffer.map_or(Vec::new(), |buffer| buffer.ranges(state.ended))
    }

    /// What can be played: the parts that every buffer has.
    pub fn playable(&self) -> Vec<Range<Time>> {
        let state = self.state();
        let used = state.buffers.values().filter(|b| !b.tracks.is_empty());
        join(used.map(|b| b.ranges(state.ended)), state.ended)
    }

    /// The end of the last sample.
    pub fn end(&self) -> Time {
        let state = self.state();
        let tracks = state.buffers.values().flat_map(|b| &b.tracks);
        tracks.map(Track::end).max().unwrap_or(0)
    }

    pub fn bytes(&self) -> usize {
        let state = self.state();
        let tracks = state.buffers.values().flat_map(|b| &b.tracks);
        tracks.map(|track| track.bytes).sum()
    }

    /// The newest format of the first track of this kind. `None` until every buffer has its
    /// start, because only then it is known what the film has.
    pub fn formats(&self) -> Option<[Option<Arc<Format>>; 2]> {
        let state = self.state();
        if state.buffers.is_empty() || state.buffers.values().any(|b| b.tracks.is_empty()) {
            return None;
        }
        let of = |kind| Some(state.track(kind)?.format.clone());
        Some([of(Kind::Picture), of(Kind::Sound)])
    }

    pub fn next(&self, kind: Kind, place: &mut Place) -> Next {
        let state = self.state();
        let nothing = || if state.ended { Next::End } else { Next::Wait };
        let Some(track) = state.track(kind) else {
            return nothing();
        };
        if let Some((decode, end, format)) = &place.last {
            let after = (Bound::Excluded(*decode), Bound::Unbounded);
            let Some((_, sample)) = track.samples.range(after).next() else {
                return nothing();
            };
            // The page removed something in between, or has not brought it yet.
            if sample.decode - decode > SECOND && sample.time - end > NEAR {
                return nothing();
            }
            if sample.key || Arc::ptr_eq(format, &sample.format) {
                return Next::Sample(place.pass(sample));
            }
            // Pieces of another quality took the place of the ones that would have come. They
            // can only be decoded from their beginning, which was over already.
            place.from = *end;
            place.last = None;
        }
        let from = place.from;
        let Some(range) = track
            .ranges
            .iter()
            .find(|r| r.start <= from + NEAR && r.end > from)
        else {
            return nothing();
        };
        let start = from.max(range.start);
        let before = track.samples.values().rev().filter(|s| s.key);
        let mut before = before.skip_while(|s| s.time > start);
        let first = before
            .next()
            .or_else(|| track.samples.values().find(|s| s.key && s.time >= start));
        match first {
            Some(sample) => Next::Sample(place.pass(sample)),
            None => nothing(),
        }
    }
}

impl Place {
    fn pass(&mut self, sample: &Sample) -> Sample {
        let end = self.last.as_ref().map_or(self.from, |(_, end, _)| *end);
        self.last = Some((sample.decode, end.max(sample.end()), sample.format.clone()));
        sample.clone()
    }
}

impl State {
    fn track(&self, kind: Kind) -> Option<&Track> {
        let mut tracks = self.buffers.values().flat_map(|b| &b.tracks);
        tracks.find(|track| track.format.codec.kind() == kind)
    }
}

impl Buffer {
    fn start(&mut self, formats: &[Format]) -> Result<()> {
        if formats.is_empty() {
            return Err("a film without tracks");
        }
        if self.tracks.is_empty() {
            let tracks = formats.iter().map(|f| Track::new(Arc::new(f.clone())));
            self.tracks = tracks.collect();
            return Ok(());
        }
        let same =
            |(track, format): (&Track, &Format)| track.format.codec.kind() == format.codec.kind();
        if self.tracks.len() != formats.len() || !self.tracks.iter().zip(formats).all(same) {
            return Err("other tracks than at the start");
        }
        for (track, format) in self.tracks.iter_mut().zip(formats) {
            // Always a new one, also if it is the same: other pieces cannot be mixed in.
            track.format = Arc::new(format.clone());
        }
        Ok(())
    }

    fn place(&mut self, raw: Raw, placing: &mut Placing) -> Result<()> {
        if placing.in_a_row {
            let end = self
                .tracks
                .iter()
                .filter_map(|t| t.run)
                .map(|(_, end)| end)
                .max();
            let track = self
                .tracks
                .get(raw.track)
                .ok_or("a sample without a track")?;
            let gap = |end| (raw.decode + placing.offset - end as Time).abs() > JOINED;
            if track.run.is_none_or(|(end, _)| gap(end))
                && let Some(end) = end
            {
                placing.offset = end - raw.time;
            }
        }
        let track = self
            .tracks
            .get_mut(raw.track)
            .ok_or("a sample without a track")?;
        let moved = |time: Time| {
            time.checked_add(placing.offset)
                .ok_or("a time without sense")
        };
        let sample = Sample {
            time: moved(raw.time)?,
            decode: moved(raw.decode)?,
            length: raw.length,
            key: raw.key,
            format: track.format.clone(),
            data: Arc::new(raw.data),
        };
        if sample.time.unsigned_abs() > (1 << 50) || sample.decode.unsigned_abs() > (1 << 50) {
            return Err("a time without sense");
        }
        if sample.time < placing.window.start || sample.end() > placing.window.end {
            track.needs_key = true;
            return Ok(());
        }
        track.put(sample);
        Ok(())
    }
}

/// Times in a film are whole numbers of parts of a second.
fn in_time(value: i64, scale: u32) -> Time {
    let time = i128::from(value) * i128::from(SECOND) / i128::from(scale.max(1));
    time.clamp(i128::from(i64::MIN / 4), i128::from(i64::MAX / 4)) as Time
}

#[cfg(test)]
mod tests;
