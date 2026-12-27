#!/usr/bin/env python3
"""Exercise a released updater against a private candidate and a real old bundle."""
import argparse
import contextlib
import functools
import http.server
import json
from pathlib import Path
import platform
import subprocess
import tempfile
import threading

PREVIOUS_RELEASES = {
    "0.6.8": ("b54b389d222108ea421baef934bf2eca1304db29", "shared/updater/producer.pub"),
    "0.6.7": ("df9571185a8045d75dcec50f14b51b3547a68edc", "shared/updater/producer.pub"),
    "0.6.6": ("6c081aa048db1dd172aa7e7e1df025392d9d2d2c", "shared/updater/producer.pub"),
    "0.6.5": ("e4e793fd20663ffb4bc9a67f24d7abec35d34e6b", "shared/updater/producer.pub"),
    "0.6.4": ("f9fd4c87ad55bc54a548d4ea31600c631466848b", "shared/updater/producer.pub"),
    "0.6.3": ("4175e80c24687dd15f0c283d3019c1f72cc54e8e", "shared/updater/producer.pub"),
    "0.6.2": ("92efaf2dfcdd3d9018c65c189e72d29a123f1c98", "shared/updater/producer.pub"),
    "0.6.1": ("6f7b53518a35a048d2804a752b379044646a0cc2", "shared/updater/producer.pub"),
    "0.6.0": ("374c0f2906a8f5e34136107a9e6d760c21f1be21", "shared/updater/producer.pub"),
    "0.5.56": ("ac0565d50abcca00a190861ac0cbe63f6d49c988", "shared/updater/producer.pub"),
    "0.5.5": ("8b67cdd382dd305707feef6bdac11e412cc57a01", "src-tauri/tauri.conf.json"),
    "0.5.55": ("bfd6260bd8e95233643697928484f301204afc87", "shared/updater/producer.pub"),
    "0.5.54": ("29fb9dd936d9b52d7303af5c3b89cf0dd80901db", "shared/updater/producer.pub"),
    "0.5.53": ("7da1d66e9a32e1580a26a04dbb6b2ce92991acb6", "shared/updater/producer.pub"),
    "0.5.52": ("668f133cd46e6e1bf420be7109cc43b6d68a372f", "shared/updater/producer.pub"),
}
DESKTOP = Path("crates/production-runtime/desktop")


def old_file(revision, name):
    return subprocess.check_output(["git", "show", f"{revision}:{name}"], text=True)


def field(app, key):
    return subprocess.check_output(
        ["plutil", "-extract", key, "raw", app / "Contents/Info.plist"], text=True
    ).strip()


def provider_ids(app):
    providers = app / "Contents/Library/SystemExtensions"
    return sorted(
        (field(p, "CFBundleIdentifier"), field(p, "OBSCameraDeviceUUID"))
        for p in providers.glob("*.systemextension")
        if not field(p, "CFBundleIdentifier").endswith("portrait-camera-extension")
    )


@contextlib.contextmanager
def private_feed(root):
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=root)
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}"
        finally:
            server.shutdown()
            thread.join()


def compat_source(base, revision, key_path, version):
    # Only transport addresses and the include location change. In particular,
    # use the old client's embedded key, signature checks, Gatekeeper and swap.
    source = old_file(revision, str(DESKTOP / "src/native_update.rs"))
    for old, new in [
        ("https://producer.dev/updates/macos-arm64.json", f"{base}/macos-arm64.json"),
        ("https://github.com/Boomin-Ai/Producer/releases/download", base),
        (f"../../../../{key_path}", "previous-updater-key"),
    ]:
        if source.count(old) != 1:
            raise RuntimeError("Unexpected old updater source")
        source = source.replace(old, new)
    return "mod updater {\n" + source + "\n}\n" + """
fn main() -> anyhow::Result<()> {
    let app = std::path::PathBuf::from(std::env::args_os().nth(1).unwrap());
    let client = updater::Client::new()?;
    let release = client.check("PREVIOUS_VERSION")?.expect("candidate newer than old installation");
    let update = client.prepare(&app, &release)?;
    update.install()?;
    anyhow::ensure!(update.install().is_err(), "repeat update unexpectedly succeeded");
    Ok(())
}
""".replace("PREVIOUS_VERSION", version)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous_archive", type=Path)
    parser.add_argument("delivery", type=Path)
    parser.add_argument("output", type=Path, help="new empty directory for isolated installation")
    parser.add_argument("--previous-version", choices=PREVIOUS_RELEASES, default="0.5.5")
    args = parser.parse_args()
    revision, key_path = PREVIOUS_RELEASES[args.previous_version]
    if platform.system() != "Darwin" or platform.machine() != "arm64":
        parser.error("Run on Apple Silicon")
    args.output.mkdir(mode=0o700, parents=True, exist_ok=False)
    app = args.output / "Producer.app"
    subprocess.run(["tar", "-xzf", args.previous_archive, "-C", args.output], check=True)
    if field(app, "CFBundleShortVersionString") != args.previous_version:
        raise RuntimeError("Unexpected previous install")
    subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
    subprocess.run(["xcrun", "stapler", "validate", app], check=True)
    subprocess.run(["python3", "scripts/check-camera-bundle.py", app], check=True)
    old_ids = provider_ids(app)
    feed = args.delivery / "macos-arm64.json"
    version = json.loads(feed.read_text())["version"]
    name = f"Producer_{version}_aarch64.app.tar.gz"
    # Use a Cargo example so this compiles with the repository's locked
    # dependencies. The temporary directory keeps it out of shipped binaries.
    examples = DESKTOP / "examples"
    examples.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="upgrade_compat_", dir=examples) as project, \
            tempfile.TemporaryDirectory() as web:
        public = Path(web)
        (public / "macos-arm64.json").symlink_to(feed.resolve())
        archive = public / f"native-silicon-{version}" / name
        archive.parent.mkdir()
        archive.symlink_to((args.delivery / name).resolve())
        example = Path(project)
        with private_feed(public) as base:
            (example / "main.rs").write_text(compat_source(base, revision, key_path, args.previous_version))
            (example / "previous-updater-key").write_text(old_file(revision, key_path))
            subprocess.run([
                "cargo", "run", "--locked", "--manifest-path", DESKTOP / "Cargo.toml",
                "--example", example.name, "--", app.resolve(),
            ], check=True)
    if field(app, "CFBundleShortVersionString") != version or provider_ids(app) != old_ids:
        raise RuntimeError("Updated version or camera device identity mismatch")
    subprocess.run(["python3", "scripts/check-camera-bundle.py", app], check=True)
    subprocess.run(["xcrun", "stapler", "validate", app], check=True)
    print(f"Verified isolated {args.previous_version} to {version} upgrade and camera provider UUID {old_ids}")


if __name__ == "__main__":
    main()
