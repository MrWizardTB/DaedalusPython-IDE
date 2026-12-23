//! Everything about Python: the language, interpreters and virtual environments, ty and
//! Ruff, runs, pytest and unittest, debugpy, and new projects.

mod actions;
mod dap;
mod fetch;
pub mod interp;
mod languages;
mod projects;
mod runs;
mod servers;
mod setup;
mod testing;

use daedalus_ui::ext::{Extensions, Plugin};

pub struct Python;

/// Work this program does for the plugin instead of opening a window: `None` when
/// the arguments ask for none.
pub fn helper(args: &[String]) -> Option<i32> {
    servers::helper(args)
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
    fn credits(&self) -> &'static str {
        "Downloads ty and Ruff by Astral (MIT) and debugpy by Microsoft (MIT), when asked"
    }
    fn register(&self, x: &mut Extensions) {
        languages::register(&mut x.core);
        languages::add_icons();
        x.core.servers.extend(servers::all());
        x.core.run_types.extend(runs::all());
        x.core.templates.extend(projects::templates());
        x.core.generators.extend(projects::generators());
        x.core.package_managers.extend(projects::managers());
        actions::register(x);
        setup::register(x);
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
