//! Shared by the model tests: running a request to its end, pictures, and the gate prompt.
#![allow(dead_code, reason = "each test program uses a part")]

pub mod gate;
pub mod images;

use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use frust_llm::{
    Event, Handle, LlmModel, Prompt, Request, Sampling, Session, SessionOptions, Stats,
};

pub fn session(model: &LlmModel, context_tokens: u32) -> Session {
    let options = SessionOptions {
        context_tokens,
        ..SessionOptions::default()
    };
    Session::new(model, &options).expect("start a session")
}

pub fn greedy(prompt: impl Into<String>, max_tokens: usize) -> Request {
    Request {
        sampling: Sampling::greedy(),
        max_tokens,
        ..Request::new(Prompt::Text(prompt.into()))
    }
}

pub fn start(session: &Session, request: Request) -> (Handle, Receiver<Event>) {
    let (sender, events) = mpsc::channel();
    let handle = session.generate(request, move |event| {
        let _ = sender.send(event);
    });
    (handle, events)
}

/// Collects the text and the one final event.
pub fn finish(events: &Receiver<Event>) -> (String, Event) {
    let mut text = String::new();
    loop {
        match events
            .recv_timeout(Duration::from_secs(300))
            .expect("a final event")
        {
            Event::Token(part) => text.push_str(&part),
            end => {
                // The sink is dropped after the final event, which closes the channel.
                assert_eq!(
                    events.recv_timeout(Duration::from_secs(5)),
                    Err(mpsc::RecvTimeoutError::Disconnected)
                );
                return (text, end);
            }
        }
    }
}

pub fn run(session: &Session, request: Request) -> (String, Stats) {
    match finish(&start(session, request).1) {
        (text, Event::Done(stats)) => (text, stats),
        (text, end) => panic!("ended with {end:?} after {text:?}"),
    }
}
