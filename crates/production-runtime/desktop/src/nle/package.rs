//! Portable .produceredit directories. File grants outside the package,
//! transient decoder paths and derived thumbnails stay on this computer.
use super::project;
use anyhow::{ensure, Context, Result};
use producer_production_contract::{
    editorial::{Edit, VERSION},
    ingress, DOCUMENT_BYTES,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

type Paths = BTreeMap<String, PathBuf>;
const MAX_MANIFEST: usize = DOCUMENT_BYTES + 256;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest<T> {
    version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<project::Meta>,
    edit: T,
}

fn open_file(path: &Path) -> Result<File> {
    ensure!(
        path.symlink_metadata()?.is_file(),
        "Expected a regular file in this edit"
    );
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    ensure!(file.metadata()?.is_file(), "Expected regular media");
    Ok(file)
}

fn transfer(source: &Path, hash: &str, mut sink: impl Write) -> Result<()> {
    let mut input = open_file(source)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        sink.write_all(&buffer[..n])?;
        digest.update(&buffer[..n]);
    }
    ensure!(
        format!("{:x}", digest.finalize()) == hash,
        "Media changed. Relink the original source"
    );
    Ok(())
}

pub(super) fn collect(edit: &Edit, paths: &Paths, dest: &Path) -> Result<()> {
    collect_project(edit, paths, dest, None)
}
pub(super) fn collect_project(
    edit: &Edit,
    paths: &Paths,
    dest: &Path,
    project: Option<project::Meta>,
) -> Result<()> {
    if let Some(p) = &project {
        p.validate(edit)?;
    }

    edit.validate().map_err(anyhow::Error::msg)?;
    // Legacy grants sometimes used a full path as the library display name.
    // Scrub those labels in the copy without mutating the operator's library.
    let mut portable = edit.clone();
    for asset in portable.assets.values_mut() {
        if let Some((_, basename)) = asset.name.rsplit_once(['/', '\\']) {
            asset.name = if basename.trim().is_empty() {
                asset.id.clone()
            } else {
                basename.to_owned()
            };
        }
    }
    ensure!(
        !dest.try_exists()?,
        "Choose a new destination for this edit"
    );
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stage = tempfile::tempdir_in(parent)?;
    let media = stage.path().join("media");
    fs::create_dir(&media)?;
    let mut copied = BTreeSet::new();
    for asset in edit.assets.values() {
        if !copied.insert(&asset.hash) {
            continue;
        }
        let source = paths
            .get(&asset.id)
            .with_context(|| format!("Relink {} before collecting", asset.name))?;
        let output = File::create_new(media.join(&asset.hash))?;
        transfer(source, &asset.hash, &output)
            .with_context(|| format!("Could not collect {}", asset.name))?;
        output.sync_all()?;
    }
    let bytes = serde_json::to_vec(&Manifest {
        version: if project.is_some() {
            project::VERSION
        } else {
            VERSION
        }
        .into(),
        project,
        edit: portable,
    })?;
    ingress::check(&bytes, MAX_MANIFEST)?;
    let mut file = File::create_new(stage.path().join("edit.json"))?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    publish(stage.path(), dest)?;
    Ok(())
}

// Same-filesystem exclusive rename. A concurrent save must never replace a
// user's existing directory, even an empty one.
#[cfg(target_os = "macos")]
fn publish(stage: &Path, dest: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(stage.as_os_str().as_bytes())?;
    let to = CString::new(dest.as_os_str().as_bytes())?;
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn publish(stage: &Path, dest: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(stage.as_os_str().as_bytes())?;
    let to = CString::new(dest.as_os_str().as_bytes())?;
    if unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
fn publish(stage: &Path, dest: &Path) -> io::Result<()> {
    fs::rename(stage, dest)
}

pub(super) fn load(dest: &Path) -> Result<(Edit, Paths)> {
    let (e, p, _) = load_project(dest)?;
    Ok((e, p))
}
pub(super) fn load_project(dest: &Path) -> Result<project::Loaded> {
    let media = dest.join("media");
    ensure!(
        dest.symlink_metadata()?.is_dir() && media.symlink_metadata()?.is_dir(),
        "Choose a collected edit directory"
    );
    let mut bytes = Vec::new();
    open_file(&dest.join("edit.json"))?
        .take(MAX_MANIFEST as u64 + 1)
        .read_to_end(&mut bytes)?;
    ingress::check(&bytes, MAX_MANIFEST)?;
    let Manifest {
        version,
        edit,
        project,
    }: Manifest<Edit> = serde_json::from_slice(&bytes)?;
    ensure!(
        version
            == if project.is_some() {
                project::VERSION
            } else {
                VERSION
            },
        "This edit needs a different Producer version"
    );
    edit.validate().map_err(anyhow::Error::msg)?;
    // Only validated SHA-256 values become paths. IDs, display names and
    // transcript strings are never interpreted as filesystem references.
    let mut verified = BTreeSet::new();
    let mut paths = Paths::new();
    for asset in edit.assets.values() {
        let path = media.join(&asset.hash);
        if verified.insert(&asset.hash) {
            transfer(&path, &asset.hash, io::sink())
                .with_context(|| format!("Missing or damaged media for {}", asset.name))?;
        }
        paths.insert(asset.id.clone(), path);
    }
    if let Some(p) = &project {
        p.validate(&edit)?;
    }
    Ok((edit, paths, project))
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::Asset;

    #[test]
    fn collect_is_atomic_portable_and_content_addressed() -> Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("private-file.wav");
        let digest = format!("{:x}", Sha256::digest(b"sound"));
        let mut edit = Edit::default();
        let mut paths = Paths::new();
        for id in ["music", "duplicate"] {
            edit.assets.insert(
                id.into(),
                Asset {
                    id: id.into(),
                    name: "Music".into(),
                    hash: digest.clone(),
                    frames: 120,
                    audio: true,
                    ..Asset::default()
                },
            );
            paths.insert(id.into(), source.clone());
        }
        let dest = root.path().join("sample.produceredit");
        edit.assets.get_mut("music").unwrap().name = "/private/home/Music".into();
        fs::write(&source, b"wrong")?;
        assert!(collect(&edit, &paths, &dest).is_err());
        assert!(!dest.exists());
        fs::write(&source, b"sound")?;
        collect(&edit, &paths, &dest)?;
        assert!(collect(&edit, &paths, &dest).is_err());
        fs::remove_file(&source)?;
        assert_eq!(fs::read_dir(dest.join("media"))?.count(), 1);
        let manifest = fs::read_to_string(dest.join("edit.json"))?;
        assert!(!manifest.contains("private-file.wav"));
        assert!(!manifest.contains("/private/home"));
        let (copy, local) = load(&dest)?;
        assert_eq!(edit.assets["music"].name, "/private/home/Music");
        edit.assets.get_mut("music").unwrap().name = "Music".into();
        assert_eq!(copy, edit);
        assert_eq!(local["music"], local["duplicate"]);
        fs::write(&local["music"], b"corrupt")?;
        assert!(load(&dest).is_err());
        #[cfg(unix)]
        {
            fs::write(&source, b"sound")?;
            fs::remove_file(&local["music"])?;
            std::os::unix::fs::symlink(&source, &local["music"])?;
            assert!(load(&dest).is_err());
        }
        Ok(())
    }
}
