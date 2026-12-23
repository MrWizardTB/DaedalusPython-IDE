//! Debugs Python through debugpy's Debug Adapter Protocol: JSON messages with a
//! `Content-Length` before each, over TCP on this computer.
//!
//! The program is started with `python -m debugpy --listen 127.0.0.1:PORT
//! --wait-for-client`, so it waits for us. debugpy answers `attach` only after
//! `configurationDone`: the breakpoints are set when it says `initialized`, before that
//! answer comes.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use daedalus_ui::platform::ext::{Breakpoint, DebugCommand, DebugEvent, Debugger, Frame, Step, Value};
use serde_json::{Value as Json, json};

/// How long the program may take to start listening (imports of a big app).
const START_LIMIT: Duration = Duration::from_secs(60);

/// A port of this computer that no one listens on now.
pub fn free_port() -> Result<u16, String> {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| format!("No free port for the debugger: {e}"))?;
    l.local_addr()
        .map(|a| a.port())
        .map_err(|e| format!("No free port for the debugger: {e}"))
}

pub struct Debugpy {
    pub port: u16,
    pub root: PathBuf,
}

enum In {
    Message(Json),
    Command(DebugCommand),
    Closed,
}

/// What a reply answers.
enum Asked {
    Nothing,
    Stack,
    Scopes(usize),
    Children(String),
    Evaluate(String),
}

impl Debugger for Debugpy {
    fn run(
        &self,
        breakpoints: Vec<Breakpoint>,
        output: Receiver<String>,
        commands: Receiver<DebugCommand>,
        events: Box<dyn Fn(DebugEvent) + Send>,
    ) {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let started = Instant::now();
        let socket = loop {
            if let Ok(s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
                break s;
            }
            // The program ended before it listened: its output says why.
            let mut ended = false;
            loop {
                match output.try_recv() {
                    Ok(_) => {}
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        ended = true;
                        break;
                    }
                }
            }
            if ended {
                return events(DebugEvent::Failed(
                    "The program ended before the debugger could reach it. See its output.".into(),
                ));
            }
            if started.elapsed() > START_LIMIT {
                return events(DebugEvent::Failed("debugpy did not start listening.".into()));
            }
            std::thread::sleep(Duration::from_millis(150));
        };
        socket.set_nodelay(true).ok();
        talk(self, socket, breakpoints, commands, events);
    }
}

/// One message: headers, a blank line, then `Content-Length` bytes.
pub fn read_message(r: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            if length.is_some() {
                break;
            }
            continue;
        }
        if let Some(n) = line.strip_prefix("Content-Length:") {
            length = n.trim().parse::<usize>().ok();
        }
    }
    let mut body = vec![0; length?];
    r.read_exact(&mut body).ok()?;
    Some(body)
}

fn talk(
    d: &Debugpy,
    socket: TcpStream,
    breakpoints: Vec<Breakpoint>,
    commands: Receiver<DebugCommand>,
    events: Box<dyn Fn(DebugEvent) + Send>,
) {
    let (tx, rx) = channel();
    let Ok(reading) = socket.try_clone() else {
        return events(DebugEvent::Failed("The debugger could not be reached.".into()));
    };
    let messages = tx.clone();
    std::thread::spawn(move || {
        let mut r = BufReader::new(reading);
        while let Some(body) = read_message(&mut r) {
            if let Ok(m) = serde_json::from_slice::<Json>(&body)
                && messages.send(In::Message(m)).is_err()
            {
                return;
            }
        }
        messages.send(In::Closed).ok();
    });
    std::thread::spawn(move || {
        for c in commands {
            if tx.send(In::Command(c)).is_err() {
                return;
            }
        }
    });
    let mut s = Session {
        socket,
        next: 0,
        asked: HashMap::new(),
        files: Vec::new(),
        thread: 1,
        frames: Vec::new(),
        frame_ids: Vec::new(),
        scopes_left: 0,
        reason: String::new(),
        events,
    };
    s.start(d, &breakpoints, &rx);
    (s.events)(DebugEvent::Ended);
}

struct Session {
    socket: TcpStream,
    next: u64,
    asked: HashMap<u64, Asked>,
    /// Files that have breakpoints, so that taking the last one away is said too.
    files: Vec<PathBuf>,
    /// The thread that stopped, which steps and goes on.
    thread: i64,
    /// The frames of the stop being gathered, and the protocol's ids of them.
    frames: Vec<Frame>,
    frame_ids: Vec<i64>,
    scopes_left: usize,
    reason: String,
    events: Box<dyn Fn(DebugEvent) + Send>,
}

impl Session {
    fn send(&mut self, command: &str, arguments: Json, asked: Asked) -> u64 {
        self.next += 1;
        let body = json!({"seq": self.next, "type": "request", "command": command, "arguments": arguments}).to_string();
        let head = format!("Content-Length: {}\r\n\r\n", body.len());
        self.socket
            .write_all(head.as_bytes())
            .and_then(|()| self.socket.write_all(body.as_bytes()))
            .ok();
        self.asked.insert(self.next, asked);
        self.next
    }

    /// Waits for a message that fits, keeping what else comes for later.
    fn wait_for(&mut self, rx: &Receiver<In>, later: &mut Vec<In>, fits: impl Fn(&Json) -> bool) -> Option<Json> {
        loop {
            match rx.recv_timeout(Duration::from_secs(60)).ok()? {
                In::Message(m) if fits(&m) => return Some(m),
                In::Closed => return None,
                other => later.push(other),
            }
        }
    }

    fn breakpoints(&mut self, all: &[Breakpoint]) {
        let mut by_file: BTreeMap<PathBuf, Vec<&Breakpoint>> = BTreeMap::new();
        for b in all {
            by_file.entry(b.file.clone()).or_default().push(b);
        }
        for f in std::mem::take(&mut self.files) {
            by_file.entry(f).or_default();
        }
        for (file, list) in by_file {
            let lines: Vec<Json> = list
                .iter()
                .map(|b| {
                    let mut one = json!({"line": b.line + 1});
                    if !b.condition.trim().is_empty() {
                        one["condition"] = json!(b.condition);
                    }
                    one
                })
                .collect();
            if !lines.is_empty() {
                self.files.push(file.clone());
            }
            self.send(
                "setBreakpoints",
                json!({"source": {"path": file}, "breakpoints": lines}),
                Asked::Nothing,
            );
        }
    }

    fn start(&mut self, d: &Debugpy, breakpoints: &[Breakpoint], rx: &Receiver<In>) {
        let mut later = Vec::new();
        let init = self.send(
            "initialize",
            json!({"clientID": "daedalus", "clientName": "Daedalus Python", "adapterID": "debugpy",
                   "linesStartAt1": true, "columnsStartAt1": true, "pathFormat": "path",
                   "supportsVariableType": true, "supportsRunInTerminalRequest": false}),
            Asked::Nothing,
        );
        let ok = self.wait_for(rx, &mut later, |m| m["type"] == "response" && m["request_seq"] == init);
        self.asked.remove(&init);
        if ok.is_none_or(|r| r["success"] != true) {
            return (self.events)(DebugEvent::Failed("debugpy did not answer as a debugger.".into()));
        }
        let attach = self.send(
            "attach",
            json!({"justMyCode": true, "cwd": d.root, "redirectOutput": false, "showReturnValue": true,
                   "subProcess": false}),
            Asked::Nothing,
        );
        // debugpy is ready for breakpoints once it says `initialized`.
        if self
            .wait_for(rx, &mut later, |m| m["type"] == "event" && m["event"] == "initialized")
            .is_none()
        {
            return (self.events)(DebugEvent::Failed("debugpy did not get ready.".into()));
        }
        self.breakpoints(breakpoints);
        // Stop where an exception is not caught, as PyCharm does.
        self.send(
            "setExceptionBreakpoints",
            json!({"filters": ["uncaught"]}),
            Asked::Nothing,
        );
        self.send("configurationDone", json!({}), Asked::Nothing);
        match self.wait_for(rx, &mut later, |m| {
            m["type"] == "response" && m["request_seq"] == attach
        }) {
            Some(r) if r["success"] == true => {}
            Some(r) => {
                let why = r["message"].as_str().unwrap_or("debugpy could not attach.");
                return (self.events)(DebugEvent::Failed(why.into()));
            }
            None => return (self.events)(DebugEvent::Failed("debugpy did not attach.".into())),
        }
        self.asked.remove(&attach);
        (self.events)(DebugEvent::Ready);
        for m in later {
            if !self.handle(m) {
                return self.disconnect();
            }
        }
        while let Ok(m) = rx.recv() {
            if !self.handle(m) {
                break;
            }
        }
        self.disconnect();
    }

    fn disconnect(&mut self) {
        self.send("disconnect", json!({"terminateDebuggee": false}), Asked::Nothing);
    }

    /// `false` when the program has ended.
    fn handle(&mut self, m: In) -> bool {
        match m {
            In::Closed => false,
            In::Command(c) => {
                self.command(c);
                true
            }
            In::Message(m) => self.message(&m),
        }
    }

    fn command(&mut self, c: DebugCommand) {
        let thread = json!({"threadId": self.thread});
        match c {
            DebugCommand::Breakpoints(b) => self.breakpoints(&b),
            DebugCommand::Resume => {
                self.send("continue", thread, Asked::Nothing);
                (self.events)(DebugEvent::Resumed);
            }
            DebugCommand::Pause => drop(self.send("pause", thread, Asked::Nothing)),
            DebugCommand::Step(s) => {
                let command = match s {
                    Step::Over => "next",
                    Step::Into => "stepIn",
                    Step::Out => "stepOut",
                };
                self.send(command, thread, Asked::Nothing);
                (self.events)(DebugEvent::Resumed);
            }
            DebugCommand::Expand(r) => {
                let Ok(n) = r.parse::<i64>() else { return };
                self.send("variables", json!({"variablesReference": n}), Asked::Children(r));
            }
            DebugCommand::Evaluate { frame, text } => {
                let mut args = json!({"expression": text, "context": "watch"});
                if let Some(id) = self.frame_ids.get(frame) {
                    args["frameId"] = json!(id);
                }
                self.send("evaluate", args, Asked::Evaluate(text));
            }
        }
    }

    fn message(&mut self, m: &Json) -> bool {
        match (m["type"].as_str(), m["event"].as_str()) {
            (Some("event"), Some("stopped")) => {
                self.thread = m["body"]["threadId"].as_i64().unwrap_or(self.thread);
                self.reason = reason(m["body"]["reason"].as_str().unwrap_or_default());
                self.send(
                    "stackTrace",
                    json!({"threadId": self.thread, "levels": 40}),
                    Asked::Stack,
                );
            }
            (Some("event"), Some("exited" | "terminated")) => return false,
            (Some("response"), _) => {
                let seq = m["request_seq"].as_u64().unwrap_or(0);
                if let Some(a) = self.asked.remove(&seq) {
                    self.reply(a, m);
                }
            }
            _ => {}
        }
        true
    }

    fn reply(&mut self, asked: Asked, m: &Json) {
        let ok = m["success"] == true;
        match asked {
            Asked::Nothing => {}
            Asked::Stack => {
                let list = m["body"]["stackFrames"].as_array().cloned().unwrap_or_default();
                self.frame_ids = list.iter().map(|f| f["id"].as_i64().unwrap_or(0)).collect();
                self.frames = list.iter().map(frame).collect();
                self.scopes_left = self.frame_ids.len();
                for (i, id) in self.frame_ids.clone().into_iter().enumerate() {
                    self.send("scopes", json!({"frameId": id}), Asked::Scopes(i));
                }
                if self.scopes_left == 0 {
                    self.paused();
                }
            }
            Asked::Scopes(i) => {
                let scopes = m["body"]["scopes"].as_array().into_iter().flatten();
                if let Some(f) = self.frames.get_mut(i) {
                    f.scopes = scopes
                        .map(|s| Value {
                            name: s["name"].as_str().unwrap_or("Locals").into(),
                            reference: reference(&s["variablesReference"]),
                            ..Value::default()
                        })
                        .collect();
                }
                self.scopes_left = self.scopes_left.saturating_sub(1);
                if self.scopes_left == 0 {
                    self.paused();
                }
            }
            Asked::Children(reference) => {
                let values = m["body"]["variables"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(500)
                    .map(|v| value(v["name"].as_str().unwrap_or_default(), v, "value"))
                    .collect();
                (self.events)(DebugEvent::Children { reference, values });
            }
            Asked::Evaluate(text) => {
                let result = if ok {
                    Ok(value(&text, &m["body"], "result"))
                } else {
                    Err(m["message"]
                        .as_str()
                        .unwrap_or("It cannot be worked out here.")
                        .to_string())
                };
                (self.events)(DebugEvent::Evaluated { text, result });
            }
        }
    }

    fn paused(&mut self) {
        (self.events)(DebugEvent::Paused {
            reason: std::mem::take(&mut self.reason),
            frames: std::mem::take(&mut self.frames),
        });
    }
}

fn reason(r: &str) -> String {
    match r {
        "breakpoint" | "function breakpoint" => "Breakpoint",
        "step" => "Step",
        "pause" => "Paused",
        "exception" => "Exception",
        "" => "Paused",
        other => other,
    }
    .into()
}

/// 0 means it has no children.
fn reference(r: &Json) -> Option<String> {
    r.as_i64().filter(|n| *n > 0).map(|n| n.to_string())
}

fn frame(f: &Json) -> Frame {
    Frame {
        name: f["name"].as_str().unwrap_or("?").into(),
        file: f["source"]["path"].as_str().map(PathBuf::from),
        line: f["line"].as_u64().unwrap_or(1).saturating_sub(1) as usize,
        scopes: Vec::new(),
    }
}

fn value(name: &str, v: &Json, field: &str) -> Value {
    Value {
        name: name.into(),
        text: v[field].as_str().unwrap_or_default().into(),
        kind: v["type"].as_str().unwrap_or_default().into(),
        reference: reference(&v["variablesReference"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_read_by_their_length() {
        let body = r#"{"type":"event","event":"initialized"}"#;
        let text = format!(
            "Content-Length: {}\r\n\r\n{body}Content-Length: 2\r\n\r\n{{}}",
            body.len()
        );
        let mut r = BufReader::new(text.as_bytes());
        assert_eq!(read_message(&mut r).unwrap(), body.as_bytes());
        assert_eq!(read_message(&mut r).unwrap(), b"{}");
        assert!(read_message(&mut r).is_none());
    }

    #[test]
    fn a_free_port_is_found() {
        assert!(free_port().unwrap() > 0);
    }
}
