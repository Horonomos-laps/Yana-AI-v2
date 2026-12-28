//! A throwaway project, and a provider on this machine that gives prepared answers.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

pub struct Answer {
    pub events: Vec<Value>,
    /// Before the answer begins.
    pub wait: Duration,
    /// After its first event.
    pub pause: Duration,
}

fn answer(events: Vec<Value>) -> Answer {
    Answer {
        events,
        wait: Duration::ZERO,
        pause: Duration::ZERO,
    }
}

/// `|` separates the pieces in which the text arrives.
pub fn says(text: &str) -> Answer {
    let piece = |text| json!({"choices": [{"delta": {"content": text}, "finish_reason": null}]});
    let mut events: Vec<Value> = text.split('|').map(piece).collect();
    events.push(json!({"choices": [{"delta": {}, "finish_reason": "stop"}]}));
    answer(events)
}

pub fn calls(tool: &str, arguments: &Value) -> Answer {
    let call = json!({
        "index": 0, "id": "call_1", "type": "function",
        "function": {"name": tool, "arguments": arguments.to_string()},
    });
    answer(vec![
        json!({"choices": [{"delta": {"tool_calls": [call]}, "finish_reason": null}]}),
        json!({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]}),
    ])
}

pub fn write_b() -> Answer {
    let arguments = json!({"path": "b.txt", "kind": "create", "content": "hello\n"});
    calls("write_file", &arguments)
}

/// Its address, and the body of each request.
pub fn serve(answers: Vec<Answer>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    let (sender, sent) = channel();
    std::thread::spawn(move || {
        for answer in answers {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let _ = sender.send(body(&stream));
            // The client may have hung up: that is what some tests are about.
            let _ = give(stream, &answer);
        }
    });
    (url, sent)
}

fn give(mut stream: TcpStream, answer: &Answer) -> std::io::Result<()> {
    std::thread::sleep(answer.wait);
    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
    stream.write_all(head.as_bytes())?;
    for (index, event) in answer.events.iter().enumerate() {
        write!(stream, "data: {event}\n\n")?;
        stream.flush()?;
        if index == 0 {
            std::thread::sleep(answer.pause);
        }
    }
    stream.write_all(b"data: [DONE]\n\n")
}

fn body(stream: &TcpStream) -> String {
    let mut reader = BufReader::new(stream);
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
        if line.trim().is_empty() {
            break;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    String::from_utf8(body).unwrap()
}

pub struct Place {
    base: tempfile::TempDir,
    pub root: PathBuf,
}

pub fn place() -> Place {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("project");
    fs::create_dir(&root).unwrap();
    Place { base, root }
}

impl Place {
    pub fn settings(&self, text: &str) {
        fs::create_dir(self.root.join(".yana-ai")).unwrap();
        fs::write(self.root.join(".yana-ai/chat-settings.json"), text).unwrap();
    }

    /// Nothing of the person's own is used: no home folder, no key and no Keychain.
    pub fn bare(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_yana-rt"));
        command
            .arg("chat")
            .args(args)
            .current_dir(&self.root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.base.path())
            .env("YANA_STATE_DIR", self.base.path().join("state"))
            .env("YANA_TRUST_DIR", self.base.path().join("trust"))
            .env("YANA_NO_KEY_STORE", "1");
        command
    }

    pub fn command(&self, server: &str, args: &[&str]) -> Command {
        let mut command = self.bare(&["--url", server, "--model", "m"]);
        command.args(args);
        command
    }

    pub fn piped(&self, answers: Vec<Answer>, args: &[&str], input: &str) -> Output {
        self.piped_to(&serve(answers).0, args, input)
    }

    pub fn piped_to(&self, server: &str, args: &[&str], input: &str) -> Output {
        finish(self.command(server, args), input)
    }

    pub fn run_with(&self, args: &[&str], input: &str) -> Output {
        finish(self.bare(args), input)
    }

    pub fn damage_remembered_answers(&self) {
        let folder = self.base.path().join("trust/human-grants");
        fs::create_dir_all(&folder).unwrap();
        let root = self.root.canonicalize().unwrap();
        let hash = format!("{:x}", Sha256::digest(root.to_str().unwrap()));
        fs::write(folder.join(format!("{}.json", &hash[..32])), "{").unwrap();
    }

    /// Every conversation of the project.
    pub fn saved(&self) -> String {
        let folder = fs::read_dir(self.root.join(".yana-ai/chat-history")).unwrap();
        let paths = folder.map(|entry| entry.unwrap().path());
        paths
            .map(|path| fs::read_to_string(path).unwrap())
            .collect()
    }
}

fn finish(mut command: Command, input: &str) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // It may end without reading.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}
