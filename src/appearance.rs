//! Best-effort import of display preferences from Electron's local file origin.
//! Only inspect recent, complete LevelDB write batches. Never open the live DB for writing.
use std::{collections::BTreeMap, fs, path::Path};
type Prefs = BTreeMap<String, String>;
pub fn legacy(data: &Path) -> Prefs {
    let mut prefs = Prefs::new();
    let Ok(files) = fs::read_dir(data.join("Local Storage/leveldb")) else {
        return prefs;
    };
    let mut logs: Vec<_> = files
        .flatten()
        .map(|f| f.path())
        .filter(|p| {
            p.extension().is_some_and(|s| s == "log")
                && p.file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.parse::<u64>().is_ok())
        })
        .collect();
    logs.sort();
    for file in logs.iter().rev().take(2).rev() {
        if !file
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 4_194_304)
        {
            continue;
        }
        let Ok(bytes) = fs::read(file) else { continue };
        for mut block in bytes.chunks(32768) {
            while block.len() >= 7 {
                let size = u16::from_le_bytes([block[4], block[5]]) as usize;
                if size == 0 || size + 7 > block.len() {
                    break;
                }
                if block[6] == 1 {
                    batch(&block[7..7 + size], &mut prefs);
                }
                block = &block[7 + size..];
            }
        }
    }
    prefs
}
fn field<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let mut len = 0;
    for shift in [0, 7, 14, 21, 28] {
        let (&part, rest) = input.split_first()?;
        *input = rest;
        len |= usize::from(part & 127) << shift;
        if part < 128 {
            let (field, rest) = input.split_at_checked(len)?;
            *input = rest;
            return Some(field);
        }
    }
    None
}
fn batch(bytes: &[u8], prefs: &mut Prefs) -> Option<()> {
    let mut input = bytes.get(12..)?;
    while !input.is_empty() {
        let (&kind, rest) = input.split_first()?;
        input = rest;
        let key = field(&mut input)?;
        let value = match kind {
            0 => None,
            1 => Some(field(&mut input)?),
            _ => return None,
        };
        let Some(key) = key
            .strip_prefix(b"_file://\0\x01")
            .and_then(|k| std::str::from_utf8(k).ok())
        else {
            continue;
        };
        let Some(value) = value else {
            prefs.remove(key);
            continue;
        };
        let Some(s) = value
            .strip_prefix(&[1])
            .and_then(|b| std::str::from_utf8(b).ok())
        else {
            continue;
        };
        let number = |a: f32, b: f32| s.parse::<f32>().is_ok_and(|n| (a..=b).contains(&n));
        if match key {
            "theme" => matches!(s, "light" | "dark" | "system"),
            "lang" => matches!(s, "en" | "ru" | "auto"),
            "sort" => matches!(s, "usage" | "name" | "recent" | "duration"),
            "vol" => number(0., 100.),
            "sideW" => number(190., 440.),
            "bottomH" => number(170., 4096.),
            "zoom" => number(0.6, 2.),
            "open" => serde_json::from_str::<Vec<String>>(s).is_ok_and(|items| {
                items.iter().all(|i| {
                    i.split_once('|')
                        .is_some_and(|(lib, _)| lib.parse::<u64>().is_ok())
                })
            }),
            _ => false,
        } {
            prefs.insert(key.into(), s.into());
        }
    }
    Some(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn allowlist() {
        let mut bytes = vec![0; 12];
        for (key, value) in [
            ("vol", "28"),
            ("sideW", "236"),
            ("zoom", "42"),
            ("unknown", "0"),
            ("sort", "usage"),
        ] {
            let k = format!("_file://\0\x01{key}");
            bytes.extend([1, k.len() as u8]);
            bytes.extend(k.as_bytes());
            bytes.extend([value.len() as u8 + 1, 1]);
            bytes.extend(value.as_bytes());
        }
        let mut prefs = Prefs::new();
        batch(&bytes, &mut prefs).unwrap();
        assert_eq!(prefs.len(), 3);
        assert_eq!(prefs["sideW"], "236");
        assert!(batch(&bytes[..bytes.len() - 1], &mut prefs).is_none());
    }
}
