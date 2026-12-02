use crate::{p0_call::Guest, platform::Shared};
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

pub fn idle() -> Value {
    json!({"phase":"idle","routePolicy":"directOnly","hostedRelayEnabled":false})
}

pub fn capacity(_: &Path) -> Value {
    json!({"testedGuests":null,"productionQualified":false})
}

pub struct Peer {
    _private: (),
}
impl Peer {
    pub(crate) fn can_host_direct(_: &Path) -> bool {
        false
    }

    pub fn start(
        _: &Path,
        _: Option<&str>,
        _: bool,
        _: bool,
        _: bool,
        _: Option<&str>,
        _: Arc<Mutex<Option<Arc<Shared>>>>,
        _: bool,
    ) -> Result<(Self, Guest)> {
        bail!("Direct native RTC is unavailable in this Windows build")
    }

    pub fn status(&mut self) -> Value {
        idle()
    }
    pub fn set_media(&self, _: Option<bool>, _: Option<bool>) -> Result<()> {
        unavailable()
    }
    pub fn mute_guest(&self, _: bool) -> Result<()> {
        unavailable()
    }
    pub fn tally(&self, _: bool) -> Result<()> {
        unavailable()
    }
    pub fn admit(&mut self, _: Option<(&str, &str, &str)>) -> Result<()> {
        unavailable()
    }
    pub fn link(&self) -> Result<String> {
        unavailable()
    }
}

fn unavailable<T>() -> Result<T> {
    bail!("No Windows native direct call")
}
