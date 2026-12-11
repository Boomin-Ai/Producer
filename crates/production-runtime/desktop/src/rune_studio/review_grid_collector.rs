use super::{clean, count, Post, Profile};
use anyhow::{Context, Result};
use serde_json::Value;
use std::{collections::HashSet, io::{BufRead, BufReader}, os::windows::process::CommandExt,
    process::{Child, Command, Stdio}, sync::mpsc, time::{Duration, Instant}};

pub(super) struct Collector {
    child: Option<(Child, tempfile::TempDir)>,
    samples: mpsc::Receiver<Value>,
    seen: HashSet<String>,
    started: Instant,
    progress: Instant,
    saw_grid: bool,
}

impl Collector {
    pub(super) fn start(profile: &Profile) -> Result<Self> {
        let browser = std::env::current_exe()?.with_file_name("browser").join("producer-browser.exe");
        let folder = tempfile::Builder::new().prefix("producer-public-profile-").tempdir()?;
        let mut child = Command::new(browser).arg("--collect-public-profile").arg(folder.path()).arg(&profile.handle)
            .creation_flags(0x08000000).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
            .spawn().context("Public profile browser unavailable")?;
        let stdout = child.stdout.take().context("Missing public profile reader")?;
        let (tx,samples) = mpsc::sync_channel(2);
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(sample) = serde_json::from_str::<Value>(&line) {
                    if tx.send(sample).is_err() { break; }
                }
            }
        });
        Ok(Self {child:Some((child,folder)), samples, started:Instant::now(), progress:Instant::now(),
            seen:profile.posts.iter().map(|p| p.id.clone()).collect(), saw_grid:false})
    }

    pub(super) fn poll(&mut self, profile: &mut Profile) -> (bool, Option<&'static str>) {
        let mut changed = false;
        let mut disconnected = false;
        loop {
            let sample = match self.samples.try_recv() {
                Ok(sample) => sample,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => { disconnected = true; break; }
            };
            if profile.name.is_empty() || profile.name.eq_ignore_ascii_case(&profile.handle) {
                let name = clean(&sample["name"],52);
                if !name.is_empty() && name != profile.name { profile.name = name; changed = true; }
            }
            for (field,stored) in [("followers",&mut profile.followers),("following",&mut profile.following),("likes",&mut profile.likes)] {
                if stored.is_none() {
                    if let Some(value) = count(&sample[field]) { *stored = Some(value); changed = true; }
                }
            }
            for item in sample["posts"].as_array().into_iter().flatten() {
                let Some(id) = item["id"].as_str().filter(|s| s.parse::<u64>().is_ok() && s.bytes().all(|c| c.is_ascii_digit())) else { continue };
                self.saw_grid = true;
                if !self.seen.insert(id.to_owned()) { continue; }
                self.progress = Instant::now();
                profile.posts.push(Post {
                    id:id.to_owned(), caption:clean(&item["caption"],160), play_url:None,
                    cover:item["cover"].as_str().filter(|u| u.starts_with("https://")).map(str::to_owned),
                    views:count(&item["views"]), likes:None, comments:None, shares:None, published_at:None,
                    media:Default::default(),
                });
                changed = true;
                if profile.posts.len() >= 5000 { return (changed,Some("Session limit reached")); }
            }
        }
        if changed {
            profile.posts.sort_by(|a,b| b.id.len().cmp(&a.id.len()).then_with(|| b.id.cmp(&a.id)));
        }
        let end = if profile.video_count.is_some_and(|n| n > 0 && profile.posts.len() as u64 >= n) {
            Some("Profile count reached")
        } else if disconnected || self.started.elapsed() > Duration::from_secs(300) ||
            self.progress.elapsed() > Duration::from_secs(if self.saw_grid { 20 } else { 45 }) {
            Some(if self.saw_grid { "Profile stopped returning new posts" } else { "Profile grid unavailable in WebView2" })
        } else { None };
        (changed,end)
    }
}

impl Drop for Collector {
    fn drop(&mut self) {
        if let Some((mut child,folder)) = self.child.take() {
            // Close the browser outside the UI thread before cleaning its isolated user-data folder.
            std::thread::spawn(move || {
                let _ = child.kill();
                let _ = child.wait();
                drop(folder);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_grid_collector_deduplicates_public_cards_and_reaches_reported_count() {
        let (tx,samples) = mpsc::sync_channel(2);
        let mut collector = Collector { child:None, samples, seen:Default::default(), started:Instant::now(),
            progress:Instant::now(), saw_grid:false };
        let mut profile = Profile { handle:"test".into(), video_count:Some(3), ..Default::default() };
        tx.send(serde_json::json!({"name":"Demo","followers":1250,"posts":[{"id":"41"},{"id":"42"}]})).unwrap();
        assert_eq!(collector.poll(&mut profile),(true,None));
        tx.send(serde_json::json!({"posts":[{"id":"42"},{"id":"43"},{"id":"other"}]})).unwrap();
        assert_eq!(collector.poll(&mut profile),(true,Some("Profile count reached")));
        assert_eq!(profile.followers,Some(1250));
        assert_eq!(profile.posts.iter().map(|p|p.id.as_str()).collect::<Vec<_>>(),["43","42","41"]);
    }
}
