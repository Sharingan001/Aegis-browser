use super::*;

// Made for these tests, four seconds each. The upper quarter gets brighter with every second.
const H264: &[u8] = include_bytes!("../../tests/media/pieces-h264.mp4");
const VP9: &[u8] = include_bytes!("../../tests/media/pieces-vp9.webm");
const AV1: &[u8] = include_bytes!("../../tests/media/pieces-av1.mp4");
const AAC: &[u8] = include_bytes!("../../tests/media/pieces-aac.mp4");

fn usual() -> Placing {
    Placing {
        offset: 0,
        window: 0..Time::MAX,
        in_a_row: false,
    }
}

fn film(container: Container, data: &[u8]) -> (Arc<Film>, usize) {
    let film = Film::new(1);
    let buffer = film.add_buffer(container);
    film.add(buffer, data, &mut usual()).unwrap();
    (film, buffer)
}

fn all(film: &Film, kind: Kind, from: Time) -> Vec<Sample> {
    let mut place = Place::new(from);
    let mut all = Vec::new();
    while let Next::Sample(sample) = film.next(kind, &mut place) {
        all.push(sample);
    }
    all
}

fn seconds(ranges: &[Range<Time>]) -> Vec<(f64, f64)> {
    let round = |time| (time as f64 / 1e5).round() / 10.0;
    ranges
        .iter()
        .map(|r| (round(r.start), round(r.end)))
        .collect()
}

#[test]
fn each_kind_of_film_is_read() {
    for (container, data, codec, count) in [
        (Container::Mp4, H264, Codec::H264, 120),
        (Container::WebM, VP9, Codec::Vp9, 120),
        (Container::Mp4, AV1, Codec::Av1, 120),
        (Container::Mp4, AAC, Codec::Aac, 188),
    ] {
        let (whole, buffer) = film(container, data);
        assert_eq!(seconds(&whole.buffered(buffer)), [(0.0, 4.0)], "{codec:?}");
        let samples = all(&whole, codec.kind(), 0);
        assert_eq!(samples.len(), count, "{codec:?}");
        let format = &samples[0].format;
        assert_eq!(format.codec, codec);
        if codec == Codec::Aac {
            assert_eq!((format.rate, format.channels), (48_000, 2));
            assert_eq!(format.config, [0x11, 0x90]);
        } else {
            assert_eq!((format.width, format.height), (320, 240));
            assert_eq!(samples.iter().filter(|s| s.key).count(), 4);
        }
        // The same, however it is cut.
        for size in [1, 7, 1000, 16 * 1024] {
            let cut = Film::new(2);
            let buffer = cut.add_buffer(container);
            for part in data.chunks(size) {
                cut.add(buffer, part, &mut usual()).unwrap();
            }
            let again = all(&cut, codec.kind(), 0);
            let same = |(a, b): (&Sample, &Sample)| a.time == b.time && a.data == b.data;
            assert!(
                again.len() == count && again.iter().zip(&samples).all(same),
                "{size}"
            );
        }
    }
}

/// The start of a film, and its pieces of one second each.
fn pieces(data: &[u8]) -> Vec<&[u8]> {
    let mut places: Vec<usize> = (4..data.len() - 4)
        .filter(|n| &data[*n..n + 4] == b"moof")
        .map(|n| n - 4)
        .collect();
    places.insert(0, 0);
    places.push(data.len());
    places.windows(2).map(|w| &data[w[0]..w[1]]).collect()
}

#[test]
fn pieces_have_their_places() {
    let cut = pieces(H264);
    let film = Film::new(3);
    let buffer = film.add_buffer(Container::Mp4);
    let add = |n: usize| film.add(buffer, cut[n], &mut usual()).unwrap();
    assert!(add(0).start.is_some());
    // The last first, and then the first.
    add(4);
    assert_eq!(seconds(&film.buffered(buffer)), [(3.0, 4.0)]);
    let mut place = Place::new(0);
    assert!(matches!(film.next(Kind::Picture, &mut place), Next::Wait));
    add(1);
    assert_eq!(seconds(&film.buffered(buffer)), [(0.0, 1.0), (3.0, 4.0)]);
    let mut count = 0;
    while let Next::Sample(sample) = film.next(Kind::Picture, &mut place) {
        assert!(sample.time < SECOND);
        count += 1;
    }
    // It waits at the gap, and goes on when that is filled.
    assert_eq!(count, 30);
    add(2);
    add(3);
    assert_eq!(seconds(&film.buffered(buffer)), [(0.0, 4.0)]);
    while let Next::Sample(_) = film.next(Kind::Picture, &mut place) {
        count += 1;
    }
    assert_eq!(count, 120);
    assert!(matches!(film.next(Kind::Picture, &mut place), Next::Wait));
    film.set_ended(true);
    assert!(matches!(film.next(Kind::Picture, &mut place), Next::End));

    // A jump begins at the last picture that needs no other.
    let from = all(&film, Kind::Picture, 2 * SECOND + SECOND / 2);
    assert!(from[0].key && from[0].time == 2 * SECOND && from.len() == 60);

    // What needs a removed picture goes as well.
    film.remove(buffer, SECOND + SECOND / 2..2 * SECOND);
    assert_eq!(seconds(&film.buffered(buffer)), [(0.0, 1.5), (2.0, 4.0)]);
    film.remove(buffer, 0..Time::MAX);
    assert_eq!((film.buffered(buffer), film.bytes()), (vec![], 0));
}

#[test]
fn another_quality_takes_the_place() {
    let cut = pieces(H264);
    let (film, buffer) = film(Container::Mp4, H264);
    let mut place = Place::new(0);
    for _ in 0..45 {
        assert!(matches!(
            film.next(Kind::Picture, &mut place),
            Next::Sample(_)
        ));
    }
    let bytes = film.bytes();
    // Seconds two to four come once more, with a new start. The player is in the middle of the second.
    film.add(
        buffer,
        &[cut[0], cut[2], cut[3], cut[4]].concat(),
        &mut usual(),
    )
    .unwrap();
    assert_eq!(film.bytes(), bytes);
    let Next::Sample(sample) = film.next(Kind::Picture, &mut place) else {
        panic!("no picture");
    };
    assert!(sample.key && sample.time == SECOND, "{}", sample.time);

    // A piece that begins inside of another one.
    let mut later = Placing {
        offset: SECOND / 2,
        ..usual()
    };
    film.add(buffer, &[cut[0], cut[1]].concat(), &mut later)
        .unwrap();
    let times: Vec<Time> = all(&film, Kind::Picture, 0)
        .iter()
        .map(|s| s.time)
        .collect();
    // The rest of the old second cannot be decoded any more.
    let (before, after) = times.split_at(45);
    assert_eq!(after[0], 2 * SECOND);
    assert!(
        before
            .windows(2)
            .all(|t| (30_000..37_000).contains(&(t[1] - t[0]))),
        "{times:?}"
    );
    assert_eq!(seconds(&film.buffered(buffer)), [(0.0, 1.5), (2.0, 4.0)]);
}

#[test]
fn pieces_can_be_moved_and_cut() {
    let cut = pieces(H264);
    let film = Film::new(4);
    let buffer = film.add_buffer(Container::Mp4);
    let start = [cut[0], cut[3]].concat();
    let mut moved = Placing {
        offset: 8 * SECOND,
        ..usual()
    };
    film.add(buffer, &start, &mut moved).unwrap();
    assert_eq!(seconds(&film.buffered(buffer)), [(10.0, 11.0)]);
    // One after the other, although both say that they are the third second.
    let mut row = Placing {
        in_a_row: true,
        offset: -2 * SECOND,
        ..usual()
    };
    film.remove(buffer, 0..Time::MAX);
    film.add(buffer, &start, &mut row).unwrap();
    film.add(buffer, cut[3], &mut row).unwrap();
    assert_eq!(seconds(&film.buffered(buffer)), [(0.0, 2.0)]);
    // Only what lies inside.
    film.remove(buffer, 0..Time::MAX);
    let mut window = Placing {
        window: 0..2 * SECOND + SECOND / 2,
        ..usual()
    };
    film.add(buffer, H264, &mut window).unwrap();
    assert_eq!(seconds(&film.buffered(buffer)), [(0.0, 2.5)]);
}

#[test]
fn sound_and_picture_are_played_together() {
    let film = Film::new(5);
    let (picture, sound) = (
        film.add_buffer(Container::Mp4),
        film.add_buffer(Container::Mp4),
    );
    assert!(film.formats().is_none());
    film.add(picture, H264, &mut usual()).unwrap();
    assert!(film.formats().is_none(), "the sound may still come");
    let cut = pieces(AAC);
    film.add(sound, &[cut[0], cut[1], cut[2]].concat(), &mut usual())
        .unwrap();
    assert!(film.formats().unwrap().iter().all(Option::is_some));
    assert_eq!(seconds(&film.playable()), [(0.0, 1.8)]);
    film.add(sound, &[cut[3], cut[4]].concat(), &mut usual())
        .unwrap();
    film.set_ended(true);
    assert_eq!(film.playable(), std::slice::from_ref(&(0..film.end())));
    assert_eq!(find(5).unwrap().bytes(), film.bytes());
    film.remove_buffer(sound);
    assert!(matches!(
        film.next(Kind::Sound, &mut Place::new(0)),
        Next::End
    ));
    drop(film);
    assert!(find(5).is_none());
}

#[test]
fn a_full_buffer_forgets_what_is_over() {
    let (film, buffer) = film(Container::Mp4, AAC);
    assert!(film.make_room(buffer, 1000, 4 * SECOND));
    assert!(
        !film.make_room(buffer, ROOM_FOR_SOUND, 4 * SECOND),
        "nothing is over for long"
    );
    assert_eq!(film.buffered(buffer).len(), 1);
    assert!(film.make_room(buffer, ROOM_FOR_SOUND - 1000, 14 * SECOND));
    assert!(film.bytes() < 1000);
}

/// Long before a buffer is full, it forgets what somebody watched a while ago, and nothing else.
#[test]
fn a_long_film_does_not_fill_its_room() {
    let (film, buffer) = film(Container::Mp4, AAC);
    let all = film.bytes();
    assert!(film.make_room(buffer, TIDY_SOUND - all, 90 * SECOND));
    assert_eq!(film.bytes(), all, "there is little yet");
    assert!(film.make_room(buffer, TIDY_SOUND, 25 * SECOND));
    assert_eq!(film.bytes(), all, "somebody may jump back to it");
    assert!(film.make_room(buffer, TIDY_SOUND, 34 * SECOND));
    assert!(film.bytes() < 1000);
}

#[test]
fn damaged_pieces_are_refused() {
    let add = |container, data: &[u8]| {
        let film = Film::new(6);
        let buffer = film.add_buffer(container);
        let result = film.add(buffer, data, &mut usual());
        // Whatever came of it, nothing here may stop the program.
        film.playable();
        all(&film, Kind::Picture, 0);
        result.map(|_| ())
    };
    for wrong in [&b"<html>Sign in to the network</html>"[..], &[0; 64], VP9] {
        assert!(add(Container::Mp4, wrong).is_err());
    }
    assert!(add(Container::WebM, H264).is_err());
    assert!(add(Container::Mp4, pieces(H264)[1]).is_err(), "no start");
    // Each byte of the descriptions wrong once, in several ways.
    for (container, data) in [
        (Container::Mp4, H264),
        (Container::Mp4, AAC),
        (Container::WebM, VP9),
    ] {
        let mut data = data[..12_000].to_vec();
        for n in 0..2500 {
            let right = data[n];
            for wrong in [0, 1, 0x7f, 0x80, 0xff, right ^ 1] {
                data[n] = wrong;
                let _ = add(container, &data);
            }
            data[n] = right;
        }
    }
    // A film that is not worth its size.
    let mut huge = b"\0\0\0\x01mdat".to_vec();
    huge.extend(u64::MAX.to_be_bytes());
    assert!(add(Container::Mp4, &huge).is_err());
}

#[test]
fn large_films_are_known_by_their_type() {
    for (kind, large) in [
        ("video/webm; codecs=\"vp9\"", false),
        (
            "video/webm; codecs=\"vp9\"; width=1920; height=1080; framerate=60",
            false,
        ),
        (
            "video/webm; codecs=\"vp9\"; width=2560; height=1440; framerate=30",
            false,
        ),
        (
            "video/webm; codecs=\"vp9\"; width=2560; height=1440; framerate=60",
            true,
        ),
        (
            "video/webm; codecs=\"vp9\"; Width=\"3840\"; height=2160",
            true,
        ),
        ("video/webm; codecs=\"vp9\"; width=x; height=2160", false),
    ] {
        assert_eq!(is_large(kind), large, "{kind}");
    }
}

#[test]
fn only_what_can_be_played_is_promised() {
    let mp4 = Some((Container::Mp4, vec![Codec::H264, Codec::Aac]));
    assert_eq!(
        understands("video/mp4; codecs=\"avc1.64002A, mp4a.40.2\""),
        mp4
    );
    let webm = Some((Container::WebM, vec![Codec::Vp9]));
    for good in [
        "video/webm; codecs=\"vp9\"",
        "Video/WebM;codecs=vp09.00.51.08.01.01.01.01.00; width=3840; height=2160; framerate=60",
        "video/webm; codecs=\"vp9\"; eotf=bt709; bitrate=20000000",
    ] {
        assert_eq!(understands(good), webm, "{good}");
    }
    assert_eq!(understands("video/mp4").unwrap().1, []);
    for bad in [
        "",
        "video/ogg",
        "audio/webm; codecs=\"opus\"",
        "video/webm; codecs=\"vp9, opus\"",
        "video/webm; codecs=\"vp9.2\"",
        "video/webm; codecs=\"vp09.02.51.10\"",
        "video/webm; codecs=\"vp9\"; width=99999",
        "video/webm; codecs=\"vp9\"; width=x",
        "video/webm; codecs=\"vp9\"; framerate=9999",
        "video/webm; codecs=\"vp9\"; eotf=smpte2084",
        "video/webm; codecs=\"vp9\"; cryptoblockformat=subsample",
        "video/webm; codecs=\"avc1.64002A\"",
        "video/mp4; codecs=\"av01.0.12M.10\"",
        "video/mp4; codecs=\"avc1.6E0033\"",
        "video/mp4; codecs=\"hvc1.1.6.L93.B0\"",
        "video/mp4; codecs=\"\"",
        "video/mp4; codecs",
    ] {
        assert_eq!(understands(bad), None, "{bad}");
    }
}

#[test]
fn what_a_camera_sees_is_checked_and_never_kept() {
    use std::time::Duration;

    use crate::live::{Live, Look, Seen, find};

    let sent = |width: u32, height: u32, points: usize| {
        let mut bytes = [width.to_le_bytes(), height.to_le_bytes()].concat();
        bytes.extend(vec![7; points]);
        bytes
    };
    assert_eq!(Look::read(sent(4, 2, 12)).unwrap().data, [7; 12]);
    for wrong in [
        sent(4, 2, 11),
        sent(4, 2, 13),
        sent(3, 2, 9),
        sent(0, 2, 0),
        sent(u32::MAX, u32::MAX, 0),
        sent(8192, 2, 24576),
        vec![1, 2, 3],
        Vec::new(),
    ] {
        assert!(Look::read(wrong).is_none());
    }
    let live = Live::new(5);
    let long = Duration::from_millis(1);
    assert!(matches!(live.next(0, long), Seen::Nothing));
    for _ in 0..3 {
        live.show(Look::read(sent(4, 2, 12)).unwrap());
    }
    // The newest one, and only once.
    let Seen::New(number, _) = live.next(0, long) else {
        panic!("no picture");
    };
    assert_eq!(number, 3);
    assert!(matches!(live.next(number, long), Seen::Nothing));
    live.add_track();
    assert!(!live.drop_track() && live.drop_track());
    live.end();
    live.show(Look::read(sent(4, 2, 12)).unwrap());
    assert!(matches!(live.next(0, long), Seen::Ended) && live.size().is_none());
    assert!(find(5).is_some());
    drop(live);
    assert!(find(5).is_none());
}

/// A picture in two parts is never mistaken for one in red, green and blue, and the painter never
/// gets one that it has no place for.
#[test]
fn only_large_pictures_come_in_two_parts() {
    use planes::{Matrix, Meaning};
    for small in [(64, 64), (1024, 576), (1023, 2000), (4098, 100), (2, 1)] {
        assert_eq!(planes::size(small.0, small.1), None, "{small:?}");
    }
    let (width, height) = (1280, 719);
    let size = planes::size(width, height).unwrap();
    assert_eq!(size, 1280 * 719 + 1280 * 360 + 2);
    let mut data = vec![7; size];
    data[1280 * 719..].fill(9);
    let meaning = Meaning {
        matrix: Matrix::Bt709,
        full: true,
    };
    planes::seal(&mut data, meaning);
    let parts = planes::split(&data, width, height).unwrap();
    assert!(parts.lights.iter().all(|light| *light == 7));
    assert!(parts.tints.iter().all(|tint| *tint == 9));
    assert_eq!((parts.tints.len(), parts.meaning), (1280 * 360, meaning));
    assert!(planes::split(&data[1..], width, height).is_none());
    assert!(planes::split(&vec![0; 1280 * 719 * 4], width, height).is_none());
}

/// What is kept up to date with each sample is what counting all of them would give, in any order and
/// after anything was removed (D-098).
#[test]
fn the_parts_are_right_without_counting_all() {
    let (film, _) = film(Container::Mp4, H264);
    let Next::Sample(like) = film.next(Kind::Picture, &mut Place::new(0)) else {
        panic!("no picture")
    };
    let sample = |time: Time, length: Time, key: bool| Sample {
        time,
        decode: time,
        length,
        key,
        ..like.clone()
    };
    // One after the other, nothing is counted.
    let mut track = Track::new(like.format.clone());
    for n in 0..5000 {
        track.put(sample(n * SECOND / 60, SECOND / 60, n % 60 == 0));
        assert!(!track.recount && track.ranges.len() == 1);
    }
    assert_eq!(track.ranges, track.counted());

    let mut state = 7_u64;
    let mut number = |below: u64| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ((state >> 33) % below) as Time
    };
    let (mut kept, mut counted) = (0, 0);
    for _ in 0..60 {
        let mut track = Track::new(like.format.clone());
        for _ in 0..200 {
            match number(12) {
                0 => {
                    let from = number(90) * SECOND;
                    track.remove(from..from + number(8) * SECOND);
                }
                1 => track.forget(number(40) * SECOND),
                2 => track.run = None,
                _ => {
                    // Some touch, some leave a small or a large gap, some lie in others.
                    let time = number(900) * SECOND / 10 + number(3) * JOINED / 2;
                    let length = SECOND / 20 + number(5) * SECOND / 20;
                    track.put(sample(time, length, number(3) > 0));
                }
            }
            match track.recount {
                true => counted += 1,
                false => kept += 1,
            }
            track.look();
            assert_eq!(track.ranges, track.counted());
            let bytes: usize = track.samples.values().map(|s| s.data.len()).sum();
            assert_eq!(track.bytes, bytes);
        }
    }
    assert!(kept > 2000 && counted > 500, "{kept} kept, {counted} counted");
}
