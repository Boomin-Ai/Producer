//! Plain-text subtitle exchange. All times are relative to the active
//! timeline's start. The original styled title objects stay in the project.
use super::*;
use anyhow::{ensure, Context};
use producer_production_contract::editorial::Title;
use std::io::{Read, Write};

const MAX_BYTES: u64 = 4 * 1024 * 1024;

fn millis(value: &str) -> Result<u64> {
    let (clock, fraction) = value
        .rsplit_once([',', '.'])
        .context("Expected milliseconds")?;
    let mut fields = clock.rsplit(':');
    let seconds = fields.next().context("Missing seconds")?.parse::<u64>()?;
    let minutes = fields.next().context("Missing minutes")?.parse::<u64>()?;
    let hours = fields.next().unwrap_or("0").parse::<u64>()?;
    ensure!(
        fields.next().is_none()
            && hours <= 24
            && minutes < 60
            && seconds < 60
            && fraction.len() == 3
            && fraction.bytes().all(|b| b.is_ascii_digit()),
        "Invalid caption time"
    );
    let ms = ((hours * 60 + minutes) * 60 + seconds) * 1000 + fraction.parse::<u64>()?;
    ensure!(ms <= 86_400_000, "Caption exceeds 24 hours");
    Ok(ms)
}

fn plain(line: &str) -> String {
    let mut text = line.trim().to_owned();
    for tag in [
        "<b>", "</b>", "<i>", "</i>", "<u>", "</u>", "<c>", "</c>", "</v>",
    ] {
        text = text.replace(tag, "");
    }
    if text.starts_with("<v ") || text.starts_with("<c.") {
        if let Some((_, spoken)) = text.split_once('>') {
            text = spoken.trim().to_owned();
        }
    }
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn parse(source: &str, fps: u32) -> Result<Vec<Title>> {
    ensure!((1..=120).contains(&fps), "Unsupported timeline frame rate");
    let source = source
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut lines = source.lines().peekable();
    let mut items = Vec::new();
    let encode = |ms: u64| (ms * u64::from(fps) + 500) / 1000;
    while let Some(line) = lines.next() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line == "WEBVTT"
            || line.starts_with("WEBVTT ")
            || line == "NOTE"
            || line.starts_with("NOTE ")
            || matches!(line, "STYLE" | "REGION")
        {
            for line in lines.by_ref() {
                if line.trim().is_empty() {
                    break;
                }
            }
            continue;
        }
        let index = items.len() + 1;
        ensure!(
            index <= producer_production_contract::NODES,
            "Too many captions for one timeline"
        );
        let timing = if line.contains("-->") {
            line
        } else {
            lines.next().context("Missing caption time")?
        };
        let (a, b) = timing
            .split_once("-->")
            .with_context(|| format!("Missing time range in caption {index}"))?;
        let start_ms =
            millis(a.trim()).with_context(|| format!("Invalid start in caption {index}"))?;
        let end_ms = millis(b.split_whitespace().next().unwrap_or_default())
            .with_context(|| format!("Invalid end in caption {index}"))?;
        ensure!(
            end_ms > start_ms,
            "Caption {index} must end after its start"
        );
        let mut text = String::new();
        let mut count = 0;
        for line in lines.by_ref() {
            if line.trim().is_empty() {
                break;
            }
            ensure!(
                !line.contains(" --> "),
                "Missing blank line after caption {index}"
            );
            count += 1;
            ensure!(
                count <= 3 && line.len() <= 4096,
                "Caption {index} is too long. Use up to three short lines."
            );
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&plain(line));
        }
        ensure!(
            !text.trim().is_empty() && text.len() <= 512,
            "Caption {index} needs 1 to 512 bytes of text"
        );
        let start = encode(start_ms);
        items.push(Title {
            id: format!("caption-{}", uuid::Uuid::new_v4().simple()),
            start,
            duration: encode(end_ms).saturating_sub(start).max(1),
            text,
            ..Title::default()
        });
    }
    ensure!(
        !items.is_empty(),
        "No captions found. Choose a UTF-8 SRT or WebVTT file."
    );
    items.sort_by_key(|t| t.start);
    Ok(items)
}

fn load(path: &Path, edit: &Edit) -> Result<Vec<Op>> {
    let metadata = path.symlink_metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_BYTES,
        "Choose a subtitle file up to 4 MB"
    );
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .context("Captions must use UTF-8")?;
    ensure!(
        text.len() as u64 <= MAX_BYTES,
        "Choose a subtitle file up to 4 MB"
    );
    let items = parse(&text, edit.fps)?;
    let mut existing = edit
        .titles
        .iter()
        .filter(|t| t.kind == "caption")
        .collect::<Vec<_>>();
    existing.sort_by_key(|t| t.start);
    let mut existing = existing.into_iter().peekable();
    for item in &items {
        while existing.peek().is_some_and(|t| t.end() <= item.start) {
            existing.next();
        }
        ensure!(
            !existing.peek().is_some_and(|t| t.start < item.end()),
            "Existing captions overlap this file. Move them or import into a new timeline."
        );
    }
    Ok(items.into_iter().map(|value| Op::Title { value }).collect())
}

fn stamp(at: u64, fps: u32, decimal: char) -> String {
    let ms = (1000 * at + u64::from(fps) / 2) / u64::from(fps);
    format!(
        "{:02}:{:02}:{:02}{decimal}{:03}",
        ms / 3600000,
        (ms / 60000) % 60,
        (ms / 1000) % 60,
        ms % 1000
    )
}

fn serialize(captions: &[&Title], fps: u32, vtt: bool) -> String {
    let decimal = if vtt { '.' } else { ',' };
    let mut out = if vtt {
        "WEBVTT\n\n".into()
    } else {
        String::new()
    };
    for (i, t) in captions.iter().enumerate() {
        let text = t
            .text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        out += &format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            stamp(t.start, fps, decimal),
            stamp(t.end(), fps, decimal),
            text
        );
    }
    out
}

fn write_pair(edit: &Edit, dir: &Path) -> Result<usize> {
    let mut items = edit
        .titles
        .iter()
        .filter(|t| t.kind == "caption")
        .collect::<Vec<_>>();
    ensure!(!items.is_empty(), "This timeline has no captions to export");
    items.sort_by_key(|t| t.start);
    let files = [dir.join("Captions.srt"), dir.join("Captions.vtt")];
    ensure!(
        files.iter().all(|p| p.symlink_metadata().is_err()),
        "Caption files already exist. Choose another folder."
    );
    let stage = |vtt| -> Result<tempfile::NamedTempFile> {
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(serialize(&items, edit.fps, vtt).as_bytes())?;
        tmp.as_file().sync_all()?;
        Ok(tmp)
    };
    let (srt, vtt) = (stage(false)?, stage(true)?);
    srt.persist_noclobber(&files[0])?;
    if let Err(e) = vtt.persist_noclobber(&files[1]) {
        return Err(anyhow::anyhow!(
            "Saved Captions.srt only. Could not save WebVTT: {}",
            e.error
        ));
    }
    Ok(items.len())
}

impl Session {
    pub(crate) fn import_captions(&mut self, path: PathBuf) {
        if self.reviewed().is_some() {
            self.status = "Apply or dismiss the preview before importing captions".into();
            return;
        }
        match load(&path, &self.edit) {
            Ok(ops) => {
                let count = ops.len();
                if self.apply_caption_blocks(&ops) {
                    self.status = format!("Imported {count} captions");
                }
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    pub(crate) fn export_captions(&mut self, dir: PathBuf) {
        if self.reviewed().is_some() {
            self.status = "Apply or dismiss the preview before exporting captions".into();
            return;
        }
        self.status = match write_pair(&self.edit, &dir) {
            Ok(n) => format!("Exported {n} captions · Captions.srt and Captions.vtt"),
            Err(e) => e.to_string(),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE:&str="\u{feff}WEBVTT\r\n\r\nNOTE private\r\nignore\r\n\r\nintro\r\n00:00.500 --> 00:02.000 align:start\r\n<v Host>Hello &amp; <b>welcome</b></v>\r\nSecond line\r\n\r\n00:02.000 --> 00:03.000\r\nTravel";
    #[test]
    fn both_formats_roundtrip_frames_and_text() -> Result<()> {
        for fps in [24, 25, 30, 60, 120] {
            let items = parse(SOURCE, fps)?;
            assert_eq!(items.len(), 2);
            assert_eq!(items[0].text, "Hello & welcome\nSecond line");
            assert_eq!(items[0].start, u64::from(fps).div_ceil(2));
            for vtt in [true, false] {
                let text = serialize(&items.iter().collect::<Vec<_>>(), fps, vtt);
                let returned = parse(&text, fps)?;
                for (a, b) in items.iter().zip(&returned) {
                    assert_eq!((a.start, a.end(), &a.text), (b.start, b.end(), &b.text));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn imports_are_atomic_undoable_and_exports_never_replace_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("original.vtt");
        let mut session = Session::default();
        std::fs::write(
            &path,
            format!("{SOURCE}\n\nbad\n00:03.000 --> 00:01.000\nbroken"),
        )?;
        session.import_captions(path.clone());
        assert!(session.edit.titles.is_empty());
        std::fs::write(&path, SOURCE)?;
        session.import_captions(path.clone());
        assert_eq!(session.edit.titles.len(), 2);
        session.import_captions(path);
        assert!(session.status.contains("overlap"));
        let existing = dir.path().join("Captions.srt");
        std::fs::write(&existing, "existing")?;
        session.export_captions(dir.path().into());
        assert_eq!(std::fs::read_to_string(&existing)?, "existing");
        assert!(!dir.path().join("Captions.vtt").exists());
        let out = tempfile::tempdir()?;
        session.export_captions(out.path().into());
        assert!(std::fs::read_to_string(out.path().join("Captions.vtt"))?.starts_with("WEBVTT\n\n"));
        assert!(std::fs::read_to_string(out.path().join("Captions.srt"))?.contains("00:00:02,000"));
        session.undo();
        assert!(session.edit.titles.is_empty());
        Ok(())
    }
}
