//! Plays the sound of sandboxed pages, which cannot reach the speakers themselves (D-052).
//!
//! This runs in the starter process of `sandbox`, one for each group of pages. It only takes
//! finished samples from the page, never a file. The page sends a 1 when it has something to
//! play. From then on this side asks for as many samples as the speakers need, for how many
//! channels, and says how long they wait until they are heard. The page
//! answers each time with a 1 and the samples, or with a 0 when it is done.

use std::fs::File;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient,
    IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0, eConsole, eRender,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
    WaitForSingleObject,
};

/// Samples per second, for each channel.
pub const RATE: u32 = 48_000;
/// How much sound waits in the speakers, in units of 100 nanoseconds.
const BUFFER: i64 = 600_000;

/// Serves one page process until it ends.
pub fn serve(mut asks: File, mut sound: File) {
    hurry();
    // SAFETY: once for this thread, before any other use of COM on it.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut start = [0];
    while sound.read_exact(&mut start).is_ok() && play(&mut asks, &mut sound).is_ok() {}
}

/// For a thread that has to be in time also when a film keeps every core busy. Otherwise the
/// sound has holes. It only ever works for a moment.
pub fn hurry() {
    // SAFETY: plain calls about this thread.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
}

fn play(asks: &mut impl Write, sound: &mut impl Read) -> io::Result<()> {
    let mut speakers = Speakers::open().ok();
    let mut checked = Instant::now();
    let mut asked = Instant::now();
    loop {
        // Headphones may have come or gone.
        if checked.elapsed() > Duration::from_secs(1) {
            checked = Instant::now();
            if !speakers.as_ref().is_some_and(Speakers::is_default) {
                speakers = Speakers::open().ok();
            }
        }
        let (frames, waiting) = match &speakers {
            Some(open) => match open.room() {
                Ok(room) => room,
                Err(_) => {
                    speakers = None;
                    asked = Instant::now();
                    continue;
                }
            },
            // Without speakers a video still has to run at its pace.
            None => {
                std::thread::sleep(Duration::from_millis(10));
                let frames = asked.elapsed().as_secs_f64() * f64::from(RATE);
                asked = Instant::now();
                ((frames as u32).min(RATE / 10), 0)
            }
        };
        if frames == 0 {
            continue;
        }
        let mut ask = frames.to_le_bytes().to_vec();
        ask.extend(waiting.to_le_bytes());
        let channels = speakers.as_ref().map_or(2, |open| open.channels);
        ask.extend(u32::from(channels).to_le_bytes());
        asks.write_all(&ask)?;
        let mut more = [0];
        sound.read_exact(&mut more)?;
        if more == [0] {
            return Ok(());
        }
        let mut samples = vec![0; frames as usize * usize::from(channels) * 4];
        sound.read_exact(&mut samples)?;
        if let Some(open) = &speakers
            && open.write(&samples).is_err()
        {
            speakers = None;
            asked = Instant::now();
        }
    }
}

/// The page may send anything. Louder than full, or not a number, is not passed on.
fn harmless(sample: [u8; 4]) -> f32 {
    let sample = f32::from_le_bytes(sample);
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

struct Speakers {
    all: IMMDeviceEnumerator,
    id: String,
    client: IAudioClient,
    render: IAudioRenderClient,
    wanted: HANDLE,
    size: u32,
    channels: u16,
}

fn id(device: &IMMDevice) -> windows::core::Result<String> {
    // SAFETY: the text is copied before it is given back to Windows.
    unsafe {
        let id = device.GetId()?;
        let text = String::from_utf16_lossy(id.as_wide());
        CoTaskMemFree(Some(id.0.cast()));
        Ok(text)
    }
}

impl Speakers {
    fn open() -> windows::core::Result<Self> {
        // SAFETY: plain calls with values that outlive them. The event is closed in `drop`.
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = all.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            // As many as Windows mixes for. That is 7.1 when it makes surround sound for
            // headphones out of it, as with Dolby Atmos or Windows Sonic.
            let mixes = client.GetMixFormat()?;
            let (channels, mask) = match (*mixes).nChannels {
                8.. => (8, 0x63f),
                6.. => (6, 0x3f),
                _ => (2, 0x3),
            };
            CoTaskMemFree(Some(mixes.cast()));
            let format = WAVEFORMATEXTENSIBLE {
                Format: WAVEFORMATEX {
                    wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                    nChannels: channels,
                    nSamplesPerSec: RATE,
                    nAvgBytesPerSec: RATE * u32::from(channels) * 4,
                    nBlockAlign: channels * 4,
                    wBitsPerSample: 32,
                    cbSize: (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16,
                },
                Samples: WAVEFORMATEXTENSIBLE_0 {
                    wValidBitsPerSample: 32,
                },
                dwChannelMask: mask,
                SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            };
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER,
                0,
                &format.Format,
                None,
            )?;
            let speakers = Self {
                id: id(&device)?,
                render: client.GetService()?,
                size: client.GetBufferSize()?,
                channels,
                wanted: CreateEventW(None, false, false, None)?,
                all,
                client,
            };
            speakers.client.SetEventHandle(speakers.wanted)?;
            speakers.client.Start()?;
            Ok(speakers)
        }
    }

    fn is_default(&self) -> bool {
        // SAFETY: a plain question.
        unsafe { self.all.GetDefaultAudioEndpoint(eRender, eConsole) }
            .and_then(|device| id(&device))
            .is_ok_and(|now| now == self.id)
    }

    /// Waits until there is room. Returns how many samples fit, and how many wait to be heard.
    fn room(&self) -> windows::core::Result<(u32, u32)> {
        // SAFETY: the event is open as long as `self`.
        let waiting = unsafe {
            WaitForSingleObject(self.wanted, 200);
            self.client.GetCurrentPadding()?
        };
        Ok((self.size.saturating_sub(waiting), waiting))
    }

    fn write(&self, samples: &[u8]) -> windows::core::Result<()> {
        let frames = (samples.len() / usize::from(self.channels) / 4) as u32;
        // SAFETY: Windows gives room for `frames` times `channels` of `f32`, which is what is written.
        unsafe {
            let room = self.render.GetBuffer(frames)?.cast::<f32>();
            for (n, sample) in samples.as_chunks().0.iter().enumerate() {
                room.add(n).write(harmless(*sample));
            }
            self.render.ReleaseBuffer(frames, 0)
        }
    }
}

impl Drop for Speakers {
    fn drop(&mut self) {
        // SAFETY: the event belongs to this value, and nothing uses it after `Stop`.
        unsafe {
            let _ = self.client.Stop();
            let _ = CloseHandle(self.wanted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_of_a_page_are_checked() {
        assert_eq!(harmless(0.5f32.to_le_bytes()), 0.5);
        assert_eq!(harmless(1e9f32.to_le_bytes()), 1.0);
        assert_eq!(harmless((-3f32).to_le_bytes()), -1.0);
        assert_eq!(harmless(f32::NAN.to_le_bytes()), 0.0);
        assert_eq!(harmless(f32::NEG_INFINITY.to_le_bytes()), 0.0);
    }

    #[test]
    fn asks_until_the_page_is_done() {
        // A page that gives silence once, and then stops. Works with and without speakers.
        struct Page {
            asked: Vec<u8>,
            answers: Vec<u8>,
        }
        let page = std::cell::RefCell::new(Page {
            asked: Vec::new(),
            answers: Vec::new(),
        });
        struct Asks<'a>(&'a std::cell::RefCell<Page>);
        impl Write for Asks<'_> {
            fn write(&mut self, ask: &[u8]) -> io::Result<usize> {
                let mut page = self.0.borrow_mut();
                let frames = u32::from_le_bytes(ask[..4].try_into().unwrap());
                let channels = u32::from_le_bytes(ask[8..].try_into().unwrap());
                assert!([2, 6, 8].contains(&channels));
                if page.asked.is_empty() {
                    page.answers.push(1);
                    page.answers
                        .extend(std::iter::repeat_n(0, (frames * channels) as usize * 4));
                } else {
                    page.answers.push(0);
                }
                page.asked.extend(ask);
                Ok(ask.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        struct Sound<'a>(&'a std::cell::RefCell<Page>);
        impl Read for Sound<'_> {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                let answers = &mut self.0.borrow_mut().answers;
                let n = out.len().min(answers.len());
                out[..n].copy_from_slice(&answers[..n]);
                answers.drain(..n);
                Ok(n)
            }
        }
        // SAFETY: once for this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        play(&mut Asks(&page), &mut Sound(&page)).unwrap();
        assert_eq!(page.borrow().asked.len(), 24);
        assert!(page.borrow().answers.is_empty());
    }
}
