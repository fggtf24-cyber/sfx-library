use super::*;
use std::path::Path;
use std::time::Instant;
use wry::http::Request;
fn wave(path: &Path, frames: u32) {
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((frames * 4 + 48).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend([1, 0, 2, 0]);
    b.extend(48000u32.to_le_bytes());
    b.extend(192000u32.to_le_bytes());
    b.extend([4, 0, 16, 0]);
    b.extend(b"junk");
    b.extend(3u32.to_le_bytes());
    b.extend(b"xyz\0");
    b.extend(b"data");
    b.extend((frames * 4).to_le_bytes());
    for i in 0..frames {
        b.extend(((i % 100) as i16 * 200 - 10000).to_le_bytes());
        b.extend(12000i16.to_le_bytes());
    }
    fs::write(path, b).unwrap();
}
#[test]
fn wave_roundtrip_and_clip() -> Result<()> {
    let t = tempfile::tempdir()?;
    let p = t.path().join("Дождь.wav");
    let cut = t.path().join("cut.wav");
    wave(&p, 48000);
    let before = fs::read(&p)?;
    for desc in ["a", "Дождь & <roof>"] {
        wav::write(&p, [desc, "Rain", "key"])?;
        let m = wav::parse(&p)?;
        assert_eq!(m.description, desc);
        assert_eq!(m.category, "Rain");
        assert_eq!(m.duration, Some(1.));
    }
    let a = wav::analyze(&p, || false)?;
    assert!(a.peaks.len() <= 8192);
    assert!((a.peak - 12000. / 32768.).abs() < 1e-6);
    assert!(wav::analyze(&p, || true).is_err());
    wav::slice(&p, 0.25, 0.75, &cut)?;
    let m = wav::parse(&cut)?;
    assert_eq!(m.duration, Some(0.5));
    assert_eq!(m.keywords, "key");
    assert_eq!(
        &fs::read(&cut)?[44..96044],
        &before[56 + 48000..56 + 144000]
    );
    assert!(wav::slice(&p, 0., 0.9, &cut).is_err());
    assert!(wav::slice(&p, 2., 3., &t.path().join("bad.wav")).is_err());
    Ok(())
}
#[test]
fn malformed_never_overwritten() -> Result<()> {
    let t = tempfile::tempdir()?;
    let p = t.path().join("bad.wav");
    wave(&p, 1);
    let mut b = fs::read(&p)?;
    b.pop();
    fs::write(&p, &b)?;
    assert!(wav::write(&p, ["", "", ""]).is_err());
    assert_eq!(fs::read(p)?, b);
    Ok(())
}
#[test]
fn migrate_fts_marks_and_ranges() -> Result<()> {
    let t = tempfile::tempdir()?;
    let dir = t.path().join("Тест 💿");
    let sub = dir.join("Roof");
    fs::create_dir_all(&sub)?;
    let path = sub.join("RAINHvy_Tin.wav");
    wave(&path, 48000);
    wave(&dir.join("._bad.wav"), 1);
    let old = t.path().join("old.db");
    let new = t.path().join("new.db");
    let mut c = library::init(&old, &old)?;
    let id = library::add(&c, &dir)?;
    assert_eq!(library::scan(&mut c, id, &dir, |_| {})?, 1);
    let r = library::search(&c, &json!({"dir":sub,"q":"rain ti"}))?;
    assert_eq!(r["total"], 1);
    assert_eq!(r["rows"][0]["category"], "RAINHvy");
    let row = r["rows"][0]["id"].as_i64().unwrap();
    c.execute("UPDATE sounds SET fav=1,uses=2 WHERE id=?", [row])?;
    let mut cp = library::init(&new, &old)?;
    let q = || library::search(&c, &json!({"fav":true}));
    assert_eq!(q()?["total"], 1);
    let errors = library::edit(
        &cp,
        &json!([row]),
        &json!({"description":"heavy rain"}),
        false,
    )?;
    assert_eq!(errors, json!([]));
    library::scan(&mut cp, id, &dir, |_| {})?;
    assert_eq!(library::search(&cp, &json!({"q":"heav"}))?["total"], 1);
    assert_eq!(library::search(&c, &json!({"q":"heav"}))?["total"], 0);
    let req = |range: &str| {
        Request::builder()
            .uri(format!("/sound/{row}"))
            .header("Range", range)
            .body(vec![])
            .unwrap()
    };
    let data = assets::serve(req("bytes=10-23"), &new)?;
    assert_eq!(data.status(), 206);
    assert_eq!(data.body().as_ref(), &fs::read(&path)?[10..24]);
    assert_eq!(assets::serve(req("bytes=1000000-"), &new)?.status(), 416);
    fs::remove_file(&path)?;
    library::scan(&mut cp, id, &dir, |_| {})?;
    wave(&path, 48000);
    library::scan(&mut cp, id, &dir, |_| {})?;
    assert_eq!(
        library::search(&cp, &json!({"fav":true}))?["rows"][0]["uses"],
        2
    );
    Ok(())
}
#[cfg(windows)]
#[test]
fn windows_includes_runtime() {
    const {
        assert!(
            cfg!(target_feature = "crt-static"),
            "Windows releases must work without the Visual C++ redistributable"
        );
    }
}

#[test]
#[ignore = "Read-only snapshot of an explicitly supplied desktop library"]
fn profile_benchmark() -> Result<()> {
    let t = tempfile::tempdir()?;
    let p = t.path().join("snapshot.db");
    let old = std::env::var("SFX_TEST_DB")?;
    if let Some(data) = Path::new(&old).parent().and_then(Path::parent) {
        let prefs = crate::appearance::legacy(data);
        eprintln!(
            "Legacy UI preferences found: {:?}",
            prefs.keys().collect::<Vec<_>>()
        );
    }
    let c = library::init(&p, Path::new(&old))?;
    let count = c.query_row("SELECT count(*) FROM sounds", [], |r| r.get::<_, i64>(0))?;
    let fav = c.query_row("SELECT count(*) FROM sounds WHERE fav=1", [], |r| {
        r.get::<_, i64>(0)
    })?;
    eprintln!("Snapshot rows {count}, favorites {fav}");
    for q in [
        json!({"sort":"name"}),
        json!({"sort":"usage"}),
        json!({"q":"rain"}),
        json!({"fav":true}),
    ] {
        let mut times = vec![];
        let mut total = 0;
        for _ in 0..30 {
            let start = Instant::now();
            let response = library::search(&c, &q)?;
            total = response["total"].as_i64().unwrap();
            std::hint::black_box(response.to_string());
            times.push(start.elapsed());
        }
        times.sort();
        eprintln!(
            "{q} hits {total}, median {:?}, p95 {:?}",
            times[15], times[28]
        );
    }
    let path = t.path().join("test.wav");
    wave(&path, 48000 * 60);
    let start = Instant::now();
    let a = wav::analyze(&path, || false)?;
    eprintln!("60s WAV {:?}, {} peaks", start.elapsed(), a.peaks.len());
    Ok(())
}
