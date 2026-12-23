//! What can be run in a Python project: a script, a module, pytest and unittest, and
//! the servers of Django, Flask and FastAPI. All run with the project's interpreter
//! (see `interp`), and all can be debugged with debugpy.

use std::path::Path;
use std::sync::Arc;

use daedalus_ui::platform::env::Env;
use daedalus_ui::platform::ext::{DebugLaunch, Launch, RunConfig, RunType, TestMark, TestPick, TestReport};
use daedalus_ui::platform::project::Project;

use crate::interp::{self, Interpreter};
use crate::testing::{self, Tool};
use crate::{dap, servers};

pub fn all() -> [Arc<dyn RunType>; 7] {
    // Tests before scripts: a test file is run as a test.
    [
        Arc::new(Pytest),
        Arc::new(Unittest),
        Arc::new(Django),
        Arc::new(Flask),
        Arc::new(FastApi),
        Arc::new(Module),
        Arc::new(Script),
    ]
}

/// One argument as `words` reads it back: quoted when it has spaces. `None` when it has
/// both kinds of quote, which `words` cannot hold.
pub fn quote_word(s: &str) -> Option<String> {
    if !s.contains(char::is_whitespace) && !s.contains(['"', '\'']) && !s.is_empty() {
        Some(s.to_string())
    } else if !s.contains('"') {
        Some(format!("\"{s}\""))
    } else if !s.contains('\'') {
        Some(format!("'{s}'"))
    } else {
        None
    }
}

/// Arguments as a shell would split them, with quotes but no escapes.
pub fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut quote = None;
    let mut open = false;
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                if !open {
                    out.push(String::new());
                    open = true;
                }
            }
            (None, c) if c.is_whitespace() => open = false,
            (_, c) => {
                if !open {
                    out.push(String::new());
                    open = true;
                }
                if let Some(w) = out.last_mut() {
                    w.push(c);
                }
            }
        }
    }
    out
}

fn relative(p: &Project, file: &Path) -> String {
    p.relative(file).to_string_lossy().replace('\\', "/")
}

/// What a run gives Python: its arguments after the interpreter, and variables.
struct Plan {
    args: Vec<String>,
    env: Vec<(String, String)>,
}

impl Plan {
    fn new(args: &[&str]) -> Self {
        Self {
            args: args.iter().map(|a| (*a).to_string()).collect(),
            env: Vec::new(),
        }
    }
}

/// Adds folders to the run's PYTHONPATH, before the user's own.
fn python_path(plan: &mut Plan, dirs: &[&Path]) {
    let mut all: Vec<std::path::PathBuf> = dirs.iter().map(|d| d.to_path_buf()).collect();
    if let Some(own) = std::env::var_os("PYTHONPATH") {
        all.extend(std::env::split_paths(&own));
    }
    let joined = std::env::join_paths(all).unwrap_or_default();
    plan.env.retain(|(k, _)| k != "PYTHONPATH");
    plan.env
        .push(("PYTHONPATH".into(), joined.to_string_lossy().into_owned()));
}

/// The run itself: the interpreter with the plan's arguments, then the configuration's.
fn launch_of(plan: Plan, c: &RunConfig, i: &Interpreter, env: &Env) -> Launch {
    let args: Vec<&str> = plan.args.iter().map(String::as_str).collect();
    let mut l = interp::python(&args, env, i);
    l.args.extend(words(&c.args));
    l.env.extend(plan.env);
    l
}

/// The same under debugpy: it listens on a free port of this computer and waits for the
/// IDE before the program starts. debugpy is put on the PYTHONPATH from the IDE's data
/// folder, never installed in the project.
fn debug_of(mut plan: Plan, c: &RunConfig, p: &Project, i: &Interpreter, env: &Env) -> Result<DebugLaunch, String> {
    let debugpy = servers::DEBUGPY
        .path(env)
        .ok_or("debugpy is downloaded once: Settings › Languages & Frameworks › Python.")?;
    let port = dap::free_port()?;
    let mut args: Vec<String> = vec![
        // Python 3.12's frozen modules hide some lines from debuggers; older Pythons
        // keep unknown -X options to themselves.
        "-Xfrozen_modules=off".into(),
        "-m".into(),
        "debugpy".into(),
        "--listen".into(),
        format!("127.0.0.1:{port}"),
        "--wait-for-client".into(),
    ];
    args.append(&mut plan.args);
    plan.args = args;
    let mut dirs: Vec<std::path::PathBuf> = vec![debugpy];
    if let Some((_, v)) = plan.env.iter().find(|(k, _)| k == "PYTHONPATH") {
        dirs.extend(std::env::split_paths(v));
    }
    let refs: Vec<&Path> = dirs.iter().map(|d| d.as_path()).collect();
    plan.env.retain(|(k, _)| k != "PYTHONPATH");
    python_path(&mut plan, &refs);
    Ok(DebugLaunch {
        launch: launch_of(plan, c, i, env),
        debugger: Arc::new(dap::Debugpy {
            port,
            root: p.root.clone(),
        }),
    })
}

/// The arguments of each kind of run, in one place for running and debugging.
trait Python: Send + Sync {
    fn plan(&self, c: &RunConfig, p: &Project, env: &Env, i: &Interpreter, debug: bool) -> Result<Plan, String>;
}

fn run_it(t: &dyn Python, c: &RunConfig, p: &Project, env: &Env) -> Result<Launch, String> {
    let i = interp::need(env, &p.root)?;
    let plan = t.plan(c, p, env, &i, false)?;
    Ok(launch_of(plan, c, &i, env))
}

fn debug_it(t: &dyn Python, c: &RunConfig, p: &Project, env: &Env) -> Option<Result<DebugLaunch, String>> {
    Some((|| {
        let i = interp::need(env, &p.root)?;
        let plan = t.plan(c, p, env, &i, true)?;
        debug_of(plan, c, p, &i, env)
    })())
}

/// Says what to install when the environment lacks a package the run needs.
fn needs(i: &Interpreter, module: &str, package: &str) -> Result<(), String> {
    if i.venv.is_some() && !interp::has_module(i, module) {
        return Err(format!(
            "{package} is not installed in {}. Install it with: pip install {package} (Tools › Python › Install Packages).",
            i.venv.as_ref().map(|v| v.display().to_string()).unwrap_or_default()
        ));
    }
    Ok(())
}

macro_rules! runs_python {
    ($t:ty) => {
        fn launch(&self, c: &RunConfig, p: &Project, env: &Env) -> Result<Launch, String> {
            run_it(self, c, p, env)
        }
        fn debugs(&self) -> bool {
            true
        }
        fn debug(&self, c: &RunConfig, p: &Project, env: &Env) -> Option<Result<DebugLaunch, String>> {
            debug_it(self, c, p, env)
        }
    };
}

/// A Python file.
struct Script;

impl Python for Script {
    fn plan(&self, c: &RunConfig, p: &Project, _: &Env, _: &Interpreter, _: bool) -> Result<Plan, String> {
        let file = c.target.trim();
        if file.is_empty() {
            return Err("Say which Python file to run.".into());
        }
        if c.dir.is_empty() && !p.has(file) {
            return Err(format!("There is no file {file} in the project."));
        }
        Ok(Plan::new(&[file]))
    }
}

impl RunType for Script {
    fn id(&self) -> &'static str {
        "python"
    }
    fn name(&self) -> &'static str {
        "Python"
    }
    fn icon(&self) -> &'static str {
        "python"
    }
    fn target_label(&self) -> &'static str {
        "Python file, from the project folder"
    }
    fn for_file(&self, p: &Project, file: &Path) -> Option<RunConfig> {
        let ext = file.extension()?.to_str()?;
        if !matches!(ext, "py" | "pyw") {
            return None;
        }
        Some(RunConfig {
            name: file.file_name()?.to_string_lossy().into_owned(),
            kind: "python".into(),
            target: relative(p, file),
            ..RunConfig::default()
        })
    }
    runs_python!(Script);
}

/// A module, as `python -m`.
struct Module;

impl Python for Module {
    fn plan(&self, c: &RunConfig, _: &Project, _: &Env, _: &Interpreter, _: bool) -> Result<Plan, String> {
        let m = c.target.trim();
        if m.is_empty() {
            return Err("Say which module to run, such as shop.cli or http.server.".into());
        }
        Ok(Plan::new(&["-m", m]))
    }
}

impl RunType for Module {
    fn id(&self) -> &'static str {
        "python-module"
    }
    fn name(&self) -> &'static str {
        "Python module"
    }
    fn icon(&self) -> &'static str {
        "python"
    }
    fn target_label(&self) -> &'static str {
        "Module, such as shop.cli"
    }
    fn detect(&self, p: &Project) -> Vec<RunConfig> {
        // Packages that can be run: a folder with __main__.py, at the top or in src.
        let mut out = Vec::new();
        for base in ["", "src"] {
            let Ok(rd) = std::fs::read_dir(p.root.join(base)) else {
                continue;
            };
            let mut found: Vec<String> = rd
                .flatten()
                .filter(|e| e.path().join("__main__.py").is_file())
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .filter(|n| !n.starts_with('.') && n != "venv")
                .collect();
            found.sort();
            out.extend(found.into_iter().map(|m| RunConfig {
                name: format!("python -m {m}"),
                kind: "python-module".into(),
                target: m,
                dir: base.into(),
                ..RunConfig::default()
            }));
        }
        out
    }
    runs_python!(Module);
}

fn test_config(kind: &str, p: &Project, file: &Path) -> Option<RunConfig> {
    let rel = relative(p, file);
    if !testing::is_test_file(&rel) {
        return None;
    }
    Some(RunConfig {
        name: file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        kind: kind.into(),
        target: quote_word(&rel)?,
        ..RunConfig::default()
    })
}

/// pytest when the project names it or its own environment has it, else unittest.
fn tool_of(p: &Project) -> Tool {
    let has = interp::project_venv(&p.root).is_some_and(|i| interp::has_module(&i, "pytest"));
    testing::tool_for(p, has)
}

fn has_tests(p: &Project) -> bool {
    p.has("tests") || p.has("test") || p.has("manage.py")
}

/// pytest: a test file, a test of one, or all of them.
struct Pytest;

impl Python for Pytest {
    fn plan(&self, c: &RunConfig, _: &Project, env: &Env, i: &Interpreter, _: bool) -> Result<Plan, String> {
        needs(i, "pytest", "pytest")?;
        let helpers = testing::helpers(env)?;
        let report = testing::fresh_report(env, c)?;
        let mut plan = Plan::new(&["-m", "pytest", "-p", "daedalus_pytest"]);
        plan.args.extend(words(c.target.trim()));
        python_path(&mut plan, &[&helpers]);
        plan.env
            .push((testing::REPORT_VAR.into(), report.to_string_lossy().into_owned()));
        Ok(plan)
    }
}

impl RunType for Pytest {
    fn id(&self) -> &'static str {
        "pytest"
    }
    fn name(&self) -> &'static str {
        "pytest"
    }
    fn icon(&self) -> &'static str {
        "test"
    }
    fn target_label(&self) -> &'static str {
        "Test files, folders or node ids; empty runs them all"
    }
    fn detect(&self, p: &Project) -> Vec<RunConfig> {
        if !(has_tests(p) && testing::uses_pytest(p)) {
            return Vec::new();
        }
        vec![RunConfig {
            name: "All tests".into(),
            kind: "pytest".into(),
            ..RunConfig::default()
        }]
    }
    fn for_file(&self, p: &Project, file: &Path) -> Option<RunConfig> {
        // The project's own tool: without pytest, unittest runs the file.
        (tool_of(p) == Tool::Pytest)
            .then(|| test_config("pytest", p, file))
            .flatten()
    }
    runs_python!(Pytest);
    fn tests(&self, _c: &RunConfig, _p: &Project) -> bool {
        true
    }
    fn report(&self, c: &RunConfig, p: &Project, env: &Env) -> Option<Result<TestReport, String>> {
        testing::read(&testing::report_file(env, c), &p.root)
    }
    fn tests_in(&self, p: &Project, file: &Path, text: &str) -> Vec<TestMark> {
        if testing::is_test_file(&relative(p, file)) {
            testing::marks(text)
        } else {
            Vec::new()
        }
    }
    fn only(&self, c: &RunConfig, p: &Project, tests: &[TestPick]) -> Option<RunConfig> {
        testing::only(c, &p.root, Tool::Pytest, tests)
    }
}

/// unittest, which comes with Python: a test file, a test, or all of them found. In a
/// Django project, through `manage.py test` (its settings and test database) with a
/// runner of ours.
struct Unittest;

impl Python for Unittest {
    fn plan(&self, c: &RunConfig, p: &Project, env: &Env, i: &Interpreter, _: bool) -> Result<Plan, String> {
        let helpers = testing::helpers(env)?;
        let report = testing::fresh_report(env, c)?;
        let mut plan = if p.has("manage.py") {
            needs(i, "django", "Django")?;
            Plan::new(&["manage.py", "test", "--testrunner", "daedalus_unittest.DjangoRunner"])
        } else {
            Plan::new(&["-m", "daedalus_unittest"])
        };
        // Files become the dotted names unittest takes.
        for t in words(c.target.trim()) {
            if t.ends_with(".py") {
                plan.args.push(testing::module_of(&t));
            } else {
                plan.args.push(t);
            }
        }
        python_path(&mut plan, &[&helpers, &p.root]);
        plan.env
            .push((testing::REPORT_VAR.into(), report.to_string_lossy().into_owned()));
        Ok(plan)
    }
}

impl RunType for Unittest {
    fn id(&self) -> &'static str {
        "unittest"
    }
    fn name(&self) -> &'static str {
        "unittest"
    }
    fn icon(&self) -> &'static str {
        "test"
    }
    fn target_label(&self) -> &'static str {
        "Test files or dotted names; empty finds them all"
    }
    fn detect(&self, p: &Project) -> Vec<RunConfig> {
        if !has_tests(p) || testing::uses_pytest(p) {
            return Vec::new();
        }
        vec![RunConfig {
            name: "All tests".into(),
            kind: "unittest".into(),
            ..RunConfig::default()
        }]
    }
    fn for_file(&self, p: &Project, file: &Path) -> Option<RunConfig> {
        (tool_of(p) == Tool::Unittest)
            .then(|| test_config("unittest", p, file))
            .flatten()
    }
    runs_python!(Unittest);
    fn tests(&self, _c: &RunConfig, _p: &Project) -> bool {
        true
    }
    fn report(&self, c: &RunConfig, p: &Project, env: &Env) -> Option<Result<TestReport, String>> {
        testing::read(&testing::report_file(env, c), &p.root)
    }
    fn tests_in(&self, p: &Project, file: &Path, text: &str) -> Vec<TestMark> {
        if testing::is_test_file(&relative(p, file)) {
            testing::marks(text)
        } else {
            Vec::new()
        }
    }
    fn only(&self, c: &RunConfig, p: &Project, tests: &[TestPick]) -> Option<RunConfig> {
        testing::only(c, &p.root, Tool::Unittest, tests)
    }
}

/// A command of Django's manage.py: the server first.
struct Django;

impl Python for Django {
    fn plan(&self, c: &RunConfig, p: &Project, _: &Env, i: &Interpreter, debug: bool) -> Result<Plan, String> {
        if !p.has("manage.py") {
            return Err("This project has no manage.py.".into());
        }
        needs(i, "django", "Django")?;
        let command = c.target.trim();
        let command = if command.is_empty() { "runserver" } else { command };
        let mut plan = Plan::new(&["manage.py"]);
        plan.args.extend(words(command));
        // Django's reloader runs the program again in a child, which the debugger would
        // not see.
        if debug && command.starts_with("runserver") {
            plan.args.push("--noreload".into());
        }
        Ok(plan)
    }
}

impl RunType for Django {
    fn id(&self) -> &'static str {
        "django"
    }
    fn name(&self) -> &'static str {
        "Django"
    }
    fn icon(&self) -> &'static str {
        "python"
    }
    fn target_label(&self) -> &'static str {
        "Command of manage.py, such as runserver or migrate"
    }
    fn detect(&self, p: &Project) -> Vec<RunConfig> {
        if !p.read("manage.py").is_some_and(|t| t.contains("django")) {
            return Vec::new();
        }
        vec![RunConfig {
            name: "Django server".into(),
            kind: "django".into(),
            target: "runserver".into(),
            ..RunConfig::default()
        }]
    }
    runs_python!(Django);
}

/// The file of a Flask or FastAPI app at the top of the project, by what it imports.
fn app_file(p: &Project, word: &str) -> Option<String> {
    [
        "app.py",
        "main.py",
        "wsgi.py",
        "asgi.py",
        "server.py",
        "app/main.py",
        "src/main.py",
    ]
    .iter()
    .find(|f| p.read(f).is_some_and(|t| t.contains(word)))
    .map(|f| (*f).to_string())
}

/// The name of the app object in a file: `app = Flask(__name__)` → `app`.
fn app_name(text: &str, maker: &str) -> String {
    text.lines()
        .filter_map(|l| {
            let (left, right) = l.split_once('=')?;
            let name = left.trim().split(':').next()?.trim();
            (right.trim_start().starts_with(maker) && name.chars().all(|c| c.is_alphanumeric() || c == '_'))
                .then(|| name.to_string())
        })
        .next()
        .unwrap_or_else(|| "app".into())
}

/// `app/main.py` → `app.main`.
fn dotted(file: &str) -> String {
    file.trim_end_matches(".py").replace('/', ".")
}

/// A Flask app, by `flask run`.
struct Flask;

impl Python for Flask {
    fn plan(&self, c: &RunConfig, p: &Project, _: &Env, i: &Interpreter, debug: bool) -> Result<Plan, String> {
        needs(i, "flask", "Flask")?;
        let file = c.target.trim();
        let file = if file.is_empty() { "app.py" } else { file };
        let name = app_name(&p.read(file).unwrap_or_default(), "Flask(");
        let app = format!("{}:{name}", dotted(file));
        let mut plan = Plan::new(&["-m", "flask", "--app", &app, "run"]);
        if debug {
            plan.args.push("--no-reload".into());
        } else {
            plan.args.push("--debug".into());
        }
        Ok(plan)
    }
}

impl RunType for Flask {
    fn id(&self) -> &'static str {
        "flask"
    }
    fn name(&self) -> &'static str {
        "Flask"
    }
    fn icon(&self) -> &'static str {
        "python"
    }
    fn target_label(&self) -> &'static str {
        "The app's file, such as app.py"
    }
    fn detect(&self, p: &Project) -> Vec<RunConfig> {
        app_file(p, "Flask(")
            .into_iter()
            .map(|f| RunConfig {
                name: "Flask server".into(),
                kind: "flask".into(),
                target: f,
                ..RunConfig::default()
            })
            .collect()
    }
    runs_python!(Flask);
}

/// A FastAPI app, by uvicorn.
struct FastApi;

impl Python for FastApi {
    fn plan(&self, c: &RunConfig, p: &Project, _: &Env, i: &Interpreter, debug: bool) -> Result<Plan, String> {
        needs(i, "uvicorn", "uvicorn")?;
        let file = c.target.trim();
        let file = if file.is_empty() { "main.py" } else { file };
        let name = app_name(&p.read(file).unwrap_or_default(), "FastAPI(");
        let app = format!("{}:{name}", dotted(file));
        let mut plan = Plan::new(&["-m", "uvicorn", &app]);
        if !debug {
            plan.args.push("--reload".into());
        }
        Ok(plan)
    }
}

impl RunType for FastApi {
    fn id(&self) -> &'static str {
        "fastapi"
    }
    fn name(&self) -> &'static str {
        "FastAPI"
    }
    fn icon(&self) -> &'static str {
        "python"
    }
    fn target_label(&self) -> &'static str {
        "The app's file, such as main.py"
    }
    fn detect(&self, p: &Project) -> Vec<RunConfig> {
        app_file(p, "FastAPI(")
            .into_iter()
            .map(|f| RunConfig {
                name: "FastAPI server".into(),
                kind: "fastapi".into(),
                target: f,
                ..RunConfig::default()
            })
            .collect()
    }
    runs_python!(FastApi);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_split_like_a_shell() {
        assert_eq!(
            words("-k 'cart and not slow' -x"),
            vec!["-k", "cart and not slow", "-x"]
        );
        assert_eq!(words(""), Vec::<String>::new());
        for w in [
            "tests/test_x.py::test_a[hello world]",
            "my tests/test_x.py",
            "t[\"a b\"]",
            "plain",
        ] {
            let q = quote_word(w).unwrap();
            assert_eq!(words(&q), vec![w.to_string()], "{q}");
        }
        assert_eq!(quote_word("a \"b\" 'c'"), None);
    }

    #[test]
    fn apps_are_found_by_their_name() {
        assert_eq!(
            app_name("from flask import Flask\n\nserver = Flask(__name__)\n", "Flask("),
            "server"
        );
        assert_eq!(app_name("api: FastAPI = FastAPI()\n", "FastAPI("), "api");
        assert_eq!(app_name("nothing here\n", "Flask("), "app");
        assert_eq!(dotted("app/main.py"), "app.main");
    }
}
