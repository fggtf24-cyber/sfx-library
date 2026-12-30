use crate::library;
use anyhow::{Context, Result, ensure};
use std::borrow::Cow;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};
use wry::http::{Request, Response};
pub type Reply = Response<Cow<'static, [u8]>>;
pub fn serve(req: Request<Vec<u8>>, db: &Path) -> Result<Reply> {
    let path = req.uri().path();
    if let Some(id) = path.strip_prefix("/sound/") {
        let id = id.parse::<i64>()?;
        let (path, ext): (String, String) =
            library::open(db)?.query_row("SELECT path,ext FROM sounds WHERE id=?", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        let mut f = File::open(path)?;
        let size = f.metadata()?.len();
        let mime = match ext.as_str() {
            ".wav" => "audio/wav",
            ".mp3" => "audio/mpeg",
            ".ogg" => "audio/ogg",
            ".m4a" => "audio/mp4",
            ".flac" => "audio/flac",
            _ => "audio/aiff",
        };
        let mut out = Response::builder()
            .header("Content-Type", mime)
            .header("Accept-Ranges", "bytes")
            .header("Cache-Control", "no-store")
            .header("Access-Control-Allow-Origin", "*");
        let mut len = size;
        if let Some(range) = req.headers().get("Range") {
            let Some(pair) = range.to_str()?.strip_prefix("bytes=") else {
                anyhow::bail!("Bad range")
            };
            let (a, b) = pair.split_once('-').context("Bad range")?;
            let start = if a.is_empty() {
                size.saturating_sub(b.parse()?)
            } else {
                a.parse()?
            };
            if start >= size {
                return Ok(out
                    .status(416)
                    .header("Content-Range", format!("bytes */{size}"))
                    .body(Vec::new().into())?);
            }
            let end = if b.is_empty() || a.is_empty() {
                size - 1
            } else {
                b.parse::<u64>()?.min(size - 1)
            }
            .min(start + 2 * 1024 * 1024 - 1);
            ensure!(end >= start, "Bad range");
            len = end - start + 1;
            f.seek(SeekFrom::Start(start))?;
            out = out
                .status(206)
                .header("Content-Range", format!("bytes {start}-{end}/{size}"));
        }
        let mut data = vec![];
        if req.method() != "HEAD" {
            f.take(len).read_to_end(&mut data)?;
        }
        return Ok(out.header("Content-Length", len).body(data.into())?);
    }
    let bytes: &'static [u8] = match path {
        "/" | "/index.html" => include_bytes!("../index.html"),
        "/style.css" => include_bytes!("../style.css"),
        "/renderer.js" => include_bytes!("../renderer.js"),
        "/icons.js" => include_bytes!("../icons.js"),
        "/boot.js" => include_bytes!("../boot.js"),
        "/node_modules/wavesurfer.js/dist/wavesurfer.min.js" => {
            include_bytes!("../node_modules/wavesurfer.js/dist/wavesurfer.min.js")
        }
        "/node_modules/wavesurfer.js/dist/plugins/regions.min.js" => {
            include_bytes!("../node_modules/wavesurfer.js/dist/plugins/regions.min.js")
        }
        _ => anyhow::bail!("Not found"),
    };
    let mime = if path.ends_with(".css") {
        "text/css"
    } else if path.ends_with(".js") {
        "application/javascript"
    } else {
        "text/html; charset=utf-8"
    };
    Ok(Response::builder()
        .header("Content-Type", mime)
        .body(Cow::Borrowed(bytes))?)
}
