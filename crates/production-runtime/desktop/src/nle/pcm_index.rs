//! Random-access stereo PCM for private monitoring. Accept only the standard
//! 48 kHz sidecar WAV or a self-contained Sony XAVC 'twos' track with an
//! identity edit. Anything else stays on the normal FFmpeg path.
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

pub(super) struct Source {
    file: File,
    // First sample and file offset of each contiguous run of stereo frames.
    chunks: Vec<(u64, u64)>,
    samples: u64,
    big_endian: bool,
}

impl Source {
    pub(super) fn open(path: &Path) -> Option<Self> {
        if !path.is_absolute() || !path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let mut file = File::open(path).ok()?;
        let length = file.metadata().ok()?.len();
        let mut header = [0; 44];
        file.read_exact(&mut header).ok()?;
        if &header[..4] == b"RIFF" {
            let word = |i: usize| u32::from_le_bytes(header[i..i + 4].try_into().unwrap()) as u64;
            if word(4) != length - 8
                || &header[8..16] != b"WAVEfmt "
                || word(16) != 16
                || header[20..24] != [1, 0, 2, 0]
                || word(24) != 48000
                || word(28) != 192000
                || header[32..36] != [4, 0, 16, 0]
                || &header[36..40] != b"data"
                || word(40) != length - 44
                || length % 4 != 0
            {
                return None;
            }
            return Some(Self {
                file,
                chunks: vec![(0, 44)],
                samples: (length - 44) / 4,
                big_endian: false,
            });
        }
        if &header[4..12] != b"ftypXAVC" {
            return None;
        }
        // Skip the camera's large media payload, including 64-bit box sizes.
        let mut offset = 0;
        let mut media = None;
        for _ in 0..8 {
            file.seek(SeekFrom::Start(offset)).ok()?;
            let mut head = [0; 16];
            file.read_exact(&mut head).ok()?;
            let (len, header_len) = match be(&head, 0)? {
                1 => (u64::from_be_bytes(head[8..].try_into().ok()?), 16),
                size => (u64::from(size), 8),
            };
            let next = offset.checked_add(len)?;
            if len < header_len || next > length {
                return None;
            }
            let start = offset + header_len;
            match &head[4..8] {
                b"mdat" if media.is_none() => media = Some(start..next),
                b"moov" if next - start <= 2 * 1024 * 1024 => {
                    file.seek(SeekFrom::Start(start)).ok()?;
                    let mut movie = vec![0; (next - start) as usize];
                    file.read_exact(&mut movie).ok()?;
                    let (chunks, samples) = index(&movie, media?)?;
                    return Some(Self {
                        file,
                        chunks,
                        samples,
                        big_endian: true,
                    });
                }
                b"ftyp" | b"uuid" | b"free" => (),
                _ => return None,
            }
            offset = next;
        }
        None
    }

    // A final video frame may extend a fraction beyond the last audio sample.
    // Pad with silence there, never read into the next interleaved video chunk.
    pub(super) fn read(&mut self, mut at: u64, bytes: &mut [u8]) -> io::Result<()> {
        if bytes.len() % 4 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Partial stereo sample",
            ));
        }
        let mut rest = &mut bytes[..];
        while !rest.is_empty() && at < self.samples {
            let i = self.chunks.partition_point(|&(sample, _)| sample <= at);
            let (sample, offset) = self.chunks[i - 1];
            let end = self.chunks.get(i).map_or(self.samples, |c| c.0);
            let count = (end - at).min((rest.len() / 4) as u64);
            self.file
                .seek(SeekFrom::Start(offset + (at - sample) * 4))?;
            let (run, next) = rest.split_at_mut(count as usize * 4);
            self.file.read_exact(run)?;
            at += count;
            rest = next;
        }
        rest.fill(0);
        if self.big_endian {
            for v in bytes.chunks_exact_mut(2) {
                v.swap(0, 1);
            }
        }
        Ok(())
    }
}

fn be(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

// Nested camera metadata uses ordinary 32-bit atom lengths. Fail closed on
// malformed sizes. Never search for identifiers within arbitrary payloads.
fn take<'a>(container: &mut &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    loop {
        let length = be(container, 0)? as usize;
        let payload = container.get(8..length)?;
        let matches = container.get(4..8)? == kind;
        *container = container.get(length..)?;
        if matches {
            return Some(payload);
        }
    }
}
fn atom<'a>(mut bytes: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    take(&mut bytes, kind)
}

type Index = (Vec<(u64, u64)>, u64);

fn index(mut movie: &[u8], media: std::ops::Range<u64>) -> Option<Index> {
    let mvhd = atom(movie, b"mvhd")?;
    if be(mvhd, 0)? != 0 || be(mvhd, 12)? != 48000 {
        return None;
    }
    loop {
        let track = take(&mut movie, b"trak")?;
        let mdia = atom(track, b"mdia")?;
        if atom(mdia, b"hdlr")?.get(8..12)? != b"soun" {
            continue;
        }
        let elst = atom(atom(track, b"edts")?, b"elst")?;
        let mdhd = atom(mdia, b"mdhd")?;
        let table = atom(atom(mdia, b"minf")?, b"stbl")?;
        let desc = atom(table, b"stsd")?;
        let size = atom(table, b"stsz")?;
        let timing = atom(table, b"stts")?;
        let samples = be(size, 8)?;
        if samples == 0
            || be(mdhd, 0)? != 0
            || be(mdhd, 12)? != 48000
            || be(mdhd, 16)? != samples
            || be(elst, 0)? != 0
            || be(elst, 4)? != 1
            || be(elst, 8)? != samples
            || be(elst, 12)? != 0
            || be(elst, 16)? != 65536
            || be(desc, 4)? != 1
            || be(desc, 8)? != 36
            || desc.get(12..16)? != b"twos"
            || be(desc, 20)? != 1
            || be(desc, 24)? != 0
            || be(desc, 32)? != 0x0002_0010
            || be(desc, 40)? != 48000 << 16
            || be(size, 4)? != 4
            || be(timing, 4)? != 1
            || be(timing, 8)? != samples
            || be(timing, 12)? != 1
            || atom(table, b"ctts").is_some()
        {
            return None;
        }
        return extents(
            atom(table, b"stco")?,
            atom(table, b"stsc")?,
            media,
            u64::from(samples),
        );
    }
}

fn extents(
    offsets: &[u8],
    runs: &[u8],
    media: std::ops::Range<u64>,
    samples: u64,
) -> Option<Index> {
    let count = be(offsets, 4)? as usize;
    let entries = be(runs, 4)? as usize;
    if !(1..=4096).contains(&count)
        || !(1..=count).contains(&entries)
        || offsets.len() != 8 + count * 4
        || runs.len() != 8 + entries * 12
    {
        return None;
    }
    let mut chunks = Vec::with_capacity(count);
    let mut sample = 0;
    let mut last = media.start;
    for i in 0..entries {
        let run = 8 + i * 12;
        let first = be(runs, run)? as usize;
        let n = u64::from(be(runs, run + 4)?);
        let next = if i + 1 == entries {
            count + 1
        } else {
            be(runs, run + 12)? as usize
        };
        if first != chunks.len() + 1
            || next <= first
            || next > count + 1
            || n == 0
            || be(runs, run + 8)? != 1
        {
            return None;
        }
        for chunk in first..next {
            let offset = u64::from(be(offsets, 4 + chunk * 4)?);
            if offset < last || offset + n * 4 > media.end {
                return None;
            }
            chunks.push((sample, offset));
            last = offset + n * 4;
            sample += n;
        }
    }
    (sample == samples).then_some((chunks, samples))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interleaved_stereo_seeks_across_video_and_stops_at_eof() -> io::Result<()> {
        let words = |v: &[u32]| v.iter().flat_map(|i| i.to_be_bytes()).collect::<Vec<_>>();
        let offsets = words(&[0, 2, 0, 16]);
        let runs = words(&[0, 2, 1, 2, 1, 2, 1, 1]);
        assert!(extents(&offsets, &runs, 0..19, 3).is_none());
        assert!(extents(&offsets, &runs, 0..20, 4).is_none());
        assert!(atom(&[0; 16], b"stco").is_none());
        let (chunks, samples) = extents(&offsets, &runs, 0..20, 3).unwrap();
        let mut file = tempfile::tempfile()?;
        std::io::Write::write_all(
            &mut file,
            &words(&[0, 0x01020304, u32::MAX, u32::MAX, 0x05060708]),
        )?;
        let mut source = Source {
            file,
            chunks,
            samples,
            big_endian: true,
        };
        let mut out = [0xff; 12];
        source.read(1, &mut out)?;
        assert_eq!(out, [2, 1, 4, 3, 6, 5, 8, 7, 0, 0, 0, 0]);
        Ok(())
    }
}
