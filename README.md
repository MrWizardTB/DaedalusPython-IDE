# Daedalus Python 1.0.1

An IDE for Python, on the Daedalus Platform. It is free and open source, under the [MIT licence](LICENSE).

Virtual environments, ty and Ruff, pytest, Django, Flask and FastAPI. From Daedalus Web: JSON, YAML, Markdown, HTML and the web languages, the database
tools, and Daedalus AI.

## Build

You need Rust 1.95 or newer. On Linux you also need the usual libraries for an egui app: X11 or
Wayland, fontconfig and OpenGL.

    git clone https://github.com/MrWizardTB/DaedalusPython-IDE.git DaedalusPython
    cd DaedalusPython
    scripts/cargo-safe run -p daedalus-python -- FOLDER

This repository holds all the IDE's source code: `core/` contains the Daedalus core and Daedalus
Web's plugins, so one clone builds the whole IDE. `.cargo/config.toml` puts the build in
`../.build`. To run the tests: `scripts/cargo-safe test --workspace`.

| Folder | What it holds |
|---|---|
| `app` | `main.rs`: the name, the logo and the list of plugins |
| `plugins/python` | The Python plugin: virtual environments, ty and Ruff, runs, pytest, the debugger, Django, Flask and FastAPI |
| `core/crates` | The Daedalus core: text, platform, UI and AI. Copied from [Daedalus Platform](https://github.com/MrWizardTB/DaedalusPlatform), branch `fast-v1`, commit 3d327ca |
| `core/plugins` | The Web and Database plugins. Copied from [Daedalus Web](https://github.com/MrWizardTB/DaedalusWeb-IDE), tag v1.0.6 |
| `core/assets` | The core's icons, fonts, themes and brand |
| `brand` | The logo and tiles |

There is no package yet: build it from source as above. It has been tried on Linux only.
