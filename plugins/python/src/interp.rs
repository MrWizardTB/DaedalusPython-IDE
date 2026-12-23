//! The Python a project runs with: the one chosen for it, else its own virtual
//! environment (`.venv`, `venv`, `env`), else `VIRTUAL_ENV`, else the system's.
//!
//! A project's interpreter is never run to learn about it before the project is trusted:
//! a virtual environment is read from its `pyvenv.cfg`.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use daedalus_ui::platform::env::Env;
use daedalus_ui::platform::ext::Launch;

/// Folders a project's own environment is looked for in, in this order.
pub const VENV_DIRS: &[&str] = &[".venv", "venv", "env", ".env"];

/// The file, in the IDE's settings folder, that holds the interpreter chosen for each
/// project. The servers' helper reads it too.
pub fn choices_file(env: &Env) -> PathBuf {
    env.config.join("python-interpreters.json")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interpreter {
    /// The program: `.venv/bin/python`, `/usr/bin/python3`.
    pub python: PathBuf,
    /// The environment's folder, when it is one.
    pub venv: Option<PathBuf>,
    /// `3.12.3`, when known without running it.
    pub version: String,
    /// Where it was found, in words: "Chosen", "Project", "VIRTUAL_ENV", "System".
    pub from: &'static str,
}

impl Interpreter {
    pub fn label(&self, env: &Env) -> String {
        let version = if self.version.is_empty() {
            String::new()
        } else {
            format!("Python {} · ", self.version)
        };
        format!("{version}{}", env.short(&self.python))
    }

    /// The folder its programs are in (`.venv/bin`).
    pub fn bin(&self) -> Option<PathBuf> {
        self.python.parent().map(Path::to_path_buf)
    }
}

fn bin_name() -> &'static str {
    if cfg!(windows) { "Scripts" } else { "bin" }
}

fn python_in(venv: &Path) -> PathBuf {
    let exe = if cfg!(windows) { "python.exe" } else { "python" };
    venv.join(bin_name()).join(exe)
}

/// `pyvenv.cfg` as keys and values.
fn cfg_of(venv: &Path) -> Option<BTreeMap<String, String>> {
    let text = std::fs::read_to_string(venv.join("pyvenv.cfg")).ok()?;
    Some(
        text.lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
            .collect(),
    )
}

/// The environment whose program this is, when it is in one.
pub fn venv_of(python: &Path) -> Option<PathBuf> {
    let dir = python.parent()?.parent()?;
    dir.join("pyvenv.cfg").is_file().then(|| dir.to_path_buf())
}

/// An environment folder, read without running it.
pub fn from_venv(venv: &Path, from: &'static str) -> Option<Interpreter> {
    let cfg = cfg_of(venv)?;
    let python = python_in(venv);
    if !python.exists() && std::fs::symlink_metadata(&python).is_err() {
        return None;
    }
    let version = cfg
        .get("version_info")
        .or_else(|| cfg.get("version"))
        .cloned()
        .unwrap_or_default();
    Some(Interpreter {
        python,
        venv: Some(venv.to_path_buf()),
        version,
        from,
    })
}

/// The project's own environment, in one of the usual folders.
pub fn project_venv(root: &Path) -> Option<Interpreter> {
    VENV_DIRS.iter().find_map(|d| from_venv(&root.join(d), "Project"))
}

/// The interpreters chosen for projects, by their folder.
pub fn choices(file: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Remembers the interpreter of a project; an empty path forgets it.
pub fn choose(env: &Env, root: &Path, python: &str) -> Result<(), String> {
    let file = choices_file(env);
    let mut all = choices(&file);
    let key = root.to_string_lossy().into_owned();
    if python.is_empty() {
        all.remove(&key);
    } else {
        all.insert(key, python.to_string());
    }
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))
}

fn from_path(python: PathBuf, from: &'static str) -> Interpreter {
    match venv_of(&python).and_then(|v| from_venv(&v, from)) {
        Some(mut i) => {
            i.python = python;
            i
        }
        None => Interpreter {
            python,
            venv: None,
            version: String::new(),
            from,
        },
    }
}

/// The system's Python on the PATH, `python3` first.
pub fn system(env: &Env) -> Option<Interpreter> {
    let found = ["python3", "python"]
        .iter()
        .filter_map(|n| env.find(n))
        // Not an environment that happens to be on the IDE's PATH.
        .find(|p| venv_of(p).is_none())?;
    Some(from_path(found, "System"))
}

/// The interpreter of a project, by the order at the top of this file.
pub fn resolve(env: &Env, root: &Path) -> Option<Interpreter> {
    resolve_with(&choices(&choices_file(env)), root, std::env::var_os("VIRTUAL_ENV")).or_else(|| system(env))
}

/// What the project gets when nothing is chosen for it.
pub fn resolve_unchosen(env: &Env, root: &Path) -> Option<Interpreter> {
    resolve_with(&BTreeMap::new(), root, std::env::var_os("VIRTUAL_ENV")).or_else(|| system(env))
}

fn resolve_with(chosen: &BTreeMap<String, String>, root: &Path, virtual_env: Option<OsString>) -> Option<Interpreter> {
    let key = root.to_string_lossy();
    if let Some(p) = chosen.get(key.as_ref()).map(PathBuf::from)
        && p.exists()
    {
        return Some(from_path(p, "Chosen"));
    }
    if let Some(i) = project_venv(root) {
        return Some(i);
    }
    virtual_env
        .map(PathBuf::from)
        .and_then(|v| from_venv(&v, "VIRTUAL_ENV"))
}

/// Every interpreter worth offering for a project: its environments, the user's
/// environments of other tools, and the system's Pythons.
pub fn all(env: &Env, root: &Path) -> Vec<Interpreter> {
    let mut out: Vec<Interpreter> = VENV_DIRS
        .iter()
        .filter_map(|d| from_venv(&root.join(d), "Project"))
        .collect();
    if let Some(v) = std::env::var_os("VIRTUAL_ENV").and_then(|v| from_venv(Path::new(&v), "VIRTUAL_ENV")) {
        out.push(v);
    }
    // Poetry, pipenv, virtualenvwrapper and pyenv keep environments in the home folder.
    for dir in [
        ".cache/pypoetry/virtualenvs",
        ".local/share/virtualenvs",
        ".virtualenvs",
        ".pyenv/versions",
    ] {
        if let Ok(rd) = std::fs::read_dir(env.home.join(dir)) {
            let mut found: Vec<Interpreter> = rd
                .flatten()
                .filter_map(|e| {
                    let p = e.path();
                    from_venv(&p, "Environment").or_else(|| {
                        let py = p.join("bin/python");
                        py.is_file().then(|| from_path(py, "pyenv"))
                    })
                })
                .collect();
            found.sort_by(|a, b| a.python.cmp(&b.python));
            out.extend(found);
        }
    }
    for name in [
        "python3",
        "python",
        "python3.14",
        "python3.13",
        "python3.12",
        "python3.11",
        "python3.10",
    ] {
        if let Some(p) = env.find(name)
            && venv_of(&p).is_none()
        {
            out.push(from_path(p, "System"));
        }
    }
    // One of each program, by where it really is.
    let mut seen: Vec<PathBuf> = Vec::new();
    out.retain(|i| {
        let real = if i.venv.is_some() {
            i.python.clone()
        } else {
            i.python.canonicalize().unwrap_or_else(|_| i.python.clone())
        };
        if seen.contains(&real) {
            false
        } else {
            seen.push(real);
            true
        }
    });
    out
}

/// The PATH for programs run with this interpreter: its folder first, so `python`,
/// `pip` and the project's own tools are the environment's.
pub fn path_var(env: &Env, i: &Interpreter) -> OsString {
    let mut all: Vec<PathBuf> = Vec::new();
    if i.venv.is_some()
        && let Some(b) = i.bin()
    {
        all.push(b);
    }
    for d in std::env::split_paths(&env.path_var()) {
        if !all.contains(&d) {
            all.push(d);
        }
    }
    std::env::join_paths(all).unwrap_or_default()
}

/// What the environment variables of a run say about the interpreter.
pub fn vars(env: &Env, i: &Interpreter) -> Vec<(String, String)> {
    let mut out = vec![
        ("PATH".to_string(), path_var(env, i).to_string_lossy().into_owned()),
        // Output comes line by line, as it is printed.
        ("PYTHONUNBUFFERED".to_string(), "1".to_string()),
        ("PYTHONIOENCODING".to_string(), "utf-8".to_string()),
    ];
    if let Some(v) = &i.venv {
        out.push(("VIRTUAL_ENV".to_string(), v.to_string_lossy().into_owned()));
    }
    out
}

/// A program started with this interpreter's environment.
pub fn launch(program: PathBuf, args: &[&str], env: &Env, i: &Interpreter) -> Launch {
    let mut l = Launch::new(program, args);
    l.env.retain(|(k, _)| k != "PATH" && k != "VIRTUAL_ENV");
    l.env.extend(vars(env, i));
    l
}

/// Python itself, with these arguments.
pub fn python(args: &[&str], env: &Env, i: &Interpreter) -> Launch {
    launch(i.python.clone(), args, env, i)
}

pub const NO_PYTHON: &str = "Python was not found. Install it (python.org, your system's packages, or uv python install), then choose it in Settings › Languages & Frameworks › Python.";

/// The interpreter of a project, or what to do without one.
pub fn need(env: &Env, root: &Path) -> Result<Interpreter, String> {
    resolve(env, root).ok_or_else(|| NO_PYTHON.to_string())
}

/// A program of the environment (`pytest`, `django-admin`), when it has it.
pub fn tool_of(i: &Interpreter, name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    i.venv.as_ref()?;
    Some(i.bin()?.join(exe)).filter(|p| p.is_file())
}

/// Is this module installed in the environment? Read from its folder, not run.
/// The environment's site-packages folders.
fn site_packages(venv: &Path) -> Vec<PathBuf> {
    if cfg!(windows) {
        vec![venv.join("Lib/site-packages")]
    } else {
        std::fs::read_dir(venv.join("lib"))
            .map(|rd| rd.flatten().map(|e| e.path().join("site-packages")).collect())
            .unwrap_or_default()
    }
}

/// When packages were last added to or taken from the environment: installing one
/// changes its site-packages folder.
pub fn packages_changed(i: &Interpreter) -> Option<std::time::SystemTime> {
    let venv = i.venv.as_ref()?;
    site_packages(venv)
        .iter()
        .filter_map(|sp| std::fs::metadata(sp).and_then(|m| m.modified()).ok())
        .max()
}

pub fn has_module(i: &Interpreter, module: &str) -> bool {
    let Some(venv) = &i.venv else { return false };
    let libs = site_packages(venv);
    libs.iter().any(|sp| {
        sp.join(module).is_dir()
            || sp.join(format!("{module}.py")).is_file()
            || std::fs::read_dir(sp).is_ok_and(|rd| {
                rd.flatten().any(|e| {
                    let n = e.file_name();
                    let n = n.to_string_lossy();
                    n.starts_with(&format!("{module}-")) && n.ends_with(".dist-info")
                })
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("daedalus-python-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    pub fn fake_venv(dir: &Path, version: &str) {
        std::fs::create_dir_all(dir.join(bin_name())).unwrap();
        std::fs::write(
            dir.join("pyvenv.cfg"),
            format!("home = /usr/bin\ninclude-system-site-packages = false\nversion_info = {version}\n"),
        )
        .unwrap();
        std::fs::write(python_in(dir), "").unwrap();
        std::fs::create_dir_all(dir.join(format!("lib/python{}/site-packages/requests", &version[..4]))).unwrap();
    }

    #[test]
    fn the_projects_venv_comes_before_virtual_env_and_the_choice_before_both() {
        let root = temp("resolve");
        let other = temp("resolve-other");
        fake_venv(&other, "3.11.9");
        assert_eq!(resolve_with(&BTreeMap::new(), &root, None), None);
        let v = resolve_with(&BTreeMap::new(), &root, Some(other.clone().into())).unwrap();
        assert_eq!((v.from, v.version.as_str()), ("VIRTUAL_ENV", "3.11.9"));
        fake_venv(&root.join(".venv"), "3.13.1");
        let v = resolve_with(&BTreeMap::new(), &root, Some(other.clone().into())).unwrap();
        assert_eq!(
            (v.from, v.venv.as_deref()),
            ("Project", Some(root.join(".venv").as_path()))
        );
        let mut chosen = BTreeMap::new();
        chosen.insert(
            root.to_string_lossy().into_owned(),
            python_in(&other).to_string_lossy().into_owned(),
        );
        let v = resolve_with(&chosen, &root, None).unwrap();
        assert_eq!((v.from, v.venv.as_deref()), ("Chosen", Some(other.as_path())));
        assert!(has_module(&v, "requests"));
        assert!(!has_module(&v, "django"));
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&other).ok();
    }

    #[test]
    fn the_venvs_folder_comes_first_on_the_path() {
        let root = temp("path");
        fake_venv(&root.join(".venv"), "3.12.3");
        let i = project_venv(&root).unwrap();
        let path = path_var(&Env::default(), &i);
        let first = std::env::split_paths(&path).next().unwrap();
        assert_eq!(first, root.join(".venv").join(bin_name()));
        let v = vars(&Env::default(), &i);
        assert!(
            v.iter()
                .any(|(k, val)| k == "VIRTUAL_ENV" && Path::new(val) == root.join(".venv"))
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn choices_are_kept_per_project() {
        let dir = temp("choices");
        let mut env = Env::default();
        env.config = dir.clone();
        choose(&env, Path::new("/p/a"), "/usr/bin/python3").unwrap();
        choose(&env, Path::new("/p/b"), "/x/python").unwrap();
        choose(&env, Path::new("/p/b"), "").unwrap();
        let all = choices(&choices_file(&env));
        assert_eq!(all.get("/p/a").map(String::as_str), Some("/usr/bin/python3"));
        assert!(!all.contains_key("/p/b"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
