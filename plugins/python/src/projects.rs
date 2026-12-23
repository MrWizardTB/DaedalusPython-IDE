//! New Python projects: three the IDE writes itself (a Python project with pytest, a
//! Flask app, a FastAPI app), and two made by their own programs through uv (`uv init`,
//! Django's `startproject`). The IDE then offers to make `.venv` and install what the
//! project needs.

use daedalus_ui::platform::ext::{Generator, PackageManager, ProjectInfo, Template};

pub fn managers() -> Vec<PackageManager> {
    vec![PackageManager {
        id: "uv",
        name: "uv",
        get: "Install it from docs.astral.sh/uv (curl -LsSf https://astral.sh/uv/install.sh | sh), or with pipx install uv.",
    }]
}

/// The package a project's code goes in: `my-shop` → `my_shop`.
pub fn package_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim_matches('_').to_string();
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        format!("app_{s}")
    } else {
        s
    }
}

pub fn generators() -> Vec<Generator> {
    vec![
        Generator {
            id: "uv-init",
            name: "uv Project",
            description: "A project by uv init: pyproject.toml, main.py and a pinned Python. uv fetches that Python if it is missing.",
            icon: "python",
            site: "https://docs.astral.sh/uv/guides/projects/",
            command: |m, name| {
                (m == "uv").then(|| {
                    ["init", "--app", "--vcs", "none", "--name", name, "."]
                        .iter()
                        .map(|a| (*a).to_string())
                        .collect()
                })
            },
            starter: None,
            made: "pyproject.toml",
        },
        Generator {
            id: "django",
            name: "Django",
            description: "A Django site by django-admin startproject. Django is fetched by uv for the run; then make .venv and install Django.",
            icon: "python",
            site: "https://docs.djangoproject.com/en/stable/intro/tutorial01/",
            command: |m, name| {
                (m == "uv").then(|| {
                    let package = package_name(name);
                    [
                        "tool",
                        "run",
                        "--from",
                        "django",
                        "django-admin",
                        "startproject",
                        &package,
                        ".",
                    ]
                    .iter()
                    .map(|a| (*a).to_string())
                    .collect()
                })
            },
            starter: None,
            made: "manage.py",
        },
    ]
}

fn readme(i: &ProjectInfo, run: &str) -> String {
    let about = if i.description.is_empty() {
        String::new()
    } else {
        format!("{}\n\n", i.description)
    };
    let by = if i.author.is_empty() {
        String::new()
    } else {
        format!("\n---\n\n© {} {}\n", i.year, i.author)
    };
    format!(
        "# {}\n\n{about}## Start\n\n```sh\npython3 -m venv .venv\n.venv/bin/pip install -r requirements.txt\n{run}\n```\n{by}",
        i.title
    )
}

const GITIGNORE: &str = "__pycache__/\n*.py[cod]\n.venv/\nvenv/\n.pytest_cache/\n.ruff_cache/\n.mypy_cache/\n.coverage\nhtmlcov/\ndist/\nbuild/\n*.egg-info/\n.env\n";

fn pyproject(i: &ProjectInfo, dependencies: &[&str]) -> String {
    let deps: Vec<String> = dependencies.iter().map(|d| format!("    \"{d}\",")).collect();
    let description = if i.description.is_empty() {
        &i.title
    } else {
        &i.description
    };
    format!(
        "[project]\nname = \"{}\"\nversion = \"0.1.0\"\ndescription = \"{}\"\nrequires-python = \">=3.10\"\ndependencies = [\n{}\n]\n\n[dependency-groups]\ndev = [\"pytest>=8\"]\n\n[tool.pytest.ini_options]\ntestpaths = [\"tests\"]\npythonpath = [\".\"]\n\n[tool.ruff]\nline-length = 100\n",
        i.name,
        description.replace('"', "'"),
        deps.join("\n")
    )
}

fn requirements(dependencies: &[&str]) -> String {
    let mut out: Vec<String> = dependencies.iter().map(|d| (*d).to_string()).collect();
    out.push("pytest>=8".into());
    out.join("\n") + "\n"
}

/// A package with a function, a script that uses it, and its tests.
fn python_project(i: &ProjectInfo) -> Vec<(String, String)> {
    let pkg = package_name(&i.name);
    let title = if i.description.is_empty() {
        &i.title
    } else {
        &i.description
    };
    vec![
        ("pyproject.toml".into(), pyproject(i, &[])),
        ("requirements.txt".into(), requirements(&[])),
        (
            format!("{pkg}/__init__.py"),
            format!(
                "\"\"\"{title}\"\"\"\n\n\ndef greet(name: str | None = None) -> str:\n    \"\"\"A greeting for someone, or for everyone.\"\"\"\n    name = (name or \"\").strip()\n    return f\"Hello, {{name}}!\" if name else \"Hello, world!\"\n"
            ),
        ),
        (
            "main.py".into(),
            format!(
                "import sys\n\nfrom {pkg} import greet\n\n\ndef main() -> None:\n    print(greet(sys.argv[1] if len(sys.argv) > 1 else None))\n\n\nif __name__ == \"__main__\":\n    main()\n"
            ),
        ),
        ("tests/__init__.py".into(), String::new()),
        (
            format!("tests/test_{pkg}.py"),
            format!(
                "from {pkg} import greet\n\n\ndef test_greets_everyone_without_a_name():\n    assert greet() == \"Hello, world!\"\n\n\ndef test_greets_someone_by_name():\n    assert greet(\" Ada \") == \"Hello, Ada!\"\n"
            ),
        ),
        (
            "README.md".into(),
            readme(i, ".venv/bin/python main.py Ada\n.venv/bin/python -m pytest"),
        ),
        (".gitignore".into(), GITIGNORE.into()),
    ]
}

/// A Flask app: a page from a template, a JSON route, a stylesheet and tests.
fn flask(i: &ProjectInfo) -> Vec<(String, String)> {
    let title = &i.title;
    let about = if i.description.is_empty() {
        "Made with Flask.".to_string()
    } else {
        i.description.clone()
    };
    vec![
        ("pyproject.toml".into(), pyproject(i, &["flask>=3.1"])),
        ("requirements.txt".into(), requirements(&["flask>=3.1"])),
        (
            "app.py".into(),
            format!(
                "from flask import Flask, jsonify, render_template, request\n\napp = Flask(__name__)\n\n\n@app.get(\"/\")\ndef index():\n    return render_template(\"index.html\", title=\"{title}\")\n\n\n@app.get(\"/api/hello\")\ndef hello():\n    name = request.args.get(\"name\", \"world\")\n    return jsonify(message=f\"Hello, {{name}}!\")\n"
            ),
        ),
        (
            "templates/index.html".into(),
            format!(
                "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n  <title>{{{{ title }}}}</title>\n  <link rel=\"stylesheet\" href=\"{{{{ url_for('static', filename='style.css') }}}}\">\n</head>\n<body>\n  <main>\n    <h1>{{{{ title }}}}</h1>\n    <p>{about}</p>\n    <p><a href=\"/api/hello?name=Ada\">/api/hello?name=Ada</a></p>\n  </main>\n</body>\n</html>\n"
            ),
        ),
        ("static/style.css".into(), STYLE.into()),
        ("tests/__init__.py".into(), String::new()),
        (
            "tests/test_app.py".into(),
            format!(
                "from app import app\n\n\ndef test_the_page_has_the_title():\n    response = app.test_client().get(\"/\")\n    assert response.status_code == 200\n    assert \"{title}\" in response.get_data(as_text=True)\n\n\ndef test_hello_answers_in_json():\n    response = app.test_client().get(\"/api/hello?name=Ada\")\n    assert response.get_json() == {{\"message\": \"Hello, Ada!\"}}\n"
            ),
        ),
        ("README.md".into(), readme(i, ".venv/bin/flask --app app run --debug")),
        (".gitignore".into(), GITIGNORE.into()),
    ]
}

/// A FastAPI app: a JSON route with a typed model, and tests.
fn fastapi(i: &ProjectInfo) -> Vec<(String, String)> {
    let title = &i.title;
    let deps = ["fastapi>=0.115", "uvicorn[standard]>=0.32", "httpx>=0.28"];
    vec![
        ("pyproject.toml".into(), pyproject(i, &deps)),
        ("requirements.txt".into(), requirements(&deps)),
        (
            "main.py".into(),
            format!(
                "from fastapi import FastAPI\nfrom pydantic import BaseModel\n\napp = FastAPI(title=\"{title}\")\n\n\nclass Greeting(BaseModel):\n    message: str\n\n\n@app.get(\"/\")\ndef index() -> dict[str, str]:\n    return {{\"name\": \"{title}\", \"docs\": \"/docs\"}}\n\n\n@app.get(\"/api/hello\")\ndef hello(name: str = \"world\") -> Greeting:\n    return Greeting(message=f\"Hello, {{name}}!\")\n"
            ),
        ),
        ("tests/__init__.py".into(), String::new()),
        (
            "tests/test_main.py".into(),
            "from fastapi.testclient import TestClient\n\nfrom main import app\n\nclient = TestClient(app)\n\n\ndef test_hello_answers_in_json():\n    response = client.get(\"/api/hello\", params={\"name\": \"Ada\"})\n    assert response.status_code == 200\n    assert response.json() == {\"message\": \"Hello, Ada!\"}\n".into(),
        ),
        ("README.md".into(), readme(i, ".venv/bin/uvicorn main:app --reload")),
        (".gitignore".into(), GITIGNORE.into()),
    ]
}

const STYLE: &str = "body {\n  margin: 0;\n  font-family: system-ui, sans-serif;\n  background: #fffdf6;\n  color: #0e1622;\n}\n\nmain {\n  max-width: 40rem;\n  margin: 4rem auto;\n  padding: 0 1.5rem;\n}\n\na {\n  color: #3b6fb6;\n}\n";

pub fn templates() -> Vec<Template> {
    vec![
        Template {
            id: "python-project",
            name: "Python Project",
            description: "A package, a script and pytest tests. The IDE then offers to make .venv and install pytest.",
            icon: "python",
            files: python_project,
            open: "main.py",
        },
        Template {
            id: "flask",
            name: "Flask App",
            description: "Flask 3: a page from a template, a JSON route, a stylesheet and tests.",
            icon: "python",
            files: flask,
            open: "app.py",
        },
        Template {
            id: "fastapi",
            name: "FastAPI App",
            description: "FastAPI with uvicorn: a typed JSON route, the API docs at /docs, and tests.",
            icon: "python",
            files: fastapi,
            open: "main.py",
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_packages() {
        assert_eq!(package_name("my-shop"), "my_shop");
        assert_eq!(package_name("2fa"), "app_2fa");
        assert_eq!(package_name("---"), "app_");
    }

    #[test]
    fn the_generators_run_with_uv() {
        let g = generators();
        assert_eq!(
            (g[1].command)("uv", "my-site"),
            Some(
                [
                    "tool",
                    "run",
                    "--from",
                    "django",
                    "django-admin",
                    "startproject",
                    "my_site",
                    "."
                ]
                .iter()
                .map(|s| s.to_string())
                .collect()
            )
        );
        assert_eq!((g[0].command)("npm", "x"), None);
    }

    #[test]
    fn the_templates_write_python_that_compiles() {
        let i = ProjectInfo::new("my-shop", "A \"shop\".", "Ada");
        for t in templates() {
            for (path, text) in (t.files)(&i) {
                if path.ends_with(".py") {
                    let ok = std::process::Command::new("python3")
                        .args(["-I", "-c", "import ast, sys; ast.parse(sys.stdin.read())"])
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn()
                        .and_then(|mut c| {
                            use std::io::Write;
                            c.stdin.take().map(|mut s| s.write_all(text.as_bytes()));
                            c.wait()
                        })
                        .map(|s| s.success());
                    // Only checked where Python is installed.
                    if let Ok(ok) = ok {
                        assert!(ok, "{path} of {}:\n{text}", t.id);
                    }
                }
                if path == "pyproject.toml" {
                    assert!(text.contains("name = \"my-shop\""), "{text}");
                    assert!(text.contains("description = \"A 'shop'.\""), "{text}");
                }
            }
        }
    }
}
