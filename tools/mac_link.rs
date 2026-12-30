// rustc on Windows uses backslashes inside its response file. Darwin lld
// treats those as shell escapes. Convert only path separators in the copy.
use std::{
    env, fs,
    process::{Command, exit},
};
fn main() {
    let mut cmd = Command::new(env::var_os("SFX_LLD").unwrap());
    for arg in env::args().skip(1) {
        if let Some(path) = arg.strip_prefix('@') {
            let bytes = fs::read(path).unwrap();
            let s = if bytes.starts_with(&[255, 254]) {
                String::from_utf16(
                    &bytes[2..]
                        .chunks_exact(2)
                        .map(|p| u16::from_le_bytes([p[0], p[1]]))
                        .collect::<Vec<_>>(),
                )
                .unwrap()
            } else {
                String::from_utf8(bytes).unwrap()
            };
            let new = format!("{path}.darwin");
            fs::write(&new, s.replace('\\', "/")).unwrap();
            cmd.arg(format!("@{new}"));
        } else {
            cmd.arg(arg.replace('\\', "/"));
        }
    }
    exit(cmd.status().unwrap().code().unwrap_or(1))
}
