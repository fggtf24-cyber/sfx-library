use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde::Serialize;
use std::{
    fs::File,
    io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::LazyLock,
};
use tempfile::NamedTempFile;

#[derive(Default, Debug)]
pub struct Meta {
    pub description: String,
    pub category: String,
    pub keywords: String,
    pub duration: Option<f64>,
    pub sr: Option<u32>,
    pub bits: Option<u16>,
    pub ch: Option<u16>,
}
#[derive(Clone, Copy)]
struct Chunk {
    id: [u8; 4],
    pos: u64,
    len: u64,
}
struct Wave {
    f: BufReader<File>,
    chunks: Vec<Chunk>,
}
fn u16at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(b[i..i + 2].try_into().unwrap())
}
fn u32at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn text(b: &[u8]) -> String {
    b.iter()
        .take_while(|&&v| v != 0)
        .map(|&v| char::from(v))
        .collect::<String>()
        .trim()
        .into()
}
fn tag(k: &str) -> Regex {
    Regex::new(&format!(r"(?is)<{k}>(.*?)</{k}>")).unwrap()
}
static TAGS: LazyLock<[Regex; 3]> =
    LazyLock::new(|| ["DESCRIPTION", "CATEGORY", "KEYWORDS"].map(tag));
fn unescape(s: &str) -> String {
    s.trim()
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}
fn put(w: &mut impl Write, id: &[u8; 4], b: &[u8]) -> Result<()> {
    w.write_all(id)?;
    w.write_all(&(b.len() as u32).to_le_bytes())?;
    w.write_all(b)?;
    if b.len() % 2 == 1 {
        w.write_all(&[0])?
    }
    Ok(())
}
impl Wave {
    fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut f = BufReader::new(file);
        let mut h = [0; 12];
        f.read_exact(&mut h)?;
        ensure!(&h[..4] == b"RIFF" && &h[8..] == b"WAVE", "Not a RIFF WAV");
        let mut chunks = vec![];
        let mut pos = 12;
        while pos + 8 <= size {
            ensure!(chunks.len() < 65536, "Too many WAV chunks");
            f.seek(SeekFrom::Start(pos))?;
            f.read_exact(&mut h[..8])?;
            let len = u32at(&h, 4) as u64;
            pos += 8;
            ensure!(pos + len <= size, "Truncated WAV chunk");
            chunks.push(Chunk {
                id: h[..4].try_into().unwrap(),
                pos,
                len,
            });
            pos += len + len % 2;
        }
        ensure!(pos == size || pos == size + 1, "Unexpected trailing bytes");
        Ok(Self { f, chunks })
    }
    fn find(&self, id: &[u8; 4]) -> Option<Chunk> {
        self.chunks.iter().copied().find(|c| c.id == *id)
    }
    fn body(&mut self, c: Chunk) -> Result<Vec<u8>> {
        ensure!(c.len <= 16 * 1024 * 1024, "Metadata chunk too large");
        self.f.seek(SeekFrom::Start(c.pos))?;
        let mut b = vec![0; c.len as usize];
        self.f.read_exact(&mut b)?;
        Ok(b)
    }
    fn fmt(&mut self) -> Result<Vec<u8>> {
        let c = self.find(b"fmt ").context("Missing fmt")?;
        ensure!((16..=65536).contains(&c.len), "Invalid fmt");
        self.body(c)
    }
    fn copy(&mut self, w: &mut impl Write, c: Chunk) -> Result<()> {
        w.write_all(&c.id)?;
        w.write_all(&(c.len as u32).to_le_bytes())?;
        self.f.seek(SeekFrom::Start(c.pos))?;
        ensure!(
            std::io::copy(&mut self.f.by_ref().take(c.len), w)? == c.len,
            "Short read"
        );
        if c.len % 2 == 1 {
            w.write_all(&[0])?
        }
        Ok(())
    }
}
pub fn parse(path: &Path) -> Result<Meta> {
    let mut r = Wave::open(path)?;
    let fmt = r.fmt()?;
    let rate = u32at(&fmt, 8);
    let mut m = Meta {
        ch: Some(u16at(&fmt, 2)),
        sr: Some(u32at(&fmt, 4)),
        bits: Some(u16at(&fmt, 14)),
        duration: r
            .find(b"data")
            .filter(|_| rate > 0)
            .map(|c| c.len as f64 / rate as f64),
        ..Default::default()
    };
    if let Some(ix) = r.find(b"iXML") {
        let b = r.body(ix)?;
        let x = String::from_utf8_lossy(&b);
        for (re, out) in TAGS
            .iter()
            .zip([&mut m.description, &mut m.category, &mut m.keywords])
        {
            if let Some(v) = re.captures(&x) {
                *out = unescape(&v[1])
            }
        }
    }
    if m.description.is_empty()
        && let Some(c) = r.find(b"bext")
    {
        let b = r.body(c)?;
        m.description = text(&b[..b.len().min(256)]);
    }
    if let Some(c) = r.find(b"LIST").filter(|c| c.len <= (16 << 20)) {
        let b = r.body(c)?;
        if b.starts_with(b"INFO") {
            let mut i = 4;
            while i + 8 <= b.len() {
                let n = u32at(&b, i + 4) as usize;
                if i + 8 + n > b.len() {
                    break;
                }
                let field = match &b[i..i + 4] {
                    b"ICMT" => Some(&mut m.description),
                    b"IKEY" => Some(&mut m.keywords),
                    b"IGNR" => Some(&mut m.category),
                    _ => None,
                };
                if let Some(s) = field
                    && s.is_empty()
                {
                    *s = text(&b[i + 8..i + 8 + n]);
                }
                i += 8 + n + n % 2;
            }
        }
    }
    Ok(m)
}
fn finish(mut w: BufWriter<&mut File>) -> Result<()> {
    let len = u32::try_from(w.stream_position()? - 8)?;
    w.rewind()?;
    w.write_all(b"RIFF")?;
    w.write_all(&len.to_le_bytes())?;
    w.write_all(b"WAVE")?;
    w.flush()?;
    Ok(())
}
pub fn write(path: &Path, values: [&str; 3]) -> Result<()> {
    let mut r = Wave::open(path)?;
    r.fmt()?;
    ensure!(r.find(b"data").is_some(), "Missing data");
    let mut bext = match r.find(b"bext") {
        Some(c) => r.body(c)?,
        None => vec![],
    };
    bext.resize(602.max(bext.len()), 0);
    bext[..256].fill(0);
    for (d, c) in bext[..256].iter_mut().zip(values[0].chars()) {
        *d = u8::try_from(c).unwrap_or(b'?');
    }
    let mut xml = match r.find(b"iXML") {
        Some(c) => String::from_utf8(r.body(c)?)?
            .trim_end_matches('\0')
            .to_owned(),
        None => "<BWFXML><IXML_VERSION>2.10</IXML_VERSION></BWFXML>".into(),
    };
    if !xml.to_ascii_lowercase().contains("</user>") {
        let i = xml
            .to_ascii_lowercase()
            .rfind("</bwfxml>")
            .context("Unsupported iXML")?;
        xml.insert_str(i, "<USER></USER>");
    }
    for ((k, v), re) in ["DESCRIPTION", "CATEGORY", "KEYWORDS"]
        .into_iter()
        .zip(values)
        .zip(TAGS.iter())
    {
        let v = v
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let node = format!("<{k}>{v}</{k}>");
        if let Some(m) = re.find(&xml) {
            xml.replace_range(m.range(), &node)
        } else {
            let i = xml
                .to_ascii_lowercase()
                .rfind("</user>")
                .context("Invalid USER")?;
            xml.insert_str(i, &node)
        }
    }
    let mut tmp = NamedTempFile::new_in(path.parent().unwrap())?;
    let mut w = BufWriter::new(tmp.as_file_mut());
    w.write_all(&[0; 12])?;
    for c in r.chunks.clone() {
        match &c.id {
            b"bext" => put(&mut w, b"bext", &bext)?,
            b"iXML" => put(&mut w, b"iXML", xml.as_bytes())?,
            _ => {
                if &c.id == b"data" && r.find(b"bext").is_none() {
                    put(&mut w, b"bext", &bext)?
                }
                r.copy(&mut w, c)?;
            }
        }
    }
    if r.find(b"iXML").is_none() {
        put(&mut w, b"iXML", xml.as_bytes())?
    }
    finish(w)?;
    drop(r);
    tmp.as_file()
        .set_permissions(path.metadata()?.permissions())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
pub fn slice(path: &Path, a: f64, b: f64, dest: &Path) -> Result<()> {
    let mut r = Wave::open(path)?;
    let fmt = r.fmt()?;
    let mut c = r.find(b"data").context("Missing data")?;
    let align = u16at(&fmt, 12) as u64;
    let sr = u32at(&fmt, 4) as f64;
    ensure!(
        align > 0 && sr > 0.0 && matches!(u16at(&fmt, 0), 1 | 3 | 65534) && b > a && a >= 0.0,
        "Invalid WAV region"
    );
    let end = (c.len / align).min((b * sr) as u64);
    let start = (a * sr) as u64;
    ensure!(start < end, "Empty clip");
    c.pos += start * align;
    c.len = (end - start) * align;
    let mut tmp = NamedTempFile::new_in(dest.parent().unwrap())?;
    let mut w = BufWriter::new(tmp.as_file_mut());
    w.write_all(&[0; 12])?;
    put(&mut w, b"fmt ", &fmt)?;
    r.copy(&mut w, c)?;
    if let Some(ix) = r.find(b"iXML") {
        r.copy(&mut w, ix)?
    }
    finish(w)?;
    tmp.persist_noclobber(dest)?;
    Ok(())
}
#[derive(Serialize, Clone)]
pub struct Peaks {
    pub duration: f64,
    pub peaks: Vec<f32>,
    pub level: f32,
    pub peak: f32,
}
pub fn analyze(path: &Path, cancel: impl Fn() -> bool) -> Result<Peaks> {
    let mut r = Wave::open(path)?;
    let fmt = r.fmt()?;
    let c = r.find(b"data").context("Missing data")?;
    let mut codec = u16at(&fmt, 0);
    if codec == 65534 && fmt.len() >= 40 {
        codec = u16at(&fmt, 24)
    }
    let ch = u16at(&fmt, 2) as usize;
    let sr = u32at(&fmt, 4) as usize;
    let align = u16at(&fmt, 12) as usize;
    let bits = u16at(&fmt, 14);
    ensure!(
        ch > 0
            && ch <= 64
            && sr >= 1000
            && align == ch * (bits as usize / 8)
            && matches!((codec, bits), (1, 8 | 16 | 24 | 32) | (3, 32)),
        "Unsupported WAV encoding"
    );
    let n = c.len as usize / align;
    ensure!(n > 0, "Empty WAV");
    let step = n.div_ceil(8192);
    let mut peaks = vec![0f32; n.div_ceil(step)];
    let mut peak = 0f32;
    let mut power = 0f64;
    let mut levels = vec![];
    let mut buf = vec![0u8; align * (131072 / align)];
    let mut i = 0;
    let win = (sr + 10) / 20;
    r.f.seek(SeekFrom::Start(c.pos))?;
    while i < n {
        if cancel() {
            bail!("superseded")
        }
        let bytes = ((n - i) * align).min(buf.len());
        r.f.read_exact(&mut buf[..bytes])?;
        for frame in buf[..bytes].chunks_exact(align) {
            let bucket = &mut peaks[i / step];
            for b in frame.chunks_exact(align / ch) {
                let v = match bits {
                    8 => (b[0] as f32 - 128.) / 128.,
                    16 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.,
                    24 => i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2147483648.,
                    _ if codec == 3 => f32::from_le_bytes(b.try_into().unwrap()),
                    _ => i32::from_le_bytes(b.try_into().unwrap()) as f32 / 2147483648.,
                };
                if !v.is_finite() {
                    continue;
                }
                if v.abs() > bucket.abs() {
                    *bucket = v
                }
                peak = peak.max(v.abs());
                power += f64::from(v) * f64::from(v);
            }
            i += 1;
            if i % win == 0 || i == n {
                let frames = (i - 1) % win + 1;
                let rms = (power / (frames * ch) as f64).sqrt() as f32;
                if rms > 0.003 {
                    levels.push(rms)
                }
                power = 0.;
            }
        }
    }
    let p = levels.len() * 9 / 10;
    let level = if levels.is_empty() {
        0.
    } else {
        *levels.select_nth_unstable_by(p, f32::total_cmp).1
    };
    Ok(Peaks {
        duration: n as f64 / sr as f64,
        peaks,
        peak,
        level,
    })
}
