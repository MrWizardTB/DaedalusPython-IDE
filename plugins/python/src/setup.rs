//! Languages & Frameworks › Python: the project's interpreter, a new virtual
//! environment, and the tools downloaded once (ty, Ruff, debugpy). A Python project
//! that would use tools not downloaded yet is offered them once.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use daedalus_ui::egui::{self, RichText, Ui, vec2};
use daedalus_ui::ext::{Extensions, SettingsPage};
use daedalus_ui::ide::{Ide, Tone};
use daedalus_ui::{theme, widgets};

use crate::fetch::{self, Fetch, Pinned};
use crate::interp::{self, Interpreter};
use crate::servers;

#[derive(Default)]
struct State {
    fetches: Vec<Fetch>,
    /// Projects already offered the tools in this window.
    offered: HashSet<PathBuf>,
    /// The interpreter the servers were started for, its packages' time, and when it
    /// was last looked at.
    serving: Option<Serving>,
    looked: Option<Instant>,
    /// The interpreters found, read once per visit to the page.
    found: Option<Vec<Interpreter>>,
}

#[derive(PartialEq)]
struct Serving {
    root: PathBuf,
    python: Option<PathBuf>,
    packages: Option<std::time::SystemTime>,
    /// Packages changed and the servers are not told yet: they are, once the time
    /// stays the same for one look (an install is over).
    settling: bool,
}

/// Starts ty and Ruff again, for a new interpreter or new packages. The hints shown in
/// open files came from the old ty (`x: Unknown` before a package was installed): they
/// are asked for again once the new one has the file.
pub fn restart_servers(ide: &mut Ide) {
    ide.code.restart();
    for t in &mut ide.tabs {
        if let daedalus_ui::ide::Content::Editor(e) = &mut t.content {
            e.hints_for = None;
        }
    }
}

pub fn register(x: &mut Extensions) {
    x.settings.push(SettingsPage {
        group: "Languages & Frameworks",
        name: "Python",
        words: "python interpreter venv virtualenv virtual environment uv pip poetry ty ruff debugpy language server download",
        ui: page,
    });
    x.ticks.push(tick);
}

pub fn start(ide: &mut Ide, p: &'static Pinned) {
    if ide.part::<State>().fetches.iter().any(|f| std::ptr::eq(f.pinned, p)) {
        return;
    }
    match Fetch::start(&ide.env, p) {
        Ok(f) => ide.part::<State>().fetches.push(f),
        Err(e) => ide.note(Tone::Info, "Not now", &e),
    }
}

/// Does the project hold Python? Reads only the top folder and `src`.
pub fn is_python(root: &Path) -> bool {
    let has_py = |d: &Path| {
        std::fs::read_dir(d).is_ok_and(|rd| {
            rd.flatten().any(|e| {
                let p = e.path();
                p.extension().is_some_and(|x| x == "py") || p.is_dir() && p.join("__init__.py").is_file()
            })
        })
    };
    ["pyproject.toml", "setup.py", "requirements.txt", "Pipfile", "manage.py"]
        .iter()
        .any(|f| root.join(f).is_file())
        || has_py(root)
        || has_py(&root.join("src"))
        || interp::project_venv(root).is_some()
}

fn tick(ide: &mut Ide) {
    let fetches = std::mem::take(&mut ide.part::<State>().fetches);
    let mut going = Vec::new();
    let mut arrived = false;
    for f in fetches {
        match f.ended() {
            None => going.push(f),
            Some(Ok(())) => {
                arrived = true;
                ide.note(
                    Tone::Info,
                    &format!("{} is ready", f.pinned.name),
                    "It is used from now on, for every project.",
                );
            }
            Some(Err(e)) => ide.note(Tone::Error, &format!("{} was not downloaded", f.pinned.name), &e),
        }
    }
    if arrived {
        ide.code.retry_missing();
    }
    if !going.is_empty() {
        ide.ctx.request_repaint_after(Duration::from_millis(250));
    }
    ide.part::<State>().fetches = going;
    let Some(p) = ide.project.clone() else { return };
    // A new interpreter for the project (chosen, or a .venv made), or packages
    // installed in it: the servers read them only when they start.
    let st = ide.part::<State>();
    if st.looked.is_none_or(|t| t.elapsed() > Duration::from_millis(1500)) {
        st.looked = Some(Instant::now());
        let found = interp::resolve(&ide.env, &p.root);
        let mut now = Serving {
            root: p.root.clone(),
            packages: found.as_ref().and_then(interp::packages_changed),
            python: found.map(|i| i.python),
            settling: false,
        };
        let st = ide.part::<State>();
        let restart = match &st.serving {
            Some(was) if was.root == now.root && was.python != now.python => true,
            Some(was) if was.root == now.root && was.packages != now.packages => {
                now.settling = true;
                false
            }
            Some(was) => was.root == now.root && was.settling,
            None => false,
        };
        st.serving = Some(now);
        if restart {
            restart_servers(ide);
        }
    }
    if !ide.part::<State>().offered.insert(p.root.clone()) || !is_python(&p.root) {
        return;
    }
    if interp::resolve(&ide.env, &p.root).is_none() {
        ide.note(Tone::Warning, "No Python was found", interp::NO_PYTHON);
    }
    let missing = servers::missing(&ide.env);
    if missing.is_empty() {
        return;
    }
    let mb: u64 = missing.iter().map(|s| s.size).sum::<u64>() / 1_000_000;
    let names: Vec<&str> = missing.iter().map(|s| s.name).collect();
    let get: Rc<dyn Fn(&mut Ide)> = Rc::new(move |ide: &mut Ide| {
        for s in &missing {
            start(ide, s);
        }
    });
    ide.note_with(
        Tone::Info,
        &format!("Download {}?", names.join(", ")),
        &format!(
            "Completion, errors as you type, Go to Declaration, Rename, Reformat Code and the debugger. \
             {mb} MB, once for every Daedalus IDE. Settings › Languages & Frameworks › Python."
        ),
        vec![("Download".into(), get)],
    );
}

fn page(ui: &mut Ui, ide: &mut Ide) {
    let p = theme::p();
    let env = ide.env.clone();
    let small = |t: String| RichText::new(t).color(p.dim).font(theme::ui(12.0));
    let head = |ui: &mut Ui, t: &str| {
        ui.label(RichText::new(t).font(theme::semibold(13.0)).color(p.text));
        ui.add_space(4.0);
    };
    head(ui, "Interpreter");
    match ide.project.clone() {
        None => {
            ui.label(small("Open a project to choose its interpreter.".into()));
        }
        Some(project) => {
            let root = project.root.clone();
            let found = ide
                .part::<State>()
                .found
                .get_or_insert_with(|| interp::all(&env, &root))
                .clone();
            let chosen = interp::choices(&interp::choices_file(&env))
                .get(root.to_string_lossy().as_ref())
                .cloned()
                .unwrap_or_default();
            let auto = match interp::resolve_unchosen(&env, &root) {
                Some(i) => format!("Automatic: {}", i.label(&env)),
                None => "Automatic: none found".to_string(),
            };
            let mut items = vec![auto];
            items.extend(found.iter().map(|i| format!("{} ({})", i.label(&env), i.from)));
            let at = found
                .iter()
                .position(|i| i.python.to_string_lossy() == chosen)
                .map_or(0, |i| i + 1);
            if let Some(i) = widgets::dropdown(ui, egui::Id::unique("python-interpreter"), &items[at], &items, 560.0) {
                let v = if i == 0 {
                    String::new()
                } else {
                    found[i - 1].python.to_string_lossy().into_owned()
                };
                if let Err(e) = interp::choose(&env, &root, &v) {
                    ide.note(Tone::Error, "The interpreter was not saved", &e);
                }
                ide.part::<State>().looked = None;
            }
            ui.label(small(
                "For this project's runs, tests, debugger, console and its language servers. Automatic is the \
                 project's .venv, venv or env, then VIRTUAL_ENV, then the system's Python."
                    .into(),
            ));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if widgets::button(ui, "Make .venv and Install", widgets::Look::Plain).clicked() {
                    crate::actions::make_env(ide);
                    ide.part::<State>().found = None;
                }
                if widgets::button(ui, "Look again", widgets::Look::Plain).clicked() {
                    ide.part::<State>().found = None;
                }
            });
        }
    }
    ui.add_space(12.0);
    head(ui, "Tools");
    let fetches = ide.part::<State>().fetches.clone();
    for s in servers::pinned() {
        let here = fetch::installed(&env, s);
        let mb = (s.size / 100_000) as f64 / 10.0;
        widgets::popup_frame().fill(p.panel).inner_margin(10).show(ui, |ui| {
            ui.set_width(ui.available_width().min(560.0));
            ui.label(RichText::new(s.name).font(theme::semibold(13.0)).color(p.text));
            ui.label(small(s.about.into()));
            ui.label(small(format!(
                "Version {} · {} licence. {mb} MB.",
                s.version, s.licence
            )));
            ui.add_space(4.0);
            ui.horizontal(|ui| match fetches.iter().find(|f| std::ptr::eq(f.pinned, s)) {
                Some(f) => {
                    let done = f.done.load(std::sync::atomic::Ordering::Relaxed) / 100_000;
                    let (r, _) = ui.allocate_exact_size(vec2(200.0, 4.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 2.0, p.line);
                    let mut full = r;
                    full.set_width((r.width() * f.part()).max(4.0));
                    ui.painter().rect_filled(full, 2.0, p.accent);
                    ui.label(small(format!("{} of {mb} MB", done as f64 / 10.0)));
                    if widgets::button(ui, "Stop", widgets::Look::Plain).clicked() {
                        f.cancel();
                    }
                }
                None if here => {
                    ui.label(RichText::new("On this computer").color(p.green));
                    if widgets::button(ui, "Remove", widgets::Look::Plain).clicked() {
                        match fetch::remove(&env, s) {
                            Ok(()) => restart_servers(ide),
                            Err(e) => ide.note(Tone::Error, "It was not removed", &e),
                        }
                    }
                }
                None => {
                    if let Some(own) = env.find(s.id).filter(|_| s.id != "debugpy") {
                        ui.label(small(format!("Using {}", env.short(&own))));
                    }
                    if widgets::button(ui, "Download", widgets::Look::Main).clicked() {
                        start(ide, s);
                    }
                }
            });
        });
        ui.add_space(6.0);
    }
    ui.label(small(format!(
        "Kept in {}, for every Daedalus IDE on this computer.",
        env.short(&fetch::root(&env))
    )));
}
