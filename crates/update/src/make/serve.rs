//! A GitHub with one release, to try updates out: debug builds take it from
//! `HANSTAT_UPDATE_SERVER` (desktop) or the file `update-server` (Android).

use crate::patch::hash_file;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

/// Serve the files in `dir` as release `tag` on this computer, until stopped.
/// With `cut`, every connection for a file breaks off after that many bytes.
pub fn serve(tag: &str, dir: &Path, port: u16, cut: Option<u64>) -> Result<(), String> {
    let e = |e: io::Error| e.to_string();
    let mut files: HashMap<String, PathBuf> = HashMap::new();
    let mut assets = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(e)? {
        let entry = entry.map_err(e)?;
        let (path, name) = (entry.path(), entry.file_name());
        let Some(name) = name.to_str().filter(|_| path.is_file()) else {
            continue;
        };
        assets.push(serde_json::json!({
            "name": name,
            "size": entry.metadata().map_err(e)?.len(),
            "state": "uploaded",
            "digest": format!("sha256:{}", hash_file(&path)?),
            "browser_download_url":
                format!("https://github.com/caocaochan/hanstat/releases/download/{tag}/{name}"),
        }));
        files.insert(name.to_owned(), path);
    }
    let latest = serde_json::json!({
        "tag_name": tag,
        "body": "### Added\n- A release from this computer.",
        "draft": false,
        "prerelease": false,
        "assets": assets,
    })
    .to_string();
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(e)?;
    println!(
        "{tag} with {} files on http://127.0.0.1:{port}",
        files.len()
    );
    std::thread::scope(|s| {
        for stream in listener.incoming().flatten() {
            let (files, latest) = (&files, &latest);
            s.spawn(move || {
                // A client that hangs up is no error.
                let _ = answer(stream, files, latest, cut);
            });
        }
    });
    Ok(())
}

fn answer(
    mut stream: TcpStream,
    files: &HashMap<String, PathBuf>,
    latest: &str,
    cut: Option<u64>,
) -> io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    let mut range = None;
    for line in lines {
        let line = line?.to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(r) = line.strip_prefix("range:") {
            range = r
                .trim()
                .strip_prefix("bytes=")
                .and_then(|r| r.split_once('-'))
                .and_then(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?)));
        }
    }
    let path = request.split(' ').nth(1).unwrap_or_default();
    let (status, extra, length, body): (_, _, _, Box<dyn Read>) =
        if path.ends_with("/releases/latest") {
            let body = latest.as_bytes().to_vec();
            let length = body.len() as u64;
            (
                "200 OK",
                String::new(),
                length,
                Box::new(io::Cursor::new(body)),
            )
        } else if let Some(file) = files.get(path.rsplit('/').next().unwrap_or_default()) {
            let mut f = File::open(file)?;
            let size = f.metadata()?.len();
            match range {
                Some((from, to)) if from <= to && to < size => {
                    f.seek(SeekFrom::Start(from))?;
                    let length = to - from + 1;
                    let sent = format!("Content-Range: bytes {from}-{to}/{size}\r\n");
                    (
                        "206 Partial Content",
                        sent,
                        length,
                        Box::new(f.take(length)),
                    )
                }
                _ => ("200 OK", String::new(), size, Box::new(f)),
            }
        } else {
            ("404 Not Found", String::new(), 0, Box::new(io::empty()))
        };
    println!("{status}, {length} bytes: {path} {extra}");
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\n{extra}Connection: close\r\n\r\n"
    )?;
    let sent = match cut {
        Some(cut) if !path.ends_with("/latest") => cut,
        _ => length,
    };
    io::copy(&mut body.take(sent), &mut stream)?;
    Ok(())
}
