//! Windows: VB-Audio virtual cables as the Game, Chat and Media outputs, a WASAPI mixer thread that
//! captures them (loopback) and plays the mix on the real output, and an elevated helper
//! (this same exe with --audio-admin) that installs the drivers and renames the outputs.

use super::{Backend, Config, Endpoint, Mixer, Shared, CHANNELS};
use crate::settings::{self, Settings};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use wasapi::{DeviceEnumerator, Direction, Role, SampleType, StreamMode, WaveFormat};

pub const CABLE_URL: &str = "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip";
pub const CABLE_PAGE: &str = "https://vb-audio.com/Cable/";
const RATE: usize = 48000;

fn com() {
    let _ = wasapi::initialize_mta();
}

// ------------------------------------------------------------------ default devices

/// IPolicyConfig: the (undocumented, but stable since Windows 7) interface the Sound control panel
/// uses to change the default devices.
mod policy {
    #![allow(non_snake_case, clippy::upper_case_acronyms)]
    use std::ffi::c_void;
    use windows_core::HRESULT;
    type PCWSTR = *const u16;

    #[windows_core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    pub unsafe trait IPolicyConfig: windows_core::IUnknown {
        pub unsafe fn GetMixFormat(&self, id: PCWSTR, fmt: *mut *mut c_void) -> HRESULT;
        pub unsafe fn GetDeviceFormat(&self, id: PCWSTR, default: i32, fmt: *mut *mut c_void) -> HRESULT;
        pub unsafe fn ResetDeviceFormat(&self, id: PCWSTR) -> HRESULT;
        pub unsafe fn SetDeviceFormat(&self, id: PCWSTR, a: *mut c_void, b: *mut c_void) -> HRESULT;
        pub unsafe fn GetProcessingPeriod(&self, id: PCWSTR, default: i32, a: *mut i64, b: *mut i64) -> HRESULT;
        pub unsafe fn SetProcessingPeriod(&self, id: PCWSTR, a: *mut i64) -> HRESULT;
        pub unsafe fn GetShareMode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
        pub unsafe fn SetShareMode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
        pub unsafe fn GetPropertyValue(&self, id: PCWSTR, key: *const c_void, v: *mut c_void) -> HRESULT;
        pub unsafe fn SetPropertyValue(&self, id: PCWSTR, key: *const c_void, v: *mut c_void) -> HRESULT;
        pub unsafe fn SetDefaultEndpoint(&self, id: PCWSTR, role: u32) -> HRESULT;
        pub unsafe fn SetEndpointVisibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
    }

    pub const CLSID_POLICY_CONFIG: windows::core::GUID = windows::core::GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
}

// ------------------------------------------------------------------ per-app output and volume

/// IAudioPolicyConfigFactory: what Windows' "App volume and device preferences" page uses to send
/// one app to another output. Undocumented; two IIDs depending on the Windows build. The first
/// three methods are IInspectable's.
mod apppolicy {
    #![allow(non_snake_case)]
    use std::ffi::c_void;
    use windows_core::HRESULT;

    macro_rules! factory {
        ($name:ident, $iid:literal) => {
            #[windows_core::interface($iid)]
            pub unsafe trait $name: windows_core::IUnknown {
                pub unsafe fn GetIids(&self, a: *mut u32, b: *mut *mut c_void) -> HRESULT;
                pub unsafe fn GetRuntimeClassName(&self, a: *mut *mut c_void) -> HRESULT;
                pub unsafe fn GetTrustLevel(&self, a: *mut i32) -> HRESULT;
                pub unsafe fn m00(&self) -> HRESULT;
                pub unsafe fn m01(&self) -> HRESULT;
                pub unsafe fn m02(&self) -> HRESULT;
                pub unsafe fn m03(&self) -> HRESULT;
                pub unsafe fn m04(&self) -> HRESULT;
                pub unsafe fn m05(&self) -> HRESULT;
                pub unsafe fn m06(&self) -> HRESULT;
                pub unsafe fn m07(&self) -> HRESULT;
                pub unsafe fn m08(&self) -> HRESULT;
                pub unsafe fn m09(&self) -> HRESULT;
                pub unsafe fn m10(&self) -> HRESULT;
                pub unsafe fn m11(&self) -> HRESULT;
                pub unsafe fn m12(&self) -> HRESULT;
                pub unsafe fn m13(&self) -> HRESULT;
                pub unsafe fn m14(&self) -> HRESULT;
                pub unsafe fn m15(&self) -> HRESULT;
                pub unsafe fn m16(&self) -> HRESULT;
                pub unsafe fn m17(&self) -> HRESULT;
                pub unsafe fn m18(&self) -> HRESULT;
                pub unsafe fn SetPersistedDefaultAudioEndpoint(&self, pid: u32, flow: i32, role: i32, device: *mut c_void) -> HRESULT;
                pub unsafe fn GetPersistedDefaultAudioEndpoint(&self, pid: u32, flow: i32, role: i32, device: *mut *mut c_void) -> HRESULT;
                pub unsafe fn ClearAllPersistedApplicationDefaultEndpoints(&self) -> HRESULT;
            }
        };
    }
    factory!(FactoryNew, "2a59116d-6c4f-45e0-a74f-707e3fef9258");
    factory!(FactoryOld, "ab3d4648-e242-459f-b02f-541c70306324");
}

enum AppPolicy {
    New(apppolicy::FactoryNew),
    Old(apppolicy::FactoryOld),
}

impl AppPolicy {
    fn get() -> Option<AppPolicy> {
        use windows::Win32::System::WinRT::RoGetActivationFactory;
        let class = windows_core::HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
        unsafe {
            if let Ok(f) = RoGetActivationFactory::<apppolicy::FactoryNew>(&class) {
                return Some(AppPolicy::New(f));
            }
            RoGetActivationFactory::<apppolicy::FactoryOld>(&class).ok().map(AppPolicy::Old)
        }
    }

    /// Sends the app to `endpoint` (an endpoint id), or back to the default with None.
    fn route(&self, pid: u32, endpoint: Option<&str>) -> bool {
        let hs = endpoint.map(|id| windows_core::HSTRING::from(format!(r"\\?\SWD#MMDEVAPI#{id}#{{e6327cad-dcec-4949-ae8a-991e976a79d2}}")));
        let ptr: *mut std::ffi::c_void = match &hs {
            Some(h) => unsafe { std::mem::transmute_copy(h) },
            None => std::ptr::null_mut(),
        };
        let mut ok = true;
        for role in [0, 1] {
            // eRender = 0; eConsole = 0, eMultimedia = 1
            let hr = unsafe {
                match self {
                    AppPolicy::New(f) => f.SetPersistedDefaultAudioEndpoint(pid, 0, role, ptr),
                    AppPolicy::Old(f) => f.SetPersistedDefaultAudioEndpoint(pid, 0, role, ptr),
                }
            };
            ok &= hr.is_ok();
        }
        ok
    }
}

fn process_name(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows_core::PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&path).file_name().map(|n| n.to_string_lossy().to_lowercase())
    }
}

/// Every app with a sound session on any output: (pid, exe name, its volume control).
fn audio_sessions() -> Vec<(u32, String, windows::Win32::Media::Audio::ISimpleAudioVolume)> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    com();
    let mut out = Vec::new();
    unsafe {
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return out };
        let Ok(coll) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return out };
        for i in 0..coll.GetCount().unwrap_or(0) {
            let Ok(dev) = coll.Item(i) else { continue };
            let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(list) = mgr.GetSessionEnumerator() else { continue };
            for j in 0..list.GetCount().unwrap_or(0) {
                let Ok(s) = list.GetSession(j) else { continue };
                let Ok(s2) = s.cast::<IAudioSessionControl2>() else { continue };
                let pid = s2.GetProcessId().unwrap_or(0);
                if pid == 0 {
                    continue; // system sounds
                }
                let Some(name) = process_name(pid) else { continue };
                if let Ok(vol) = s.cast::<ISimpleAudioVolume>() {
                    out.push((pid, name, vol));
                }
            }
        }
    }
    out
}

/// Keeps the apps of app-mode channels on the real output, with their channel's volume.
fn app_thread(output: String, chans: Vec<(usize, Vec<String>)>, shared: Arc<Shared>) {
    use std::collections::{HashMap, HashSet};
    com();
    let policy = AppPolicy::get();
    if policy.is_none() {
        settings::log("audio: per-app output isn't available on this Windows version");
    }
    let mut routed: HashSet<u32> = HashSet::new();
    let mut vols: Vec<(u32, usize, windows::Win32::Media::Audio::ISimpleAudioVolume, f32)> = Vec::new();
    let mut tick = 0u32;
    while !shared.stop.load(Ordering::Relaxed) {
        if tick % 8 == 0 {
            // New apps and sessions show up all the time; look every 2 s.
            let mut next = Vec::new();
            for (pid, name, vol) in audio_sessions() {
                let Some((ch, _)) = chans.iter().find(|(_, apps)| apps.iter().any(|a| *a == name)) else { continue };
                if let Some(p) = &policy {
                    if routed.insert(pid) && !p.route(pid, Some(&output)) {
                        settings::log(&format!("audio: couldn't send {name} to the output"));
                    }
                }
                let last = vols.iter().find(|v| v.0 == pid && v.1 == *ch).map(|v| v.3).unwrap_or(-1.0);
                next.push((pid, *ch, vol, last));
            }
            vols = next;
        }
        for v in vols.iter_mut() {
            let g = shared.gain(v.1).clamp(0.0, 1.0);
            if (g - v.3).abs() > 0.001 {
                unsafe {
                    let _ = v.2.SetMasterVolume(g, std::ptr::null());
                }
                v.3 = g;
            }
        }
        tick = tick.wrapping_add(1);
        thread::sleep(Duration::from_millis(250));
    }
    // Hand the apps back: full volume, default output.
    for v in &vols {
        unsafe {
            let _ = v.2.SetMasterVolume(1.0, std::ptr::null());
        }
    }
    if let Some(p) = &policy {
        for pid in routed {
            p.route(pid, None);
        }
    }
}

/// Makes `id` the default output for the given roles (0 console, 1 multimedia, 2 communications).
fn set_default(id: &str, roles: &[u32]) -> Result<(), String> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    com();
    let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let pc: policy::IPolicyConfig = CoCreateInstance(&policy::CLSID_POLICY_CONFIG, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        for r in roles {
            pc.SetDefaultEndpoint(wide.as_ptr(), *r).ok().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn default_id(role: Role) -> String {
    com();
    DeviceEnumerator::new().and_then(|e| e.get_default_device_for_role(Direction::Render, role)).and_then(|d| d.get_id()).unwrap_or_default()
}

// ------------------------------------------------------------------ endpoints

/// Which channel a VB-Audio cable is for: the free cable is Game, A is Chat, B is Media.
fn cable_channel(name: &str, iface: &str) -> Option<usize> {
    let n = format!("{} | {}", name, iface).to_lowercase();
    if !n.contains("vb-audio") && !n.contains("cable") {
        return None;
    }
    if !iface.to_lowercase().contains("vb-audio") {
        return None;
    }
    let i = iface.to_lowercase();
    if i.contains("cable a") || i.contains("cable-a") || n.contains("cable-a input") {
        Some(1)
    } else if i.contains("cable b") || i.contains("cable-b") || n.contains("cable-b input") {
        Some(2)
    } else if i.contains("virtual cable") {
        Some(0)
    } else {
        None
    }
}

/// "…USB\VID_36BC&PID_0001…" somewhere in the endpoint's properties.
fn usb_ids(dev: &wasapi::Device) -> Option<(u16, u16)> {
    use windows::Win32::System::Com::STGM_READ;
    unsafe {
        let store = dev.as_immdevice().OpenPropertyStore(STGM_READ).ok()?;
        let n = store.GetCount().ok()?;
        for i in 0..n {
            let mut key = windows::Win32::Foundation::PROPERTYKEY::default();
            if store.GetAt(i, &mut key).is_err() {
                continue;
            }
            let Ok(v) = store.GetValue(&key) else { continue };
            let s = v.to_string().to_uppercase();
            if let Some(p) = s.find("VID_") {
                let vid = u16::from_str_radix(s.get(p + 4..p + 8)?, 16).ok()?;
                let pid = s.find("PID_").and_then(|q| u16::from_str_radix(s.get(q + 4..q + 8)?, 16).ok()).unwrap_or(0);
                return Some((vid, pid));
            }
        }
    }
    None
}

pub fn list_endpoints() -> Vec<Endpoint> {
    com();
    let Ok(en) = DeviceEnumerator::new() else { return Vec::new() };
    let default = default_id(Role::Console);
    let Ok(coll) = en.get_device_collection(Direction::Render) else { return Vec::new() };
    let mut out = Vec::new();
    for dev in &coll {
        let Ok(dev) = dev else { continue };
        let Ok(id) = dev.get_id() else { continue };
        let name = dev.get_friendlyname().unwrap_or_default();
        let iface = dev.get_interface_friendlyname().unwrap_or_default();
        out.push(Endpoint { cable: cable_channel(&name, &iface), usb: usb_ids(&dev), is_default: id == default, id, name });
    }
    out
}

// ------------------------------------------------------------------ mixer

struct Streams {
    render: wasapi::AudioClient,
    render_client: wasapi::AudioRenderClient,
    event: wasapi::Handle,
    captures: Vec<(usize, wasapi::AudioClient, wasapi::AudioCaptureClient)>,
}

fn format() -> WaveFormat {
    WaveFormat::new(32, 32, SampleType::Float, RATE, 2, None)
}

fn open(output: &str, inputs: &[(usize, String)]) -> Result<Streams, String> {
    com();
    let en = DeviceEnumerator::new().map_err(|e| e.to_string())?;
    let fmt = format();
    let out_dev = en.get_device(output).map_err(|e| format!("The output isn't available ({e})."))?;
    let mut render = out_dev.get_iaudioclient().map_err(|e| e.to_string())?;
    render
        .initialize_client(&fmt, Direction::Render, StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 200_000 }, None)
        .map_err(|e| format!("Couldn't open the output: {e}"))?;
    let event = render.set_get_eventhandle().map_err(|e| e.to_string())?;
    let render_client = render.get_audiorenderclient().map_err(|e| e.to_string())?;
    let mut captures = Vec::new();
    for (ch, id) in inputs {
        let dev = en.get_device(id).map_err(|e| format!("The {} output isn't available ({e}).", CHANNELS[*ch]))?;
        let mut c = dev.get_iaudioclient().map_err(|e| e.to_string())?;
        // Loopback on the cable's playback side: whatever apps play into it.
        c.initialize_client(&fmt, Direction::Capture, StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: 1_000_000 }, None)
            .map_err(|e| format!("Couldn't listen to the {} output: {e}", CHANNELS[*ch]))?;
        let cc = c.get_audiocaptureclient().map_err(|e| e.to_string())?;
        captures.push((*ch, c, cc));
    }
    for (_, c, _) in &captures {
        c.start_stream().map_err(|e| e.to_string())?;
    }
    render.start_stream().map_err(|e| e.to_string())?;
    Ok(Streams { render, render_client, event, captures })
}

fn run_streams(s: &Streams, shared: &Shared) -> Result<(), String> {
    // 60 ms per channel at most: enough for the clocks to drift a little, low enough for chat.
    let mut mixer = Mixer::new(RATE * 60 / 1000);
    let mut bytes = Vec::new();
    let mut out = Vec::new();
    let mut peaks = [0f32; 3];
    while !shared.stop.load(Ordering::Relaxed) {
        if s.event.wait_for_event(100).is_err() {
            continue;
        }
        for (ch, _, cc) in &s.captures {
            loop {
                let n = cc.get_next_packet_size().map_err(|e| e.to_string())?.unwrap_or(0);
                if n == 0 {
                    break;
                }
                bytes.resize(n as usize * 8, 0);
                let (frames, _info) = cc.read_from_device(&mut bytes).map_err(|e| e.to_string())?;
                let samples: Vec<f32> = bytes[..frames as usize * 8].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                mixer.push(*ch, &samples);
            }
        }
        let space = s.render.get_available_space_in_frames().map_err(|e| e.to_string())? as usize;
        if space == 0 {
            continue;
        }
        let gains = [shared.gain(0), shared.gain(1), shared.gain(2)];
        let p = mixer.mix(space, gains, &mut out);
        let data: Vec<u8> = out.iter().flat_map(|v| v.to_le_bytes()).collect();
        s.render_client.write_to_device(&data, None).map_err(|e| e.to_string())?;
        for i in 0..3 {
            peaks[i] = (peaks[i] * 0.85).max(p[i]);
            shared.peaks[i].store(peaks[i].to_bits(), Ordering::Relaxed);
        }
    }
    Ok(())
}

fn mixer_thread(output: String, inputs: Vec<(usize, String)>, shared: Arc<Shared>) {
    let mut logged = false;
    while !shared.stop.load(Ordering::Relaxed) {
        match open(&output, &inputs) {
            Ok(s) => {
                shared.running.store(true, Ordering::Relaxed);
                shared.set_error(None);
                settings::log("audio: mixer running");
                logged = false;
                let r = run_streams(&s, &shared);
                let _ = s.render.stop_stream();
                for (_, c, _) in &s.captures {
                    let _ = c.stop_stream();
                }
                shared.running.store(false, Ordering::Relaxed);
                if let Err(e) = r {
                    settings::log(&format!("audio: mixer stopped: {e}"));
                    shared.set_error(Some(format!("Audio stopped: {e}. Retrying…")));
                }
            }
            Err(e) => {
                if !logged {
                    settings::log(&format!("audio: {e}"));
                    logged = true;
                }
                shared.set_error(Some(e));
            }
        }
        // Devices come and go (headset off, cable reinstalled): try again shortly.
        for _ in 0..20 {
            if shared.stop.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    for p in &shared.peaks {
        p.store(0f32.to_bits(), Ordering::Relaxed);
    }
}

// ------------------------------------------------------------------ backend

pub struct WinBackend {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    apps: Option<JoinHandle<()>>,
}

impl WinBackend {
    pub fn new(shared: Arc<Shared>) -> WinBackend {
        WinBackend { shared, thread: None, apps: None }
    }

    fn stop(&mut self) {
        if self.thread.is_some() || self.apps.is_some() {
            self.shared.stop.store(true, Ordering::Relaxed);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
            if let Some(t) = self.apps.take() {
                let _ = t.join();
            }
            self.shared.stop.store(false, Ordering::Relaxed);
        }
        self.shared.running.store(false, Ordering::Relaxed);
    }

    /// Runs this exe elevated with --audio-admin, in the background, and reports in the UI.
    fn run_admin_job(&mut self, job: Value, busy: &str) -> Result<String, String> {
        if self.shared.task.lock().ok().and_then(|t| t.clone()).is_some_and(|(b, _)| b) {
            return Err("Still busy with the previous step.".into());
        }
        let shared = self.shared.clone();
        shared.set_task(true, busy);
        thread::spawn(move || {
            let r = (|| -> Result<String, String> {
                let mut job = job;
                if let Some(url) = job.get("download").and_then(Value::as_str).map(str::to_string) {
                    let zip = download(&url)?;
                    job["zips"] = json!([zip]);
                }
                let mut setups = Vec::new();
                for z in job.get("zips").and_then(Value::as_array).cloned().unwrap_or_default() {
                    let dir = super::extract_zip(Path::new(z.as_str().unwrap_or_default()))?;
                    setups.extend(find_setups(&dir));
                }
                if job.get("zips").is_some() && setups.is_empty() {
                    return Err("The download doesn't contain a VB-Audio setup program.".into());
                }
                job["setups"] = json!(setups.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>());
                shared.set_task(true, if setups.is_empty() { "Waiting for you to allow the change…" } else { "Installing: confirm the Windows prompts…" });
                run_elevated(&job)
            })();
            match r {
                Ok(m) => shared.set_task(false, &m),
                Err(e) => shared.set_task(false, &format!("⚠ {e}")),
            }
        });
        Ok(busy.to_string())
    }
}

impl Backend for WinBackend {
    fn endpoints(&mut self) -> Vec<Endpoint> {
        list_endpoints()
    }

    fn apply(&mut self, cfg: &Config, prev: &Config, st: &mut Settings) -> Result<(), String> {
        self.stop();
        let ours: Vec<String> = cfg.channels.iter().map(|c| c.endpoint.clone()).filter(|e| !e.is_empty()).collect();
        let console = default_id(Role::Console);
        let comms = default_id(Role::Communications);
        if !cfg.enabled {
            // Put the defaults back if they are still ours.
            if prev.enabled && prev.set_defaults {
                let prev_ours: Vec<&str> = prev.channels.iter().map(|c| c.endpoint.as_str()).collect();
                let back = st.get("audio.prev.console", "");
                if prev_ours.contains(&console.as_str()) && !back.is_empty() {
                    let _ = set_default(&back, &[0, 1]);
                }
                let back = st.get("audio.prev.comms", "");
                if prev_ours.contains(&comms.as_str()) && !back.is_empty() {
                    let _ = set_default(&back, &[2]);
                }
            }
            return Ok(());
        }
        if !ours.contains(&console) && !console.is_empty() {
            st.set("audio.prev.console", &console);
        }
        if !ours.contains(&comms) && !comms.is_empty() {
            st.set("audio.prev.comms", &comms);
        }
        let output = if !cfg.output.is_empty() { cfg.output.clone() } else { st.get("audio.prev.console", &console) };
        if output.is_empty() || ours.contains(&output) {
            return Err("Pick the output the mix should go to (your headset or speakers).".into());
        }
        let inputs: Vec<(usize, String)> = cfg.channels.iter().enumerate().filter(|(_, c)| !c.endpoint.is_empty() && c.endpoint != output).map(|(i, c)| (i, c.endpoint.clone())).collect();
        if cfg.channels[0].endpoint.is_empty() {
            return Err(format!("{} needs VB-CABLE: install it under Setup.", cfg.channels[0].name));
        }
        let app_chans: Vec<(usize, Vec<String>)> = cfg.channels.iter().enumerate().filter(|(_, c)| c.app_mode()).map(|(i, c)| (i, c.apps.clone())).collect();
        if cfg.set_defaults {
            let game = &cfg.channels[0].endpoint;
            let chat = &cfg.channels[1].endpoint;
            if !game.is_empty() {
                let _ = set_default(game, &[0, 1]);
            }
            if !chat.is_empty() {
                let _ = set_default(chat, &[2]);
            }
        }
        let shared = self.shared.clone();
        let out2 = output.clone();
        self.thread = Some(thread::spawn(move || mixer_thread(output, inputs, shared)));
        if !app_chans.is_empty() {
            let shared = self.shared.clone();
            self.apps = Some(thread::spawn(move || app_thread(out2, app_chans, shared)));
        }
        Ok(())
    }

    fn gains_changed(&mut self, _cfg: &Config) {
        // The mixer reads the gains live.
    }

    fn install(&mut self, what: &str, cfg: &Config) -> Result<String, String> {
        let names: Vec<&str> = cfg.channels.iter().map(|c| c.name.as_str()).collect();
        let endpoints: Vec<&str> = cfg.channels.iter().map(|c| c.endpoint.as_str()).collect();
        match what {
            "ab" => {
                let Some(zip) = find_ab_zip() else {
                    open_url(CABLE_PAGE);
                    return Err("VB-CABLE A+B isn't in your Downloads folder yet. The VB-Audio page is open: get “VB-CABLE A+B” there (donationware), then press this button again.".into());
                };
                self.run_admin_job(json!({"zips": [zip.to_string_lossy()], "names": names, "endpoints": endpoints}), "Installing VB-CABLE A+B…")
            }
            _ => self.run_admin_job(json!({"download": CABLE_URL, "names": names, "endpoints": endpoints}), "Downloading VB-CABLE…"),
        }
    }

    fn rename(&mut self, cfg: &Config) -> Result<String, String> {
        let names: Vec<&str> = cfg.channels.iter().map(|c| c.name.as_str()).collect();
        let endpoints: Vec<&str> = cfg.channels.iter().map(|c| c.endpoint.as_str()).collect();
        self.run_admin_job(json!({"names": names, "endpoints": endpoints}), "Renaming: allow the change in the Windows prompt…")
    }

    fn sessions(&mut self) -> Vec<String> {
        let mut v: Vec<String> = audio_sessions().into_iter().map(|(_, n, _)| n).collect();
        v.sort();
        v.dedup();
        v
    }

    fn needs_drivers(&self) -> bool {
        true
    }

    fn supported(&self) -> bool {
        true
    }
}

impl Drop for WinBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

// ------------------------------------------------------------------ install helpers

fn download(url: &str) -> Result<PathBuf, String> {
    let resp = ureq::get(url).timeout(Duration::from_secs(60)).call().map_err(|e| format!("Couldn't download VB-CABLE: {e}"))?;
    let mut data = Vec::new();
    std::io::Read::read_to_end(&mut resp.into_reader().take(50 << 20), &mut data).map_err(|e| e.to_string())?;
    let path = std::env::temp_dir().join("RazerLite-VBCABLE.zip");
    std::fs::write(&path, data).map_err(|e| e.to_string())?;
    Ok(path)
}

use std::io::Read as _;

fn find_setups(dir: &Path) -> Vec<PathBuf> {
    let x64 = cfg!(target_arch = "x86_64") || cfg!(target_arch = "aarch64");
    let mut all = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Some(n) = p.file_name().and_then(|n| n.to_str()).map(str::to_lowercase) {
                if n.ends_with(".exe") && n.contains("setup") {
                    all.push((n, p));
                }
            }
        }
    }
    let pick: Vec<PathBuf> = all.iter().filter(|(n, _)| n.contains("x64") == x64).map(|(_, p)| p.clone()).collect();
    if pick.is_empty() { all.into_iter().map(|(_, p)| p).collect() } else { pick }
}

/// The newest VB-CABLE A+B zip in the Downloads folder.
fn find_ab_zip() -> Option<PathBuf> {
    let dir = dirs::download_dir()?;
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            n.ends_with(".zip") && n.contains("vbcable") && (n.contains("_ab") || n.contains("a+b") || n.contains("cable_a"))
        })
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

pub fn open_url(url: &str) {
    let _ = std::process::Command::new("explorer").arg(url).spawn();
}

/// Starts `RazerLite.exe --audio-admin <job.json>` with a UAC prompt and waits for it.
fn run_elevated(job: &Value) -> Result<String, String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let dir = std::env::temp_dir();
    let job_path = dir.join("RazerLite-audio-job.json");
    let result_path = dir.join("RazerLite-audio-result.txt");
    let _ = std::fs::remove_file(&result_path);
    std::fs::write(&job_path, job.to_string()).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(format!("--audio-admin \"{}\"", job_path.display()));
    let verb = HSTRING::from("runas");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).map_err(|_| "Windows didn't get permission to make the change.".to_string())?;
        if !info.hProcess.is_invalid() {
            WaitForSingleObject(info.hProcess, INFINITE);
            let mut code = 0u32;
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
        }
    }
    let result = std::fs::read_to_string(&result_path).unwrap_or_else(|_| "Done.".into());
    let _ = std::fs::remove_file(&job_path);
    if let Some(e) = result.strip_prefix("ERR ") {
        Err(e.trim().to_string())
    } else {
        Ok(result.trim().to_string())
    }
}

/// The elevated helper: installs drivers, then names the outputs. Writes its result for the app.
pub fn admin_main(job_path: &str) -> i32 {
    let result_path = std::env::temp_dir().join("RazerLite-audio-result.txt");
    let r = (|| -> Result<String, String> {
        let job: Value = serde_json::from_str(&std::fs::read_to_string(job_path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let mut done = Vec::new();
        for s in job.get("setups").and_then(Value::as_array).cloned().unwrap_or_default() {
            let s = s.as_str().unwrap_or_default();
            // VB-Audio's own silent switches; Windows still asks once to trust the driver.
            let st = std::process::Command::new(s).args(["-i", "-h"]).status().map_err(|e| format!("Couldn't start the installer: {e}"))?;
            if !st.success() {
                return Err(format!("The VB-Audio installer stopped (code {}).", st.code().unwrap_or(-1)));
            }
            done.push(Path::new(s).file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
        }
        let names: Vec<String> = job.get("names").and_then(Value::as_array).map(|a| a.iter().map(|v| v.as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default();
        let configured: Vec<String> = job.get("endpoints").and_then(Value::as_array).map(|a| a.iter().map(|v| v.as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default();
        // Freshly installed cables take a few seconds to show up.
        let mut renamed = 0;
        for attempt in 0..20 {
            let eps = list_endpoints();
            renamed = 0;
            let mut missing = false;
            for (i, name) in names.iter().enumerate().take(3) {
                let id = configured.get(i).filter(|c| !c.is_empty() && eps.iter().any(|e| &e.id == *c)).cloned().or_else(|| eps.iter().find(|e| e.cable == Some(i)).map(|e| e.id.clone()));
                match id {
                    Some(id) => {
                        if rename_endpoint(&id, name).is_ok() {
                            renamed += 1;
                        }
                    }
                    None => missing = true,
                }
            }
            if !missing || done.is_empty() || attempt == 19 {
                break;
            }
            thread::sleep(Duration::from_millis(750));
        }
        Ok(match (done.is_empty(), renamed) {
            (true, n) => format!("Renamed {n} output{}.", if n == 1 { "" } else { "s" }),
            (false, n) => format!("Installed and named {n} output{}. You may need to restart apps so they see them.", if n == 1 { "" } else { "s" }),
        })
    })();
    let text = match &r {
        Ok(m) => m.clone(),
        Err(e) => format!("ERR {e}"),
    };
    let _ = std::fs::write(result_path, text);
    if r.is_ok() { 0 } else { 1 }
}

/// Sets the output's name as Windows shows it (“Game” in “Game (VB-Audio Virtual Cable)”). Needs admin.
fn rename_endpoint(id: &str, name: &str) -> Result<(), String> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_DeviceDesc;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::STGM_READWRITE;
    com();
    let en = DeviceEnumerator::new().map_err(|e| e.to_string())?;
    let dev = en.get_device(id).map_err(|e| e.to_string())?;
    unsafe {
        let store = dev.as_immdevice().OpenPropertyStore(STGM_READWRITE).map_err(|e| e.to_string())?;
        store.SetValue(&PKEY_Device_DeviceDesc, &PROPVARIANT::from(name)).map_err(|e| e.to_string())?;
        store.Commit().map_err(|e| e.to_string())?;
    }
    Ok(())
}
