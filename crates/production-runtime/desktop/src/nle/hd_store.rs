//! Bounded, studio-local picture cache. Only publish completed encodes under
//! their final key. Each player holds independent links, so eviction cannot
//! invalidate an active reader or leak its paths into a portable project.
use super::*;
#[path="hd_identity.rs"]
mod identity;
use std::time::SystemTime;

use self::identity::PREFIX;
const LIMIT: u64 = 768 * MIB;
const ENTRIES: usize = 12;

pub(super) fn location(root:&Path,scope:&Scope)->Option<PathBuf>{
    let (edit,paths)=&scope.doc;
    identity::location(root, edit, paths, [enabled(scope.view,0) as u8,enabled(scope.view,1) as u8])
}

fn regular(path:&Path)->bool{path.symlink_metadata().is_ok_and(|m|m.is_file())}
pub(super) fn discard(path:&Path){
    if !path.symlink_metadata().is_ok_and(|m|m.is_dir()){return}
    for name in FILES {
        let file=path.join(name);
        if regular(&file){let _=fs::remove_file(file);}
    }
    let _=fs::remove_dir(path);
}

pub(super) fn restore(path:&Path,dir:&Path,view:CanvasView)->bool{
    if !path.symlink_metadata().is_ok_and(|m|m.is_dir()){return false}
    for (i,name) in FILES.iter().enumerate(){
        if !enabled(view,i){continue}
        let file=path.join(name);
        if !regular(&file)||analysis::proxy_cache::complete(&file).is_none()||fs::hard_link(&file,dir.join(name)).is_err(){
            for f in FILES {let _=fs::remove_file(dir.join(f));}
            discard(path);
            return false
        }
    }
    if let Ok(d)=fs::File::open(path){let _=d.set_modified(SystemTime::now());}
    true
}

pub(super) fn publish(path:&Path,dir:&Path,view:CanvasView,bytes:u64)->Result<()>{
    let root=path.parent().context("Missing HD cache")?;
    let mut old=vec![];
    let mut total=bytes;
    for entry in fs::read_dir(root)? {
        let entry=entry?;
        let name=entry.file_name();
        let Some(key)=name.to_str().and_then(|s|s.strip_prefix(PREFIX)) else { continue };
        if !entry.file_type()?.is_dir()||key.len()!=64||!key.bytes().all(|b|b.is_ascii_hexdigit()){continue;}
        let size=FILES.iter().filter_map(|f|entry.path().join(f).symlink_metadata().ok()).map(|m|m.len()).sum::<u64>();
        total=total.saturating_add(size);
        old.push((entry.metadata()?.modified()?,entry.path(),size));
    }
    old.sort_unstable();
    let mut count=old.len();
    for (_,folder,size) in old {
        if total<=LIMIT && count<ENTRIES {break}
        discard(&folder);
        if !folder.exists(){total=total.saturating_sub(size);count-=1;}
    }
    ensure!(total<=LIMIT && count<ENTRIES,"HD storage full");
    let stage=tempfile::Builder::new().prefix(super::PREFIX).tempdir_in(root)?;
    for (i,name) in FILES.iter().enumerate(){
        if enabled(view,i){fs::hard_link(dir.join(name),stage.path().join(name))?;}
    }
    fs::rename(stage.path(),path)?;
    Ok(())
}
