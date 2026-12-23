//! ty, Astral's type checker, for completion, errors as you type, hovers, Go to
//! Declaration, Find Usages and Rename; Ruff for lint warnings, quick fixes and
//! Reformat Code. Both are single programs, downloaded once (see `fetch`), or the
//! user's own on the PATH. They start through this program, which tells them the
//! project's interpreter: neither runs Python, they read the environment's files.

use std::path::{Path, PathBuf};

use daedalus_ui::platform::env::Env;
use daedalus_ui::platform::ext::{Launch, ServerSpec};
use serde_json::Value;

use crate::fetch::{self, Pinned};
use crate::interp;

/// The argument that makes this program start a server instead of a window.
pub const HELPER: &str = "--daedalus-python-server";

macro_rules! astral {
    ($name:literal, $tool:literal, $version:literal, $target:literal, $sha:literal, $size:literal, $about:expr) => {
        Pinned {
            id: $tool,
            name: $name,
            version: $version,
            url: concat!(
                "https://github.com/astral-sh/",
                $tool,
                "/releases/download/",
                $version,
                "/",
                $tool,
                "-",
                $target,
                ".tar.gz"
            ),
            sha256: $sha,
            size: $size,
            folder: concat!($tool, "-", $version),
            inside: concat!($tool, "-", $target, "/", $tool),
            licence: "MIT",
            about: $about,
        }
    };
}

const TY_ABOUT: &str = "Completion, errors as you type, hovers, Go to Declaration, Find Usages and Rename.";
const RUFF_ABOUT: &str = "Lint warnings with quick fixes, Organize Imports and Reformat Code.";

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod pins {
    use super::*;
    pub static TY: Pinned = astral!(
        "ty",
        "ty",
        "1.5.0",
        "x86_64-unknown-linux-gnu",
        "de0fbbcdecc1de7c6afc6f27719e342786113836ee1dc493c998b5a311e95e2e",
        17_659_351,
        TY_ABOUT
    );
    pub static RUFF: Pinned = astral!(
        "Ruff",
        "ruff",
        "0.17.8",
        "x86_64-unknown-linux-gnu",
        "eb8f0373b712c82e328f85665d1db98ca3442c7e3a7bf6ba64bc9cbaaf94d5d5",
        10_288_236,
        RUFF_ABOUT
    );
}
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
mod pins {
    use super::*;
    pub static TY: Pinned = astral!(
        "ty",
        "ty",
        "1.5.0",
        "aarch64-unknown-linux-gnu",
        "c36bc9968dcc9dd8788bd220eef0b3d988e9e160cb4326ef43fb2796466eddd2",
        15_333_801,
        TY_ABOUT
    );
    pub static RUFF: Pinned = astral!(
        "Ruff",
        "ruff",
        "0.17.8",
        "aarch64-unknown-linux-gnu",
        "331d7d3e4a1c2f2faf54336f796c5b77f31befd57fab370b9eeec02b29c46e19",
        9_721_008,
        RUFF_ABOUT
    );
}
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
mod pins {
    use super::*;
    pub static TY: Pinned = astral!(
        "ty",
        "ty",
        "1.5.0",
        "x86_64-apple-darwin",
        "64919a4531c11e0af258d966fd0f87cb8e9db60d708885be50be695f2dce80ca",
        15_171_226,
        TY_ABOUT
    );
    pub static RUFF: Pinned = astral!(
        "Ruff",
        "ruff",
        "0.17.8",
        "x86_64-apple-darwin",
        "5e195932481573e33ff329a081bf115d0f6aa551d81375810e6a23dcdedf6fb4",
        10_179_737,
        RUFF_ABOUT
    );
}
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod pins {
    use super::*;
    pub static TY: Pinned = astral!(
        "ty",
        "ty",
        "1.5.0",
        "aarch64-apple-darwin",
        "96d7d389ffea673a1e5e2c4123a47eb59ea5726af0ffa120f9f7e3925afc2d0b",
        14_851_018,
        TY_ABOUT
    );
    pub static RUFF: Pinned = astral!(
        "Ruff",
        "ruff",
        "0.17.8",
        "aarch64-apple-darwin",
        "4a03725c823daa642e533db3a50b8d76b11149626ec39b0bcc1ad4b356704f5b",
        9_501_900,
        RUFF_ABOUT
    );
}

/// debugpy, Microsoft's debugger for Python, as the wheel for every computer. It is put
/// on the program's PYTHONPATH, never installed in the project's environment.
pub static DEBUGPY: Pinned = Pinned {
    id: "debugpy",
    name: "debugpy",
    version: "1.8.23",
    url: "https://files.pythonhosted.org/packages/04/90/727107de3bd0293183e511ef2dd89b2997b115593dfb8b0f58307f2ef11c/debugpy-1.8.23-py2.py3-none-any.whl",
    sha256: "3de923cdca73124a59f380cef34fbfd7c04d1b9640128247551959f85a9c9813",
    size: 3_359_241,
    folder: "debugpy-1.8.23",
    inside: "",
    licence: "MIT",
    about: "Breakpoints, stepping and variables in the debugger.",
};

/// Everything the plugin downloads, for this computer.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn pinned() -> Vec<&'static Pinned> {
    vec![&pins::TY, &pins::RUFF, &DEBUGPY]
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn pinned() -> Vec<&'static Pinned> {
    vec![&DEBUGPY]
}

fn pin(id: &str) -> Option<&'static Pinned> {
    pinned().into_iter().find(|p| p.id == id)
}

/// The program of a server: the downloaded one, else the user's own on the PATH.
pub fn program(env: &Env, id: &str) -> Option<PathBuf> {
    pin(id)
        .and_then(|p| p.path(env))
        .filter(|p| p.is_file())
        .or_else(|| env.find(id))
}

/// The pinned tools a project would use that are not here yet.
pub fn missing(env: &Env) -> Vec<&'static Pinned> {
    pinned()
        .into_iter()
        .filter(|p| !fetch::installed(env, p) && (p.id == "debugpy" || env.find(p.id).is_none()))
        .collect()
}

fn launch(env: &Env, id: &str) -> Option<Launch> {
    let server = program(env, id)?;
    let me = std::env::current_exe().ok()?;
    let choices = interp::choices_file(env);
    let mut l = Launch::new(me, &[HELPER, &server.to_string_lossy(), &choices.to_string_lossy()]);
    l.env
        .push(("PATH".into(), env.path_var().to_string_lossy().into_owned()));
    Some(l)
}

pub fn all() -> Vec<ServerSpec> {
    vec![
        ServerSpec {
            id: "ty",
            name: "ty",
            languages: &["python"],
            launch: |e| launch(e, "ty"),
            options: |_, _| Value::Null,
            missing: "ty is downloaded once: Settings › Languages & Frameworks › Python.",
            ..ServerSpec::default()
        },
        ServerSpec {
            id: "ruff",
            name: "Ruff",
            languages: &["python"],
            launch: |e| launch(e, "ruff"),
            options: |_, _| Value::Null,
            missing: "Ruff is downloaded once: Settings › Languages & Frameworks › Python.",
            ..ServerSpec::default()
        },
    ]
}

/// The helper: `HELPER SERVER CHOICES`, in the project's folder. Starts `SERVER server`
/// with the project's interpreter as `VIRTUAL_ENV` and first on the PATH.
pub fn helper(args: &[String]) -> Option<i32> {
    if args.first().map(String::as_str) != Some(HELPER) {
        return None;
    }
    Some(match run_helper(&args[1..]) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    })
}

/// The variables a server is started with, for the project at `root`.
pub fn server_vars(
    choices: &Path,
    root: &Path,
    path: &std::ffi::OsStr,
    virtual_env: Option<&std::ffi::OsStr>,
) -> Vec<(String, String)> {
    let chosen = interp::choices(choices);
    let found = chosen
        .get(root.to_string_lossy().as_ref())
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .map(|p| {
            interp::venv_of(&p)
                .and_then(|v| interp::from_venv(&v, "Chosen"))
                .unwrap_or(interp::Interpreter {
                    python: p,
                    venv: None,
                    version: String::new(),
                    from: "Chosen",
                })
        })
        .or_else(|| interp::project_venv(root))
        // As runs do: the environment the IDE was started in comes after the project's.
        .or_else(|| virtual_env.and_then(|v| interp::from_venv(Path::new(v), "VIRTUAL_ENV")));
    let mut out = Vec::new();
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(i) = &found {
        if let Some(v) = &i.venv {
            out.push(("VIRTUAL_ENV".to_string(), v.to_string_lossy().into_owned()));
        }
        dirs.extend(i.bin());
    }
    dirs.extend(std::env::split_paths(path));
    out.push((
        "PATH".to_string(),
        std::env::join_paths(dirs)
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    ));
    out
}

fn run_helper(args: &[String]) -> Result<i32, String> {
    let [server, choices] = args else {
        return Err(format!("{HELPER} wants: SERVER CHOICES"));
    };
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let virtual_env = std::env::var_os("VIRTUAL_ENV");
    let mut c = std::process::Command::new(server);
    c.arg("server");
    c.env_remove("VIRTUAL_ENV");
    for (k, v) in server_vars(Path::new(choices), &root, &path, virtual_env.as_deref()) {
        c.env(k, v);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // In this process's place: the IDE talks to the server itself and ends it.
        let e = c.exec();
        Err(format!("{server} did not start: {e}"))
    }
    #[cfg(not(unix))]
    {
        let s = c.status().map_err(|e| format!("{server} did not start: {e}"))?;
        Ok(s.code().unwrap_or(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_gets_the_projects_venv() {
        let root = std::env::temp_dir().join(format!("daedalus-python-servers-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        let venv = root.join(".venv");
        std::fs::create_dir_all(venv.join("bin")).unwrap();
        std::fs::write(venv.join("pyvenv.cfg"), "version_info = 3.12.3\n").unwrap();
        std::fs::write(venv.join("bin/python"), "").unwrap();
        let other = root.join("elsewhere");
        std::fs::create_dir_all(other.join("bin")).unwrap();
        std::fs::write(other.join("pyvenv.cfg"), "version_info = 3.11.0\n").unwrap();
        std::fs::write(other.join("bin/python"), "").unwrap();
        let vars = server_vars(
            &root.join("none.json"),
            &root,
            std::ffi::OsStr::new("/usr/bin"),
            Some(other.as_os_str()),
        );
        assert!(vars.contains(&("VIRTUAL_ENV".into(), venv.to_string_lossy().into_owned())));
        let path = &vars.iter().find(|(k, _)| k == "PATH").unwrap().1;
        assert!(path.starts_with(&venv.join("bin").to_string_lossy().into_owned()));
        // Without a .venv in the project, the VIRTUAL_ENV the IDE was started in.
        std::fs::remove_dir_all(&venv).unwrap();
        let vars = server_vars(
            &root.join("none.json"),
            &root,
            std::ffi::OsStr::new("/usr/bin"),
            Some(other.as_os_str()),
        );
        assert!(vars.contains(&("VIRTUAL_ENV".into(), other.to_string_lossy().into_owned())));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_pins_point_at_their_programs() {
        for p in pinned() {
            assert_eq!(p.sha256.len(), 64, "{}", p.id);
            assert!(p.url.starts_with("https://"), "{}", p.id);
        }
    }
}
