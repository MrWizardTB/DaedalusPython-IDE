//! pytest and unittest: the results of a run, the marks beside tests, and runs of only
//! some of them. Each writes JSON through a small Python file of ours
//! (`python/daedalus_pytest.py`, a pytest plugin; `python/daedalus_unittest.py`, a
//! runner), put on the run's PYTHONPATH: nothing is installed in the project.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use daedalus_ui::platform::env::Env;
use daedalus_ui::platform::ext::{Outcome, RunConfig, TestCase, TestMark, TestPick, TestReport};
use daedalus_ui::platform::project::Project;
use serde::Deserialize;

const PYTEST_PLUGIN: &str = include_str!("../python/daedalus_pytest.py");
const UNITTEST_RUNNER: &str = include_str!("../python/daedalus_unittest.py");

/// The variable that tells our Python files where to write.
pub const REPORT_VAR: &str = "DAEDALUS_TEST_REPORT";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pytest,
    Unittest,
}

/// Is this a test file, by its name? `test_*.py` and `*_test.py`, as pytest and
/// unittest's discovery find them.
pub fn is_test_file(file: &str) -> bool {
    let Some(name) = Path::new(file).file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    name.ends_with(".py") && (name.starts_with("test_") || name.ends_with("_test.py") || name == "tests.py")
}

/// Does the project use pytest? Its settings, or its name in what the project installs.
pub fn uses_pytest(p: &Project) -> bool {
    if p.has("pytest.ini") || p.has("conftest.py") || p.has("tests/conftest.py") {
        return true;
    }
    let mentions = |f: &str, what: &str| p.read(f).is_some_and(|t| t.contains(what));
    mentions("pyproject.toml", "[tool.pytest")
        || mentions("pyproject.toml", "pytest")
        || mentions("setup.cfg", "[tool:pytest]")
        || mentions("tox.ini", "[pytest]")
        || [
            "requirements.txt",
            "requirements-dev.txt",
            "requirements_dev.txt",
            "dev-requirements.txt",
        ]
        .iter()
        .any(|f| mentions(f, "pytest"))
}

/// The tool for a project: pytest when the project uses it or has it installed, else
/// unittest, which comes with Python.
pub fn tool_for(p: &Project, has_pytest: bool) -> Tool {
    if has_pytest || uses_pytest(p) {
        Tool::Pytest
    } else {
        Tool::Unittest
    }
}

/// `<cache>/python`, with our Python files written in it (again when they changed).
pub fn helpers(env: &Env) -> Result<PathBuf, String> {
    let dir = env.cache.join("python");
    for (rel, text) in [
        ("daedalus_pytest.py", PYTEST_PLUGIN),
        ("daedalus_unittest.py", UNITTEST_RUNNER),
    ] {
        let path = dir.join(rel);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text) {
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(dir)
}

/// Where a run of this configuration writes its results; one file per window and
/// configuration.
pub fn report_file(env: &Env, c: &RunConfig) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&c.kind, &c.target, &c.args, &c.dir).hash(&mut h);
    env.cache
        .join("tests")
        .join(format!("python-{}-{:016x}.json", std::process::id(), h.finish()))
}

/// The report file, empty of an earlier run, and its folder made.
pub fn fresh_report(env: &Env, c: &RunConfig) -> Result<PathBuf, String> {
    let report = report_file(env, c);
    if let Some(dir) = report.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::remove_file(&report).ok();
    Ok(report)
}

#[derive(Deserialize)]
struct Report {
    #[serde(default)]
    examples: Vec<Example>,
    #[serde(default)]
    errors: Vec<String>,
}

#[derive(Deserialize)]
struct Example {
    #[serde(default)]
    file: String,
    line: Option<usize>,
    #[serde(default)]
    groups: Vec<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: String,
    millis: Option<f64>,
    #[serde(default)]
    message: String,
    #[serde(default)]
    backtrace: Vec<String>,
}

fn whole(root: &Path, file: &str) -> PathBuf {
    let p = Path::new(file);
    if p.is_absolute() { p.to_path_buf() } else { root.join(p) }
}

/// Folders of code that is not the project's own.
fn foreign(path: &Path) -> bool {
    path.components().any(|c| {
        matches!(
            c.as_os_str().to_str(),
            Some(".venv" | "venv" | "env" | "site-packages" | "dist-packages" | ".tox" | ".nox")
        )
    })
}

/// The innermost line of a backtrace in the project's own code.
fn failed_at(root: &Path, backtrace: &[String]) -> Option<(PathBuf, usize)> {
    backtrace.iter().find_map(|l| {
        let mut parts = l.rsplitn(3, ':');
        let (_, line, file) = (parts.next()?, parts.next()?.parse::<usize>().ok()?, parts.next()?);
        let path = whole(root, file);
        (path.starts_with(root) && !foreign(path.strip_prefix(root).ok()?) && line > 0).then(|| (path, line - 1))
    })
}

fn tidy(root: &Path, message: &str) -> String {
    let mut prefix = root.to_string_lossy().into_owned();
    prefix.push('/');
    message.replace(&prefix, "").trim_end().to_string()
}

/// The results a run wrote: `None` when it wrote none (it did not start, or stopped).
pub fn read(path: &Path, root: &Path) -> Option<Result<TestReport, String>> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(parse(&text, root))
}

pub fn parse(text: &str, root: &Path) -> Result<TestReport, String> {
    let r: Report = serde_json::from_str(text).map_err(|e| format!("The test results could not be read: {e}"))?;
    let cases = r
        .examples
        .into_iter()
        .map(|e| {
            let outcome = match e.status.as_str() {
                "passed" => Outcome::Passed,
                "skipped" => Outcome::Skipped,
                _ => Outcome::Failed,
            };
            let failed = (outcome == Outcome::Failed)
                .then(|| failed_at(root, &e.backtrace))
                .flatten();
            TestCase {
                file: whole(root, &e.file),
                groups: e.groups,
                name: e.name,
                project: String::new(),
                line: e.line.and_then(|l| l.checked_sub(1)),
                outcome,
                millis: e.millis,
                message: tidy(root, &e.message),
                failed_at: failed,
            }
        })
        .collect();
    let errors = r.errors.into_iter().map(|m| (None, tidy(root, &m))).collect();
    Ok(TestReport { cases, errors })
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The name after `def ` or `async def `, `class `.
fn defined(t: &str, word: &str) -> Option<String> {
    let rest = t.strip_prefix("async ").unwrap_or(t).strip_prefix(word)?;
    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    (!name.is_empty()).then_some(name)
}

/// The tests and classes of tests a file holds, for the marks beside them. Tests with
/// `@pytest.mark.parametrize` are named at run time (`test_x[1-2]`): `filled`.
pub fn marks(text: &str) -> Vec<TestMark> {
    let mut out = Vec::new();
    // Open blocks: their indent, name, and whether they are classes.
    let mut open: Vec<(usize, String, bool)> = Vec::new();
    let mut decorators: Vec<String> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let ind = indent(line);
        while open.last().is_some_and(|(i, _, _)| *i >= ind) {
            open.pop();
        }
        if t.starts_with('@') {
            decorators.push(t.to_string());
            continue;
        }
        // Only what is at the top or in classes counts: not what is inside a function.
        let in_classes = open.iter().all(|o| o.2);
        let groups: Vec<String> = open.iter().map(|o| o.1.clone()).collect();
        if let Some(name) = defined(t, "class ") {
            let testy =
                name.starts_with("Test") || name.ends_with("Test") || name.ends_with("Tests") || t.contains("TestCase");
            if testy && in_classes {
                out.push(TestMark {
                    line: n,
                    groups,
                    name: name.clone(),
                    group: true,
                    filled: false,
                });
            }
            open.push((ind, name, true));
        } else if let Some(name) = defined(t, "def ") {
            if name.starts_with("test") && in_classes {
                out.push(TestMark {
                    line: n,
                    groups,
                    name: name.clone(),
                    group: false,
                    filled: decorators.iter().any(|d| d.contains("parametrize")),
                });
            }
            open.push((ind, name, false));
        }
        decorators.clear();
    }
    out
}

fn rel(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}

/// The dotted name unittest knows a file by: `tests/test_cart.py` → `tests.test_cart`.
pub fn module_of(rel: &str) -> String {
    rel.trim_end_matches(".py").replace('/', ".")
}

/// A configuration that runs only these tests: pytest's node ids
/// (`tests/test_cart.py::TestCart::test_x`), or unittest's dotted names.
pub fn only(c: &RunConfig, root: &Path, tool: Tool, tests: &[TestPick]) -> Option<RunConfig> {
    let first = tests.first()?;
    let mut ids: Vec<String> = tests
        .iter()
        .map(|t| {
            let file = rel(root, &t.file);
            let mut parts: Vec<String> = t.groups.clone();
            parts.push(t.name.clone());
            match tool {
                Tool::Pytest => {
                    let mut id = file;
                    for p in &parts {
                        id.push_str("::");
                        id.push_str(p);
                    }
                    id
                }
                Tool::Unittest => {
                    let mut id = module_of(&file);
                    for p in &parts {
                        id.push('.');
                        id.push_str(p);
                    }
                    id
                }
            }
        })
        .collect();
    ids.dedup();
    // An id with spaces is quoted; one that cannot be runs its whole test, without the
    // parameters in brackets.
    let quoted: Vec<String> = ids
        .iter()
        .map(|id| {
            crate::runs::quote_word(id).unwrap_or_else(|| {
                let bare = id.split('[').next().unwrap_or(id);
                crate::runs::quote_word(bare).unwrap_or_else(|| bare.replace(['"', '\''], ""))
            })
        })
        .collect();
    let mut out = c.clone();
    out.found = false;
    out.target = quoted.join(" ");
    let file = rel(root, &first.file);
    let short = file.rsplit('/').next().unwrap_or(&file).to_string();
    out.name = if tests.len() == 1 {
        format!("{short} ({})", first.name)
    } else {
        format!("{short} ({})", tests.len())
    };
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_files_by_name() {
        assert!(is_test_file("tests/test_cart.py"));
        assert!(is_test_file("cart_test.py"));
        assert!(is_test_file("shop/tests.py"));
        assert!(!is_test_file("shop/cart.py"));
        assert!(!is_test_file("tests/test_data.json"));
    }

    #[test]
    fn marks_of_functions_classes_and_parametrized_tests() {
        let text = "import pytest\n\n\ndef test_empty():\n    def helper():\n        pass\n    assert helper() is None\n\n\n@pytest.mark.parametrize(\"n\", [1, 2])\ndef test_counts(n):\n    pass\n\n\nclass TestCart:\n    def test_items(self):\n        pass\n\n    def setup_method(self):\n        pass\n\n\nclass CartTest(unittest.TestCase):\n    async def test_async(self):\n        pass\n\n\ndef helper_test():\n    pass\n";
        let m = marks(text);
        let found: Vec<(usize, Vec<String>, &str, bool, bool)> = m
            .iter()
            .map(|t| (t.line, t.groups.clone(), t.name.as_str(), t.group, t.filled))
            .collect();
        assert_eq!(
            found,
            vec![
                (3, vec![], "test_empty", false, false),
                (10, vec![], "test_counts", false, true),
                (14, vec![], "TestCart", true, false),
                (15, vec!["TestCart".to_string()], "test_items", false, false),
                (22, vec![], "CartTest", true, false),
                (23, vec!["CartTest".to_string()], "test_async", false, false),
            ]
        );
    }

    #[test]
    fn only_some_tests() {
        let root = Path::new("/p");
        let c = RunConfig {
            name: "All tests".into(),
            kind: "pytest".into(),
            ..RunConfig::default()
        };
        let pick = |groups: &[&str], name: &str, group: bool| TestPick {
            file: root.join("tests/test_cart.py"),
            groups: groups.iter().map(|g| g.to_string()).collect(),
            name: name.into(),
            line: Some(3),
            group,
        };
        let one = only(&c, root, Tool::Pytest, &[pick(&["TestCart"], "test_items", false)]).unwrap();
        assert_eq!(one.target, "tests/test_cart.py::TestCart::test_items");
        assert_eq!(one.name, "test_cart.py (test_items)");
        let class = only(&c, root, Tool::Unittest, &[pick(&[], "CartTest", true)]).unwrap();
        assert_eq!(class.target, "tests.test_cart.CartTest");
    }

    #[test]
    fn results_are_read_with_the_failing_line() {
        let root = Path::new("/p");
        let text = r#"{"examples": [
            {"file": "/p/tests/test_cart.py", "line": 11, "groups": [], "name": "test_counts[3-9.5]", "status": "failed",
             "millis": 1.5, "message": "AssertionError: assert 9.0 == 9.5",
             "backtrace": ["/p/.venv/lib/python3.12/site-packages/x.py:3:in f", "tests/test_cart.py:14:in test", "/p/shop/cart.py:20:in total"]},
            {"file": "tests/test_cart.py", "line": 4, "groups": ["TestCart"], "name": "test_ok", "status": "passed"}
        ], "errors": ["/p/tests/test_bad.py\nImportError"]}"#;
        let r = parse(text, root).unwrap();
        assert_eq!(r.cases[0].outcome, Outcome::Failed);
        assert_eq!(r.cases[0].line, Some(10));
        assert_eq!(r.cases[0].failed_at, Some((root.join("tests/test_cart.py"), 13)));
        assert_eq!(r.cases[1].file, root.join("tests/test_cart.py"));
        assert_eq!(r.errors[0].1, "tests/test_bad.py\nImportError");
    }
}
