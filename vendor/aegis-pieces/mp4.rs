//! Reads MP4 in fragments (ISO 14496-12), as it arrives.

use std::collections::VecDeque;

use crate::{Codec, Format, Found, Raw, Result, Time, Wrong, in_time};

/// The parts that describe others. The samples themselves are not in them.
const MAX_ABOUT: u64 = 8 << 20;
const MAX_SAMPLES: usize = 50_000;
const MAX_SAMPLE: u64 = 32 << 20;
const SHORT: Wrong = "a part of the film is too short";

struct Track {
    id: u32,
    scale: u32,
    /// Subtracted from each time: the film says that it begins later than its samples.
    skip: i64,
    length: u32,
    size: u32,
    flags: u32,
    next: i64,
}

struct Pending {
    at: u64,
    size: u64,
    raw: Raw,
}

#[derive(Default)]
pub struct Reader {
    bytes: Vec<u8>,
    /// How many of `bytes` are done. They are removed together, because moving the rest takes time.
    done: usize,
    /// The place of the first one that is not done, counted from where the reader began.
    at: u64,
    /// The end of the part that holds samples, while inside of it.
    samples_until: Option<u64>,
    skip_until: u64,
    pending: VecDeque<Pending>,
    tracks: Vec<Track>,
}

/// Takes numbers from the front. Fails instead of reading past the end.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or(SHORT)?;
        self.0 = rest;
        Ok(taken)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }
    /// The version, and the flags.
    fn full(&mut self) -> Result<(u8, u32)> {
        let both = self.u32()?;
        Ok(((both >> 24) as u8, both & 0xff_ffff))
    }
    /// A number that is longer in version 1.
    fn long(&mut self, version: u8) -> Result<u64> {
        if version == 1 {
            self.u64()
        } else {
            Ok(self.u32()?.into())
        }
    }
}

/// All parts inside of `bytes`.
fn parts(bytes: &[u8]) -> Result<Vec<([u8; 4], &[u8])>> {
    let mut rest = Bytes(bytes);
    let mut parts = Vec::new();
    // Some films end a list with four zeros.
    while rest.0.len() >= 8 {
        let size = rest.u32()? as usize;
        let name = rest.take(4)?.try_into().unwrap();
        parts.push((name, rest.take(size.checked_sub(8).ok_or(SHORT)?)?));
    }
    Ok(parts)
}

fn part<'a>(bytes: &'a [u8], path: &[&[u8; 4]]) -> Result<Option<&'a [u8]>> {
    let mut bytes = bytes;
    for name in path {
        match parts(bytes)?.into_iter().find(|(found, _)| found == *name) {
            Some((_, inside)) => bytes = inside,
            None => return Ok(None),
        }
    }
    Ok(Some(bytes))
}

fn need<'a>(bytes: &'a [u8], path: &[&[u8; 4]]) -> Result<&'a [u8]> {
    part(bytes, path)?.ok_or("a part of the film is missing")
}

/// The settings of AAC, which are wrapped in several layers.
fn aac_settings(esds: &[u8]) -> Result<Vec<u8>> {
    let mut bytes = Bytes(esds);
    bytes.full()?;
    loop {
        let tag = bytes.u8()?;
        let mut size = 0usize;
        for _ in 0..4 {
            let part = bytes.u8()?;
            size = size << 7 | usize::from(part & 127);
            if part & 128 == 0 {
                break;
            }
        }
        match tag {
            3 => {
                bytes.take(2)?;
                let flags = bytes.u8()?;
                if flags & 0x80 != 0 {
                    bytes.take(2)?;
                }
                if flags & 0x40 != 0 {
                    let count = bytes.u8()?.into();
                    bytes.take(count)?;
                }
                if flags & 0x20 != 0 {
                    bytes.take(2)?;
                }
            }
            4 => {
                if bytes.u8()? != 0x40 {
                    return Err("this kind of sound is not known");
                }
                bytes.take(12)?;
            }
            5 if (2..64).contains(&size) => return Ok(bytes.take(size)?.to_vec()),
            5 => return Err(SHORT),
            _ => {
                bytes.take(size)?;
            }
        }
    }
}

fn format(kind: &[u8], stsd: &[u8]) -> Result<Format> {
    let mut bytes = Bytes(stsd);
    bytes.full()?;
    bytes.u32()?;
    let (name, entry) = parts(bytes.0)?.into_iter().next().ok_or(SHORT)?;
    let mut entry = Bytes(entry);
    entry.take(8)?;
    if kind == b"vide" {
        let (codec, about) = match &name {
            b"avc1" | b"avc3" => (Codec::H264, b"avcC"),
            b"av01" => (Codec::Av1, b"av1C"),
            b"vp09" => (Codec::Vp9, b"vpcC"),
            _ => return Err("this kind of picture is not known"),
        };
        entry.take(16)?;
        let (width, height) = (entry.u16()?.into(), entry.u16()?.into());
        entry.take(50)?;
        let config = need(entry.0, &[about])?.to_vec();
        // The names of its lists, and at least one of each.
        if codec == Codec::H264 && config.len() < 7 {
            return Err(SHORT);
        }
        return Ok(Format {
            codec,
            config,
            width,
            height,
            rate: 0,
            channels: 0,
        });
    }
    entry.take(8)?;
    let channels = entry.u16()?.into();
    entry.take(6)?;
    let rate = entry.u32()? >> 16;
    let (codec, config) = match &name {
        b"mp4a" => (Codec::Aac, aac_settings(need(entry.0, &[b"esds"])?)?),
        b"ac-3" => (Codec::Ac3, need(entry.0, &[b"dac3"])?.to_vec()),
        b"ec-3" => (Codec::Eac3, need(entry.0, &[b"dec3"])?.to_vec()),
        _ => return Err("this kind of sound is not known"),
    };
    Ok(Format {
        codec,
        config,
        width: 0,
        height: 0,
        rate,
        channels,
    })
}

fn start(moov: &[u8]) -> Result<(Vec<Track>, Vec<Format>, Option<Time>)> {
    let (mut tracks, mut formats) = (Vec::new(), Vec::new());
    for (name, trak) in parts(moov)? {
        if &name != b"trak" {
            continue;
        }
        let kind = need(trak, &[b"mdia", b"hdlr"])?.get(8..12).ok_or(SHORT)?;
        // Subtitles inside of a film are not shown.
        if kind != b"vide" && kind != b"soun" {
            continue;
        }
        let mut about = Bytes(need(trak, &[b"tkhd"])?);
        let (version, _) = about.full()?;
        about.take(if version == 1 { 16 } else { 8 })?;
        let id = about.u32()?;
        let mut about = Bytes(need(trak, &[b"mdia", b"mdhd"])?);
        let (version, _) = about.full()?;
        about.take(if version == 1 { 16 } else { 8 })?;
        let scale = about.u32()?;
        if scale == 0 {
            return Err("a film without a clock");
        }
        let mut skip = 0;
        if let Some(list) = part(trak, &[b"edts", b"elst"])? {
            let mut list = Bytes(list);
            let (version, _) = list.full()?;
            for _ in 0..list.u32()?.min(8) {
                list.long(version)?;
                let from = if version == 1 {
                    list.u64()? as i64
                } else {
                    (list.u32()? as i32).into()
                };
                list.u32()?;
                // A pause at the beginning is -1.
                if from >= 0 {
                    skip = from;
                    break;
                }
            }
        }
        formats.push(format(
            kind,
            need(trak, &[b"mdia", b"minf", b"stbl", b"stsd"])?,
        )?);
        tracks.push(Track {
            id,
            scale,
            skip,
            length: 0,
            size: 0,
            flags: 0,
            next: 0,
        });
    }
    let mvex = need(moov, &[b"mvex"])?;
    for (name, trex) in parts(mvex)? {
        if &name == b"trex" {
            let mut trex = Bytes(trex);
            trex.full()?;
            let id = trex.u32()?;
            trex.u32()?;
            if let Some(track) = tracks.iter_mut().find(|track| track.id == id) {
                [track.length, track.size, track.flags] = [trex.u32()?, trex.u32()?, trex.u32()?];
            }
        }
    }
    let mut about = Bytes(need(moov, &[b"mvhd"])?);
    let (version, _) = about.full()?;
    about.take(if version == 1 { 16 } else { 8 })?;
    let scale = about.u32()?;
    let mut length = about.long(version)?;
    if let Some(mehd) = part(mvex, &[b"mehd"])? {
        let mut mehd = Bytes(mehd);
        let (version, _) = mehd.full()?;
        length = mehd.long(version)?;
    }
    let unknown = length == 0 || length >= u32::MAX.into() || scale == 0;
    let length = (!unknown).then(|| in_time(length as i64, scale));
    Ok((tracks, formats, length))
}

impl Reader {
    pub fn reset(&mut self) {
        *self = Self {
            tracks: std::mem::take(&mut self.tracks),
            ..Self::default()
        };
    }

    pub fn read(&mut self, data: &[u8], found: &mut Vec<Found>) -> Result<()> {
        self.bytes.drain(..self.done);
        self.done = 0;
        self.bytes.extend_from_slice(data);
        loop {
            let end = self.at + (self.bytes.len() - self.done) as u64;
            if self.at < self.skip_until {
                self.drop_to(self.skip_until.min(end));
                if self.at < self.skip_until {
                    return Ok(());
                }
                continue;
            }
            if let Some(until) = self.samples_until {
                while let Some(next) = self.pending.front() {
                    if next.at < self.at || next.at + next.size > until {
                        return Err("a sample lies outside of its place");
                    }
                    if next.at + next.size > end {
                        break;
                    }
                    let mut next = self.pending.pop_front().unwrap();
                    self.drop_to(next.at);
                    next.raw.data = self.bytes[self.done..][..next.size as usize].to_vec();
                    found.push(Found::Sample(next.raw));
                }
                if end < until {
                    // What lies before the next sample is not needed again.
                    let next = self.pending.front().map_or(end, |next| next.at.min(end));
                    self.drop_to(next);
                    return Ok(());
                }
                self.drop_to(until);
                self.samples_until = None;
                continue;
            }
            let mut head = Bytes(&self.bytes[self.done..]);
            let (Ok(size), Ok(name)) = (head.u32(), head.take(4)) else {
                return Ok(());
            };
            let name: [u8; 4] = name.try_into().unwrap();
            let mut size = u64::from(size);
            let mut start = 8;
            if size == 1 {
                let Ok(long) = head.u64() else {
                    return Ok(());
                };
                (size, start) = (long, 16);
            }
            if size < start || size > 1 << 40 {
                return Err("this is not MP4");
            }
            match &name {
                b"mdat" => {
                    self.samples_until = Some(self.at + size);
                    self.drop_to(self.at + start);
                }
                b"moov" | b"moof" => {
                    if size > MAX_ABOUT {
                        return Err("the description of the film is too long");
                    }
                    if end - self.at < size {
                        return Ok(());
                    }
                    let inside = self.bytes[self.done..][start as usize..size as usize].to_vec();
                    if &name == b"moov" {
                        let (tracks, formats, length) = self::start(&inside)?;
                        self.tracks = tracks;
                        self.pending.clear();
                        found.push(Found::Start(formats, length));
                    } else {
                        self.fragment(&inside, size)?;
                    }
                    self.drop_to(self.at + size);
                }
                b"ftyp" | b"styp" | b"sidx" | b"ssix" | b"free" | b"skip" | b"emsg" | b"prft"
                | b"uuid" | b"pdin" | b"mfra" | b"meta" | b"udta" | b"wide" => {
                    self.skip_until = self.at + size;
                }
                _ => return Err("this is not MP4"),
            }
        }
    }

    fn drop_to(&mut self, at: u64) {
        let count = (at.saturating_sub(self.at) as usize).min(self.bytes.len() - self.done);
        self.done += count;
        self.at += count as u64;
    }

    /// Notes where each sample of a fragment will be.
    fn fragment(&mut self, moof: &[u8], size: u64) -> Result<()> {
        if self.tracks.is_empty() {
            return Err("a piece came before the start of the film");
        }
        let mut all: Vec<Pending> = Vec::new();
        for (name, traf) in parts(moof)? {
            if &name != b"traf" {
                continue;
            }
            let mut head = Bytes(need(traf, &[b"tfhd"])?);
            let (_, flags) = head.full()?;
            let id = head.u32()?;
            let Some(number) = self.tracks.iter().position(|track| track.id == id) else {
                continue;
            };
            let track = &mut self.tracks[number];
            if flags & 1 != 0 {
                return Err("a piece that only fits into a whole file");
            }
            if flags & 2 != 0 {
                head.u32()?;
            }
            let mut or = |bit, usual| {
                if flags & bit != 0 {
                    head.u32()
                } else {
                    Ok(usual)
                }
            };
            let (length, usual_size) = (or(8, track.length)?, or(16, track.size)?);
            let usual_flags = or(32, track.flags)?;
            if let Some(time) = part(traf, &[b"tfdt"])? {
                let mut time = Bytes(time);
                let (version, _) = time.full()?;
                track.next = i64::try_from(time.long(version)?).map_err(|_| SHORT)?;
            }
            let mut at = self.at + size + 8;
            for (name, trun) in parts(traf)? {
                if &name != b"trun" {
                    continue;
                }
                let mut trun = Bytes(trun);
                let (version, flags) = trun.full()?;
                let count = trun.u32()? as usize;
                if count + all.len() > MAX_SAMPLES {
                    return Err("too many samples in one piece");
                }
                if flags & 1 != 0 {
                    let from = i64::from(trun.u32()? as i32);
                    at = self.at.checked_add_signed(from).ok_or(SHORT)?;
                }
                let first = if flags & 4 != 0 {
                    Some(trun.u32()?)
                } else {
                    None
                };
                for n in 0..count {
                    let mut or = |bit, usual| {
                        if flags & bit != 0 {
                            trun.u32()
                        } else {
                            Ok(usual)
                        }
                    };
                    let length = or(0x100, length)?;
                    let size = u64::from(or(0x200, usual_size)?);
                    let usual = first.filter(|_| n == 0).unwrap_or(usual_flags);
                    let sample = or(0x400, usual)?;
                    let later = or(0x800, 0)?;
                    let later = if version == 0 {
                        later.into()
                    } else {
                        (later as i32).into()
                    };
                    if size > MAX_SAMPLE {
                        return Err("a sample is too long");
                    }
                    let decode = track.next - track.skip;
                    let time = |value: i64| in_time(value, track.scale);
                    let raw = Raw {
                        track: number,
                        time: time(decode.saturating_add(later)),
                        decode: time(decode),
                        length: time(decode.saturating_add(length.into())) - time(decode),
                        key: sample & 0x1_0000 == 0,
                        data: Vec::new(),
                    };
                    all.push(Pending { at, size, raw });
                    at += size;
                    track.next = track.next.saturating_add(length.into());
                }
            }
        }
        all.sort_by_key(|pending| pending.at);
        self.pending = all.into();
        Ok(())
    }
}
