//! Everything about Python: the language, interpreters and virtual environments, ty and
//! Ruff, runs, pytest and unittest, debugpy, and new projects.

pub mod interp;
mod languages;

use daedalus_ui::ext::{Extensions, Plugin};

pub struct Python;

/// Work this program does for the plugin instead of opening a window: `None` when
/// the arguments ask for none.
pub fn helper(_args: &[String]) -> Option<i32> {
    None
}

impl Plugin for Python {
    fn id(&self) -> &'static str {
        "python"
    }
    fn name(&self) -> &'static str {
        "Python"
    }
    fn description(&self) -> &'static str {
        "Python with ty and Ruff; virtual environments; runs, pytest, unittest and the debugger; Django, Flask and FastAPI."
    }
    fn logo(&self) -> Option<&'static [u8]> {
        Some(include_bytes!("../logo.svg"))
    }
    fn category(&self) -> &'static str {
        "Languages & Frameworks"
    }
    fn register(&self, x: &mut Extensions) {
        languages::register(&mut x.core);
        x.core.generated_dirs.extend([
            "__pycache__",
            ".venv",
            "venv",
            ".pytest_cache",
            ".mypy_cache",
            ".ruff_cache",
            ".tox",
            ".nox",
            ".eggs",
            "htmlcov",
        ]);
    }
}
