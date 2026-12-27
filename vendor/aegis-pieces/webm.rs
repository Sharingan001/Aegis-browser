//! Reads WebM (a subset of Matroska) as it arrives. Only pictures in VP9 and AV1, because that is
//! how sites send 4K.

use crate::{Codec, Format, Found, Raw, Result, SECOND, Time, Wrong};

const MAX_PART: u64 = 32 << 20;
const SHORT: Wrong = "a part of the film is too short";

const HEAD: u32 = 0x1a45_dfa3;
const SEGMENT: u32 = 0x1853_8067;
const INFO: u32 = 0x1549_a966;
const TRACKS: u32 = 0x1654_ae6b;
const CLUSTER: u32 = 0x1f43_b675;
const CLUSTER_TIME: u32 = 0xe7;
const SIMPLE_BLOCK: u32 = 0xa3;
const BLOCK_GROUP: u32 = 0xa0;

struct Track {
    number: u64,
    /// In billionths of a second, if the film says it.
    length: Option<u64>,
    last: Option<Time>,
    usual: Time,
}

pub struct Reader {
    bytes: Vec<u8>,
    skip: u64,
    /// Billionths of a second in one step of the clock.
    scale: u64,
    length: Option<Time>,
    cluster: u64,
    tracks: Vec<Track>,
}

impl Default for Reader {
    fn default() -> Self {
        Self {
            bytes: Vec::new(),
            skip: 0,
            scale: 1_000_000,
            length: None,
            cluster: 0,
            tracks: Vec::new(),
        }
    }
}

/// A number whose first bits tell its length, and that length. `None` until it is whole.
fn number(bytes: &[u8], keep_mark: bool) -> Option<(u64, usize)> {
    let first = *bytes.first()?;
    let length = first.leading_zeros() as usize + 1;
    if length > 8 {
        return Some((u64::MAX, 0));
    }
    let bytes = bytes.get(..length)?;
    let value = bytes.iter().fold(0, |n, b| n << 8 | u64::from(*b));
    let mark = 1u64 << (7 * length);
    Some((if keep_mark { value } else { value & (mark - 1) }, length))
}

/// The next element: its name, its size (`None` if it is not known) and where its content begins.
fn element(bytes: &[u8]) -> Result<Option<(u32, Option<u64>, usize)>> {
    let Some((id, a)) = number(bytes, true) else {
        return Ok(None);
    };
    if a == 0 || a > 4 {
        return Err("this is not WebM");
    }
    let Some((size, b)) = number(&bytes[a..], false) else {
        return Ok(None);
    };
    if b == 0 {
        return Err("this is not WebM");
    }
    let unknown = size == (1 << (7 * b)) - 1;
    Ok(Some((id as u32, (!unknown).then_some(size), a + b)))
}

fn elements(mut bytes: &[u8]) -> Result<Vec<(u32, &[u8])>> {
    let mut all = Vec::new();
    while !bytes.is_empty() {
        let (id, size, start) = element(bytes)?.ok_or(SHORT)?;
        let size = usize::try_from(size.ok_or(SHORT)?).map_err(|_| SHORT)?;
        let end = start.checked_add(size).ok_or(SHORT)?;
        all.push((id, bytes.get(start..end).ok_or(SHORT)?));
        bytes = &bytes[end..];
    }
    Ok(all)
}

fn whole(bytes: &[u8]) -> Result<u64> {
    if bytes.len() > 8 {
        return Err(SHORT);
    }
    Ok(bytes.iter().fold(0, |n, b| n << 8 | u64::from(*b)))
}

fn broken(bytes: &[u8]) -> f64 {
    match bytes.len() {
        4 => f32::from_be_bytes(bytes.try_into().unwrap()).into(),
        8 => f64::from_be_bytes(bytes.try_into().unwrap()),
        _ => 0.0,
    }
}

impl Reader {
    pub fn reset(&mut self) {
        self.bytes.clear();
        self.skip = 0;
        for track in &mut self.tracks {
            track.last = None;
        }
    }

    fn in_time(&self, steps: i64) -> Time {
        let time = i128::from(steps) * i128::from(self.scale) / 1000;
        time.clamp(i128::from(i64::MIN / 4), i128::from(i64::MAX / 4)) as Time
    }

    pub fn read(&mut self, data: &[u8], found: &mut Vec<Found>) -> Result<()> {
        self.bytes.extend_from_slice(data);
        let mut done = 0;
        let result = self.read_from(&mut done, found);
        self.bytes.drain(..done);
        result
    }

    fn read_from(&mut self, done: &mut usize, found: &mut Vec<Found>) -> Result<()> {
        loop {
            let here = (self.bytes.len() - *done) as u64;
            let skipped = self.skip.min(here);
            self.skip -= skipped;
            *done += skipped as usize;
            let bytes = &self.bytes[*done..];
            let Some((id, size, start)) = element(bytes)? else {
                return Ok(());
            };
            // These two only hold others. Where they end does not matter.
            if id == SEGMENT || id == CLUSTER {
                *done += start;
                continue;
            }
            let size = size.ok_or("a part of the film has no length")?;
            let known = [HEAD, INFO, TRACKS, CLUSTER_TIME, SIMPLE_BLOCK, BLOCK_GROUP];
            if !known.contains(&id) {
                self.skip = start as u64 + size;
                continue;
            }
            if size > MAX_PART {
                return Err("a part of the film is too long");
            }
            let Some(inside) = bytes.get(start..start + size as usize) else {
                return Ok(());
            };
            let inside = inside.to_vec();
            *done += start + inside.len();
            match id {
                INFO => self.info(&inside)?,
                TRACKS => {
                    let formats = self.start(&inside)?;
                    found.push(Found::Start(formats, self.length));
                }
                CLUSTER_TIME => self.cluster = whole(&inside)?,
                SIMPLE_BLOCK => self.block(&inside, None, found)?,
                BLOCK_GROUP => {
                    let all = elements(&inside)?;
                    let of = |id| all.iter().find(|(found, _)| *found == id).map(|(_, b)| *b);
                    let block = of(0xa1).ok_or(SHORT)?;
                    // It needs another one if it names it.
                    self.block(block, Some(of(0xfb).is_none()), found)?;
                }
                _ => {}
            }
        }
    }

    fn info(&mut self, info: &[u8]) -> Result<()> {
        let mut length = 0.0;
        for (id, value) in elements(info)? {
            match id {
                0x2a_d7b1 => self.scale = whole(value)?.clamp(1, 1_000_000_000),
                0x4489 => length = broken(value),
                _ => {}
            }
        }
        let length = length * self.scale as f64 / 1000.0;
        let known = length.is_finite() && length > 0.0 && length < 1e15;
        self.length = known.then_some(length as Time);
        Ok(())
    }

    fn start(&mut self, tracks: &[u8]) -> Result<Vec<Format>> {
        self.tracks.clear();
        let mut formats = Vec::new();
        for (id, entry) in elements(tracks)? {
            if id != 0xae {
                continue;
            }
            let all = elements(entry)?;
            let of = |id| all.iter().find(|(found, _)| *found == id).map(|(_, b)| *b);
            if of(0x6d80).is_some() {
                return Err("this film is locked");
            }
            let codec = match of(0x86).ok_or(SHORT)? {
                b"V_VP9" => Codec::Vp9,
                b"V_AV1" => Codec::Av1,
                _ => return Err("this kind of film is not known"),
            };
            let size = elements(of(0xe0).ok_or(SHORT)?)?;
            let size = |id| match size.iter().find(|(found, _)| *found == id) {
                Some((_, value)) => whole(value).map(|n| n.min(1 << 16) as u32),
                None => Err(SHORT),
            };
            formats.push(Format {
                codec,
                config: of(0x63a2).unwrap_or_default().to_vec(),
                width: size(0xb0)?,
                height: size(0xba)?,
                rate: 0,
                channels: 0,
            });
            self.tracks.push(Track {
                number: whole(of(0xd7).ok_or(SHORT)?)?,
                length: of(0x23_e383).map(whole).transpose()?,
                last: None,
                usual: SECOND / 30,
            });
        }
        Ok(formats)
    }

    fn block(&mut self, block: &[u8], key: Option<bool>, found: &mut Vec<Found>) -> Result<()> {
        let (number, start) = number(block, false).filter(|n| n.1 > 0).ok_or(SHORT)?;
        let [a, b, flags, data @ ..] = &block[start..] else {
            return Err(SHORT);
        };
        if self.tracks.is_empty() {
            return Err("a piece came before the start of the film");
        }
        let steps = i64::try_from(self.cluster).map_err(|_| SHORT)?;
        let time = self.in_time(steps.saturating_add(i16::from_be_bytes([*a, *b]).into()));
        let Some(place) = self.tracks.iter().position(|track| track.number == number) else {
            return Ok(());
        };
        if flags & 6 != 0 {
            return Err("several samples in one block");
        }
        let track = &mut self.tracks[place];
        // A block does not say how long it is shown, but the one before it was about as long.
        if let Some(gap) = track.last.map(|last| time - last)
            && (1..SECOND / 2).contains(&gap)
        {
            track.usual = gap;
        }
        track.last = Some(time);
        let length = track
            .length
            .map_or(track.usual, |length| (length / 1000) as Time);
        found.push(Found::Sample(Raw {
            track: place,
            time,
            decode: time,
            length: length.clamp(1, SECOND),
            key: key.unwrap_or(flags & 0x80 != 0),
            data: data.to_vec(),
        }));
        Ok(())
    }
}
