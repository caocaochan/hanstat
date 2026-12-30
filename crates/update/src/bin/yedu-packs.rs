//! Makes the update packs of a release (see `.github/workflows/release.yml`).
//!
//! ```text
//! yedu-packs pack <target> <tag> <new archive> <out folder> [<old tag>=<old archive>]...
//! yedu-packs manifest <tag> <out folder>
//! yedu-packs serve <tag> <folder> <port> [<bytes>]
//! ```
//!
//! `pack` writes `yedu-<target>.pack` and its description `<target>.json`,
//! and tries out every section the way the app does. Old releases go from
//! new to old. `manifest` puts the descriptions together into
//! `yedu-updates.json`, reads it like the app and removes them. `serve` is
//! for trying updates out: debug builds take them from this computer. With
//! `<bytes>`, every download breaks off after that many.

use hanstat_update::make::{Packer, Release, read_release, serve, try_out};
use hanstat_update::{MANIFEST_NAME, Manifest, Section, Target, pack_name, parse};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["pack", target, tag, new, out, ref old @ ..] => {
            pack(target, tag, new.as_ref(), out.as_ref(), old)
        }
        ["manifest", tag, out] => manifest(tag, out.as_ref()),
        ["serve", tag, dir, port, ref cut @ ..] if cut.len() < 2 => {
            let cut = cut.first().map(|c| c.parse()).transpose();
            match (port.parse(), cut) {
                (Ok(port), Ok(cut)) => serve(tag, dir.as_ref(), port, cut),
                _ => Err("The port and the bytes are numbers".to_owned()),
            }
        }
        _ => Err("Usage: yedu-packs pack <target> <tag> <new archive> <out folder> [<old tag>=<old archive>]... | manifest <tag> <out folder> | serve <tag> <folder> <port> [<bytes>]".into()),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn mb(bytes: u64) -> String {
    format!("{:.2} MB", bytes as f64 / 1e6)
}

fn pack(target: &str, tag: &str, new: &Path, out: &Path, old: &[&str]) -> Result<(), String> {
    let old: Vec<(&str, PathBuf)> = old
        .iter()
        .map(|a| {
            let (tag, path) = a
                .split_once('=')
                .ok_or_else(|| format!("{a:?} is not <tag>=<archive>"))?;
            Ok((tag, path.into()))
        })
        .collect::<Result<_, String>>()?;
    let start = Instant::now();
    println!("{target} {tag}: patches from {} releases", old.len());
    let e = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(out).map_err(e)?;
    let new = read_release(new)?;
    let path = out.join(pack_name(target));
    let file = std::io::BufWriter::new(std::fs::File::create(&path).map_err(e)?);
    let mut packer = Packer::new(&new, file)?;
    let seconds = || start.elapsed().as_secs();
    println!("  new files compressed after {} s", seconds());
    // Several at once: a patch of the Windows exe needs about 1.5 GB of memory.
    let at_once = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let mut done = 0;
    for some in old.chunks(at_once) {
        let patches = std::thread::scope(|s| {
            let jobs: Vec<_> = some
                .iter()
                .map(|(_, archive)| s.spawn(|| packer.patch(&read_release(archive)?)))
                .collect();
            jobs.into_iter()
                .map(|j| j.join().map_err(|_| "Making a patch failed".to_owned())?)
                .collect::<Result<Vec<_>, String>>()
        })?;
        for ((tag, _), patch) in some.iter().zip(patches) {
            println!("  from {tag}: {}", mb(packer.add(tag, patch)?.length));
        }
        done += some.len() as u64;
        let left = seconds() * (old.len() as u64 - done) / done;
        println!(
            "  {done}/{} after {} s, about {left} s left",
            old.len(),
            seconds()
        );
    }
    let t = packer.finish()?;
    println!("  full: {}", mb(t.full.length));

    // The app's own steps, for every section.
    let try_one = |section: &Section, old: Option<&Release>| {
        let dir = out.join(format!("{target}-try"));
        let result = try_out(&t, section, &path, old, &dir);
        std::fs::remove_dir_all(&dir).map_err(e)?;
        result
    };
    try_one(&t.full, None).map_err(|e| format!("The full files of {target}: {e}"))?;
    for (section, (tag, archive)) in t.patches.iter().zip(&old) {
        try_one(section, Some(&read_release(archive)?))
            .map_err(|e| format!("The patch of {target} from {tag}: {e}"))?;
    }
    let json = serde_json::to_vec(&t).map_err(|e| e.to_string())?;
    std::fs::write(out.join(format!("{target}.json")), json).map_err(e)?;
    println!(
        "  all {} sections rebuild the release; pack {}, {} s",
        old.len() + 1,
        mb(t.pack_size),
        seconds()
    );
    Ok(())
}

fn manifest(tag: &str, out: &Path) -> Result<(), String> {
    let mut m = Manifest::new(tag);
    let mut read = Vec::new();
    for entry in std::fs::read_dir(out).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let Some(target) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".json"))
            .filter(|n| *n != MANIFEST_NAME.trim_end_matches(".json"))
        else {
            continue;
        };
        let bad = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let t: Target = serde_json::from_slice(&std::fs::read(&path).map_err(|e| bad(&e))?)
            .map_err(|e| bad(&e))?;
        let size = std::fs::metadata(out.join(pack_name(target)))
            .map_err(|e| bad(&e))?
            .len();
        if size != t.pack_size {
            return Err(bad(&format!(
                "the pack has {size} bytes, not {}",
                t.pack_size
            )));
        }
        m.targets.insert(target.to_owned(), t);
        read.push(path);
    }
    if m.targets.is_empty() {
        return Err(format!("No packs in {}", out.display()));
    }
    let json = serde_json::to_string(&m).map_err(|e| e.to_string())?;
    parse(&json, tag)?;
    std::fs::write(out.join(MANIFEST_NAME), &json).map_err(|e| e.to_string())?;
    for path in read {
        std::fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    println!(
        "{MANIFEST_NAME}: {} ({} bytes)",
        m.targets.keys().cloned().collect::<Vec<_>>().join(", "),
        json.len()
    );
    Ok(())
}
