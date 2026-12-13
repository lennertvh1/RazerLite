//! macOS: not available yet (it needs a virtual audio driver such as BlackHole).

use super::{Backend, Config, Endpoint, Shared};
use crate::settings::Settings;
use std::sync::Arc;

pub struct Unsupported;

impl Unsupported {
    pub fn new(_shared: Arc<Shared>) -> Unsupported {
        Unsupported
    }
}

impl Backend for Unsupported {
    fn endpoints(&mut self) -> Vec<Endpoint> {
        Vec::new()
    }
    fn apply(&mut self, cfg: &Config, _prev: &Config, _st: &mut Settings) -> Result<(), String> {
        if cfg.enabled {
            Err("Virtual audio devices aren't available on macOS yet.".into())
        } else {
            Ok(())
        }
    }
    fn gains_changed(&mut self, _cfg: &Config) {}
    fn install(&mut self, _what: &str, _cfg: &Config) -> Result<String, String> {
        Err("Not available on macOS yet.".into())
    }
    fn rename(&mut self, _cfg: &Config) -> Result<String, String> {
        Err("Not available on macOS yet.".into())
    }
    fn needs_drivers(&self) -> bool {
        false
    }
    fn supported(&self) -> bool {
        false
    }
}
