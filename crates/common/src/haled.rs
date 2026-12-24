//! haled, the service that changes the computer: chapter 3 of CONTRACTS.md in core.

use crate::bus::{Buses, Line, Peer, Trouble, Which};
use hale_ui::Words;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    thread,
    time::{Duration, Instant},
};

/// Where it is on the bus of the computer.
pub const PEER: Peer<'static> =
    Peer { name: "org.halelinux.System1", path: "/org/halelinux/System1", interface: "org.halelinux.System1" };

/// Longer answers are not read: nothing here is that large.
const MOST: usize = 8 << 20;
/// Never ask more often than this while something is under way.
const ROUND: Duration = Duration::from_millis(900);

/// What became of a request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// It is done, or there was nothing to do.
    Ok,
    /// It was not allowed.
    Denied,
    /// The person is being asked.
    PendingApproval,
    /// It is still going on.
    Running,
    /// It did not work.
    #[default]
    #[serde(other)]
    Failed,
}

/// The answer to a request.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Answer {
    /// What became of it.
    pub status: Status,
    /// What the action found out, for programs.
    pub output: String,
    /// The event to follow; empty when nothing was written down.
    pub snapshot_id: String,
    /// What to tell the person.
    pub text: Words,
}

/// How far something is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// It is being done.
    Running,
    /// The person is being asked.
    Waiting,
    /// It was done.
    Done,
    /// It did not work.
    Failed,
    /// It was not allowed.
    Refused,
    /// It was done and taken back, or something this version does not know.
    #[default]
    #[serde(other)]
    Other,
}

/// Something that haled does or did.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Event {
    /// Names it.
    pub id: String,
    /// How far it is.
    pub state: State,
    /// More about it, in words for the person.
    pub detail: Words,
}

/// A step on the way of a request.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// The person is asked on the approval screen.
    Waiting,
    /// It is being done.
    Working,
}

/// A connection to haled.
pub struct Haled(Line);

fn read<T: DeserializeOwned>(json: &str) -> Result<T, Trouble> {
    if json.len() > MOST {
        return Err(Trouble::Failed(format!("an answer of {} bytes", json.len())));
    }
    serde_json::from_str(json).map_err(|e| Trouble::Failed(e.to_string()))
}

impl Haled {
    /// Connects to it.
    pub fn at(buses: &Buses) -> Result<Self, Trouble> {
        buses.line(Which::System).map(Self)
    }

    fn execute(&self, request: &Value) -> Result<Answer, Trouble> {
        read(&self.0.text(&PEER, "Execute", &request.to_string())?)
    }

    fn events(&self) -> Result<Vec<Event>, Trouble> {
        let all: Option<Vec<Value>> = read(&self.0.text(&PEER, "ListEvents", &(40u32, 0i64))?)?;
        Ok(all.unwrap_or_default().into_iter().filter_map(|e| serde_json::from_value(e).ok()).collect())
    }

    /// Asks for something that only looks, and returns what it found.
    pub fn look(&self, tool: &str, action: &str) -> Result<Value, Trouble> {
        let request = json!({"tool": tool, "action": action});
        let begin = Instant::now();
        loop {
            let answer = self.execute(&request)?;
            match answer.status {
                Status::Ok => return read(&answer.output),
                Status::Running if begin.elapsed() < Duration::from_secs(60) => thread::sleep(ROUND),
                Status::Running => return Err(Trouble::Silent),
                _ if answer.text.is_empty() => return Err(Trouble::Failed(answer.output)),
                _ => return Err(Trouble::Said(answer.text)),
            }
        }
    }

    /// Asks for something to be done and follows it to its end. `tell` hears about every step. When the
    /// person says no, the error says so in haled's words.
    pub fn carry_out(
        &self,
        tool: &str,
        action: &str,
        args: Value,
        reason: &str,
        mut tell: impl FnMut(Step),
    ) -> Result<(), Trouble> {
        let answer = self.execute(&json!({"tool": tool, "action": action, "args": args, "reason": reason}))?;
        let mut last = None;
        let mut say = |step: Step| {
            if last.as_ref() != Some(&step) {
                last = Some(step.clone());
                tell(step);
            }
        };
        match answer.status {
            Status::Ok => return Ok(()),
            Status::PendingApproval => say(Step::Waiting),
            Status::Running => say(Step::Working),
            Status::Denied | Status::Failed if answer.text.is_empty() => return Err(Trouble::Failed(answer.output)),
            Status::Denied | Status::Failed => return Err(Trouble::Said(answer.text)),
        }
        // haled may leave and come back meanwhile; only when it stays away for long there is no hope.
        let mut lost = 0;
        loop {
            thread::sleep(ROUND);
            let events = match self.events() {
                Ok(all) => all,
                Err(e) if lost > 20 => return Err(e),
                Err(_) => {
                    lost += 1;
                    continue;
                }
            };
            lost = 0;
            let Some(event) = events.into_iter().find(|e| e.id == answer.snapshot_id) else {
                return Err(Trouble::Silent);
            };
            match event.state {
                State::Waiting => say(Step::Waiting),
                State::Running => say(Step::Working),
                State::Done => return Ok(()),
                _ if event.detail.is_empty() => return Err(Trouble::Away),
                _ => return Err(Trouble::Said(event.detail)),
            }
        }
    }

    /// Opens the approval screen, if something waits.
    pub fn show_approval(&self) -> Result<(), Trouble> {
        self.0.call(&PEER, "ShowApproval", &()).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_this_version_does_not_know_does_no_harm() {
        let a: Answer = read(r#"{"status":"pending_approval","snapshot_id":"7","new":1}"#).unwrap();
        assert_eq!((a.status, &*a.snapshot_id), (Status::PendingApproval, "7"));
        assert_eq!(read::<Answer>(r#"{"status":"exploded"}"#).unwrap().status, Status::Failed);
        let e: Event = read(r#"{"id":"1","state":"resting"}"#).unwrap();
        assert_eq!(e.state, State::Other);
        assert!(read::<Answer>("nonsense").is_err());
    }
}
