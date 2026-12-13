//! Linux: PipeWire (through its PulseAudio interface) or PulseAudio. Each channel is a null sink
//! named razerlite_<channel> with a loopback from its monitor to the real output; the loopback's
//! stream volume carries the channel's gain. No mixer thread is needed.

use super::{Backend, Config, Endpoint, Shared, CHANNELS};
use crate::settings::{self, Settings};
use serde_json::Value;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const PREFIX: &str = "razerlite_";

pub struct LinuxBackend {
    shared: Arc<Shared>,
    /// Loopback module per channel, to find its stream for volume changes.
    loops: [Option<u32>; 3],
}

fn pactl(args: &[&str]) -> Result<String, String> {
    let out = Command::new("pactl").args(args).output().map_err(|e| format!("pactl isn't available ({e}). Install PipeWire's pipewire-pulse or PulseAudio."))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn pactl_json(args: &[&str]) -> Vec<Value> {
    let mut a = vec!["-f", "json"];
    a.extend_from_slice(args);
    pactl(&a).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default()
}

fn hex_prop(props: &Value, key: &str) -> Option<u16> {
    let s = props.get(key)?.as_str()?;
    u16::from_str_radix(s.trim_start_matches("0x"), 16).ok()
}

/// Names go into module arguments; keep them simple.
fn clean(name: &str) -> String {
    name.chars().filter(|c| !matches!(c, '"' | '\'' | '\\' | '=')).collect()
}

impl LinuxBackend {
    pub fn new(shared: Arc<Shared>) -> LinuxBackend {
        let mut b = LinuxBackend { shared, loops: [None; 3] };
        b.unload_all(); // left over from a crash
        b
    }

    fn our_modules() -> Vec<u32> {
        // The short list has the index (the JSON one doesn't, in pactl 16): "index<TAB>name<TAB>arguments".
        pactl(&["list", "short", "modules"])
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains(PREFIX))
            .filter_map(|l| l.split('\t').next()?.trim().parse().ok())
            .collect()
    }

    fn unload_all(&mut self) {
        // Loopbacks first, then the sinks they read from.
        let mut mods = Self::our_modules();
        mods.sort_unstable_by(|a, b| b.cmp(a));
        for m in mods {
            let _ = pactl(&["unload-module", &m.to_string()]);
        }
        self.loops = [None; 3];
        self.shared.running.store(false, Ordering::Relaxed);
    }

    fn set_volumes(&self, cfg: &Config) {
        let gains = cfg.gains();
        let inputs = pactl_json(&["list", "sink-inputs"]);
        for (i, m) in self.loops.iter().enumerate() {
            let Some(m) = m else { continue };
            for si in &inputs {
                let owner = si.get("owner_module").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
                if owner == Some(*m as u64) {
                    if let Some(idx) = si.get("index").and_then(Value::as_u64) {
                        let _ = pactl(&["set-sink-input-volume", &idx.to_string(), &format!("{:.4}", gains[i])]);
                    }
                }
            }
        }
    }
}

impl Backend for LinuxBackend {
    fn endpoints(&mut self) -> Vec<Endpoint> {
        let default = pactl(&["get-default-sink"]).unwrap_or_default();
        pactl_json(&["list", "sinks"])
            .iter()
            .filter_map(|s| {
                let id = s.get("name")?.as_str()?.to_string();
                let props = s.get("properties").cloned().unwrap_or(Value::Null);
                let cable = id.strip_prefix(PREFIX).and_then(|c| CHANNELS.iter().position(|x| *x == c));
                let usb = match (hex_prop(&props, "device.vendor.id"), hex_prop(&props, "device.product.id")) {
                    (Some(v), Some(p)) if props.get("device.bus").and_then(Value::as_str) == Some("usb") => Some((v, p)),
                    _ => None,
                };
                Some(Endpoint { name: s.get("description").and_then(Value::as_str).unwrap_or(&id).to_string(), is_default: id == default, id, cable, usb })
            })
            .collect()
    }

    fn apply(&mut self, cfg: &Config, prev: &Config, st: &mut Settings) -> Result<(), String> {
        let default = pactl(&["get-default-sink"]).unwrap_or_default();
        if !cfg.enabled {
            self.unload_all();
            let back = st.get("audio.prev.sink", "");
            if prev.enabled && default.starts_with(PREFIX) && !back.is_empty() {
                let _ = pactl(&["set-default-sink", &back]);
            }
            return Ok(());
        }
        // The real output: the chosen one, else the default as it was before we took it over.
        let output = if !cfg.output.is_empty() {
            cfg.output.clone()
        } else if !default.starts_with(PREFIX) && !default.is_empty() {
            default.clone()
        } else {
            st.get("audio.prev.sink", "")
        };
        if output.is_empty() || output.starts_with(PREFIX) {
            return Err("Pick the output the mix should go to.".into());
        }
        if !default.starts_with(PREFIX) && !default.is_empty() {
            st.set("audio.prev.sink", &default);
        }
        self.unload_all();
        for (i, ch) in cfg.channels.iter().enumerate() {
            let sink = format!("{PREFIX}{}", CHANNELS[i]);
            pactl(&[
                "load-module",
                "module-null-sink",
                &format!("sink_name={sink}"),
                &format!("sink_properties='device.description=\"{}\" device.icon_name=audio-card'", clean(&ch.name)),
            ])
            .map_err(|e| format!("Couldn't create the {} output: {e}", ch.name))?;
            let m = pactl(&[
                "load-module",
                "module-loopback",
                &format!("source={sink}.monitor"),
                &format!("sink={output}"),
                "latency_msec=30",
                "source_dont_move=true",
                &format!("sink_input_properties='media.name=\"RazerLite {}\"'", clean(&ch.name)),
            ])
            .map_err(|e| format!("Couldn't connect {} to the output: {e}", ch.name))?;
            self.loops[i] = m.trim().parse().ok();
        }
        if cfg.set_defaults {
            let _ = pactl(&["set-default-sink", &format!("{PREFIX}game")]);
        } else if default.starts_with(PREFIX) {
            let _ = pactl(&["set-default-sink", &output]);
        }
        // Give PipeWire a moment to create the loopback streams before setting their volume.
        std::thread::sleep(std::time::Duration::from_millis(150));
        self.set_volumes(cfg);
        self.shared.running.store(true, Ordering::Relaxed);
        settings::log(&format!("audio: virtual outputs on, mixing into {output}"));
        Ok(())
    }

    fn gains_changed(&mut self, cfg: &Config) {
        self.set_volumes(cfg);
    }

    fn install(&mut self, _what: &str, _cfg: &Config) -> Result<String, String> {
        Ok("Nothing to install on Linux: the outputs are created when you switch them on.".into())
    }

    fn rename(&mut self, cfg: &Config) -> Result<String, String> {
        if cfg.enabled {
            let mut st = Settings::load();
            self.apply(cfg, cfg, &mut st)?;
            st.save();
        }
        Ok("Names updated.".into())
    }

    fn needs_drivers(&self) -> bool {
        false
    }

    fn supported(&self) -> bool {
        Command::new("pactl").arg("--version").output().is_ok_and(|o| o.status.success())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Channel, Config};

    /// Needs a running PulseAudio/PipeWire: cargo test -- --ignored pulse
    #[test]
    #[ignore]
    fn pulse_round_trip() {
        let shared = Shared::new();
        let mut b = LinuxBackend::new(shared.clone());
        assert!(b.supported());
        let before = pactl(&["get-default-sink"]).unwrap();
        let ch = |n: &str| Channel { name: n.into(), endpoint: String::new(), volume: 100, muted: false, apps: vec![] };
        let mut cfg = Config { enabled: true, channels: [ch("Game"), ch("Voice Chat"), ch("Media")], output: String::new(), chatmix: 0, set_defaults: true };
        let off = Config { enabled: false, ..cfg.clone() };
        let mut st = Settings::default();
        b.apply(&cfg, &off, &mut st).unwrap();
        let eps = b.endpoints();
        let names: Vec<_> = eps.iter().map(|e| (e.id.clone(), e.name.clone(), e.cable)).collect();
        println!("{names:?}");
        assert!(eps.iter().any(|e| e.id == "razerlite_chat" && e.name == "Voice Chat" && e.cable == Some(1)));
        assert_eq!(pactl(&["get-default-sink"]).unwrap(), "razerlite_game");
        assert_eq!(st.get("audio.prev.sink", ""), before);
        cfg.chatmix = 100; // game silent
        b.gains_changed(&cfg);
        let inputs = pactl_json(&["list", "sink-inputs"]);
        let vols: Vec<String> = inputs.iter().map(|i| i["volume"].to_string()).collect();
        println!("{vols:?}");
        assert!(vols.iter().any(|v| v.contains("\"0%\"")));
        b.apply(&off, &cfg, &mut st).unwrap();
        assert_eq!(pactl(&["get-default-sink"]).unwrap(), before);
        assert!(!b.endpoints().iter().any(|e| e.id.starts_with(PREFIX)));
    }
}
