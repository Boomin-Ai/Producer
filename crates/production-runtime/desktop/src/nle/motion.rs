//! Producer Motion's only executable input is the bundled scene library.
//! Each query is a pure function of document data and an integer local frame.
//! The worker never receives source footage, credentials, a project path or a URL.
use super::*;
use anyhow::{ensure, Context};
use producer_production_contract::editorial::Title;

use sha2::{Digest, Sha256};
use std::{fs, io::Write, process::{Command,Stdio}};

const SCENES: &str = include_str!("motion.js");

struct Paint {
    title: Title,
    fps: u32,
    portrait: bool,
    first: u64,
    count: u64,
}
fn key(t: &Title, portrait: bool, fps: u32) -> Result<String> {
    let mut layer = t.clone();
    layer.id.clear();
    layer.start = 0;
    let mut h=Sha256::new();
    h.update(b"canvas-skia-v1");
    h.update(SCENES);
    h.update(serde_json::to_vec(&(layer,portrait,fps))?);
    Ok(format!("{:x}",h.finalize()))
}

pub(super) fn root() -> PathBuf {
    #[cfg(test)]
    if let Some(p)=std::env::var_os("PRODUCER_MOTION_ROOT") {return p.into()}
    crate::workspace_root().join("MotionCache")
}

const MIB: u64 = 1024 * 1024;
const MAX_PNG: u64 = 1_500_000;
const SPACE_INTERVAL: u64 = 16;

// A cached still needs no writes. For misses, bound the next block of PNGs,
// including allocation rounding and a safety margin. Movies, Program and
// prepared previews retain the existing 2 GiB admission policy.
fn check_space(free: Option<u64>, interactive: bool, remaining: u64) -> Result<()> {
    let available = free.context("Motion couldn’t check free space on the studio drive.")?;
    let block = remaining.min(SPACE_INTERVAL) * (MAX_PNG + 4096);
    let minimum = if interactive { 512 * MIB + block } else { 2048 * MIB };
    ensure!(available > minimum,
        "Motion paused · {} MiB free on the studio drive. Free at least {} MiB, then retry.",
        available / MIB, (minimum - available.min(minimum)) / MIB + 1);
    Ok(())
}

fn paint(jobs:&[(PathBuf,Paint)]) -> Result<()> {
    use std::io::Read;
    #[cfg(test)]
    let host=PathBuf::from(std::env::var_os("PRODUCER_MOTION_HOST").context("Choose a packaged Motion host")?);
    #[cfg(not(test))]
    let host=std::env::current_exe()?.parent().context("Missing app folder")?.join("../Resources/ProducerMotion");
    // Only the signed, bundled scene library runs in this process. No
    // plugin resolution via the working directory, NODE_PATH or user options.
    let mut frames=Vec::new();
    for (_,job) in jobs {
        let t=&job.title;
        let plan=render::motion::Plan::new(&t.style.animation,t.duration);
        let poses=(job.first..job.first+job.count).map(|local|serde_json::json!({
            "frame":local,
            "x":t.sample("x",local)+plan.x.value(local),
            "y":t.sample("y",local)+plan.y.value(local),
            "size":t.sample("size",local),
            "alpha":t.sample("opacity",local)*(1.+plan.opacity.value(local)).clamp(0.,1.),
            "sx":1.+plan.width.value(local),"sy":1.+plan.height.value(local),
            "angle":plan.angle.value(local)
        })).collect::<Vec<_>>();
        frames.push(serde_json::json!({"title":t,"portrait":job.portrait,"fps":job.fps,"poses":poses}));
    }
    let json=serde_json::to_vec(&frames)?;
    let mut child=Command::new(host.join("node")).current_dir(&host)
        .env_clear().env("LANG","en_US.UTF-8")
        // Use the hardened runtime without adding a JIT entitlement to the helper.
        .arg("--jitless").arg("-e").arg(format!("{}\n{}",SCENES,include_str!("motion_worker.js")))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().context("Motion needs the bundled Canvas renderer")?;
    let result=(|| -> Result<()> {
        child.stdin.take().unwrap().write_all(&json)?;
        let mut out=child.stdout.take().unwrap();
        let mut remaining = jobs.iter().map(|(_, j)| j.count).sum::<u64>();
        let mut written = 0;
        for (path,job) in jobs {
            fs::create_dir_all(path)?;
            for frame in job.first..job.first+job.count {
                if written > 0 && written % SPACE_INTERVAL == 0 {
                    check_space(analysis::proxy_cache::free(path), true, remaining)?;
                }
                let mut size=[0;4];
                out.read_exact(&mut size).context("Motion canvas stopped before this frame.")?;
                let size=u32::from_be_bytes(size) as usize;
                ensure!((24..=MAX_PNG as usize).contains(&size),"Unexpected Motion frame size");
                let mut png=vec![0;size];
                out.read_exact(&mut png)?;
                ensure!(png.starts_with(b"\x89PNG\r\n\x1a\n"),"Invalid Motion image");
                let mut tmp=tempfile::NamedTempFile::new_in(path)?;
                tmp.write_all(&png)?;
                tmp.persist(path.join(format!("{frame:06}.png")))?;
                remaining -= 1;
                written += 1;
            }
        }
        Ok(())
    })();
    if result.is_err(){let _=child.kill();}
    let status=child.wait()?;
    result?;
    ensure!(status.success(),"Motion renderer exited with {status}");
    Ok(())
}

/// All pictures, scrubs, HD renders and exports consume the same transparent
/// 1080p frames. Never use preview media as an input to a delivery render.
pub(super) fn prepare(e:&Edit,portrait:bool,start:u64,frames:u64,interactive:bool)->Result<BTreeMap<usize,PathBuf>> {
    static LOCK:std::sync::Mutex<()> = std::sync::Mutex::new(());
    let mut paths=BTreeMap::new();
    if !e.titles.iter().any(|t|t.style.motion.is_some() && !compositor::composition(t) && t.start<start+frames && t.end()>start) {return Ok(paths)}
    // Scrubs on a warm frame must not wait for a long export. Single-frame
    // misses can also race ahead because frames publish by atomic rename.
    let _guard=(frames > 1).then(|| LOCK.lock().unwrap_or_else(|p|p.into_inner()));
    let mut jobs=Vec::new();
    for (idx,t) in e.titles.iter().enumerate().filter(|(_,t)|t.style.motion.is_some() && !compositor::composition(t) && t.start<start+frames && t.end()>start) {
        let title=t.projected(portrait).into_owned();
        if let Some(scene) = title.style.motion.as_ref().filter(|s| s.design == "web") {
            ensure!(scene.valid_for(&title), "Invalid web composition");
            let dir = root().join("web").join(&scene.label).join(e.fps.to_string())
                .join(if portrait { "portrait" } else { "landscape" });
            let end = scene.offset as u64 + (start + frames - t.start).min(t.duration);
            let first = scene.offset as u64 + start.saturating_sub(t.start);
            ensure!([first,end-1].iter().all(|n| dir.join(format!("{n:06}.png")).is_file()),
                "Re-render the web package for {} at {} fps", title.text, e.fps);
            paths.insert(idx,dir);
            continue;
        }
        let dir=root().join(key(&title,portrait,e.fps)?);
        let first=start.saturating_sub(t.start);
        let last=(start+frames-t.start).min(t.duration);
        let mut at=first;
        while at<last {
            let begin=at;
            while at<last && at-begin<3600 && !dir.join(format!("{at:06}.png")).is_file(){at+=1}
            if begin<at {
                jobs.push((dir.clone(),Paint{title:title.clone(),portrait,fps:e.fps,first:begin,count:at-begin}));
            }else{at+=1}
        }
        paths.insert(idx,dir);
    }
    for batch in jobs.chunks(12) {
        let cache = root();
        fs::create_dir_all(&cache)?;
        let count = batch.iter().map(|(_, job)| job.count).sum();
        check_space(analysis::proxy_cache::free(&cache), interactive, count)?;
        paint(batch)?;
    }
    Ok(paths)
}


#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::MotionScene;
    #[test]
    fn motion_budget_distinguishes_interactive_frames_and_delivery() {
        assert!(check_space(Some(1024 * MIB), true, 1).is_ok());
        assert!(check_space(Some(1024 * MIB), true, 7200).is_ok());
        assert!(check_space(Some(1024 * MIB), false, 1).is_err());
        assert!(check_space(Some(2049 * MIB), false, 1).is_ok());
        assert!(check_space(None, true, 1).is_err());
        assert!(check_space(Some(513 * MIB), true, 1).unwrap_err().to_string().contains("513 MiB free"));
        assert!(check_space(Some(524 * MIB), true, 16).is_err());
    }

    fn cue() -> Title {
        let mut t=Title { id:"reveal".into(),text:"Move closer".into(),duration:25,..Default::default() };
        t.style.motion=Some(MotionScene{beats:vec![0,10],..Default::default()});
        t
    }
    #[test]
    #[ignore = "Needs the staged Apple Silicon Motion runtime"]
    fn packaged_motion_renders_both_orientations() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut jobs = Vec::new();
        for design in ["wind", "orbit", "spoken"] {
            for portrait in [false, true] {
                let mut title = cue();
                let scene = title.style.motion.as_mut().unwrap();
                scene.design = design.into();
                if design != "spoken" {
                    scene.beats.clear();
                }
                ensure!(title.style.motion.as_ref().unwrap().valid_for(&title));
                let path = tmp.path().join(format!("{design}-{portrait}"));
                jobs.push((path, Paint { title, portrait, fps: 30, first: 9, count: 2 }));
            }
        }
        paint(&jobs)?;
        for (path, job) in jobs {
            let load = |frame| -> Result<_> {
                let image = image::open(path.join(format!("{frame:06}.png")))?.into_rgba8();
                let size = if job.portrait { (1080, 1920) } else { (1920, 1080) };
                ensure!(image.dimensions() == size);
                ensure!(image.pixels().any(|p| p[3] > 0), "Empty Motion graphic");
                Ok(image)
            };
            ensure!(load(9)? != load(10)?, "Frozen Motion graphic");
        }
        Ok(())
    }

    #[test]
    fn word_beats_and_cache_scope() -> Result<()> {
        let mut t=cue();
        let mut edit=Edit::default();
        edit.titles.push(t.clone());
        edit.validate().map_err(anyhow::Error::msg)?;
        let a=key(&t,false,30)?;
        t.start=137;
        assert_eq!(a,key(&t,false,30)?);
        assert_ne!(a,key(&t,true,30)?);
        assert_ne!(a,key(&t,false,60)?);
        t.style.motion.as_mut().unwrap().beats[1]=11;
        assert_ne!(a,key(&t,false,30)?);
        t.text.push('!');
        assert_ne!(a,key(&t,false,30)?);
        for bad in [vec![10,5],vec![0,25],vec![0]] {
            edit.titles[0].style.motion.as_mut().unwrap().beats=bad;
            assert!(edit.validate().is_err());
        }
        edit.titles[0].style.motion.as_mut().unwrap().beats.clear();
        edit.titles[0].style.motion.as_mut().unwrap().design="unknown".into();
        assert!(edit.validate().is_err());
        Ok(())
    }

    #[test]
    #[ignore="Build graphics for a detached Motion edit with the packaged worker"]
    fn prepare_motion_edit() -> Result<()> {
        let dir=PathBuf::from(std::env::var_os("PRODUCER_MOTION_PROOF").context("Choose proof directory")?);
        let (e,_,_)=storage::load_project(&dir)?.context("No project")?;
        for portrait in [false,true] {
            let layers=prepare(&e,portrait,0,e.duration(),false)?;
            ensure!(!layers.is_empty() || e.titles.iter().any(compositor::composition));
            for t in e.titles.iter().filter(|t|compositor::composition(t)){motion_swatch(t,e.fps,t.duration/2,portrait)?;}
            for (idx,path) in layers {
                let t=&e.titles[idx];
                let first=path.join("000000.png");
                ensure!(first.is_file() && path.join(format!("{:06}.png",t.duration-1)).is_file());
                let source=image::open(first)?;
                ensure!((source.width() as usize,source.height() as usize)==render::size(portrait,true));
            }
        }
        Ok(())
    }

    #[test]
    #[ignore="Needs a detached studio with local footage and a bundled renderer"]
    fn verify_motion_edit() -> Result<()> {
        use render::Target;
        use std::io::Read;
        let dir=PathBuf::from(std::env::var_os("PRODUCER_MOTION_PROOF").context("Choose proof directory")?);
        let (e,paths,_)=storage::load_project(&dir)?.context("No project")?;
        let count=e.duration();
        ensure!(count>0 && count<=1200);
        ensure!(e.titles.iter().any(|t|t.style.motion.is_some()));
        let portrait=std::env::var_os("PRODUCER_PORTRAIT").is_some();
        let movie=dir.join(if portrait{"Tall.mp4"}else{"Wide.mp4"});
        if !movie.exists() {
            render::execute(render::command(&e,&paths,0,count,Target::Movie(portrait,&movie))?,&||true)?;
        }
        let mut graph=render::command(&e,&paths,0,count,Target::FullPicture(portrait))?;
        let mut stream=graph.stdout(Stdio::piped()).spawn()?;
        let mut raw=stream.stdout.take().unwrap();
        let mut player=Command::new(ffmpeg()).args(["-v","error","-i"]).arg(&movie)
            .args(["-an","-f","rawvideo","-pix_fmt","nv12","pipe:1"]).stdout(Stdio::piped()).spawn()?;
        let mut decoded=player.stdout.take().unwrap();
        let mut a=vec![0u8;1920*1080*3/2];
        let mut b=a.clone();
        let mut seek_times=vec![];
        let points=[1,count/7,count/3,count/2,2*count/3,count-3];
        for at in 0..count {
            raw.read_exact(&mut a)?;
            decoded.read_exact(&mut b)?;
            if points.contains(&at) {
                let start=Instant::now();
                let probe=render::command(&e,&paths,at,1,Target::FullPicture(portrait))?.output()?;
                seek_times.push(start.elapsed().as_millis());
                ensure!(probe.status.success()&&probe.stdout.len()==a.len(),"Seek failed");
                let delta=a.iter().zip(&probe.stdout).map(|(x,y)|x.abs_diff(*y) as u64).sum::<u64>()as f64/a.len()as f64;
                let compression=a.iter().zip(&b).map(|(x,y)|x.abs_diff(*y)as u64).sum::<u64>()as f64/a.len()as f64;
                eprintln!("frame {at}  mean seek delta {delta:.4}  encoded {compression:.4}");
                ensure!(delta<1.0 && compression<4.0,"Picture mismatch");
            }
        }
        ensure!(raw.read(&mut a)?==0 && decoded.read(&mut b)?==0);
        ensure!(stream.wait()?.success() && player.wait()?.success());
        eprintln!("Checked {count} frames, uncached individual seeks {seek_times:?} ms");
        let mut player=playback::Player::default();
        let view=if portrait {CanvasView::Vertical}else{CanvasView::Landscape};
        ensure!(player.select_quality("1080p"));
        let surfaces=[NativeSurface::new(),NativeSurface::new()];
        let (e,paths)=(Arc::new(e),Arc::new(paths));
        let temp=tempfile::tempdir()?;
        player.bench_hd(temp.path(),(e.clone(),paths.clone()),view)?;
        let mut timing=vec![];
        for i in 0..72 {
            let at=(if i<36 {i*13} else {i+60})%count;
            let surface=&surfaces[portrait as usize];
            let before=surface.latest().map(|f|f.id);
            let started=Instant::now();
            player.skim(&e,at,view,&surfaces,&paths);
            while surface.latest().map(|f|f.id)==before {
                ensure!(started.elapsed()<Duration::from_secs(4),"Monitor stalled");
                thread::sleep(Duration::from_millis(1));
            }
            timing.push(started.elapsed().as_millis());
            if timing.len()==36 {
                timing.sort();
                eprintln!("Prepared HD {} p50 {} ms p95 {} ms worst {} ms",if i<36{"jumps"}else{"drag"},timing[17],timing[34],timing[35]);
                timing.clear();
            }
        }
        Ok(())
    }
}

// Older packages contain full-canvas frames without a sidecar.
pub(super) fn web_bounds(dir: &std::path::Path, portrait: bool) -> Option<(u32,u32,u32,u32)> {
    #[derive(serde::Deserialize)]
    struct Bounds { x:u32, y:u32, width:u32, height:u32 }
    let (w,h) = if portrait { (1080,1920) } else { (1920,1080) };
    let bytes = match std::fs::read(dir.join("bounds.json")) {
        Ok(data) => data,
        Err(e) if e.kind()==std::io::ErrorKind::NotFound => return Some((0,0,w,h)),
        _ => return None,
    };
    let Bounds { x,y,width,height } = serde_json::from_slice(&bytes).ok()?;
    (width>0 && height>0 && x.checked_add(width)?<=w && y.checked_add(height)?<=h)
        .then_some((x,y,width,height))
}
