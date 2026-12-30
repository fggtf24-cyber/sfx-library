use crate::wav;
use anyhow::{Context, Result, ensure};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, params, params_from_iter, types::Value as Sql,
};
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use walkdir::WalkDir;

pub fn open(file: &Path) -> Result<Connection> {
    let c = Connection::open(file)?;
    c.busy_timeout(std::time::Duration::from_secs(8))?;
    c.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY;")?;
    Ok(c)
}
pub fn init(file: &Path, old: &Path) -> Result<Connection> {
    if !file.exists() && old.is_file() {
        let tmp = tempfile::NamedTempFile::new_in(file.parent().unwrap())?.into_temp_path();
        let src = Connection::open_with_flags(old, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        src.backup("main", &tmp, None::<fn(rusqlite::backup::Progress)>)?;
        let copy = open(&tmp)?;
        ensure!(
            copy.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? == "ok",
            "Library backup failed"
        );
        copy.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        drop(copy);
        tmp.persist_noclobber(file)?;
    }
    let c = open(file)?;
    if c.table_exists(None, "sounds")? {
        for (name, def) in [
            ("plays", "INTEGER DEFAULT 0"),
            ("uses", "INTEGER DEFAULT 0"),
            ("last_used", "REAL"),
        ] {
            if !c.column_exists(None, "sounds", name)? {
                c.execute_batch(&format!("ALTER TABLE sounds ADD COLUMN {name} {def}"))?;
            }
        }
    }
    c.execute_batch(include_str!("schema.sql"))?;
    c.execute_batch(
        "CREATE INDEX IF NOT EXISTS sounds_name ON sounds(name);
 CREATE INDEX IF NOT EXISTS sounds_by_dir ON sounds(lib_id,path);
 CREATE INDEX IF NOT EXISTS sounds_fav ON sounds(fav,name) WHERE fav=1;
 CREATE INDEX IF NOT EXISTS sounds_used ON sounds((uses+plays*0.15) DESC,name);",
    )?;
    Ok(c)
}
pub fn add(c: &Connection, dir: &Path) -> Result<i64> {
    ensure!(dir.is_absolute() && dir.is_dir(), "Invalid folder");
    let p = dir.to_str().context("Unsupported folder name")?;
    let name = dir.file_name().and_then(|v| v.to_str()).unwrap_or(p);
    c.execute(
        "INSERT OR IGNORE INTO libraries(path,name) VALUES(?,?)",
        (p, name),
    )?;
    Ok(c.query_row("SELECT id FROM libraries WHERE path=?", [p], |r| r.get(0))?)
}
pub fn libs(c: &Connection) -> Result<Vec<V>> {
    let mut s=c.prepare("SELECT id,path,name,(SELECT count(*) FROM sounds WHERE lib_id=l.id) FROM libraries l ORDER BY name")?;
    Ok(s.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"path":r.get::<_,String>(1)?,"name":r.get::<_,String>(2)?,"n":r.get::<_,i64>(3)?})))?.collect::<rusqlite::Result<_>>()?)
}
fn modified(m: &fs::Metadata) -> f64 {
    m.modified()
        .ok()
        .and_then(|v| v.duration_since(UNIX_EPOCH).ok())
        .map_or(0., |v| v.as_secs_f64() * 1000.)
}
fn read_meta(path: &Path) -> wav::Meta {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
    {
        wav::parse(path).unwrap_or_default()
    } else {
        Default::default()
    }
}
fn upsert(
    c: &Connection,
    lib: i64,
    path: &Path,
    st: &fs::Metadata,
    mut m: wav::Meta,
) -> Result<()> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = format!(
        ".{}",
        path.extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase()
    );
    if m.category.is_empty()
        && let Some((id, _)) = name.split_once('_')
        && (3..=12).contains(&id.len())
        && id.as_bytes()[0].is_ascii_uppercase()
        && id.bytes().all(|v| v.is_ascii_alphabetic())
    {
        m.category = id.into();
    }
    c.prepare_cached("INSERT INTO sounds(lib_id,path,name,ext,duration,sr,bits,ch,description,category,keywords,mtime,size)
 VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(path) DO UPDATE SET duration=excluded.duration,sr=excluded.sr,bits=excluded.bits,ch=excluded.ch,description=excluded.description,category=excluded.category,keywords=excluded.keywords,mtime=excluded.mtime,size=excluded.size")?
 .execute(params![lib,path.to_str().context("Non-UTF8 path")?,name,ext,m.duration,m.sr,m.bits,m.ch,m.description,m.category,m.keywords,modified(st),st.len() as i64])?;
    Ok(())
}
pub fn index_download(c: &Connection, path: &Path) -> Result<()> {
    let folder = path.parent().unwrap();
    let lib = libs(c)?
        .into_iter()
        .find(|l| folder.starts_with(l["path"].as_str().unwrap()));
    let id = match lib {
        Some(l) => l["id"].as_i64().unwrap(),
        None => add(c, folder)?,
    };
    upsert(c, id, path, &path.metadata()?, read_meta(path))
}
pub fn scan(c: &mut Connection, lib: i64, root: &Path, progress: impl Fn(usize)) -> Result<usize> {
    let mut known = c
        .prepare("SELECT path,mtime,size FROM sounds WHERE lib_id=?")?
        .query_map([lib], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (
                    r.get::<_, Option<f64>>(1)?.unwrap_or(0.),
                    r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                ),
            ))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    let mut batch = vec![];
    let mut n = 0;
    // Slow reads on external drives must not hold SQLite's write lock.
    let flush =
        |batch: &mut Vec<(PathBuf, fs::Metadata, wav::Meta)>, c: &mut Connection| -> Result<()> {
            if batch.is_empty() {
                return Ok(());
            }
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            ensure!(
                tx.query_row("SELECT path FROM libraries WHERE id=?", [lib], |r| r
                    .get::<_, String>(0))?
                    == root.to_string_lossy(),
                "Folder removed"
            );
            for (f, st, meta) in batch.drain(..) {
                upsert(&tx, lib, &f, &st, meta)?;
            }
            tx.commit()?;
            Ok(())
        };
    for entry in WalkDir::new(root).max_open(16) {
        let e = entry?;
        if !e.file_type().is_file() || e.file_name().to_string_lossy().starts_with("._") {
            continue;
        }
        let path = e.path();
        if !matches!(
            path.extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "wav" | "aif" | "aiff" | "mp3" | "flac" | "ogg" | "m4a"
        ) {
            continue;
        }
        let Some(p) = path.to_str() else { continue };
        let old = known.remove(p);
        let Ok(meta) = e.metadata() else { continue };
        if !old.is_some_and(|(t, z)| z == meta.len() as i64 && (t - modified(&meta)).abs() < 0.001)
        {
            batch.push((path.to_owned(), meta, read_meta(path)));
        }
        n += 1;
        if batch.len() == 128 {
            flush(&mut batch, c)?;
        }
        if n % 500 == 0 {
            progress(n)
        }
    }
    flush(&mut batch, c)?;
    if !known.is_empty() && root.is_dir() {
        let tx = c.transaction()?;
        for p in known.keys() {
            tx.prepare_cached("DELETE FROM sounds WHERE lib_id=? AND path=?")?
                .execute((lib, p))?;
        }
        tx.commit()?;
    }
    Ok(n)
}
const COLS: &str = "id,lib_id,path,name,ext,duration,sr,bits,ch,description,category,keywords,fav,uses,plays,last_used,size";
fn row(r: &rusqlite::Row) -> rusqlite::Result<V> {
    let mut result = serde_json::Map::with_capacity(17);
    for (i, key) in COLS.split(',').enumerate() {
        let v = match r.get_ref(i)? {
            rusqlite::types::ValueRef::Integer(n) => V::from(n),
            rusqlite::types::ValueRef::Real(n) => V::from(n),
            rusqlite::types::ValueRef::Text(s) => {
                V::String(String::from_utf8_lossy(s).into_owned())
            }
            _ => V::Null,
        };
        result.insert(key.into(), v);
    }
    Ok(V::Object(result))
}
pub fn by_path(c: &Connection, p: &str) -> Result<V> {
    Ok(
        c.query_row(&format!("SELECT {COLS} FROM sounds WHERE path=?"), [p], row)
            .optional()?
            .unwrap_or(V::Null),
    )
}
pub fn search(c: &Connection, q: &V) -> Result<V> {
    let mut cond = vec![];
    let mut args = vec![];
    if let Some(id) = q["lib"].as_i64() {
        cond.push("lib_id=?");
        args.push(Sql::Integer(id))
    }
    if let Some(dir) = q["dir"].as_str().filter(|s| !s.is_empty()) {
        let sep = std::path::MAIN_SEPARATOR;
        let prefix = format!("{}{sep}", dir.trim_end_matches(sep));
        cond.push("path>=? AND path<?");
        args.push(Sql::Text(prefix.clone()));
        args.push(Sql::Text(format!(
            "{}{}",
            dir.trim_end_matches(sep),
            char::from(sep as u8 + 1)
        )));
    }
    if q["fav"] == true {
        cond.push("fav=1")
    }
    if q["top"] == true {
        cond.push("uses+plays*0.15>0")
    }
    let fq = q["q"]
        .as_str()
        .unwrap_or("")
        .split_whitespace()
        .map(|t| t.replace('"', ""))
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\"*"))
        .collect::<Vec<_>>()
        .join(" ");
    if !fq.is_empty() {
        cond.push("id IN (SELECT rowid FROM sounds_fts WHERE sounds_fts MATCH ?)");
        args.push(Sql::Text(fq))
    }
    let order = match q["sort"].as_str() {
        Some("name") => "name",
        Some("duration") => "duration DESC,name",
        Some("recent") => "max(coalesce(last_used,0),coalesce(mtime,0)) DESC,name",
        _ => "(uses+plays*0.15) DESC,name",
    };
    let filter = if cond.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", cond.join(" AND "))
    };
    let mut s = c.prepare_cached(&format!(
        "SELECT {COLS} FROM sounds {filter} ORDER BY {order} LIMIT 1000"
    ))?;
    let rows = s
        .query_map(params_from_iter(&args), row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let total: i64 = if rows.len() < 1000 {
        rows.len() as i64
    } else {
        c.query_row(
            &format!("SELECT count(*) FROM sounds {filter}"),
            params_from_iter(&args),
            |r| r.get(0),
        )?
    };
    let mut result = json!({"total":total});
    result["rows"] = V::Array(rows);
    Ok(result)
}
pub fn dirs(c: &Connection, id: i64) -> Result<V> {
    let mut map = BTreeMap::new();
    let mut s = c.prepare_cached("SELECT path FROM sounds WHERE lib_id=?")?;
    let mut rows = s.query([id])?;
    while let Some(r) = rows.next()? {
        let p = r.get_ref(0)?.as_str()?;
        if let Some(parent) = Path::new(p).parent() {
            *map.entry(parent.to_owned()).or_insert(0usize) += 1;
        }
    }
    Ok(json!(map.into_iter().collect::<Vec<_>>()))
}
pub fn edit(c: &Connection, ids: &V, fields: &V, to_file: bool) -> Result<V> {
    let mut errors = vec![];
    for id in ids.as_array().context("Missing ids")? {
        let id = id.as_i64().context("Invalid id")?;
        let mut data = c.query_row(&format!("SELECT {COLS} FROM sounds WHERE id=?"), [id], row)?;
        for k in ["description", "category", "keywords"] {
            if fields[k].is_string() {
                data[k] = fields[k].clone()
            }
        }
        let [desc, cat, keys] =
            ["description", "category", "keywords"].map(|k| data[k].as_str().unwrap_or(""));
        c.execute(
            "UPDATE sounds SET description=?,category=?,keywords=? WHERE id=?",
            (desc, cat, keys, id),
        )?;
        if to_file {
            if data["ext"] != ".wav" {
                errors.push(json!([data["name"], null]));
                continue;
            }
            let p = Path::new(data["path"].as_str().unwrap());
            match wav::write(p, [desc, cat, keys]) {
                Ok(()) => {
                    let st = p.metadata()?;
                    c.execute(
                        "UPDATE sounds SET mtime=?,size=? WHERE id=?",
                        (modified(&st), st.len() as i64, id),
                    )?;
                }
                Err(e) => errors.push(json!([data["name"], e.to_string()])),
            }
        }
    }
    Ok(json!(errors))
}
