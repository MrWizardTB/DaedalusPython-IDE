//! Python's tools, downloaded once on request: a pinned file, checked by its SHA-256,
//! unpacked into the user's data folder and shared by every Daedalus IDE on the
//! computer. (The same way as Daedalus Java's language servers.)

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use daedalus_ui::platform::env::Env;
use daedalus_ui::platform::process;

/// A file to download, as its makers published it.
#[derive(Debug)]
pub struct Pinned {
    pub id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
    /// The folder it is unpacked into, under `servers`.
    pub folder: &'static str,
    /// The program or folder that is used, inside that folder.
    pub inside: &'static str,
    pub licence: &'static str,
    /// What it does for the IDE, in a few words.
    pub about: &'static str,
}

impl Pinned {
    /// The file or folder that is used, once it is here.
    pub fn path(&self, env: &Env) -> Option<PathBuf> {
        installed(env, self).then(|| folder(env, self).join(self.inside))
    }
}

/// Written last, so a folder without it is not a whole server.
const WHOLE: &str = ".daedalus-whole";

/// The folder kept for all Daedalus IDEs: `<data>/Daedalus/servers`.
pub fn root(env: &Env) -> PathBuf {
    let shared = env.data.parent().map_or_else(|| env.data.clone(), Path::to_path_buf);
    shared.join("servers")
}

pub fn folder(env: &Env, p: &Pinned) -> PathBuf {
    root(env).join(p.folder)
}

pub fn installed(env: &Env, p: &Pinned) -> bool {
    folder(env, p).join(WHOLE).is_file()
}

pub fn remove(env: &Env, p: &Pinned) -> Result<(), String> {
    let dir = folder(env, p);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    Ok(())
}

/// A download in progress, followed from the UI.
#[derive(Clone)]
pub struct Fetch {
    pub pinned: &'static Pinned,
    pub done: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    /// `Some` when it ended: `Ok` with the server unpacked, or why not.
    result: Arc<Mutex<Option<Result<(), String>>>>,
}

impl Fetch {
    /// Downloads in the background into a part file that goes on from an earlier try.
    /// One window at a time: the others are told.
    pub fn start(env: &Env, pinned: &'static Pinned) -> Result<Self, String> {
        let dir = root(env);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let lock = std::fs::File::create(dir.join(format!("{}.lock", pinned.folder))).map_err(|e| e.to_string())?;
        if lock.try_lock().is_err() {
            return Err(format!("Another Daedalus window is downloading {}.", pinned.name));
        }
        let f = Fetch {
            pinned,
            done: Arc::new(AtomicU64::new(0)),
            stop: Arc::new(AtomicBool::new(false)),
            result: Arc::new(Mutex::new(None)),
        };
        let (env, me) = (env.clone(), f.clone());
        std::thread::spawn(move || {
            let r = me.run(&env);
            drop(lock);
            if let Ok(mut slot) = me.result.lock() {
                *slot = Some(r);
            }
        });
        Ok(f)
    }

    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn ended(&self) -> Option<Result<(), String>> {
        self.result.lock().ok()?.clone()
    }

    /// From 0 to 1.
    pub fn part(&self) -> f32 {
        (self.done.load(Ordering::Relaxed) as f64 / self.pinned.size.max(1) as f64) as f32
    }

    fn run(&self, env: &Env) -> Result<(), String> {
        let p = self.pinned;
        if installed(env, p) {
            return Ok(());
        }
        let part = root(env).join(format!("{}.part", p.folder));
        if std::fs::metadata(&part).is_ok_and(|f| f.len() > p.size) {
            std::fs::remove_file(&part).ok();
        }
        if std::fs::metadata(&part).map_or(true, |f| f.len() < p.size) {
            self.fetch(env, &part)?;
        }
        let sum = sha256(&part)?;
        if sum != p.sha256 {
            std::fs::remove_file(&part).ok();
            return Err(format!(
                "{} came back changed (SHA-256 {sum}); it was not kept.",
                p.name
            ));
        }
        unpack(env, &part, p.url, &folder(env, p))?;
        std::fs::remove_file(&part).ok();
        self.done.store(p.size, Ordering::Relaxed);
        Ok(())
    }

    fn fetch(&self, env: &Env, part: &Path) -> Result<(), String> {
        let p = self.pinned;
        let out = part.as_os_str().to_owned();
        let (program, args): (PathBuf, Vec<std::ffi::OsString>) = if let Some(curl) = env.find("curl") {
            let args = [
                "--fail",
                "--location",
                "--silent",
                "--show-error",
                "--continue-at",
                "-",
                "--output",
            ];
            let mut a: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
            a.extend([out, p.url.into()]);
            (curl, a)
        } else if let Some(wget) = env.find("wget") {
            let mut a: Vec<std::ffi::OsString> = ["--quiet", "--continue", "--output-document"]
                .iter()
                .map(Into::into)
                .collect();
            a.extend([out, p.url.into()]);
            (wget, a)
        } else {
            return Err("Neither curl nor wget is installed; one of them downloads the file.".into());
        };
        let mut child = process::quiet(&program, &args)?;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                child.kill().ok();
                child.wait().ok();
                return Err("The download was stopped. The next one goes on from there.".into());
            }
            let now = std::fs::metadata(part).map_or(0, |f| f.len());
            self.done.store(now.min(p.size), Ordering::Relaxed);
            match child.try_wait() {
                Ok(Some(s)) if s.success() => return Ok(()),
                Ok(Some(_)) => {
                    let mut why = String::new();
                    if let Some(mut e) = child.stderr.take() {
                        std::io::Read::read_to_string(&mut e, &mut why).ok();
                    }
                    return Err(format!("{} did not download. {}", p.name, why.trim()));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(200)),
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

/// Unpacks a .tar.gz with the system's tar into a folder beside `to`, which becomes
/// `to` only once it is whole: a server is never half there.
fn unpack(env: &Env, archive: &Path, url: &str, to: &Path) -> Result<(), String> {
    let staging = to.with_extension("unpacking");
    if staging.exists() {
        std::fs::remove_dir_all(&staging).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let (program, args): (PathBuf, Vec<std::ffi::OsString>) = if url.ends_with(".whl") || url.ends_with(".zip") {
        // A wheel is a zip: Python's own zipfile unpacks it, and keeps every path inside.
        let python = env
            .find("python3")
            .or_else(|| env.find("python"))
            .ok_or("Python is not installed; it unpacks the file.")?;
        let args = vec![
            "-I".into(),
            "-m".into(),
            "zipfile".into(),
            "-e".into(),
            archive.as_os_str().to_owned(),
            staging.as_os_str().to_owned(),
        ];
        (python, args)
    } else {
        let tar = env.find("tar").ok_or("tar is not installed; it unpacks the file.")?;
        let args = vec![
            "-xzf".into(),
            archive.as_os_str().to_owned(),
            "-C".into(),
            staging.as_os_str().to_owned(),
            // Links and owners from the archive are not trusted.
            "--no-same-owner".into(),
        ];
        (tar, args)
    };
    let status = process::quiet(&program, &args)?.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        std::fs::remove_dir_all(&staging).ok();
        return Err(format!("{} could not be unpacked.", archive.display()));
    }
    std::fs::write(staging.join(WHOLE), "").map_err(|e| e.to_string())?;
    if to.exists() {
        std::fs::remove_dir_all(to).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&staging, to).map_err(|e| e.to_string())
}

/// The SHA-256 of a file, by the system's sha256sum.
fn sha256(path: &Path) -> Result<String, String> {
    let out = process::tool("sha256sum", &[path.as_os_str()])?;
    out.split_whitespace()
        .next()
        .map(str::to_string)
        .ok_or_else(|| "sha256sum said nothing".to_string())
}
