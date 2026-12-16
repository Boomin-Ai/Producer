//! Background-only, disposable derivatives. The digest-scoped cache belongs
//! to the studio. Nothing here writes a source file or modifies an edit.
use producer_production_contract::editorial::{Asset, Word};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};

const TRANSCRIPT_BYTES: usize = 4 * 1024 * 1024;
const MAX_PEAKS: u64 = 24_000;
const MAX_TILES: u64 = 32;
const SKIM_TILES: u64 = 180;
const SKIM_BYTES: usize = 8 * 1024 * 1024;
const JPEG_BYTES: usize = 256 * 1024;

#[derive(Debug)]
pub(super) enum Analysis {
    Thumbnail(u64, Vec<u8>),
    Peaks(Vec<f32>),
    Proxy(PathBuf),
    ProxyHd(PathBuf),
    MonitorAudio(PathBuf),
    Words(Vec<Word>),
    Notice(String),
}

#[path = "proxy.rs"]
pub(super) mod proxy_cache;

// This runs on its own serial lane. Long proxies must never hold back
// another file's waveform, filmstrip, import, or speech job.
pub(super) fn proxy(
    ffmpeg: &Path,
    source: &Path,
    cache: &Path,
    asset: &Asset,
    fps: u32,
    active: &impl Fn() -> bool,
    send: impl Fn(Analysis),
) {
    if let Some(path) = proxy_cache::obtain(ffmpeg, source, cache, asset, fps, active) {
        if active() {
            send(Analysis::Proxy(path));
        }
    }
    if let Some(path) = proxy_cache::obtain_hd(ffmpeg, source, cache, asset, fps, active) {
        if active() {
            send(Analysis::ProxyHd(path));
        }
    }
}

/// A cheap first pass for every visible card. A hit on the first tile
/// never opens a decoder, even when the source volume is disconnected.
pub(super) fn cover(
    ffmpeg: &Path,
    source: &Path,
    cache: &Path,
    asset: &Asset,
    fps: u32,
    active: &impl Fn() -> bool,
    send: impl Fn(Analysis),
) -> bool {
    if !asset.video
        || !active()
        || !(1..=120).contains(&fps)
        || asset.frames == 0
        || asset.frames > u64::from(fps) * 86400
    {
        return false;
    }
    if let Some(path) = proxy_cache::cached_video(source, cache, asset, fps, false) {
        send(Analysis::Proxy(path));
    }
    if let Some(path) = proxy_cache::cached_video(source, cache, asset, fps, true) {
        send(Analysis::ProxyHd(path));
    }
    let online = source.is_file();
    if let Some(jpeg) = thumbnail(ffmpeg, source, cache, 0, fps, &|| online && active()) {
        if active() {
            send(Analysis::Thumbnail(0, jpeg));
            return true;
        }
    } else if online && active() {
        send(Analysis::Notice("Could not decode this filmstrip".into()));
    }
    false
}

pub(super) fn analyze(
    ffmpeg: &Path,
    source: &Path,
    cache: &Path,
    asset: &Asset,
    fps: u32,
    has_cover: bool,
    active: &impl Fn() -> bool,
    send: impl Fn(Analysis),
) {
    if !(1..=120).contains(&fps) || asset.frames == 0 || asset.frames > u64::from(fps) * 86400 {
        send(Analysis::Notice("Check the duration of this asset".into()));
        return;
    }
    let online = source.is_file();
    let may_read = || online && active();
    if asset.audio && active() {
        // Run on the indexing lane, independent of video transcoding. Read
        // waveform peaks from the same time-aligned PCM when available.
        let monitor = proxy_cache::monitor(ffmpeg, source, cache, asset, fps, active);
        if !active() {
            return;
        }
        if let Some(path) = &monitor {
            send(Analysis::MonitorAudio(path.clone()));
        }
        if let Some(peaks) = waveform(
            ffmpeg,
            source,
            monitor.as_deref(),
            cache,
            asset.frames,
            fps,
            &may_read,
        ) {
            send(Analysis::Peaks(peaks));
        } else if online {
            send(Analysis::Notice("Could not decode this waveform".into()));
        }
    }
    if has_cover && crate::nle::storage::still_codec(source).is_none() {
        // Decode short material in one pass instead of issuing a new seek for
        // every sample. Keep the sparse path for long takes and codec fallback.
        if asset.frames <= u64::from(fps) * 120 && active() {
            if let Some((step, tiles)) =
                skim_strip(ffmpeg, source, cache, asset.frames, fps, &may_read)
            {
                for (i, tile) in tiles.into_iter().enumerate().skip(1) {
                    if !active() {
                        break;
                    }
                    send(Analysis::Thumbnail(i as u64 * step, tile));
                }
                return;
            }
        }
        let step = asset.frames.div_ceil(MAX_TILES).max(fps.into()) as usize;
        for frame in (0..asset.frames).step_by(step).skip(1) {
            if !active() {
                break;
            }
            let Some(jpeg) = thumbnail(ffmpeg, source, cache, frame, fps, &may_read) else {
                break;
            };
            send(Analysis::Thumbnail(frame, jpeg));
        }
    }
}

// Only accept complete FFmpeg MJPEG packets. Discard incomplete cache entries
// instead of shifting the frame numbers of every later sample.
fn skim_packets(bytes: &[u8], count: usize) -> Option<Vec<Vec<u8>>> {
    let mut packets = Vec::with_capacity(count);
    let mut rest = bytes;
    while !rest.is_empty() {
        if packets.len() >= count || !rest.starts_with(&[255, 216]) {
            return None;
        }
        let end = rest.windows(2).position(|p| p == [255, 217])? + 2;
        if end > JPEG_BYTES {
            return None;
        }
        packets.push(rest[..end].to_vec());
        rest = &rest[end..];
    }
    (packets.len() == count).then_some(packets)
}

fn skim_strip(
    ffmpeg: &Path,
    source: &Path,
    cache: &Path,
    frames: u64,
    fps: u32,
    active: &impl Fn() -> bool,
) -> Option<(u64, Vec<Vec<u8>>)> {
    let step = frames.div_ceil(SKIM_TILES).max(u64::from(fps) / 12);
    let count = frames.div_ceil(step) as usize;
    if count <= 1 {
        return None;
    }
    let path = cache.join(format!("skim-v1-{fps}-{frames}-{step}.mjpg"));
    if let Some(tiles) = cached(&path, SKIM_BYTES).and_then(|b| skim_packets(&b, count)) {
        return Some((step, tiles));
    }
    let mut cmd = decoder(ffmpeg, 0, fps, source);
    cmd.args(["-map", "0:V:0", "-an", "-vf"])
        .arg(format!("fps={fps},framestep={step},scale=224:126:force_original_aspect_ratio=decrease:force_divisible_by=2"))
        .arg("-frames:v").arg(count.to_string())
        .args(["-c:v", "mjpeg", "-q:v", "4", "-f", "image2pipe", "pipe:1"]);
    let bytes = run(&mut cmd, 45, active, |pipe| bounded(pipe, SKIM_BYTES))?;
    let tiles = skim_packets(&bytes, count)?;
    let _ = save(&path, &bytes);
    Some((step, tiles))
}

pub(super) fn transcribe(
    ffmpeg: &Path,
    source: &Path,
    cache: &Path,
    asset: &Asset,
    fps: u32,
    active: &impl Fn() -> bool,
    send: impl Fn(Analysis),
) {
    if asset.audio
        && source.is_file()
        && asset.words.is_empty()
        && active()
        && (1..=120).contains(&fps)
        && (1..=u64::from(fps) * 86400).contains(&asset.frames)
    {
        let adapter = std::env::var_os("PRODUCER_TRANSCRIBE_ADAPTER").map(PathBuf::from);
        match transcript(
            ffmpeg,
            source,
            cache,
            asset.frames,
            fps,
            adapter.as_deref(),
            active,
        ) {
            Ok(Some(words)) => send(Analysis::Words(words)),
            Ok(None) => (),
            Err(reason) => send(Analysis::Notice(reason.into())),
        }
    }
}

fn decoder(ffmpeg: &Path, frame: u64, fps: u32, source: &Path) -> Command {
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-protocol_whitelist",
        "file,pipe",
        "-threads",
        "1",
        "-filter_threads",
        "1",
    ]);
    if crate::nle::storage::still_input(&mut cmd, source, fps) {
        return cmd;
    }
    if frame != 0 {
        cmd.arg("-ss")
            .arg(format!("{:.9}", frame as f64 / fps as f64));
    }
    cmd.arg("-i")
        .arg(source)
        .args(["-sn", "-dn", "-threads", "1"]);
    cmd
}

// Drain the pipe concurrently. A reader rejecting oversized data closes the
// pipe immediately. Reap timed-out or uncooperative children on every exit.
pub(super) fn run<T: Send + 'static>(
    cmd: &mut Command,
    seconds: u64,
    active: &impl Fn() -> bool,
    read: impl FnOnce(ChildStdout) -> Option<T> + Send + 'static,
) -> Option<T> {
    run_with_priority(cmd, seconds, active, read, false)
}

pub(super) fn run_with_priority<T: Send + 'static>(
    cmd: &mut Command,
    seconds: u64,
    active: &impl Fn() -> bool,
    read: impl FnOnce(ChildStdout) -> Option<T> + Send + 'static,
    background: bool,
) -> Option<T> {
    if !active() {
        return None;
    }
    if !cmd.get_args().any(|a|a=="pipe:0"){cmd.stdin(Stdio::null());}
    let mut child = super::playback::decoder::Process::launch(
        cmd.stderr(Stdio::null()).stdout(Stdio::piped()),
        active, background,
    ).ok()?;
    let pipe = child.take_stdout()?;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let deadline = Instant::now() + Duration::from_secs(seconds);
    std::thread::Builder::new()
        .name("analysis reader".into())
        .spawn(move || {
            let _ = tx.send(read(pipe));
        })
        .ok()?;
    let value = loop {
        if !active() || Instant::now() >= deadline {
            return None;
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(value) => break value?,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => return None,
        }
    };
    while active() && Instant::now() < deadline {
        if let Some(status) = child.try_wait().ok()? {
            return status.success().then_some(value);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

pub(super) fn bounded(reader: impl Read, max: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(max as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= max).then_some(bytes)
}

fn cached(path: &Path, max: usize) -> Option<Vec<u8>> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    bounded(File::open(path).ok()?, max)
}

fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    file.write_all(bytes)?;
    file.persist(path)?;
    Ok(())
}

pub(super) fn thumbnail(
    ffmpeg: &Path,
    source: &Path,
    cache: &Path,
    frame: u64,
    fps: u32,
    active: &impl Fn() -> bool,
) -> Option<Vec<u8>> {
    let path = cache.join(format!("strip-v1-{fps}-{frame}.jpg"));
    let jpeg = |bytes: &Vec<u8>| bytes.starts_with(&[255, 216]) && bytes.ends_with(&[255, 217]);
    if let Some(bytes) = cached(&path, JPEG_BYTES).filter(jpeg) {
        return Some(bytes);
    }
    let mut cmd = decoder(ffmpeg, frame, fps, source);
    cmd.args([
        "-map",
        "0:V:0",
        "-an",
        "-frames:v",
        "1",
        "-vf",
        "scale=224:126:force_original_aspect_ratio=decrease:force_divisible_by=2",
        "-c:v",
        "mjpeg",
        "-q:v",
        "4",
        "-f",
        "image2pipe",
        "pipe:1",
    ]);
    let bytes = run(&mut cmd, 15, active, |pipe| bounded(pipe, JPEG_BYTES)).filter(jpeg)?;
    let _ = save(&path, &bytes);
    Some(bytes)
}

fn waveform(
    ffmpeg: &Path,
    source: &Path,
    monitor: Option<&Path>,
    cache: &Path,
    frames: u64,
    fps: u32,
    active: &impl Fn() -> bool,
) -> Option<Vec<f32>> {
    // Original waveform caches predate sample alignment for late tracks.
    let version = if monitor.is_some() {
        "monitor-v1"
    } else {
        "v1"
    };
    let path = cache.join(format!("wave-{version}-{fps}-{frames}.json"));
    let count = frames.min(MAX_PEAKS) as usize;
    if let Some(values) = cached(&path, count * 20 + 2)
        .and_then(|data| serde_json::from_slice::<Vec<f32>>(&data).ok())
        .filter(|values| values.len() == count && values.iter().all(|p| (0.0..=1.0).contains(p)))
    {
        return Some(values);
    }
    let mut cmd = decoder(ffmpeg, 0, fps, monitor.unwrap_or(source));
    cmd.args(["-map", "0:a:0", "-vn", "-ac", "1", "-ar", "8000", "-t"])
        .arg(format!("{:.9}", frames as f64 / fps as f64))
        .args(["-f", "s16le", "pipe:1"]);
    let samples = (frames * 8000).div_ceil(fps.into());
    let values = run(&mut cmd, 600, active, move |pipe| {
        envelope(pipe, samples, count)
    })?;
    let _ = save(&path, &serde_json::to_vec(&values).ok()?);
    Some(values)
}

// Stream mono signed PCM into uniform source-time buckets. Keep trailing
// silence if the audio stream ends before the picture.
fn envelope(mut pcm: impl Read, samples: u64, count: usize) -> Option<Vec<f32>> {
    let mut peaks = vec![0_f32; count];
    let mut buffer = [0u8; 65536];
    let mut index = 0u64;
    let mut carry = 0;
    while index < samples {
        let n = pcm.read(&mut buffer[carry..]).ok()?;
        if n == 0 {
            break;
        }
        let bytes = n + carry;
        for pair in buffer[..bytes].chunks_exact(2) {
            if index == samples {
                break;
            }
            let peak = i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs() as f32 / 32768.;
            let bin = (index * count as u64 / samples) as usize;
            peaks[bin] = peaks[bin].max(peak);
            index += 1;
        }
        carry = bytes % 2;
        if carry == 1 {
            buffer[0] = buffer[bytes - 1];
        }
    }
    (index > 0).then_some(peaks)
}

type AnalysisResult<T> = Result<T, &'static str>;

pub(super) fn transcript(
    ffmpeg: &Path,
    source: &Path,
    cache: &Path,
    frames: u64,
    fps: u32,
    adapter: Option<&Path>,
    active: &impl Fn() -> bool,
) -> AnalysisResult<Option<Vec<Word>>> {
    for ext in ["srt", "vtt"] {
        let sidecar = source.with_extension(ext);
        if sidecar == source || !sidecar.symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        let bytes =
            cached(&sidecar, TRANSCRIPT_BYTES).ok_or("Check subtitle file size and permissions")?;
        let text = std::str::from_utf8(&bytes).map_err(|_| "Use UTF-8 subtitles")?;
        return subtitles(text, frames, fps).map(Some);
    }
    let Some(adapter) = adapter else {
        return Ok(None);
    };
    if !adapter.is_absolute() || !adapter.is_file() {
        return Err("Choose a local transcription adapter by absolute path");
    }
    let mut key = Sha256::new();
    let mut executable =
        File::open(adapter).map_err(|_| "Check transcription adapter permissions")?;
    io::copy(&mut executable, &mut key).map_err(|_| "Cannot identify transcription adapter")?;
    key.update(adapter.as_os_str().as_encoded_bytes());
    key.update([0]);
    key.update(
        std::env::var_os("PRODUCER_TRANSCRIBE_VERSION")
            .unwrap_or_default()
            .as_encoded_bytes(),
    );
    let path = cache.join(format!(
        "speech-v1-{fps}-{frames}-{:x}.json",
        key.finalize()
    ));
    if let Some(words) = cached(&path, TRANSCRIPT_BYTES).and_then(|b| decode_words(&b, frames).ok())
    {
        return Ok(Some(words));
    }
    // Pass only temporary mono audio to the trusted local executable. Cap
    // per-call disk use, with one second of surrounding context at each edge.
    let tmp = tempfile::tempdir_in(cache).map_err(|_| "Cannot prepare transcription cache")?;
    let audio = tmp.path().join("audio.wav");
    let second = u64::from(fps);
    let mut words = Vec::new();
    let mut start = 0u64;
    let mut total = 0;
    while start < frames {
        let end = frames.min(start + 600 * second);
        let lo = start.saturating_sub(second);
        let hi = frames.min(end + second);
        let mut cmd = decoder(ffmpeg, lo, fps, source);
        cmd.args(["-map", "0:a:0", "-vn", "-ac", "1", "-ar", "16000", "-t"])
            .arg(format!("{:.9}", (hi - lo) as f64 / fps as f64))
            .args(["-c:a", "pcm_s16le", "-f", "wav", "-y"])
            .arg(&audio);
        run(&mut cmd, 120, active, |pipe| bounded(pipe, 0))
            .ok_or("Could not extract speech audio")?;
        let mut adapter_cmd = Command::new(adapter);
        adapter_cmd
            .arg("--input")
            .arg(&audio)
            .arg("--fps")
            .arg(fps.to_string());
        let bytes = run(&mut adapter_cmd, 900, active, |pipe| {
            bounded(pipe, TRANSCRIPT_BYTES)
        })
        .ok_or("Transcription adapter failed or timed out")?;
        total += bytes.len();
        if total > TRANSCRIPT_BYTES {
            return Err("Transcript too large for this timeline");
        }
        for mut word in decode_words(&bytes, hi - lo)? {
            word.start += lo;
            word.end += lo;
            if (start..end).contains(&((word.start + word.end) / 2)) {
                words.push(word);
            }
        }
        start = end;
    }
    words.sort_by_key(|w| w.start);
    let data = serde_json::to_vec(&words).map_err(|_| "Could not store transcript")?;
    if data.len() > TRANSCRIPT_BYTES {
        return Err("Transcript too large for this timeline");
    }
    let _ = save(&path, &data);
    Ok(Some(words))
}

fn decode_words(bytes: &[u8], frames: u64) -> AnalysisResult<Vec<Word>> {
    let reason = "Check transcription adapter JSON and source frame ranges";
    producer_production_contract::ingress::check(bytes, TRANSCRIPT_BYTES).map_err(|_| reason)?;
    let words: Vec<Word> = serde_json::from_slice(bytes).map_err(|_| reason)?;
    validate_words(&words, frames)
        .then_some(words)
        .ok_or(reason)
}

fn validate_words(words: &[Word], frames: u64) -> bool {
    words.iter().all(|w| {
        w.start < w.end
            && w.end <= frames
            && !w.text.trim().is_empty()
            && w.text.len() <= 4096
            && !w.text.chars().any(char::is_control)
    }) && words.windows(2).all(|pair| pair[0].start <= pair[1].start)
}

fn milliseconds(value: &str) -> Option<u64> {
    let (clock, frac) = value.split_once([',', '.'])?;
    if frac.len() != 3 || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut clock = clock.rsplit(':');
    let s = clock.next()?.parse::<u64>().ok()?;
    let m = clock.next()?.parse::<u64>().ok()?;
    let h = clock.next().unwrap_or("0").parse::<u64>().ok()?;
    if s >= 60 || m >= 60 || h > 24 || clock.next().is_some() {
        return None;
    }
    Some(((h * 60 + m) * 60 + s) * 1000 + frac.parse::<u64>().ok()?)
}

// A subtitle cue remains one timed span. Splitting its text into guessed
// word-level timings would give the editor false frame precision.
fn subtitles(input: &str, frames: u64, fps: u32) -> AnalysisResult<Vec<Word>> {
    let text = input
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut words = Vec::new();
    let reason = "Check subtitle timestamps and text";
    for block in text.split("\n\n") {
        let mut lines = block.lines();
        let Some((a, b)) = lines.find_map(|line| line.split_once("-->")) else {
            continue;
        };
        let a = milliseconds(a.trim()).ok_or(reason)?;
        let b = milliseconds(b.split_whitespace().next().ok_or(reason)?).ok_or(reason)?;
        if b <= a {
            return Err(reason);
        }
        let start = a * u64::from(fps) / 1000;
        let end = (b * u64::from(fps)).div_ceil(1000).min(frames);
        if start >= frames {
            continue;
        }
        let text = lines
            .flat_map(str::split_whitespace)
            .collect::<Vec<_>>()
            .join(" ");
        words.push(Word { text, start, end });
    }
    if words.is_empty() || !validate_words(&words, frames) {
        return Err(reason);
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn invalidated_session_cancels_sleeping_adapter() {
        let start = Instant::now();
        let mut sleeper = Command::new("/bin/sleep");
        sleeper.arg("5");
        let active = || start.elapsed() < Duration::from_millis(100);
        let result = run(&mut sleeper, 30, &active, |pipe| bounded(pipe, 0));
        assert!(result.is_none());
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn captions_keep_real_source_intervals_and_never_fake_word_alignment() {
        let words=subtitles("\u{feff}1\r\n00:00:00,199 --> 00:00:01,101\r\nTwo\r\nwords\r\n\r\n2\r\n00:00:01,200 --> 00:00:03,000\r\nLast",60,30).unwrap();
        assert_eq!(
            words,
            vec![
                Word {
                    text: "Two words".into(),
                    start: 5,
                    end: 34
                },
                Word {
                    text: "Last".into(),
                    start: 36,
                    end: 60
                }
            ]
        );
        assert_eq!(
            subtitles(
                "WEBVTT\n\n00:01.000 --> 00:01.250 align:center\nword",
                60,
                24
            )
            .unwrap()[0]
                .end,
            30
        );
        assert!(subtitles("00:03.000 --> 00:01.000\nOops", 60, 30).is_err());
        assert!(subtitles("00:03.000 --> 00:08.000\nOops", 60, 30).is_err());
    }

    #[test]
    fn adapter_must_supply_timed_evidence_only() {
        assert!(decode_words(br#"[{"start":1,"end":2,"text":"ok"}]"#, 2).is_ok());
        assert!(decode_words(br#"[{"start":1,"end":5,"text":"ok"}]"#, 2).is_err());
        assert!(decode_words(br#"[{"start":1,"end":2,"text":"ok","command":"cut"}]"#, 2).is_err());
        assert!(decode_words(br#"[{"start":1,"start":2,"end":3,"text":"ok"}]"#, 4).is_err());
    }

    #[test]
    fn covers_survive_offline_sources_and_are_sent_once_per_epoch() {
        let dir = tempfile::tempdir().unwrap();
        let ffmpeg = dir.path().join("missing-decoder");
        let source = dir.path().join("offline.mp4");
        let asset = Asset {
            video: true,
            frames: 31,
            ..Default::default()
        };
        let frames = std::cell::RefCell::new(Vec::new());
        let emit = |event| {
            if let Analysis::Thumbnail(frame, _) = event {
                frames.borrow_mut().push(frame);
            }
        };
        let jpeg = [255u8, 216, 255, 217];
        for frame in [0, 30] {
            std::fs::write(dir.path().join(format!("strip-v1-30-{frame}.jpg")), jpeg).unwrap();
        }
        assert!(!cover(
            &ffmpeg,
            &source,
            dir.path(),
            &asset,
            30,
            &|| false,
            emit
        ));
        assert!(frames.borrow().is_empty());
        let first = cover(&ffmpeg, &source, dir.path(), &asset, 30, &|| true, emit);
        assert!(first);
        assert_eq!(*frames.borrow(), [0]);
        analyze(
            &ffmpeg,
            &source,
            dir.path(),
            &asset,
            30,
            first,
            &|| true,
            emit,
        );
        assert_eq!(*frames.borrow(), [0, 30]);
    }

    #[test]
    fn waveform_normalizes_negative_and_positive_peaks_and_retains_silence() {
        let pcm: Vec<_> = [0i16, i16::MIN, 16384, 0]
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect();
        assert_eq!(envelope(&pcm[..], 6, 3).unwrap(), [1., 0.5, 0.]);
    }
}

#[cfg(all(test, unix))]
#[test]
#[ignore = "requires packaged ffmpeg in LIVE_TEST_FFMPEG"]
fn media_and_adapter_round_trip() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    let ffmpeg = PathBuf::from(std::env::var_os("LIVE_TEST_FFMPEG").unwrap());
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("sample.mp4");
    assert!(Command::new(&ffmpeg)
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=30",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:r=48000",
            "-t",
            "2",
            "-c:v",
            "libx264",
            "-c:a",
            "aac"
        ])
        .arg(&file)
        .status()
        .unwrap()
        .success());
    fs::write(
        file.with_extension("srt"),
        "1\n00:00:00,500 --> 00:00:01,000\nSpeech",
    )
    .unwrap();
    let asset = Asset {
        frames: 60,
        audio: true,
        video: true,
        ..Asset::default()
    };
    for cold in [true, false] {
        let items = std::cell::RefCell::new(vec![]);
        let decoder = if cold { &ffmpeg } else { &file };
        let emit = |event| items.borrow_mut().push(event);
        let first = cover(decoder, &file, tmp.path(), &asset, 30, &|| true, emit);
        assert!(first);
        analyze(
            decoder,
            &file,
            tmp.path(),
            &asset,
            30,
            first,
            &|| true,
            emit,
        );
        transcribe(decoder, &file, tmp.path(), &asset, 30, &|| true, |event| {
            items.borrow_mut().push(event)
        });
        let items = items.into_inner();
        assert!(items
            .iter()
            .any(|item| matches!(item, Analysis::Peaks(p) if p.len()==60 && p[10]>0.05)));
        assert!(matches!(items.last(), Some(Analysis::Words(w)) if w[0].start==15 && w[0].end==30));
        let tiles: Vec<_> = items
            .iter()
            .filter_map(|event| match event {
                Analysis::Thumbnail(frame, data) => Some((*frame, data)),
                _ => None,
            })
            .collect();
        assert_eq!(tiles.len(), 30);
        for (i, (frame, bytes)) in tiles.iter().enumerate() {
            assert_eq!(*frame, i as u64 * 2);
            assert!(image::load_from_memory(bytes).is_ok());
        }
        assert_ne!(tiles[0].1, tiles[15].1);
    }
    fs::remove_file(file.with_extension("srt")).unwrap();
    let adapter = tmp.path().join("adapter");
    fs::write(
        &adapter,
        r#"#!/bin/sh
test "$1" = --input && test -s "$2" && test "$3" = --fps && test "$4" = 30 || exit 1
printf '%s' '[{"start":0,"end":3,"text":"sample"}]'
"#,
    )
    .unwrap();
    fs::set_permissions(&adapter, fs::Permissions::from_mode(0o700)).unwrap();
    let run = |tool: &Path| {
        transcript(tool, &file, tmp.path(), 60, 30, Some(&adapter), &|| true)
            .unwrap()
            .unwrap()
    };
    assert_eq!(run(&ffmpeg)[0].text, "sample");
    assert_eq!(run(&file)[0].text, "sample");
}
