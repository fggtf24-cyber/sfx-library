use crate::{Proxy, notify};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tiny_http::{Method, Response, Server};

#[derive(Default, Clone)]
pub struct Bridge {
    jobs: Arc<Mutex<Vec<(Instant, Value)>>>,
    seen: Arc<Mutex<Option<Instant>>>,
}
impl Bridge {
    pub fn add(&self, job: Value) {
        let mut jobs = self.jobs.lock().unwrap();
        jobs.retain(|(t, v)| t.elapsed().as_secs() < 180 && v["clip"] != job["clip"]);
        jobs.push((Instant::now(), job));
    }
    pub fn connected(&self) -> bool {
        self.seen
            .lock()
            .unwrap()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
    }
    pub fn listen(&self, proxy: Proxy) {
        let this = self.clone();
        thread::spawn(move || {
            let Ok(server) = Server::http("127.0.0.1:47391") else {
                return;
            };
            for mut req in server.incoming_requests() {
                if req.headers().iter().any(|h| h.field.equiv("Origin")) {
                    let _ = req.respond(Response::empty(403));
                    continue;
                }
                let value = match (req.method(), req.url()) {
                    (&Method::Get, "/premiere/jobs") => {
                        *this.seen.lock().unwrap() = Some(Instant::now());
                        let mut jobs = this.jobs.lock().unwrap();
                        jobs.retain(|(t, _)| t.elapsed().as_secs() < 180);
                        json!(jobs.iter().map(|(_, j)| j).collect::<Vec<_>>())
                    }
                    (&Method::Post, "/premiere/done") => {
                        let done: Vec<String> =
                            serde_json::from_reader(req.as_reader().take(65536))
                                .unwrap_or_default();
                        this.jobs
                            .lock()
                            .unwrap()
                            .retain(|(_, j)| !done.iter().any(|p| j["clip"] == *p));
                        if !done.is_empty() {
                            notify(&proxy, "premiereSwapped", Value::Null);
                        }
                        json!({"ok":true})
                    }
                    _ => {
                        let _ = req.respond(Response::empty(404));
                        continue;
                    }
                };
                let _ = req.respond(Response::from_string(value.to_string()));
            }
        });
    }
}
pub fn folder() -> PathBuf {
    directories::BaseDirs::new()
        .unwrap()
        .data_dir()
        .join("Adobe/CEP/extensions/com.sfxlibrary.premiere")
}
pub fn install() -> Result<()> {
    let path = folder();
    fs::create_dir_all(path.join("CSXS"))?;
    for ver in [11, 12] {
        #[cfg(windows)]
        let result = {
            use std::os::windows::process::CommandExt;
            Command::new("reg.exe")
                .creation_flags(0x08000000)
                .args([
                    "add",
                    &format!("HKCU\\Software\\Adobe\\CSXS.{ver}"),
                    "/v",
                    "PlayerDebugMode",
                    "/t",
                    "REG_SZ",
                    "/d",
                    "1",
                    "/f",
                ])
                .status()?
        };
        #[cfg(target_os = "macos")]
        let result = Command::new("/usr/bin/defaults")
            .args([
                "write",
                &format!("com.adobe.CSXS.{ver}"),
                "PlayerDebugMode",
                "-string",
                "1",
            ])
            .status()?;
        ensure!(result.success(), "Adobe CEP {ver}");
    }
    for (name, data) in [
        ("index.html", include_str!("../premiere/index.html")),
        ("host.jsx", include_str!("../premiere/host.jsx")),
        (
            "CSXS/manifest.xml",
            include_str!("../premiere/CSXS/manifest.xml"),
        ),
    ] {
        fs::write(path.join(name), data)?
    }
    Ok(())
}
