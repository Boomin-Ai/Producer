//! Room-local, bounded cache of public post media. The foreground lane stays available
//! while the background lane prepares the visible page and its successor.
use super::{post_card, Post};
use crate::review_playback::Playback;
use anyhow::{bail, ensure, Context, Result};
use std::{collections::VecDeque, io::Write, sync::{Arc, Mutex}, time::Duration};
use tempfile::TempPath;

const MAX_POST: usize = 48 * 1024 * 1024;
const MAX_CACHE: usize = 128 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Request {
    pub owner: String,
    pub post: String,
    pub details: Option<Post>,
}

impl Request {
    fn same(&self, other: &Self) -> bool {
        self.owner == other.owner && self.post == other.post
    }
}

struct Entry {
    owner: String,
    post: String,
    file: Arc<TempPath>,
    bytes: usize,
}

#[derive(Default)]
struct State {
    entries: VecDeque<Entry>,
    warm: VecDeque<Request>,
    pending: Option<(Request, Playback, u64)>,
    warming: bool,
    selecting: bool,
}

impl State {
    fn get(&mut self, request: &Request) -> Option<Arc<TempPath>> {
        let index = self.entries.iter().position(|e| e.owner == request.owner && e.post == request.post)?;
        let entry = self.entries.remove(index)?;
        let file = entry.file.clone();
        self.entries.push_back(entry);
        Some(file)
    }

    fn store(&mut self, request: &Request, file: Arc<TempPath>, bytes: usize) {
        self.entries.retain(|e| e.owner != request.owner || e.post != request.post);
        self.entries.push_back(Entry { owner: request.owner.clone(), post: request.post.clone(), file, bytes });
        let mut used: usize = self.entries.iter().map(|e| e.bytes).sum();
        while used > MAX_CACHE || self.entries.len() > 12 {
            if let Some(old) = self.entries.pop_front() { used -= old.bytes; } else { break; }
        }
    }
}

#[derive(Default, Clone)]
pub(in super::super) struct MediaCache(Arc<Mutex<State>>);

impl MediaCache {
    pub(super) fn warm(&self, requests: Vec<Request>) {
        let mut state = self.0.lock().unwrap();
        state.warm = requests.into_iter().filter(|r| !state.entries.iter().any(|e| e.owner == r.owner && e.post == r.post))
            .take(12).collect();
        if state.warming || state.warm.is_empty() { return; }
        state.warming = true;
        drop(state);
        self.start(false);
    }

    pub(super) fn select(&self, request: Request, playback: Playback, token: u64) {
        let mut state = self.0.lock().unwrap();
        if let Some(file) = state.get(&request) {
            drop(state);
            playback.open_cached(token, file);
            return;
        }
        state.warm.retain(|r| !r.same(&request));
        state.pending = Some((request, playback, token));
        if state.selecting { return; }
        state.selecting = true;
        drop(state);
        self.start(true);
    }

    fn start(&self, foreground: bool) {
        let cache = self.clone();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
            let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(18)).build();
            loop {
                let work = {
                    let mut state = cache.0.lock().unwrap();
                    let work = if foreground {
                        state.pending.take().map(|(r,p,t)| (r,Some((p,t))))
                    } else {
                        state.warm.pop_front().map(|r| (r,None))
                    };
                    if work.is_none() {
                        if foreground { state.selecting = false; } else { state.warming = false; }
                    }
                    work
                };
                let Some((request, selection)) = work else { break };
                let cancelled = || selection.as_ref().is_some_and(|(p,t)| !p.current(*t));
                if cancelled() { continue; }
                let cached = cache.0.lock().unwrap().get(&request);
                let result = match (cached, &runtime, &client) {
                    (Some(file), _, _) => Ok(file),
                    (None, Ok(runtime), Ok(client)) => runtime.block_on(download(client, &request, cancelled))
                        .map(|(file,size)| {
                            let file = Arc::new(file);
                            cache.0.lock().unwrap().store(&request,file.clone(),size);
                            file
                        }),
                    _ => Err(anyhow::anyhow!("Could not start the review media worker.")),
                };
                if let Some((playback, token)) = selection {
                    match result {
                        Ok(file) => playback.open_cached(token,file),
                        Err(_) if !playback.current(token) => (),
                        Err(_) => playback.fail(token, "Video unavailable. Reload the public profile and try again.".into()),
                    }
                }
            }
        });
    }
}

fn media_url(address: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(address)?;
    ensure!(url.scheme() == "https" && url.port_or_known_default() == Some(443)
        && url.username().is_empty() && url.password().is_none()
        && url.host_str().is_some_and(|host| [".tiktokcdn-us.com", ".tiktokcdn.com", ".tiktok.com"]
            .iter().any(|suffix| host.ends_with(suffix))), "Unsupported post media host");
    Ok(url)
}

async fn download(client: &reqwest::Client, request: &Request, cancelled: impl Fn() -> bool) -> Result<(TempPath, usize)> {
    let owner = super::handle(&request.owner)?;
    let id = &request.post;
    ensure!(!id.is_empty() && id.parse::<u64>().is_ok() && id.bytes().all(|c| c.is_ascii_digit()), "Invalid post ID");
    let referer = format!("https://www.tiktok.com/@{owner}/video/{id}");
    let url = request.details.as_ref().and_then(Post::media_address);
    if let Some(url) = url {
        if let Ok(media) = download_url(client, url, &referer, &cancelled).await { return Ok(media); }
    }
    ensure!(!cancelled(), "Selection changed");
    let detail = post_card::fetch_post(client, &owner, id).await?;
    let url = detail["video"]["playAddr"].as_str().context("No public playback URL")?;
    download_url(client, url, &referer, &cancelled).await
}

async fn download_url(client: &reqwest::Client, address: &str, referer: &str, cancelled: &impl Fn() -> bool) -> Result<(TempPath, usize)> {
    let mut url = media_url(address)?;
    for _ in 0..=3 {
        ensure!(!cancelled(), "Selection changed");
        let response = client.get(url.clone()).header(reqwest::header::REFERER, referer).send().await?;
        if response.status().is_redirection() {
            let address = response.headers().get(reqwest::header::LOCATION).context("Missing media location")?.to_str()?;
            url = media_url(url.join(address)?.as_str())?;
            continue;
        }
        let mut response = response.error_for_status()?;
        ensure!(response.content_length().is_none_or(|len| len <= MAX_POST as u64), "Post exceeds cache limit");
        let mut file = tempfile::Builder::new().prefix("producer-post-").suffix(".mp4").tempfile()?;
        let mut size = 0;
        while let Some(chunk) = response.chunk().await? {
            ensure!(!cancelled(), "Selection changed");
            size += chunk.len();
            ensure!(size <= MAX_POST, "Post exceeds cache limit");
            file.write_all(&chunk)?;
        }
        ensure!(size > 0, "Empty post");
        file.flush()?;
        return Ok((file.into_temp_path(), size));
    }
    bail!("Too many media redirects")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_cache_validates_redirect_hosts_and_bounds_disk() {
        assert!(media_url("https://v1.tiktokcdn.com/video").is_ok());
        for rejected in ["http://v1.tiktokcdn.com/video", "https://v1.tiktokcdn.com:444/video",
            "https://cdn.tiktok.com.invalid/local", "https://user@v1.tiktokcdn.com/video", "https://127.0.0.1/video"] {
            assert!(media_url(rejected).is_err());
        }
        let mut state = State::default();
        for n in 0..4 {
            let r = Request { owner:"test".into(), post:n.to_string(), details:None };
            state.store(&r, Arc::new(tempfile::NamedTempFile::new().unwrap().into_temp_path()), MAX_POST);
        }
        assert_eq!(state.entries.len(), 2);
        assert_eq!(state.entries.front().unwrap().post, "2");
    }
}
