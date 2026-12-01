//! Bounded loopback control. A per-Studio DPAPI secret authenticates both endpoints.
pub use crate::ipc_protocol::AssistantRequest;
use crate::{
    engine::Handle,
    ipc_protocol::{self, MAX_REQUEST},
};
use anyhow::{bail, ensure, Context, Result};
use ring::hmac;
use std::{
    fs,
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

#[derive(serde::Serialize, serde::Deserialize)]
struct Endpoint {
    port: u16,
    key: [u8; 32],
}

pub struct RoomListener {
    _owner: fs::File,
    listener: TcpListener,
    endpoint: Endpoint,
    path: PathBuf,
}

pub fn lock_studio(root: &Path) -> Result<fs::File> {
    fs::create_dir_all(root)?;
    let owner = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("studio.lock"))?;
    fs2::FileExt::try_lock_exclusive(&owner).context("This Studio is open in another window")?;
    Ok(owner)
}
pub fn reserve(root:&Path)->Result<RoomListener>{
    let owner=lock_studio(root)?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let key = nonces(
        uuid::Uuid::new_v4().into_bytes(),
        uuid::Uuid::new_v4().into_bytes(),
    );
    let endpoint = Endpoint {
        port: listener.local_addr()?.port(),
        key,
    };
    Ok(RoomListener {
        _owner: owner,
        listener,
        endpoint,
        path: endpoint_path(root),
    })
}

fn endpoint_path(root: &Path) -> PathBuf {
    root.join(".studio-control.dpapi")
}

pub fn serve(reserved: RoomListener, handle: Arc<Handle>) -> Result<()> {
    crate::credentials::save_file(&reserved.path, &serde_json::to_vec(&reserved.endpoint)?)?;
    std::thread::Builder::new()
        .name("studio-control".into())
        .spawn(move || {
            let key = Arc::new(hmac::Key::new(hmac::HMAC_SHA256, &reserved.endpoint.key));
            let active = Arc::new(AtomicUsize::new(0));
            while !handle.closed.load(Ordering::Acquire) {
                let (stream, _) = match reserved.listener.accept() {
                    Ok(conn) => conn,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    Err(_) => break,
                };
                if active.fetch_add(1, Ordering::AcqRel) >= 16 {
                    active.fetch_sub(1, Ordering::Release);
                    continue;
                }
                let (key, count, h) = (key.clone(), active.clone(), handle.clone());
                let started = std::thread::Builder::new()
                    .name("studio-control-client".into())
                    .spawn(move || {
                        let _ = serve_request(stream, &key, &h);
                        count.fetch_sub(1, Ordering::Release);
                    });
                if started.is_err() {
                    active.fetch_sub(1, Ordering::Release);
                }
            }
            let _ = fs::remove_file(&reserved.path);
            // Keep the lease through backend teardown, including capture helpers.
            while !handle.done.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(20));
            }
        })?;
    Ok(())
}

fn nonces(first: [u8; 16], second: [u8; 16]) -> [u8; 32] {
    let mut out = [0; 32];
    out[..16].copy_from_slice(&first);
    out[16..].copy_from_slice(&second);
    out
}

fn proof(role: u8, challenge: [u8; 32]) -> [u8; 33] {
    let mut out = [role; 33];
    out[1..].copy_from_slice(&challenge);
    out
}

fn serve_request(mut stream: TcpStream, key: &hmac::Key, handle: &Handle) -> Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut client_nonce = [0; 16];
    stream.read_exact(&mut client_nonce)?;
    let server_nonce = uuid::Uuid::new_v4().into_bytes();
    let challenge = nonces(client_nonce, server_nonce);
    stream.write_all(&server_nonce)?;
    stream.write_all(hmac::sign(key, &proof(b's', challenge)).as_ref())?;
    let mut check = [0; 32];
    stream.read_exact(&mut check)?;
    hmac::verify(key, &proof(b'c', challenge), &check)
        .map_err(|_| anyhow::anyhow!("Studio control authorization failed"))?;
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    ensure!(
        length > 0 && length <= MAX_REQUEST as usize,
        "Control request too large"
    );
    let mut body = vec![0; length];
    stream.read_exact(&mut body)?;
    let result = ipc_protocol::dispatch(handle, &body)
        .unwrap_or_else(|e| serde_json::json!({"ok":false,"error":e.to_string()}));
    serde_json::to_writer(&mut stream, &result)?;
    stream.write_all(b"\n")?;
    Ok(())
}

pub fn request(root: &Path, json: &str) -> Result<()> {
    ipc_protocol::validate(json)?;
    let bytes = crate::credentials::load_file(&endpoint_path(root))?;
    let Endpoint { port, key } = serde_json::from_slice(&bytes)?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, &key);
    let mut stream =
        TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let client = uuid::Uuid::new_v4().into_bytes();
    stream.write_all(&client)?;
    let mut server = [0; 16];
    stream.read_exact(&mut server)?;
    let challenge = nonces(client, server);
    let mut check = [0; 32];
    stream.read_exact(&mut check)?;
    if hmac::verify(&key, &proof(b's', challenge), &check).is_err() {
        bail!("Could not authenticate the Producer Studio");
    }
    stream.write_all(hmac::sign(&key, &proof(b'c', challenge)).as_ref())?;
    stream.write_all(&(json.len() as u32).to_le_bytes())?;
    stream.write_all(json.as_bytes())?;
    let mut reply = String::new();
    stream.take(12 * 1024 * 1024).read_to_string(&mut reply)?;
    ensure!(!reply.is_empty(), "Studio control closed before answering");
    print!("{reply}");
    Ok(())
}
