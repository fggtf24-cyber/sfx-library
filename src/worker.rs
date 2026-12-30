use crate::{
    Call, Event, Proxy, library as db, notify,
    premiere::{self, Bridge},
    reply, wav,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::Connection;
use serde_json::{Value as V, json};
use std::{
    collections::VecDeque,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
pub struct Workers {
    pub db: Sender<Call>,
    pub wave: Sender<Call>,
    pub latest: Arc<AtomicU64>,
}
impl Workers {
    pub fn start(
        file: PathBuf,
        docs: PathBuf,
        c: Connection,
        proxy: Proxy,
        bridge: Bridge,
    ) -> Result<Self> {
        let (dbtx, rx) = mpsc::channel::<Call>();
        let (wave, waverx) = mpsc::channel::<Call>();
        let (scan, scans) = mpsc::channel::<Option<i64>>();
        let latest = Arc::new(AtomicU64::new(0));
        let current = latest.clone();
        let p = proxy.clone();
        let audio = db::open(&file)?;
        thread::spawn(move || {
            let mut cache: VecDeque<(String, u64, SystemTime, V)> = VecDeque::new();
            for call in waverx {
                let mut work = || -> Result<V> {
                    let id = call.args[0].as_i64().context("id")?;
                    let path: String =
                        audio
                            .query_row("SELECT path FROM sounds WHERE id=?", [id], |r| r.get(0))?;
                    let meta = fs::metadata(&path)?;
                    let ts = meta.modified()?;
                    if let Some(v) = cache
                        .iter()
                        .find(|e| e.0 == path && e.1 == meta.len() && e.2 == ts)
                    {
                        return Ok(v.3.clone());
                    }
                    let a = wav::analyze(Path::new(&path), || {
                        current.load(Ordering::Relaxed) != call.id
                    })?;
                    let v = serde_json::to_value(a)?;
                    if cache.len() >= 24 {
                        cache.pop_front();
                    }
                    cache.push_back((path, meta.len(), ts, v.clone()));
                    Ok(v)
                };
                reply(&p, call.id, work());
            }
        });
        let p = proxy.clone();
        let mut sc = db::open(&file)?;
        thread::spawn(move || {
            for only in scans {
                for lib in db::libs(&sc).unwrap_or_default() {
                    let id = lib["id"].as_i64().unwrap();
                    if only.is_some_and(|x| x != id) {
                        continue;
                    }
                    let report = |done: usize, finished: bool, error: Option<String>| {
                        notify(
                            &p,
                            "scan",
                            json!({"lib":lib["name"],"done":done,"total":if finished{done.to_string()}else{"…".into()},"finished":finished,"error":error}),
                        )
                    };
                    match db::scan(&mut sc, id, Path::new(lib["path"].as_str().unwrap()), |n| {
                        report(n, false, None)
                    }) {
                        Ok(n) => report(n, true, None),
                        Err(e) => report(0, true, Some(e.to_string())),
                    }
                }
            }
        });
        thread::spawn(move || {
            let mut backend = Backend {
                docs,
                proxy: proxy.clone(),
                bridge,
                c,
                scan,
            };
            for call in rx {
                let res = backend.invoke(&call.cmd, &call.args);
                reply(&proxy, call.id, res);
            }
        });
        Ok(Self {
            db: dbtx,
            wave,
            latest,
        })
    }
}
struct Backend {
    docs: PathBuf,
    proxy: Proxy,
    bridge: Bridge,
    c: Connection,
    scan: Sender<Option<i64>>,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn safe(s: &str) -> String {
    let mut base: String = s
        .chars()
        .take(100)
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    while base.len() > 190 {
        base.pop();
    }
    let base = base.trim().trim_matches('.');
    if base.is_empty() {
        "Sound".into()
    } else {
        base.into()
    }
}
fn unique(dir: &Path, name: &str) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let mut p = dir.join(format!("{name}.wav"));
    let mut i = 2;
    while p.try_exists()? {
        p = dir.join(format!("{name} ({i}).wav"));
        i += 1;
    }
    Ok(p)
}
fn reveal(path: &Path, item: bool) -> Result<()> {
    ensure!(path.is_absolute(), "Expected absolute path");
    if !item {
        fs::create_dir_all(path)?;
    }
    #[cfg(windows)]
    {
        let mut c = Command::new("explorer.exe");
        if item {
            c.arg("/select,");
        }
        c.arg(path).spawn()?;
    }
    #[cfg(target_os = "macos")]
    {
        let mut c = Command::new("/usr/bin/open");
        if item {
            c.arg("-R");
        }
        c.arg(path).spawn()?;
    }
    Ok(())
}
impl Backend {
    fn invoke(&mut self, cmd: &str, a: &V) -> Result<V> {
        let c = &self.c;
        let id = || a[0].as_i64().context("Missing id");
        let s = || a[0].as_str().context("Missing path");
        let downloads = self.docs.join("Downloads");
        match cmd {
            "libs" => return Ok(json!(db::libs(c)?)),
            "addLib" => {
                let list = a[0].as_array().context("No folders")?;
                for dir in list {
                    let lib = db::add(c, Path::new(dir.as_str().context("path")?))?;
                    self.scan.send(Some(lib))?;
                }
                return Ok(json!(list.len()));
            }
            "removeLib" => {
                let tx = c.unchecked_transaction()?;
                tx.execute("DELETE FROM sounds WHERE lib_id=?", [id()?])?;
                tx.execute("DELETE FROM libraries WHERE id=?", [id()?])?;
                tx.commit()?;
            }
            "rescan" => {
                self.scan.send(None)?;
            }
            "dirs" => return db::dirs(c, id()?),
            "search" => return db::search(c, &a[0]),
            "fav" => {
                c.execute(
                    "UPDATE sounds SET fav=? WHERE id=?",
                    (a[1] == true || a[1] == 1, id()?),
                )?;
            }
            "played" => {
                if let Some(n) = a[0].as_i64() {
                    c.execute("UPDATE sounds SET plays=plays+1 WHERE id=?", [n])?;
                }
            }
            "saveMeta" => return db::edit(c, &a[0], &a[1], a[2] == true),
            "reveal" | "openPath" => reveal(Path::new(s()?), cmd == "reveal")?,
            "recDefault" => return Ok(json!(downloads)),
            "favDefault" => return Ok(json!(self.docs.join("Favorites"))),
            "markFav" => {
                c.execute("UPDATE sounds SET fav=1 WHERE path=?", [s()?])?;
            }
            "soundByPath" => return db::by_path(c, s()?),
            "premiereStatus" => {
                return Ok(
                    json!({"installed":premiere::folder().join("CSXS/manifest.xml").is_file(),"connected":self.bridge.connected()}),
                );
            }
            "installPremiere" => {
                premiere::install()?;
                return Ok(json!(true));
            }
            "saveTemp" | "saveRecording" => {
                let d = &a[0];
                let temp = cmd == "saveTemp";
                let dir = if temp {
                    self.docs.join("clips/web")
                } else {
                    d["dir"]
                        .as_str()
                        .filter(|v| !v.is_empty())
                        .map(PathBuf::from)
                        .unwrap_or(downloads)
                };
                ensure!(dir.is_absolute(), "Invalid directory");
                let path = unique(&dir, &safe(d["name"].as_str().unwrap_or("Sound")))?;
                let bytes = STANDARD.decode(d["data"].as_str().context("Empty audio")?)?;
                ensure!(
                    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE"),
                    "Not a WAV"
                );
                let mut file = tempfile::NamedTempFile::new_in(&dir)?;
                file.write_all(&bytes)?;
                file.persist_noclobber(&path)?;
                if !temp {
                    wav::write(
                        &path,
                        ["description", "category", "keywords"]
                            .map(|k| d[k].as_str().unwrap_or("")),
                    )?;
                    db::index_download(c, &path)?;
                    notify(&self.proxy, "libsChanged", V::Null);
                }
                return Ok(json!(path));
            }
            "drag" => {
                let d = &a[0];
                let mut files = vec![];
                for p in d["paths"].as_array().context("No audio")? {
                    let path = PathBuf::from(p.as_str().context("Missing file")?);
                    ensure!(
                        path.is_absolute()
                            && path.is_file()
                            && (path.starts_with(self.docs.join("clips/web"))
                                || !db::by_path(c, p.as_str().unwrap())?.is_null()),
                        "Audio unavailable"
                    );
                    c.execute(
                        "UPDATE sounds SET uses=uses+1,last_used=? WHERE path=?",
                        (now() as i64, p.as_str().unwrap()),
                    )?;
                    files.push(path);
                }
                ensure!(!files.is_empty(), "No audio");
                if files.len() == 1
                    && let (Some(start), Some(end)) = (d["start"].as_f64(), d["end"].as_f64())
                    && files[0]
                        .extension()
                        .is_some_and(|v| v.eq_ignore_ascii_case("wav"))
                {
                    let base = safe(&files[0].file_stem().unwrap().to_string_lossy());
                    let out = unique(
                        &self.docs.join("clips"),
                        &format!("{base}_clip{:.0}-{:.0}", start * 1000., end * 1000.),
                    )?;
                    wav::slice(&files[0], start, end, &out)?;
                    self.bridge
                        .add(json!({"clip":out,"orig":files[0],"start":start,"end":end,"t":now()}));
                    files[0] = out;
                }
                let _ = self.proxy.send_event(Event::Drag(
                    files,
                    d["minimize"] == true,
                    d["stay"] == true,
                ));
            }
            _ => bail!("Unknown command {cmd}"),
        }
        Ok(V::Null)
    }
}
