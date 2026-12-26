//! For an app with a window: a macro works on another thread, and the window hears what it says and gives the answers.

use super::{Answer, Buttons, Message, Outcome, Screen, Start};
use crate::edit::sheet::SheetEdit;
use crate::edit::word::WordEdit;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

/// What a macro says to the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Talk {
    /// A message. The macro waits for [`Reply::Button`].
    Message(Message),
    /// A question for a text. The macro waits for [`Reply::Text`].
    Ask { text: String, title: String, now: String },
    /// A text for the status bar; empty: the usual one again.
    Status(String),
    /// A line of Debug.Print.
    Print(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Button(Answer),
    /// None: the person said Cancel.
    Text(Option<String>),
}

/// The window's end. When it goes away, the macro stops.
pub struct Remote {
    to: Sender<Reply>,
    stop: Arc<AtomicBool>,
}

impl Remote {
    pub fn answer(&self, r: Reply) {
        // A macro that ended meanwhile needs no answer.
        let _ = self.to.send(r);
    }

    /// The person stops the macro. An open question counts as Cancel.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Far<F> {
    say: F,
    from: Receiver<Reply>,
    stop: Arc<AtomicBool>,
}

impl<F: Fn(Talk) + Send> Far<F> {
    fn wait(&self) -> Option<Reply> {
        while self.goes_on() {
            match self.from.recv_timeout(Duration::from_millis(100)) {
                Ok(r) => return Some(r),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
        None
    }

    fn goes_on(&self) -> bool {
        !self.stop.load(Ordering::Relaxed)
    }
}

/// The answer of a message that nobody answers.
fn closed(b: Buttons) -> Answer {
    match b {
        Buttons::Ok => Answer::Ok,
        Buttons::YesNo => Answer::No,
        Buttons::AbortRetryIgnore => Answer::Abort,
        _ => Answer::Cancel,
    }
}

impl<F: Fn(Talk) + Send> Screen for Far<F> {
    fn message(&mut self, m: &Message) -> Answer {
        (self.say)(Talk::Message(m.clone()));
        match self.wait() {
            Some(Reply::Button(a)) => a,
            _ => closed(m.buttons),
        }
    }

    fn ask(&mut self, text: &str, title: &str, now: &str) -> Option<String> {
        (self.say)(Talk::Ask { text: text.into(), title: title.into(), now: now.into() });
        match self.wait() {
            Some(Reply::Text(t)) => t,
            _ => None,
        }
    }

    fn print(&mut self, line: &str) {
        (self.say)(Talk::Print(line.into()));
    }

    fn status(&mut self, text: &str) {
        (self.say)(Talk::Status(text.into()));
    }

    fn go_on(&mut self) -> bool {
        self.goes_on()
    }
}

/// The two ends: one for the window, one for the macro. `say` runs on the thread of the macro, and must only hand the words
/// over to the window.
pub fn remote(say: impl Fn(Talk) + Send + 'static) -> (Remote, Box<dyn Screen>) {
    let (to, from) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    (Remote { to, stop: stop.clone() }, Box::new(Far { say, from, stop }))
}

/// What a macro works on: a copy of what the window shows. The window takes it back when the macro is done.
pub enum Work {
    Word(Box<WordEdit>),
    Sheet(Box<SheetEdit>),
}

impl Work {
    pub fn on_text(e: &WordEdit) -> Work {
        Work::Word(Box::new(e.twin()))
    }

    pub fn on_sheet(e: &SheetEdit) -> Work {
        Work::Sheet(Box::new(e.twin()))
    }

    /// Runs a macro here and now. The window calls this on another thread.
    pub fn run(&mut self, s: &Start, file: &str, screen: Box<dyn Screen>) -> Outcome {
        match self {
            Work::Word(e) => super::run_on_text(s, e, file, screen),
            Work::Sheet(e) => super::run_on_sheet(s, e, file, screen),
        }
    }
}
