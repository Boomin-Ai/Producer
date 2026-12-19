//! Offline, explicitly invoked delivery. Never open the shell, capture devices or Program.
use super::*;
use anyhow::{ensure, Context};
use render::Target;

pub(crate) fn agent_export() -> Result<bool> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("motion-export")) {
        return Ok(false);
    }
    let dir = PathBuf::from(args.next().context("Expected a detached room")?);
    ensure!(
        dir.is_absolute() && dir.is_dir(),
        "Choose an absolute room path"
    );
    let still = args
        .next()
        .map(|s| s.to_string_lossy().parse::<u64>())
        .transpose()?;
    ensure!(args.next().is_none(), "Unexpected argument");
    let (edit, paths, _) = storage::load_project(&dir)?.context("No project")?;
    edit.validate().map_err(anyhow::Error::msg)?;
    let count = edit.duration();
    ensure!(
        count > 0 && count <= 36000 && still.unwrap_or(0) < count,
        "Invalid duration or frame"
    );
    for (portrait, name) in [(false, "Wide"), (true, "Tall")] {
        if let Some(at) = still {
            let frame =
                render::command(&edit, &paths, at, 1, Target::FullPicture(portrait))?.output()?;
            ensure!(
                frame.status.success() && frame.stdout.len() == 1920 * 1080 * 3 / 2,
                "Incomplete frame at {at}: {}",
                String::from_utf8_lossy(&frame.stderr)
            );
            let mut f = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(dir.join(format!("{name}.nv12")))?;
            std::io::Write::write_all(&mut f, &frame.stdout)?;
        } else {
            let staged = dir.join(format!("{name}.partial.mp4"));
            let out = dir.join(format!("{name}.mp4"));
            ensure!(
                !out.exists() && !staged.exists(),
                "Choose a fresh delivery directory"
            );
            render::execute(
                render::command(&edit, &paths, 0, count, Target::Movie(portrait, &staged))?,
                &|| true,
            )?;
            std::fs::hard_link(&staged, out)?;
            std::fs::remove_file(staged)?;
        }
    }
    Ok(true)
}
