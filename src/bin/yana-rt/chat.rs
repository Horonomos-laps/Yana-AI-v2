//! `yana-rt chat`: a conversation line by line, in the project of the current folder.
//!
//! In a terminal every line is a message. Otherwise all of standard input is one message, and
//! only the answer goes to standard output. What a model or a file says is never written to a
//! terminal as it is, and only a person at a terminal can approve a call.

#[path = "chat/choice.rs"]
mod choice;
#[path = "chat/connect.rs"]
mod connect;
#[path = "chat/interrupt.rs"]
mod interrupt;
#[path = "chat/screen.rs"]
mod screen;
#[path = "chat/terminal.rs"]
mod terminal;

use anyhow::{anyhow, bail, Context, Result};
use interrupt::Interrupt;
use screen::Screen;
use std::io::{IsTerminal, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use yana_guard::chat::history::History;
use yana_guard::chat::session::{ChatSession, Question, Setup, Step};
use yana_guard::chat::tools::hidden_tool_notices;
use yana_guard::chat::{settings, visible::visible};
use yana_guard::model::provider::ChatMessage;
use yana_guard::runtime::receipt::ReceiptStore;
use yana_guard::runtime::{HaltStore, LevelStore};

const MAX_PIPED_BYTES: u64 = 1024 * 1024;
/// As a shell reports a program that Ctrl-C ended.
const STOPPED: u8 = 130;

#[derive(clap::Args)]
pub(crate) struct ChatArgs {
    /// Provider ID from the catalog; without it, Ollama on this machine
    #[arg(long)]
    provider: Option<String>,
    #[arg(long)]
    model: Option<String>,
    /// Chat address of another server that speaks OpenAI's format and needs no key: on this
    /// machine, or public HTTPS
    #[arg(long)]
    url: Option<String>,
    /// Go on with an earlier conversation of this project
    #[arg(long, value_name = "SESSION")]
    resume: Option<String>,
    /// The model can look at the project but propose no change and no command
    #[arg(long)]
    plan: bool,
}

struct Chat {
    session: ChatSession,
    screen: Screen<std::io::Stdout, std::io::Stderr>,
}

impl ChatArgs {
    pub(crate) fn run(self) -> Result<ExitCode> {
        let root = std::env::current_dir()
            .and_then(|root| root.canonicalize())
            .context("cannot resolve project root")?;
        let by_line = std::io::stdin().is_terminal();
        let person = by_line && std::io::stdout().is_terminal() && !crate::inside_agent_command();
        let id = match &self.resume {
            Some(id) => id.clone(),
            None => uuid::Uuid::new_v4().to_string(),
        };
        let mut chat = self.open(&root, &id, person)?;
        let code = if by_line {
            chat.talk().map(|()| ExitCode::SUCCESS)
        } else {
            chat.once()
        };
        if !chat.session.messages().is_empty() && History::new(&root).load(&id).is_ok() {
            chat.screen
                .note(&format!("go on later with: yana-rt chat --resume {id}"));
        }
        code
    }

    fn open(self, root: &Path, id: &str, person: bool) -> Result<Chat> {
        let mut screen = Screen::new(std::io::stdout(), std::io::stderr());
        let settings = settings::load(root)?;
        let url = self.url;
        // An address on the command line is a choice too.
        let provider = self.provider.or(url.as_ref().map(|_| "custom".to_string()));
        let asked = |question: &str| -> Result<bool> {
            Ok(person && terminal::confirm(&format!("{question}\nType 'yes' to use it: "), "yes")?)
        };
        let choice = choice::choose(provider, self.model, &settings, asked)?;
        let route = connect::connect(&choice, url.as_deref())?;
        // The file can only make this stricter: nothing is saved when it says so.
        let keep = settings.privacy.log_messages;
        let earlier = match &self.resume {
            Some(_) => resume(root, id, keep, &mut screen)?,
            None => Vec::new(),
        };
        let place = route.provider.runtime_kind().label().to_lowercase();
        let (name, model) = (visible(route.provider.name()), visible(&route.model));
        screen.note(&format!("{name} ({place}), model {model}"));
        let notes = choice.note.iter().chain(&route.notes);
        for note in notes.chain(&hidden_tool_notices(root)) {
            screen.note(note);
        }
        let setup = Setup {
            root: root.to_path_buf(),
            session_id: id.to_string(),
            provider: route.provider,
            model: route.model,
            api_key: route.api_key,
            plan_mode: self.plan,
            person_present: person,
            keep,
            halts: HaltStore::for_user()?,
            levels: Some(LevelStore::for_user()?),
            receipts: ReceiptStore::open()?,
        };
        Ok(Chat {
            session: ChatSession::open(setup, earlier),
            screen,
        })
    }
}

fn resume(
    root: &Path,
    id: &str,
    keep: bool,
    screen: &mut Screen<std::io::Stdout, std::io::Stderr>,
) -> Result<Vec<ChatMessage>> {
    let history = History::new(root);
    let loaded = if keep {
        history.resume(id)?
    } else {
        history.load(id)?
    };
    let (damaged, lost) = (loaded.damaged_lines.len(), loaded.lost_results);
    if damaged + lost > 0 {
        screen.note(&format!(
            "parts of this conversation are missing: {damaged} damaged lines, {lost} results without their call"
        ));
    }
    if let Ok(saved) = history.load_metadata(id) {
        let (provider, model) = (visible(&saved.provider), visible(&saved.model));
        screen.note(&format!(
            "this conversation was with {provider}, model {model}"
        ));
    }
    Ok(loaded.messages)
}

impl Chat {
    fn talk(&mut self) -> Result<()> {
        self.screen.note("an empty line does nothing, /exit ends");
        while let Some(line) = terminal::read_line("you> ")? {
            match line.trim() {
                "" => {}
                "/exit" | "/quit" => break,
                text => match self.turn(text) {
                    Ok(Step::Cancelled) => self.screen.note("stopped"),
                    Ok(_) => {}
                    Err(error) => self.screen.note(&format!("error: {error:#}")),
                },
            }
            self.screen.check()?;
        }
        Ok(())
    }

    fn once(&mut self) -> Result<ExitCode> {
        let mut text = String::new();
        let read = std::io::stdin()
            .lock()
            .take(MAX_PIPED_BYTES + 1)
            .read_to_string(&mut text)
            .context("cannot read the message")?;
        if read as u64 > MAX_PIPED_BYTES {
            bail!("the message is larger than {MAX_PIPED_BYTES} bytes");
        }
        // An error can repeat a name from the project.
        let step = self
            .turn(&text)
            .map_err(|error| anyhow!(visible(&format!("{error:#}"))))?;
        self.screen.check()?;
        Ok(match step {
            Step::Cancelled => ExitCode::from(STOPPED),
            _ => ExitCode::SUCCESS,
        })
    }

    /// One message until its answer, with every question on the way.
    fn turn(&mut self, text: &str) -> Result<Step> {
        let Self { session, screen } = self;
        let watched = Interrupt::watch();
        let mut step = session.say(text, watched.token(), &mut |event| screen.show(event));
        // While a question waits, Ctrl-C ends the program as usual, and nothing has run.
        drop(watched);
        while let Ok(Step::Question(question)) = step {
            let yes = ask(&question, screen)?;
            let watched = Interrupt::watch();
            step = session.answer(*question, yes, watched.token(), &mut |event| {
                screen.show(event)
            });
        }
        screen.end_line();
        step
    }
}

fn ask<O: Write, E: Write>(question: &Question, screen: &mut Screen<O, E>) -> Result<bool> {
    screen.question(question.tool(), question.preview());
    // The person cannot approve what they did not see.
    screen.check()?;
    if question.is_truncated() {
        let prompt = "NOT EVERYTHING IS SHOWN ABOVE. Type 'yes unseen' to allow it anyway: ";
        return terminal::confirm(prompt, "yes unseen");
    }
    terminal::confirm("Type 'yes' to allow it: ", "yes")
}
