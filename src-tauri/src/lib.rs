//! RazerLite: Tauri shell around the device engine.

mod chroma_ffi;
mod audio;
mod controller;
mod devices;
mod fractal;
mod hidio;
mod input;
mod report;
mod settings;
mod updater;
mod via;

use controller::{ButtonMap, Engine, Host};
use serde_json::{json, Value};
use std::sync::{Arc, RwLock};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

/// "2.2.0" for releases; CI dev builds set RAZERLITE_BUILD and become "2.2.0-dev.N".
pub fn version() -> String {
    let base = env!("CARGO_PKG_VERSION");
    match option_env!("RAZERLITE_BUILD") {
        Some(n) if !n.is_empty() && n != "0" => format!("{base}-dev.{n}"),
        _ => base.to_string(),
    }
}

struct AppState {
    engine: Engine,
}

/// The one command the UI uses: "state", or an action such as "dpi" or "lighting".
#[tauri::command]
async fn api(state: tauri::State<'_, AppState>, path: String, body: Value) -> Result<Value, String> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if path == "state" {
            engine.call(|c| c.state())
        } else {
            engine.call(move |c| {
                let (ok, message) = c.handle(&path, &body);
                json!({ "ok": ok, "message": message, "state": c.state() })
            })
        }
        .ok_or_else(|| "A device is busy, try again.".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The small "1,600 DPI" badge next to the cursor.
fn flash(app: &AppHandle, text: String) {
    static GENERATION: AtomicU64 = AtomicU64::new(0);
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        let w = match app2.get_webview_window("osd") {
            Some(w) => w,
            None => match WebviewWindowBuilder::new(&app2, "osd", WebviewUrl::App("index.html".into()))
                .initialization_script("window.__RAZERLITE_OSD__ = true;")
                .title("RazerLite DPI")
                .inner_size(220.0, 48.0)
                .decorations(false)
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .focused(false)
                .shadow(false)
                .visible(false)
                .build()
            {
                Ok(w) => w,
                Err(_) => return,
            },
        };
        if let Ok(p) = app2.cursor_position() {
            let _ = w.set_position(tauri::PhysicalPosition::new(p.x as i32 + 20, p.y as i32 + 20));
        }
        let _ = app2.emit_to("osd", "osd", text);
        let _ = w.show();
        let gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let app3 = app2.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1400));
            if GENERATION.load(Ordering::SeqCst) == gen {
                if let Some(w) = app3.get_webview_window("osd") {
                    let _ = w.hide();
                }
            }
        });
    });
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    // Elevated helper for the virtual audio devices (install drivers, rename outputs).
    #[cfg(windows)]
    if let Some(i) = args.iter().position(|a| a == "--audio-admin") {
        std::process::exit(audio::windows::admin_main(args.get(i + 1).map(String::as_str).unwrap_or_default()));
    }
    let demo = args.iter().any(|a| a == "--demo");
    let start_hidden = args.iter().any(|a| a == "--tray");

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--tray"])))
        .setup(move |app| {
            settings::log(&format!("---- RazerLite {} starting on {}", version(), std::env::consts::OS));
            let handle = app.handle().clone();
            let buttons = Arc::new(RwLock::new(ButtonMap::default()));

            let upd = Arc::new(updater::Updater::default());
            let (u_state, u_check, u_install) = (upd.clone(), upd.clone(), upd.clone());
            let h_quit = handle.clone();
            let h_flash = handle.clone();
            let h_tray = handle.clone();
            let h_auto_get = handle.clone();
            let h_auto_set = handle.clone();
            let hook_active = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let hook_flag = hook_active.clone();
            let host = Host {
                flash: Box::new(move |msg| flash(&h_flash, msg)),
                tray_text: Box::new(move |t| {
                    if let Some(tray) = h_tray.tray_by_id("main") {
                        let _ = tray.set_tooltip(Some(t));
                    }
                }),
                get_autostart: Box::new(move || h_auto_get.autolaunch().is_enabled().unwrap_or(false)),
                set_autostart: Box::new(move |on| {
                    let m = h_auto_set.autolaunch();
                    if on { m.enable() } else { m.disable() }.map_err(|e| e.to_string())
                }),
                hook_active: Box::new(move || hook_flag.load(std::sync::atomic::Ordering::Relaxed)),
                update_state: Box::new(move || Some(u_state.state())),
                update_check: Box::new(move |dev| u_check.check(dev)),
                update_install: Box::new(move || {
                    let r = u_install.install();
                    if r.is_ok() {
                        let h = h_quit.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_millis(700));
                            h.exit(0);
                        });
                    }
                    r
                }),
            };
            let engine = controller::start(demo, host, buttons.clone());

            // Button hook (per OS).
            let hook_engine = engine.clone();
            let hook_buttons = buttons.clone();
            let active = input::start_hook(Arc::new(move |b, down| controller::on_button(&hook_engine, &hook_buttons, b, down)));
            hook_active.store(active, std::sync::atomic::Ordering::Relaxed);

            app.manage(AppState { engine: engine.clone() });

            // Look for updates 20 s after start, then every 6 hours (unless turned off).
            if !demo {
                let (bg_engine, bg_upd) = (engine.clone(), upd.clone());
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(20));
                    loop {
                        if let Some((auto, dev)) = bg_engine.call(|c| c.update_prefs()) {
                            if auto {
                                bg_upd.check(dev);
                            }
                        }
                        std::thread::sleep(std::time::Duration::from_secs(6 * 3600));
                    }
                });
            }

            // Tray icon.
            let open = MenuItem::with_id(app, "open", "Open RazerLite", true, None::<&str>)?;
            let next = MenuItem::with_id(app, "next", "Next DPI stage", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &next, &PredefinedMenuItem::separator(app)?, &quit])?;
            let tray_engine = engine.clone();
            TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().cloned().expect("app icon"))
                .tooltip("RazerLite")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, ev| match ev.id().as_ref() {
                    "open" => show_main(app),
                    "next" => tray_engine.post(|c| c.dpi_step(1, true)),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;

            if !start_hidden {
                show_main(&handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps RazerLite running in the tray (remapped buttons need it).
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![api])
        .build(tauri::generate_context!())
        .expect("error while running RazerLite")
        .run(|app, ev| {
            if let tauri::RunEvent::Exit = ev {
                // Put the default audio devices back before quitting.
                if let Some(st) = app.try_state::<AppState>() {
                    st.engine.call(|c| c.shutdown());
                }
            }
        });
}
