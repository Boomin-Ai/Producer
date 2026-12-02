# Producer Linux staging studio

This one-guest prototype runs the upstream Rust producer-core on Linux amd64. The core generates and validates a responsive Set and computes its wide layout. A Python WebRTC adapter scales the guest's video into the screen slot in a 640 × 360 program. It measures incoming audio and generates a separate 660 Hz return. The Chrome guest publishes a moving 10 fps pattern and a 440 Hz tone. Sampling starts after the first program frame. Every ten seconds for three minutes, the driver requires decoded video, incoming audio packets, audible host input, and evidence of the program tone.

## Build and stage

From the repo root on Linux amd64 with the musl target installed:

```sh
cargo build --locked --release --target x86_64-unknown-linux-musl --manifest-path crates/production-runtime/Cargo.toml -p producer-production-cli --config 'profile.release.strip=true'
cd labs/cloud-studio-staging
npm ci
wrangler deploy
wrangler secret put RUN_KEY
```

Before deploying, set PRODUCER_CORE_SHA256 in wrangler.jsonc to the SHA-256 of your Linux executable. The Worker verifies the upload before executing it. Use a random staging-only value for RUN_KEY. Set STUDIO_URL to the deployed Worker origin and STUDIO_KEY to that value in the test driver's environment. The single staging instance is shared between test runs. Run one driver at a time.

## Managed Chrome

Set CF_ACCOUNT and CF_BROWSER_TOKEN for Cloudflare Browser Run. Configure TURN_KEY_ID and TURN_KEY_API_TOKEN as encrypted staging Worker secrets. The authenticated /turn route issues ten-minute credentials. Managed Chrome requires a relay candidate on the selected connection throughout the three-minute test.

```sh
npm run test:guest -- ../../crates/production-runtime/target/x86_64-unknown-linux-musl/release/producer-core
```

The driver releases the browser and destroys the staging container in its cleanup path. Local samples.json records both sides of the media connection.

## Chrome alongside the studio

POST the Linux executable bytes to /prepare using the STUDIO_KEY bearer token. POST /start-local-guest to run Google Chrome in a separate process inside the staging container. Poll GET /guest-result for the process log and exit code. Save the measurements before calling POST /stop in cleanup. This path qualifies the media adapter without an external relay. It uses the same guest and assertions as the managed-browser path.

The prototype uses staging signaling and synthetic sources. Application sign-in, the production guest invite and People panel, desktop rendering, and higher-resolution throughput require separate tests.




## Native Studio qualification

The authenticated `/native-studio` endpoint installs the hash-checked Blacksmith Linux Studio artifact. Use `/native-rtc-setup` with freshly issued TURN credentials to install peer dependencies, then `/native-restart` to start Studio. Each provisioning path installs the Linux DTLS record fix before the peer starts.

The Windows qualification driver reads `GET /native-audio-markers` while Linux is a Studio guest. Each new guest process resets the observation. The response reports elapsed detection times for the 541 Hz guest, 913 Hz DJ and 1301 Hz soundboard fixtures and their levels. The DJ and soundboard overlap measures the Windows program return. The guest tone should be absent from that mix-minus return.

Run `python test_staging_peer.py` in the Studio RTC Python environment to exercise peer startup and the fixture meter.
