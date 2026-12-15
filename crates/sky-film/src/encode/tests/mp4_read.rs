//! A strict little MP4 reader, to check the muxer without any other program.

use super::super::aac::{AacTrack, PACKET};
use super::super::h264::ParameterSets;
use super::super::mp4::{Mp4Writer, Sample};
use super::*;

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes(b[at..at + 2].try_into().unwrap())
}

/// Splits `b` into boxes. Fails if any length does not add up.
fn boxes(b: &[u8]) -> Vec<(String, &[u8])> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let kind = String::from_utf8(b[at + 4..at + 8].to_vec()).unwrap();
        let (head, len) = match u32_at(b, at) {
            1 => (16, u64::from_be_bytes(b[at + 8..at + 16].try_into().unwrap()) as usize),
            n => (8, n as usize),
        };
        assert!(len >= head && at + len <= b.len(), "box {kind} at {at} is {len} bytes long");
        found.push((kind, &b[at + head..at + len]));
        at += len;
    }
    found
}

/// Follows a path such as "mdia/minf/stbl".
fn find<'a>(b: &'a [u8], path: &str) -> &'a [u8] {
    path.split('/').fold(b, |b, name| {
        let all = boxes(b);
        all.iter().find(|(kind, _)| kind == name).unwrap_or_else(|| panic!("no {name} of {path}")).1
    })
}

/// A list of 32-bit numbers after version, flags and a count.
fn table(b: &[u8], columns: usize) -> Vec<Vec<u32>> {
    let rows = u32_at(b, 4) as usize;
    assert_eq!(b.len(), 8 + rows * columns * 4);
    (0..rows).map(|r| (0..columns).map(|c| u32_at(b, 8 + (r * columns + c) * 4)).collect()).collect()
}

pub(super) struct Track {
    pub timescale: u32,
    /// Where each sample lies in the file.
    pub samples: Vec<std::ops::Range<usize>>,
    /// Ticks per sample.
    pub delta: u32,
    pub keys: Vec<u32>,
    /// Edit list entry: shown ticks of the film clock, and the first tick of the track used.
    pub edit: Option<(u32, u32)>,
    /// The sample entry's box name and its contents.
    pub entry: (String, Vec<u8>),
}

pub(super) struct Film {
    pub timescale: u32,
    pub duration: u32,
    pub video: Track,
    pub sound: Option<Track>,
}

pub(super) fn read(file: &[u8]) -> Film {
    let top = boxes(file);
    let order: Vec<&str> = top.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(order, ["ftyp", "moov", "mdat"], "the index has to come first");
    let moov = top[1].1;
    let mdat = top[2].1.as_ptr() as usize - file.as_ptr() as usize..file.len();
    let mvhd = find(moov, "mvhd");
    let mut tracks = boxes(moov).into_iter().filter(|(kind, _)| kind == "trak").map(|(_, b)| track(b, &mdat));
    let film = Film {
        timescale: u32_at(mvhd, 12),
        duration: u32_at(mvhd, 16),
        video: tracks.next().unwrap(),
        sound: tracks.next(),
    };
    assert_eq!(mvhd.len(), 100);
    // Samples must fill the data exactly, without gaps or overlaps.
    let mut all = film.video.samples.clone();
    all.extend(film.sound.iter().flat_map(|s| s.samples.clone()));
    all.sort_by_key(|r| r.start);
    let mut at = mdat.start;
    for r in all {
        assert_eq!(r.start, at);
        at = r.end;
    }
    assert_eq!(at, mdat.end);
    film
}

fn track(b: &[u8], mdat: &std::ops::Range<usize>) -> Track {
    assert_eq!(find(b, "tkhd").len(), 84);
    let mdhd = find(b, "mdia/mdhd");
    let stbl = find(b, "mdia/minf/stbl");
    let has = |name: &str| boxes(stbl).iter().any(|(kind, _)| kind == name);
    let sizes = find(stbl, "stsz");
    assert_eq!(u32_at(sizes, 4), 0);
    let sizes: Vec<usize> =
        (0..u32_at(sizes, 8) as usize).map(|i| u32_at(sizes, 12 + i * 4) as usize).collect();
    let chunks: Vec<usize> = if has("co64") {
        let b = find(stbl, "co64");
        (0..u32_at(b, 4) as usize)
            .map(|i| u64::from_be_bytes(b[8 + i * 8..16 + i * 8].try_into().unwrap()) as usize)
            .collect()
    } else {
        table(find(stbl, "stco"), 1).into_iter().map(|r| r[0] as usize).collect()
    };
    let runs = table(find(stbl, "stsc"), 3);
    let mut samples = Vec::new();
    for (i, &start) in chunks.iter().enumerate() {
        let run = runs.iter().rev().find(|r| r[0] as usize <= i + 1).unwrap();
        let mut at = start;
        for _ in 0..run[1] {
            let len = sizes[samples.len()];
            assert!(at >= mdat.start && at + len <= mdat.end, "a sample lies outside the data");
            samples.push(at..at + len);
            at += len;
        }
    }
    assert_eq!(samples.len(), sizes.len());
    let times = table(find(stbl, "stts"), 2);
    assert_eq!(times.len(), 1);
    assert_eq!(times[0][0] as usize, samples.len());
    let edit = boxes(b).iter().any(|(kind, _)| kind == "edts").then(|| {
        let rows = table(find(b, "edts/elst"), 3);
        assert_eq!((rows.len(), rows[0][2]), (1, 0x10000));
        (rows[0][0], rows[0][1])
    });
    let entry = boxes(&find(stbl, "stsd")[8..]).remove(0);
    Track {
        timescale: u32_at(mdhd, 12),
        samples,
        delta: times[0][1],
        keys: if has("stss") { table(find(stbl, "stss"), 1).into_iter().map(|r| r[0]).collect() } else { vec![] },
        edit,
        entry: (entry.0, entry.1.to_vec()),
    }
}

#[test]
fn built_in_file_is_well_formed() {
    let dir = Scratch::new("structure");
    let path = dir.file("film.mp4");
    let settings = VideoSettings { width: 320, height: 180, fps: Fps::F23_976, ..Default::default() };
    let done = export(&path, &settings, Backend::BuiltIn, 70);
    assert_eq!(dir.list(), ["film.mp4"], "temporary files stay behind");
    let file = std::fs::read(&path).unwrap();
    assert_eq!(done.bytes, file.len() as u64);
    assert_eq!(done.frames, 70);

    let film = read(&file);
    assert_eq!((film.video.timescale, film.video.delta), (24_000, 1001));
    assert_eq!(film.video.samples.len(), 70);
    assert_eq!(film.duration, 70 * 1001);
    // A key frame about every second, and each is where the index says.
    assert_eq!(film.video.keys, [1, 25, 49]);
    for (i, r) in film.video.samples.iter().enumerate() {
        let mut nals = Vec::new();
        let mut at = r.start;
        while at < r.end {
            nals.push(file[at + 4] & 31);
            at += 4 + u32_at(&file, at) as usize;
        }
        assert_eq!(at, r.end);
        let key = film.video.keys.contains(&(i as u32 + 1));
        assert_eq!(nals, [if key { 5 } else { 1 }], "frame {i}");
    }
    // Size, High profile, and BT.709 in limited range.
    let (kind, entry) = &film.video.entry;
    assert_eq!(kind, "avc1");
    assert_eq!((u16_at(entry, 24), u16_at(entry, 26)), (320, 180));
    let avcc = find(&entry[78..], "avcC");
    assert_eq!((avcc[0], avcc[1], avcc[4], avcc[5]), (1, 100, 0xFF, 0xE1));
    assert_eq!(find(&entry[78..], "colr"), b"nclx\0\x01\0\x01\0\x01\0");

    // The sound is cut to the pictures, and starts after the encoder's run-in.
    let sound = film.sound.unwrap();
    assert_eq!((sound.timescale, sound.delta), (48_000, PACKET));
    assert_eq!(sound.edit, Some((70 * 1001, 1024)));
    let needed = (70.0f64 * 1001.0 / 24_000.0 * 48_000.0 + 1024.0) / 1024.0;
    assert_eq!(sound.samples.len(), needed.ceil() as usize);
    let (kind, entry) = &sound.entry;
    assert_eq!(kind, "mp4a");
    let esds = find(&entry[28..], "esds");
    // AAC-LC, 48 kHz, stereo.
    assert!(esds.windows(4).any(|w| w == [0x05, 2, 0x11, 0x90]), "{esds:x?}");
}

#[test]
fn files_past_4_gb_use_long_offsets() {
    let dir = Scratch::new("long");
    let (side, target) = (dir.file("side"), dir.file("film.mp4"));
    let sound = AacTrack {
        data: vec![7; 50 * 10],
        sizes: vec![10; 50],
        priming: 1024,
        samples: 48_000,
        config: vec![0x11, 0x90],
    };
    let mut mp4 = Mp4Writer::create(&side, Fps::F30, Some(sound)).unwrap();
    mp4.wide = true;
    for group in 0..3 {
        let pictures: Vec<Sample> =
            (0..10).map(|i| Sample { data: vec![group as u8; 100 + i], key: i == 0 }).collect();
        mp4.push(&pictures).unwrap();
    }
    let sets = ParameterSets { sps: vec![0x67, 100, 0, 30, 1, 2], pps: vec![0x68, 1] };
    mp4.finish(&side, &target, (64, 64), &sets, &|| Ok(())).unwrap();
    let file = std::fs::read(&target).unwrap();
    let film = read(&file);
    assert_eq!(film.timescale, 15_360);
    assert_eq!(film.video.samples.len(), 30);
    assert_eq!(file[film.video.samples[25].clone()], [2; 105]);
    assert_eq!(film.sound.unwrap().samples.len(), 48);
}
