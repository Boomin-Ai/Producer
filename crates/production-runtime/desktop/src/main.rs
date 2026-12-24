use producer_music as music;
mod global_cues;
mod audience_badge;
mod marquee;
mod headline;
mod glb;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod virtual_camera;
#[cfg(debug_assertions)]
mod authoring_bench;
mod posters;
mod post_carousel;
mod inspect_picture;
mod aic_layout;
mod render_graph;
mod weather;
mod room_share;
mod stage_history;
mod take_control;
mod p0_call;
mod producer_rtc;
mod rtc_signaling;
mod program_clock;
mod assets;
mod assistant;
mod authored_set;
mod studio_build;
mod assistant_log;
mod assistant_image;
mod clips;
mod studio_audio;
mod dj_visual;
mod broadcast;
mod show_presence;
mod starter_sets;
mod speaker_split;
mod host_director;
mod show_playback;
mod studio_presets;
mod boomin_account;
#[path = "../../../../shared/desktop/boomin.rs"]
mod boomin;
mod error {
    #[derive(Debug, thiserror::Error)]
    pub enum EngineError {
        #[error("{0}")]
        Other(String),
        #[error(transparent)]
        Http(#[from] reqwest::Error),
    }
    pub type EngineResult<T> = Result<T, EngineError>;
}
#[path = "../../../../shared/desktop/clips_media.rs"]
mod clips_media;
mod engine;
mod ipc;
mod model;
mod live_sources;
mod nle;
mod mic_sync;
mod native_update;
mod set_slots;
mod monkey;
mod discord;
mod platform;
mod presentation;
mod recording;
mod take_playback;
mod rune_studio;
mod visual_fixture;
mod visuals;
mod workspace;
use anyhow::{Context, Result};

use std::{
    path::PathBuf,

};
const CHROMIUM_DEV_BUILD: bool = option_env!("PRODUCER_CHROMIUM_DEV").is_some();
const BUNDLED_CHROMIUM: bool = option_env!("PRODUCER_BUNDLED_CHROMIUM").is_some();
static ACTIVE_ROOT:std::sync::RwLock<Option<PathBuf>>=std::sync::RwLock::new(None);
fn root()->PathBuf{ACTIVE_ROOT.read().unwrap().clone().unwrap_or_else(workspace_root)}
fn workspace_root() -> PathBuf {
    std::env::var_os("PRODUCER_NATIVE_ROOM_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            #[cfg(debug_assertions)]
            {
                let exe = std::env::current_exe().ok()?;
                let resources = exe.parent()?.parent()?.join("Resources");
                let profile = PathBuf::from(std::fs::read_to_string(resources.join("witness-profile")).ok()?.trim());
                return (profile.is_absolute() && profile.join("p0-request-microphone").is_file()).then_some(profile);
            }
            #[cfg(not(debug_assertions))]
            None
        })
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").expect("User home directory"))
                .join(if CHROMIUM_DEV_BUILD {
                    "Library/Application Support/Producer Chromium Dev"
                } else if cfg!(debug_assertions) {
                    "Library/Application Support/Producer Native Dev"
                } else {
                    "Library/Application Support/ai.boomin.producer/native"
                })
        })
}
fn main() -> Result<()> {
    let _private_decoders = nle::DecoderShutdown;
    let args: Vec<String> = std::env::args().collect();
    #[cfg(all(debug_assertions, target_os = "macos"))]
    if let Ok(mode) = std::env::var("PRODUCER_DEV_MOTION_BENCH") {
        if mode=="screen" || mode=="screen-hd" {rune_studio::check_monitor();return Ok(())}
        return nle::motion_bench::run(&workspace_root(), mode == "prepared");
    }
    #[cfg(all(debug_assertions,target_os="macos"))]
    if nle::agent_export()? { return Ok(()); }
    match args.get(1).map(String::as_str) {
        #[cfg(all(debug_assertions,target_os="macos"))]
        Some("studio-capture") => return rune_studio::studio_capture::run(&args[2..]),
        #[cfg(debug_assertions)]
        Some("music-master") => return nle::instruments::master_project(&args[2..]),
        #[cfg(debug_assertions)]
        Some("music-project") => return nle::instruments::create_project(&args[2..]),
        #[cfg(debug_assertions)]
        Some("music-presets") => return nle::instruments::presets(&args[2..]),
        #[cfg(debug_assertions)]
        Some("--benchmark-graph-studio") => return engine::show_preview::benchmark_studio(&args[2..]),
        #[cfg(debug_assertions)]
        Some("--benchmark-motion-set") => return engine::motion_rehearsal::benchmark(&args[2..]),
        #[cfg(debug_assertions)]
        #[cfg(target_os = "macos")]
        Some("--broadcast-house-proof") => return rune_studio::broadcast_house_proof(),
        #[cfg(debug_assertions)]
        Some("--assistant-motion-proof") => return assistant::timeline::assistant_motion_proof(std::path::Path::new(args.get(2).context("Choose detached proof directory")?)),
        #[cfg(debug_assertions)]
        Some("--assistant-sign-in") => return assistant::sign_in_check(),
        #[cfg(debug_assertions)]
        Some("--copy-guest-link") => {
            let room_root = root();
            let project: model::RoomProject = serde_json::from_slice(&std::fs::read(room_root.join("room.json"))?)?;
            boomin_account::link_dev_room(&workspace_root(), &room_root, &project.room, &project.production.title)?;
            room_share::copy_url(&room_share::link(&room_root, room_share::LinkKind::Guest)?)?;
            println!("Guest invitation copied");
            return Ok(());
        }
        Some("--assistant-log") => return assistant_log::print(&root(), args.get(2).map_or("latest", String::as_str)),
        Some("--export-authored-set") => {
            anyhow::ensure!(args.len()==4,"Expected set ID and new package folder");
            return authored_set::package::export(&root(),&args[2],std::path::Path::new(&args[3]));
        }
        Some("--import-authored-set") => {
            anyhow::ensure!((3..=4).contains(&args.len()),"Expected package folder and optional new set ID");
            return authored_set::package::import(&root(),std::path::Path::new(&args[2]),args.get(3).map(String::as_str));
        }
        Some("--build-studio") => {
            anyhow::ensure!(args.len() == 4, "Expected source folder and new studio destination");
            return studio_build::build(args[2].as_ref(), args[3].as_ref());
        }
        Some("--rehearse-authored-set") => {
            anyhow::ensure!(matches!(args.len(), 4 | 5 | 7), "Expected design JSON, preview directory, optional new studio directory and optional project and timeline IDs");
            // A portable rehearsal starts from generated sources. Exporting it cannot carry
            // device assignments, recordings, credentials or projects from the running studio.
            let mut room: model::RoomProject = if args.get(4).is_some() {
                model::RoomProject::demo()
            } else {
                serde_json::from_slice(&std::fs::read(root().join("room.json"))?)?
            };
            let design: serde_json::Value=serde_json::from_slice(&std::fs::read(&args[2])?)?;
            let id=design["id"].as_str().context("Missing set ID")?.to_owned();
            let design_has_motion = design.get("motionBadge").is_some_and(|badge| !badge.is_null());
            authored_set::prepare(&room, design)?.install(&mut room)?;
            render_graph::inspect(&room.production.sets[&id])?;
            if args[3] != "-" {
                posters::authored_pairs(&room,&id,std::path::Path::new(&args[3]), |_| Ok(()))?;
            } else {
                anyhow::ensure!(args.len() >= 5, "Provide a new rehearsal studio directory when omitting posters");
                room.compile()?;
            }
            if let Some(dir) = args.get(4) {
                use std::io::Write;
                if let [project, tab] = &args[5..] {
                    uuid::Uuid::parse_str(project)?;
                    uuid::Uuid::parse_str(tab)?;
                    anyhow::ensure!(design_has_motion, "A timeline link requires a Motion badge");
                    room.motion_link = Some(authored_set::motion::Link {
                        set: id.clone(), project: project.clone(), tab: tab.clone(),
                    });
                }
                room.room.clone_from(&id);
                room.production.title = id.replace('-', " ");
                authored_set::motion::take_rehearsal_set(&mut room, id)?;
                if authored_set::motion::resonance_values(&room).is_some() {
                    use crate::workspace::{Edge,PanelId,WorkspaceCommand};
                    let desk=&mut room.workspace;
                    desk.apply(WorkspaceCommand::Visibility{panel:PanelId::Sources,visible:false})?;
                    desk.apply(WorkspaceCommand::Move{panel:PanelId::Controls,edge:Edge::Left})?;
                    desk.apply(WorkspaceCommand::Visibility{panel:PanelId::Inspector,visible:true})?;
                    if let Some(right)=desk.docks.get_mut(&Edge::Right){right.size=330.;}
                    if let Some(left)=desk.docks.get_mut(&Edge::Left){left.size=242.;}
                    desk.validate()?;
                    room.production.title = room.room.split('-').map(|part| {
                        let mut chars = part.chars();
                        chars.next().map(|c| c.to_uppercase().to_string() + chars.as_str()).unwrap_or_default()
                    }).collect::<Vec<_>>().join(" ");
                }
                let bytes = serde_json::to_vec_pretty(&room)?;
                std::fs::create_dir(dir).context("Choose a new rehearsal studio directory")?;
                let mut file = tempfile::NamedTempFile::new_in(dir)?;
                file.write_all(&bytes)?;
                file.persist_noclobber(std::path::Path::new(dir).join("room.json"))?;
            }
            return Ok(());
        }
        #[cfg(debug_assertions)]
        Some("--qualify-author-load") => return authoring_bench::loaded(&args[2..]),
        #[cfg(debug_assertions)]
        Some("--benchmark-author-edits") => return authoring_bench::run(&args[2..]),
        #[cfg(debug_assertions)]
        Some("--rehearse-layout-cues") => return engine::motion_rehearsal::run(&args[2..]),
        Some("--inspect-set-picture") => {
            anyhow::ensure!(args.len() == 4, "Expected query JSON file and output directory");
            let room = serde_json::from_slice(&std::fs::read(root().join("room.json"))?)?;
            let query = serde_json::from_slice(&std::fs::read(&args[2])?)?;
            println!("{}", inspect_picture::capture(&root(), &room, query, std::path::Path::new(&args[3]))?);
            return Ok(());
        }
        Some("--check-set-graph") => {
            anyhow::ensure!(args.len()==4, "Expected set ID and draft JSON path");
            let room: model::RoomProject = serde_json::from_slice(&std::fs::read(root().join("room.json"))?)?;
            let draft = serde_json::from_slice(&std::fs::read(&args[3])?)?;
            engine::set_edit_project(&room, &args[2], &draft)?;
            println!("{}", serde_json::to_string_pretty(&render_graph::inspect(&draft)?)?);
            return Ok(());
        }
        Some("--set-filmstrip") => return posters::filmstrip(&args[2..]),
        Some("--set-posters") => return posters::run(&args[2..], false, false),
        Some("--output-graph-rehearsal") => return posters::run(&args[2..], true, true),
        Some("--render-graph-rehearsal") => return posters::run(&args[2..], true, false),
        _ => {}
    }
    if args.get(1).map(String::as_str)==Some("--forecast-refresh") { return weather::refresh(&root()); }
    if args.get(1).map(String::as_str) == Some("--print-room-link") {
        println!("{}",room_share::link(&root(),room_share::LinkKind::Room)?);
        return Ok(());
    }
    if args.get(1).map(String::as_str) == Some("--import-worker") {
        return assets::import_worker(
            std::path::Path::new(
                args.get(2)
                    .ok_or_else(|| anyhow::anyhow!("Missing source"))?,
            ),
            std::path::Path::new(
                args.get(3)
                    .ok_or_else(|| anyhow::anyhow!("Missing destination"))?,
            ),
        );
    }
    if args.get(1).map(String::as_str) == Some("--inspect-mov") {
        let path = std::path::Path::new(
            args.get(2)
                .ok_or_else(|| anyhow::anyhow!("Missing movie path"))?,
        );
        let mut movie = platform::Movie::open(path)?;
        let frame = movie.frame(movie.start, 1);
        println!(
            "{}",
            serde_json::json!({"duration":movie.duration,"start":movie.start,"frame":frame.as_ref().map(|f|(f.width,f.height))})
        );
        return Ok(());
    }
    if args.get(1).map(String::as_str) == Some("--visual-fixture") {
        let p = visual_fixture::project(args.get(2).map(String::as_str) == Some("light"));
        p.compile()?;
        println!("{}", serde_json::to_string_pretty(&p)?);
        return Ok(());
    }
    let root = root();
    if args.get(1).map(String::as_str) == Some("--inspect-take") {
        let name = args
            .get(2)
            .ok_or_else(|| anyhow::anyhow!("Missing local take name"))?;
        let track = args
            .get(3)
            .ok_or_else(|| anyhow::anyhow!("Missing track"))?
            .parse()?;
        let mut reader = take_playback::TakeDecoder::open(&root, name, track, None)?;
        let mut samples = Vec::new();
        for (i, at) in args.iter().skip(4).enumerate() {
            let at: f64 = at.parse()?;
            let frame = reader.frame(at, i as u64 + 1)?;
            let mut pcm = [0.; 960];
            reader.read(at, i as u64 + 1, &mut pcm)?;
            samples.push(serde_json::json!({"at":at,"frame":frame.as_ref().map(|f|[f.width,f.height]),"audioRms":(pcm.iter().map(|v|v*v).sum::<f32>()/960.).sqrt()}));
        }
        println!("{}", serde_json::json!({"samples":samples}));
        return Ok(());
    }
    if args.get(1).map(String::as_str) == Some("--request") {
        return ipc::request(
            &root,
            args.get(2)
                .ok_or_else(|| anyhow::anyhow!("Expected JSON command"))?,
        );
    }
    #[cfg(all(debug_assertions, target_os = "macos"))]
    if root.join("p0-request-microphone").is_file() && args.len() == 1 {
        use std::ffi::CString;
        unsafe extern "C" { fn nr_request_witness_microphone(path: *const std::ffi::c_char); }
        let receipt = CString::new(root.join("p0-microphone-status").as_os_str().as_encoded_bytes())?;
        unsafe { nr_request_witness_microphone(receipt.as_ptr()); }
    }
    #[cfg(target_os = "macos")]
    unsafe {
        unsafe extern "C" { fn nr_chromium_prepare_application(); }
        // Dev-only media rehearsals can run independently of the embedded
        // browser (including its startup prompts). Never change an existing
        // browser profile or replace the system credential store. Consume
        // the one-shot marker in macOS's per-user temporary directory.
        // Writing to Documents here can block before AppKit can show UI.
        #[cfg(debug_assertions)]
        let offline_rehearsal = std::env::var_os("PRODUCER_DEV_OPEN_LOCAL_ROOM").is_some()
            && (std::env::var_os("PRODUCER_DEV_PANEL_DEMO").is_some()
                || std::fs::remove_file(std::env::temp_dir().join("producer-dev-editorial-once")).is_ok());
        #[cfg(not(debug_assertions))]
        let offline_rehearsal = false;
        if !offline_rehearsal { nr_chromium_prepare_application(); }
    }
    rune_studio::run();
    Ok(())
}
