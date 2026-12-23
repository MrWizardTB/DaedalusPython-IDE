//! Tools › Python: make the project's environment and install what it needs, install
//! packages, the Python console, a Terminal with the environment first on the PATH, and
//! Django's manage.py. A project that names its packages but has no environment is
//! offered one, once.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use daedalus_ui::dialogs::{Ask, Settings, Trust};
use daedalus_ui::ext::{Action, Extensions};
use daedalus_ui::ide::{Ide, Tone};
use daedalus_ui::platform::ext::{Launch, RunConfig};
use daedalus_ui::platform::project::Project;
use daedalus_ui::run;

use crate::interp;
use crate::runs::words;

fn has_project(ide: &Ide) -> bool {
    ide.project.is_some()
}

fn django_project(ide: &Ide) -> bool {
    ide.project.as_ref().is_some_and(|p| p.has("manage.py"))
}

/// The project, if it is trusted to run its own code; else asks.
fn trusted(ide: &mut Ide) -> Option<Project> {
    let p = ide.project.clone()?;
    if !ide.trusted {
        ide.dialogs.push(Box::new(Trust));
        return None;
    }
    Some(p)
}

/// A command whose output goes to the Run window.
fn in_run(ide: &mut Ide, title: &str, launch: Result<Launch, String>) {
    match launch {
        Ok(l) => run::start_launch(
            ide,
            RunConfig {
                name: title.into(),
                kind: "python".into(),
                ..RunConfig::default()
            },
            l,
        ),
        Err(e) => ide.note(Tone::Error, &format!("{title} did not start"), &e),
    }
}

/// A program that talks with the user, in its own Terminal tab.
fn in_terminal(ide: &mut Ide, title: &str, launch: Result<Launch, String>) {
    let Some(root) = ide.project.as_ref().map(|p| p.root.clone()) else {
        return;
    };
    match launch {
        Ok(l) => run::generate(ide, title, &l, &root, None),
        Err(e) => ide.note(Tone::Error, &format!("{title} did not start"), &e),
    }
}

/// Single quotes for sh.
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The lines that make `.venv` and install what the project names: `uv sync` for a uv
/// project, else its requirements files.
pub fn env_script(p: &Project, uv: Option<&str>, python: Option<&str>) -> Option<String> {
    let reqs: Vec<&str> = ["requirements.txt", "requirements-dev.txt", "requirements_dev.txt"]
        .into_iter()
        .filter(|f| p.has(f))
        .collect();
    let mut lines = Vec::new();
    match (uv, python) {
        (Some(uv), _) if p.has("pyproject.toml") && (p.has("uv.lock") || reqs.is_empty()) => {
            lines.push(format!("{} sync", quoted(uv)));
        }
        (Some(uv), _) => {
            lines.push(format!("{} venv .venv", quoted(uv)));
            for r in &reqs {
                lines.push(format!("{} pip install --python .venv -r {r}", quoted(uv)));
            }
        }
        (None, Some(py)) => {
            lines.push(format!("{} -m venv .venv", quoted(py)));
            let venv_py = if cfg!(windows) {
                ".venv/Scripts/python"
            } else {
                ".venv/bin/python"
            };
            for r in &reqs {
                lines.push(format!("{venv_py} -m pip install -r {r}"));
            }
        }
        (None, None) => return None,
    }
    Some(lines.join("\n"))
}

pub fn make_env(ide: &mut Ide) {
    let Some(p) = trusted(ide) else { return };
    let uv = ide.env.find("uv").map(|u| u.to_string_lossy().into_owned());
    let python = interp::system(&ide.env).map(|i| i.python.to_string_lossy().into_owned());
    let Some(lines) = env_script(&p, uv.as_deref(), python.as_deref()) else {
        return ide.note(Tone::Error, "The environment was not made", interp::NO_PYTHON);
    };
    let Some(sh) = ide.env.find("sh") else {
        return ide.note(
            Tone::Error,
            "The environment was not made",
            "There is no sh to run the commands.",
        );
    };
    run::run_script(ide, "Make .venv", &sh, &lines, &p.root, None);
}

/// pip of the project's environment, or uv's when it is installed. Never the system's
/// Python: it would change the computer's own packages (and most systems refuse).
fn pip(ide: &Ide, p: &Project, args: &[&str]) -> Result<Launch, String> {
    let i = interp::need(&ide.env, &p.root)?;
    if i.venv.is_none() {
        return Err("The project has no virtual environment. Make one first: Tools › Python › Make .venv.".into());
    }
    if let Some(uv) = ide.env.find("uv") {
        let py = i.python.to_string_lossy().into_owned();
        let mut all = vec!["pip", args[0], "--python", py.as_str()];
        all.extend_from_slice(&args[1..]);
        return Ok(interp::launch(uv, &all, &ide.env, &i));
    }
    let mut all = vec!["-m", "pip"];
    all.extend_from_slice(args);
    Ok(interp::python(&all, &ide.env, &i))
}

fn install(ide: &mut Ide) {
    ide.dialogs.push(Box::new(Ask::new(
        "Install Packages",
        "Packages, as pip takes them",
        "requests rich",
        "Install",
        |ide, what| {
            let Some(p) = trusted(ide) else { return };
            let names = words(what);
            let mut args: Vec<&str> = vec!["install"];
            args.extend(names.iter().map(String::as_str));
            let launch = pip(ide, &p, &args);
            in_run(ide, &format!("pip install {what}"), launch);
        },
    )));
}

fn list_packages(ide: &mut Ide) {
    let Some(p) = trusted(ide) else { return };
    let launch = pip(ide, &p, &["list"]);
    in_run(ide, "pip list", launch);
}

fn console(ide: &mut Ide) {
    let Some(p) = trusted(ide) else { return };
    let launch = interp::need(&ide.env, &p.root).map(|i| {
        if p.has("manage.py") {
            interp::python(&["manage.py", "shell"], &ide.env, &i)
        } else {
            interp::python(&[], &ide.env, &i)
        }
    });
    let title = if p.has("manage.py") {
        "Django shell"
    } else {
        "Python Console"
    };
    in_terminal(ide, title, launch);
}

/// The user's shell with the environment first on the PATH, as `activate` does.
fn terminal(ide: &mut Ide) {
    let Some(p) = ide.project.clone() else { return };
    let Some(i) = interp::resolve(&ide.env, &p.root) else {
        return ide.note(Tone::Error, "No interpreter", interp::NO_PYTHON);
    };
    let shell = std::env::var_os("SHELL")
        .map(PathBuf::from)
        .or_else(|| ide.env.find("bash"))
        .or_else(|| ide.env.find("sh"));
    let launch = shell
        .map(|s| interp::launch(s, &[], &ide.env, &i))
        .ok_or_else(|| "No shell was found.".to_string());
    let name = i.venv.as_ref().and_then(|v| v.file_name()).map_or_else(
        || "Terminal".to_string(),
        |n| format!("Terminal ({})", n.to_string_lossy()),
    );
    in_terminal(ide, &name, launch);
}

fn manage(ide: &mut Ide) {
    ide.dialogs.push(Box::new(Ask::new(
        "manage.py",
        "A command of Django's manage.py",
        "makemigrations",
        "Run",
        |ide, what| {
            let Some(p) = trusted(ide) else { return };
            let launch = interp::need(&ide.env, &p.root).map(|i| {
                let mut args = vec!["manage.py".to_string()];
                args.extend(words(what));
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                interp::python(&refs, &ide.env, &i)
            });
            in_run(ide, &format!("manage.py {what}"), launch);
        },
    )));
}

#[derive(Default)]
struct Offered(HashSet<PathBuf>);

/// A project that names its packages but has no environment is offered one, once.
fn offer(ide: &mut Ide) {
    let Some(p) = ide.project.clone() else { return };
    if !ide.part::<Offered>().0.insert(p.root.clone()) {
        return;
    }
    let names_packages = p.has("requirements.txt") || p.has("pyproject.toml") || p.has("Pipfile");
    if !names_packages || interp::project_venv(&p.root).is_some() {
        return;
    }
    let make: Rc<dyn Fn(&mut Ide)> = Rc::new(make_env);
    ide.note_with(
        Tone::Info,
        "Make a virtual environment?",
        "This project names the packages it needs but has no .venv. Make one and install them, so runs, tests and completion use them.",
        vec![("Make .venv".into(), make)],
    );
}

pub fn register(x: &mut Extensions) {
    x.actions.extend([
        Action::new(
            "python-make-env",
            "Make .venv and Install",
            "Tools/Python",
            "",
            make_env,
        )
        .when(has_project),
        Action::new("python-install", "Install Packages…", "Tools/Python", "", install).when(has_project),
        Action::new(
            "python-list",
            "Show Installed Packages",
            "Tools/Python",
            "",
            list_packages,
        )
        .when(has_project),
        Action::new("python-console", "Python Console", "Tools/Python", "", console).when(has_project),
        Action::new(
            "python-terminal",
            "Terminal with the Environment",
            "Tools/Python",
            "",
            terminal,
        )
        .when(has_project),
        Action::new(
            "python-interpreter",
            "Choose Interpreter…",
            "Tools/Python",
            "",
            |ide| {
                ide.dialogs.push(Box::new(Settings::page("Python")));
            },
        )
        .when(has_project),
        Action::new("django-manage", "manage.py Command…", "Tools/Django", "", manage).when(django_project),
        Action::new("django-migrate", "Run Migrations", "Tools/Django", "", |ide| {
            let Some(p) = trusted(ide) else { return };
            let launch =
                interp::need(&ide.env, &p.root).map(|i| interp::python(&["manage.py", "migrate"], &ide.env, &i));
            in_run(ide, "manage.py migrate", launch);
        })
        .when(django_project),
    ]);
    x.ticks.push(offer);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(files: &[&str]) -> (PathBuf, Project) {
        let d = std::env::temp_dir().join(format!(
            "daedalus-python-actions-{}-{}",
            files.len(),
            std::process::id()
        ));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        for f in files {
            std::fs::write(d.join(f), "").unwrap();
        }
        let p = Project::open(&d).unwrap();
        (d, p)
    }

    #[test]
    fn the_environment_is_made_the_projects_way() {
        let (d, p) = project(&["pyproject.toml", "uv.lock"]);
        assert_eq!(env_script(&p, Some("/u/uv"), None).unwrap(), "'/u/uv' sync");
        std::fs::remove_dir_all(&d).ok();
        let (d, p) = project(&["requirements.txt", "pyproject.toml", "requirements-dev.txt"]);
        assert_eq!(
            env_script(&p, Some("/u/uv"), Some("/usr/bin/python3")).unwrap(),
            "'/u/uv' venv .venv\n'/u/uv' pip install --python .venv -r requirements.txt\n'/u/uv' pip install --python .venv -r requirements-dev.txt"
        );
        assert_eq!(
            env_script(&p, None, Some("/usr/bin/python3")).unwrap(),
            "'/usr/bin/python3' -m venv .venv\n.venv/bin/python -m pip install -r requirements.txt\n.venv/bin/python -m pip install -r requirements-dev.txt"
        );
        assert_eq!(env_script(&p, None, None), None);
        std::fs::remove_dir_all(&d).ok();
    }
}
