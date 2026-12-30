#![cfg_attr(windows, windows_subsystem = "windows")]
mod appearance;
mod assets;
mod extensions;
mod library;
mod premiere;
#[cfg(windows)]
mod shortcuts;
mod sites;
#[cfg(test)]
mod tests;
mod update;
mod wav;
#[cfg(windows)]
mod webview_runtime;
mod worker;

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::atomic::Ordering, thread};
use tao::{
    dpi::LogicalSize,
    event::{Event as WindowEventLoop, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::WindowBuilder,
};
use wry::{WebContext, WebViewBuilder};

fn app_window() -> Result<WindowBuilder> {
    let builder = WindowBuilder::new();
    #[cfg(windows)]
    let builder = {
        use tao::{
            dpi::PhysicalSize,
            platform::windows::{IconExtWindows, WindowBuilderExtWindows},
            window::Icon,
        };
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
        // winresource embeds the application icon as group 1. Windows requires
        // explicit small and large icons for each native top-level window.
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
        builder
            .with_window_icon(Some(Icon::from_resource(
                1,
                Some(PhysicalSize::new(size, size)),
            )?))
            .with_taskbar_icon(Some(Icon::from_resource(
                1,
                Some(PhysicalSize::new(64, 64)),
            )?))
    };
    Ok(builder)
}

#[cfg(windows)]
fn check_window_icons(window: &tao::window::Window) -> Result<()> {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::{
        Foundation::{HWND, WPARAM},
        UI::WindowsAndMessaging::{ICON_BIG, ICON_SMALL, SendMessageW, WM_GETICON},
    };
    let hwnd = HWND(window.hwnd() as _);
    for kind in [ICON_SMALL, ICON_BIG] {
        // The window belongs to this thread and is alive throughout the query.
        let icon = unsafe { SendMessageW(hwnd, WM_GETICON, Some(WPARAM(kind as usize)), None) };
        anyhow::ensure!(icon.0 != 0, "WM_GETICON({kind}) returned no icon");
    }
    Ok(())
}

type Proxy = EventLoopProxy<Event>;
#[derive(Deserialize, Debug)]
struct Call {
    id: u64,
    cmd: String,
    args: Value,
}
#[derive(Debug)]
enum Event {
    Call(Call),
    Js(String),
    Site(String, Value),
    Drag(Vec<PathBuf>, bool, bool),
    Restore(bool),
    Fail,
    Restart,
}
fn reply(p: &Proxy, id: u64, res: Result<Value>) {
    let (v, e) = match res {
        Ok(v) => (v, Value::Null),
        Err(e) => (Value::Null, json!(format!("{e:#}"))),
    };
    let _ = p.send_event(Event::Js(format!("window.sfxReply?.({id},{v},{e})")));
}
fn notify(p: &Proxy, key: &str, v: Value) {
    let _ = p.send_event(Event::Js(format!("window.sfxEvent?.('{key}',{v})")));
}
fn main() {
    #[cfg(windows)]
    webview_runtime::use_installed_runtime();
    if let Err(e) = run() {
        if std::env::args().any(|a| a == "--smoke" || a == "--verify-update") {
            eprintln!("{e:?}");
            std::process::exit(1);
        }
        rfd::MessageDialog::new()
            .set_title("SFX Library")
            .set_description(format!("{e:#}"))
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}
fn run() -> Result<()> {
    let mode = std::env::args().nth(1);
    if mode.as_deref() == Some("--verify-running") {
        thread::sleep(std::time::Duration::from_secs(2));
        return Ok(());
    }
    if mode.as_deref() == Some("--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if mode.as_deref() == Some("--verify-update") {
        return update::smoke(
            std::env::args_os()
                .nth(2)
                .as_deref()
                .map(std::path::Path::new),
        );
    }
    let smoke = std::env::args().any(|a| a == "--smoke");
    let profile = if smoke {
        Some(tempfile::tempdir()?)
    } else {
        None
    };
    let data = profile
        .as_ref()
        .map(|t| t.path().to_owned())
        .unwrap_or_else(|| {
            directories::BaseDirs::new()
                .unwrap()
                .data_dir()
                .join("SFX Library")
        });
    let home = data.join("Rust");
    fs::create_dir_all(&home)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.join("app.lock"))?;
    if mode.as_deref() == Some("--updated") {
        for _ in 0..100 {
            if fs2::FileExt::try_lock_exclusive(&lock).is_ok() {
                fs2::FileExt::unlock(&lock)?;
                break;
            }
            thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    fs2::FileExt::try_lock_exclusive(&lock).context("SFX Library уже запущена")?;
    let file = home.join("library.db");
    let c = library::init(&file, &data.join("library.db"))?;
    let docs = if smoke {
        data.join("Documents")
    } else {
        directories::UserDirs::new()
            .context("Home")?
            .document_dir()
            .context("Documents")?
            .join("SFX Library")
    };
    if smoke {
        let dir = docs.join("Тест 💿/Rain");
        fs::create_dir_all(&dir)?;
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend(96036u32.to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend([1, 0, 1, 0]);
        b.extend(48000u32.to_le_bytes());
        b.extend(96000u32.to_le_bytes());
        b.extend([2, 0, 16, 0]);
        b.extend(b"data");
        b.extend(96000u32.to_le_bytes());
        for i in 0..48000 {
            b.extend(((i % 160) as i16 * 100 - 8000).to_le_bytes());
        }
        fs::write(dir.join("RAINHvy_Roof.wav"), b)?;
        for i in 0..999 {
            fs::write(dir.join(format!("Thunder{i:04}.mp3")), [])?;
        }
        library::add(&c, &docs)?;
    }
    let event_loop = EventLoopBuilder::<Event>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let updates = (!smoke).then(|| update::start(proxy.clone()));
    let bridge = premiere::Bridge::default();
    if !smoke {
        #[cfg(windows)]
        thread::spawn(|| {
            update::cleanup();
            let _ = shortcuts::maintain();
        });
        bridge.listen(proxy.clone())
    }
    let workers = worker::Workers::start(file.clone(), docs, c, proxy.clone(), bridge)?;
    let builder = app_window()?;
    #[cfg(windows)]
    let builder = {
        use tao::platform::windows::WindowBuilderExtWindows;
        builder
            .with_decorations(false)
            .with_undecorated_shadow(true)
    };
    #[cfg(target_os = "macos")]
    let builder = {
        use tao::platform::macos::WindowBuilderExtMacOS;
        builder
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
    };
    let window = builder
        .with_title(concat!("SFX Library  ·  ", env!("CARGO_PKG_VERSION")))
        .with_visible(!smoke)
        .with_inner_size(LogicalSize::new(1340., 860.))
        .with_min_inner_size(LogicalSize::new(960., 600.))
        .build(&event_loop)?;
    #[cfg(windows)]
    if smoke {
        check_window_icons(&window)?;
    }
    let mut ctx = WebContext::new(Some(home.join("WebView")));
    let mut remote_ctx = WebContext::new(Some(home.join("Sites")));
    let mut tabs = sites::Sites::default();
    let mut extensions = extensions::Settings::load(&home, smoke)?;
    let p = proxy.clone();
    let mut script = include_str!("bridge.js").replace("__VERSION__", env!("CARGO_PKG_VERSION"));
    if !smoke && !home.join("appearance-imported").exists() {
        let prefs = appearance::legacy(&data);
        if !prefs.is_empty() {
            script.push_str(&format!(
                "\nwindow.sfxImportAppearance?.({});",
                json!(prefs)
            ));
        }
    }
    if smoke {
        script.push_str(include_str!("smoke.js"));
        let timer = proxy.clone();
        thread::spawn(move || {
            thread::sleep(std::time::Duration::from_secs(30));
            let _ = timer.send_event(Event::Fail);
        });
    }
    let (tx, rx) =
        std::sync::mpsc::channel::<(wry::http::Request<Vec<u8>>, wry::RequestAsyncResponder)>();
    thread::spawn(move || {
        for (req, res) in rx {
            res.respond(assets::serve(req, &file).unwrap_or_else(|_| {
                wry::http::Response::builder()
                    .status(404)
                    .body(Vec::new().into())
                    .unwrap()
            }));
        }
    });
    let view = WebViewBuilder::new_with_web_context(&mut ctx)
        .with_asynchronous_custom_protocol("sfx".into(), move |_, req, res| {
            let _ = tx.send((req, res));
        })
        .with_navigation_handler(|s| {
            matches!(
                s.as_str(),
                "sfx://localhost/" | "http://sfx.localhost/" | "about:blank"
            )
        })
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_initialization_script(script)
        .with_ipc_handler(move |req| {
            if let Ok(c) = serde_json::from_str::<Call>(req.body()) {
                let _ = p.send_event(Event::Call(c));
            }
        })
        .with_autoplay(true)
        .with_url("sfx://localhost/")
        .build(&window)?;
    event_loop.run(move |e, target, flow| {
        let _keep_alive = (&lock, &profile, &ctx);
        *flow = ControlFlow::Wait;
        match e {
            WindowEventLoop::LoopDestroyed => {
                if let Some(updater) = &updates
                    && let Err(error) = updater.on_exit()
                {
                    eprintln!("Update on exit: {error:#}");
                }
            }
            #[cfg(windows)]
            WindowEventLoop::WindowEvent {
                window_id,
                event: WindowEvent::Resized(_),
                ..
            } if window_id == window.id() => {
                notify(&proxy, "maximized", json!(window.is_maximized()));
            }
            WindowEventLoop::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if window_id == window.id() {
                    *flow = ControlFlow::Exit
                } else {
                    tabs.close_window(window_id, &proxy)
                }
            }
            WindowEventLoop::UserEvent(event) => match event {
                Event::Restart => *flow = ControlFlow::Exit,
                Event::Js(js) => {
                    let _ = view.evaluate_script(&js);
                }
                Event::Site(k, d) => tabs.result(k, d, &proxy),
                Event::Fail => {
                    eprintln!("WebView smoke timeout");
                    *flow = ControlFlow::ExitWithCode(1)
                }
                Event::Call(mut c) => {
                    let id = c.id;
                    match c.cmd.as_str() {
                        "appearanceImported" => reply(
                            &proxy,
                            id,
                            fs::write(home.join("appearance-imported"), [])
                                .map(|_| Value::Null)
                                .map_err(Into::into),
                        ),
                        "window" => {
                            use tao::window::ResizeDirection::*;
                            match c.args[0].as_str().unwrap_or_default() {
                                "close" => *flow = ControlFlow::Exit,
                                "maximize" => window.set_maximized(!window.is_maximized()),
                                "minimize" => window.set_minimized(true),
                                "drag" => {
                                    let _ = window.drag_window();
                                }
                                edge => {
                                    let direction = match edge {
                                        "n" => North,
                                        "s" => South,
                                        "e" => East,
                                        "w" => West,
                                        "ne" => NorthEast,
                                        "nw" => NorthWest,
                                        "se" => SouthEast,
                                        "sw" => SouthWest,
                                        _ => return,
                                    };
                                    let _ = window.drag_resize_window(direction);
                                }
                            }
                            reply(&proxy, id, Ok(Value::Null));
                        }
                        "ublock" | "extensions" | "addExtension" | "removeExtension" => {
                            reply(&proxy, id, extensions.command(&c, &window));
                        }
                        "checkUpdate" | "installUpdate" => {
                            if let Some(tx) = &updates {
                                let _ = tx.tx.try_send(if c.cmd == "checkUpdate" {
                                    update::Action::Check
                                } else {
                                    update::Action::Install
                                });
                            } else {
                                notify(
                                    &proxy,
                                    "updateState",
                                    json!({"state":"current","version":env!("CARGO_PKG_VERSION")}),
                                );
                            }
                            reply(&proxy, id, Ok(Value::Null));
                        }
                        "test" if smoke => {
                            println!("{}", c.args);
                            let _ = fs::write("build/smoke-result.json", c.args.to_string());
                            *flow =
                                ControlFlow::ExitWithCode(if c.args[0] == true { 0 } else { 1 });
                        }
                        "setZoom" => reply(
                            &proxy,
                            id,
                            view.zoom(c.args[0].as_f64().unwrap_or(1.).clamp(0.6, 2.))
                                .map(|_| Value::Null)
                                .map_err(Into::into),
                        ),
                        "pickRecDir" => {
                            let mut picker = rfd::FileDialog::new().set_parent(&window);
                            if let Some(dir) = c.args[0].as_str().filter(|s| !s.is_empty()) {
                                picker = picker.set_directory(dir)
                            }
                            reply(&proxy, id, Ok(json!(picker.pick_folder())));
                        }
                        "addLib" => {
                            let list = rfd::FileDialog::new()
                                .set_parent(&window)
                                .pick_folders()
                                .unwrap_or_default();
                            c.args = json!([list]);
                            let _ = workers.db.send(c);
                        }
                        "analyze" => {
                            workers.latest.store(id, Ordering::Relaxed);
                            let _ = workers.wave.send(c);
                        }
                        "navigate" | "tabJs" | "closeSite" | "muteSite" => {
                            match tabs.handle(&c, target, &mut remote_ctx, &proxy, &mut extensions)
                            {
                                Ok(true) => reply(&proxy, id, Ok(Value::Null)),
                                Ok(false) => (),
                                Err(e) => reply(&proxy, id, Err(e)),
                            }
                        }
                        _ => {
                            let _ = workers.db.send(c);
                        }
                    }
                }
                Event::Drag(files, minimize, stay) => {
                    let p = proxy.clone();
                    if minimize {
                        window.set_visible(false)
                    }
                    let r = drag::start_drag(
                        &window,
                        drag::DragItem::Files(files),
                        drag::Image::Raw(include_bytes!("../build/icon.png").to_vec()),
                        move |_, _| {
                            let _ = p.send_event(Event::Restore(minimize && stay));
                        },
                        Default::default(),
                    );
                    if r.is_err() {
                        window.set_visible(true);
                        notify(&proxy, "dragError", json!("Drag failed"))
                    }
                }
                Event::Restore(stay) => {
                    window.set_visible(true);
                    if stay {
                        window.set_minimized(true)
                    }
                    notify(&proxy, "used", Value::Null);
                }
            },
            _ => (),
        }
    });
}
