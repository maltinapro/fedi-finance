//! The partner handshake (E05-06) as a state machine without I/O.
//!
//! Two instances link up with the activities `Follow` (request), `Accept`, `Reject` and `Undo`. This module only
//! decides what a request, a decision or a received activity does to the link of one partner: the new state, the
//! activity to send in answer and the notice for the user. Storing the link and delivering the activities is the
//! business of the caller (`fedifinance-api`), so every rule can be tested here.
//!
//! ```text
//!                     request                         accept
//!   (none) ───────────────────► Requested ◄─── Received ───────► Linked
//!   Rejected / Removed ─┘          │  │          │   │             │ │
//!                                  │  └─ accept ─┼───┼─────────────┘ │ remove (Undo, or Reject if the
//!                       rejected ◄─┘   (Accept)  │   └─ reject ──► Rejected    other side started it)
//!                       by the partner           │                  │
//!                                       withdrawn by the partner    ▼
//!                                       (Undo) ──► Removed ◄────────┘
//! ```
//!
//! - **Requested**: this instance sent a `Follow` and waits. **Received**: the partner sent one and a user decides.
//! - **Linked**: both agreed. **Rejected**: the request was refused (by either side). **Removed**: a link or a pending
//!   request ended (withdrawn or removed by either side).
//! - A link is ended by the side that started it with `Undo` of its `Follow`; the side that accepted it ends it with
//!   `Reject` of the `Follow` it had accepted (as Mastodon does for followers). If both instances asked at the same time
//!   (crossing requests), both `Follow` activities are remembered, and either kind of ending works.
//! - A message only counts if it names a `Follow` the link knows (`local_follow`, `remote_follow`), so a late message
//!   of an earlier request cannot change a newer one. Messages that do not fit the current state are ignored: the
//!   signature authenticates the partner, but the state decides what it may do.

use std::fmt;

/// Where the link to one partner stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// This instance asked, the partner has not answered.
    Requested,
    /// The partner asked, a user of this instance has not decided.
    Received,
    Linked,
    Rejected,
    Removed,
}

impl State {
    pub const ALL: [State; 5] = [
        State::Requested,
        State::Received,
        State::Linked,
        State::Rejected,
        State::Removed,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            State::Requested => "requested",
            State::Received => "received",
            State::Linked => "linked",
            State::Rejected => "rejected",
            State::Removed => "removed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == value)
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The link to one partner: its state and the `Follow` activities (ids) that belong to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub state: State,
    /// The `Follow` this instance sent, if it asked.
    pub local_follow: Option<String>,
    /// The `Follow` the partner sent, if it asked.
    pub remote_follow: Option<String>,
}

/// What a user of this instance can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Ask the partner to link up. `follow_id` is the id of the new `Follow` activity. If the partner has asked
    /// already, this is the same as [`Command::Accept`].
    Request { follow_id: String },
    /// Accept the request of the partner.
    Accept,
    /// Refuse the request of the partner.
    Reject,
    /// End the link, or withdraw the own pending request.
    Remove,
}

/// An activity received from the partner (already authenticated and checked for form).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    Follow { id: String },
    Accept { follow: String },
    Reject { follow: String },
    Undo { follow: String },
}

/// The activity this instance has to send to the partner. The `Follow` ids are the ones the activity refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Follow { id: String },
    Accept { follow: String },
    Reject { follow: String },
    Undo { follow: String },
}

/// What users of this instance are told about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// The partner asks to link up: someone has to decide.
    Requested,
    /// The link was made (the partner accepted, or asked at the same time).
    Linked,
    /// The partner refused the request.
    Rejected,
    /// The partner ended the link.
    Ended,
    /// The partner withdrew its request.
    Withdrawn,
}

/// The result of a command or a received activity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The link as it is now.
    pub link: Link,
    /// To be delivered to the partner.
    pub send: Option<Message>,
    /// To be shown to the users.
    pub notice: Option<Notice>,
}

/// A command that the state of the link does not allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("a request to this partner is pending already")]
    AlreadyRequested,
    #[error("this partner is linked already")]
    AlreadyLinked,
    #[error("there is no pending request of this partner")]
    NotReceived,
    #[error("there is no link or pending request to remove")]
    NothingToRemove,
}

fn outcome(link: Link, send: Option<Message>, notice: Option<Notice>) -> Outcome {
    Outcome { link, send, notice }
}

fn with_state(link: &Link, state: State) -> Link {
    Link {
        state,
        ..link.clone()
    }
}

/// Applies a command of a user to the link (`None`: there is none yet).
pub fn command(link: Option<&Link>, command: Command) -> Result<Outcome, Refused> {
    match (command, link) {
        (Command::Request { follow_id }, None) => Ok(requested(follow_id)),
        (Command::Request { follow_id }, Some(link)) => match link.state {
            State::Rejected | State::Removed => Ok(requested(follow_id)),
            State::Received => accept(link),
            State::Linked => Err(Refused::AlreadyLinked),
            State::Requested => Err(Refused::AlreadyRequested),
        },

        (Command::Accept, Some(link)) => accept(link),
        (Command::Reject, Some(link)) if link.state == State::Received => {
            let follow = link.remote_follow.clone().ok_or(Refused::NotReceived)?;
            Ok(outcome(
                with_state(link, State::Rejected),
                Some(Message::Reject { follow }),
                None,
            ))
        }
        (Command::Accept | Command::Reject, _) => Err(Refused::NotReceived),

        (Command::Remove, Some(link)) if matches!(link.state, State::Linked | State::Requested) => {
            // The side that asked takes its request back; the side that accepted refuses the request it had accepted.
            let message = match (&link.local_follow, &link.remote_follow) {
                (Some(follow), _) => Message::Undo {
                    follow: follow.clone(),
                },
                (None, Some(follow)) => Message::Reject {
                    follow: follow.clone(),
                },
                (None, None) => return Err(Refused::NothingToRemove),
            };
            Ok(outcome(
                with_state(link, State::Removed),
                Some(message),
                None,
            ))
        }
        (Command::Remove, _) => Err(Refused::NothingToRemove),
    }
}

fn requested(follow_id: String) -> Outcome {
    outcome(
        Link {
            state: State::Requested,
            local_follow: Some(follow_id.clone()),
            remote_follow: None,
        },
        Some(Message::Follow { id: follow_id }),
        None,
    )
}

fn accept(link: &Link) -> Result<Outcome, Refused> {
    if link.state != State::Received {
        return Err(Refused::NotReceived);
    }
    let follow = link.remote_follow.clone().ok_or(Refused::NotReceived)?;
    Ok(outcome(
        with_state(link, State::Linked),
        Some(Message::Accept { follow }),
        None,
    ))
}

/// Applies an activity of the partner to the link (`None`: there is none yet). `None` is returned if the activity
/// does not fit and is ignored.
pub fn receive(link: Option<&Link>, incoming: Incoming) -> Option<Outcome> {
    match incoming {
        Incoming::Follow { id } => Some(match link.map(|link| (link.state, link)) {
            Some((State::Requested, link)) => {
                // Both asked at the same time: that is agreement.
                let mut linked = with_state(link, State::Linked);
                linked.remote_follow = Some(id.clone());
                outcome(
                    linked,
                    Some(Message::Accept { follow: id }),
                    Some(Notice::Linked),
                )
            }
            Some((State::Linked, link)) => {
                // The partner lost the link or asks again: answer it, but tell nobody.
                let mut linked = link.clone();
                linked.remote_follow = Some(id.clone());
                outcome(linked, Some(Message::Accept { follow: id }), None)
            }
            Some((State::Received, link)) => {
                // Asked again before anyone decided: the latest Follow counts, the users were told already.
                let mut received = link.clone();
                received.remote_follow = Some(id);
                outcome(received, None, None)
            }
            _ => outcome(
                Link {
                    state: State::Received,
                    local_follow: None,
                    remote_follow: Some(id),
                },
                None,
                Some(Notice::Requested),
            ),
        }),
        Incoming::Accept { follow } => {
            let link = link?;
            if link.state == State::Requested && link.local_follow.as_deref() == Some(&follow) {
                Some(outcome(
                    with_state(link, State::Linked),
                    None,
                    Some(Notice::Linked),
                ))
            } else {
                None
            }
        }
        Incoming::Reject { follow } => {
            let link = link?;
            if link.local_follow.as_deref() != Some(&follow) {
                return None;
            }
            match link.state {
                State::Requested => Some(outcome(
                    with_state(link, State::Rejected),
                    None,
                    Some(Notice::Rejected),
                )),
                State::Linked => Some(outcome(
                    with_state(link, State::Removed),
                    None,
                    Some(Notice::Ended),
                )),
                _ => None,
            }
        }
        Incoming::Undo { follow } => {
            let link = link?;
            if link.remote_follow.as_deref() != Some(&follow) {
                return None;
            }
            match link.state {
                State::Received => Some(outcome(
                    with_state(link, State::Removed),
                    None,
                    Some(Notice::Withdrawn),
                )),
                State::Linked => Some(outcome(
                    with_state(link, State::Removed),
                    None,
                    Some(Notice::Ended),
                )),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(state: State, local: Option<&str>, remote: Option<&str>) -> Link {
        Link {
            state,
            local_follow: local.map(str::to_owned),
            remote_follow: remote.map(str::to_owned),
        }
    }

    /// A link in every state, as it can occur.
    fn requested_link() -> Link {
        link(State::Requested, Some("L1"), None)
    }
    fn received_link() -> Link {
        link(State::Received, None, Some("R1"))
    }
    fn linked_by_us() -> Link {
        link(State::Linked, Some("L1"), None)
    }
    fn linked_by_them() -> Link {
        link(State::Linked, None, Some("R1"))
    }
    fn request() -> Command {
        Command::Request {
            follow_id: "L2".to_owned(),
        }
    }
    fn follow(id: &str) -> Incoming {
        Incoming::Follow { id: id.to_owned() }
    }
    fn accepted(id: &str) -> Incoming {
        Incoming::Accept {
            follow: id.to_owned(),
        }
    }
    fn rejected(id: &str) -> Incoming {
        Incoming::Reject {
            follow: id.to_owned(),
        }
    }
    fn undone(id: &str) -> Incoming {
        Incoming::Undo {
            follow: id.to_owned(),
        }
    }

    #[test]
    fn states_have_stable_names() {
        for state in State::ALL {
            assert_eq!(State::parse(state.as_str()), Some(state));
        }
        assert_eq!(State::parse("pending"), None);
        assert_eq!(State::Linked.to_string(), "linked");
    }

    #[test]
    fn a_request_starts_from_nothing_and_after_a_refusal_or_removal() {
        for start in [
            None,
            Some(link(State::Rejected, Some("L1"), None)),
            Some(link(State::Removed, None, Some("R1"))),
        ] {
            let result = command(start.as_ref(), request()).unwrap();
            assert_eq!(result.link, link(State::Requested, Some("L2"), None));
            assert_eq!(
                result.send,
                Some(Message::Follow {
                    id: "L2".to_owned()
                })
            );
            assert_eq!(result.notice, None);
        }
    }

    #[test]
    fn a_request_is_refused_while_pending_or_linked() {
        assert_eq!(
            command(Some(&requested_link()), request()),
            Err(Refused::AlreadyRequested)
        );
        assert_eq!(
            command(Some(&linked_by_us()), request()),
            Err(Refused::AlreadyLinked)
        );
        assert_eq!(
            command(Some(&linked_by_them()), request()),
            Err(Refused::AlreadyLinked)
        );
    }

    #[test]
    fn a_request_to_a_partner_that_asked_is_an_acceptance() {
        let result = command(Some(&received_link()), request()).unwrap();
        assert_eq!(result.link, link(State::Linked, None, Some("R1")));
        assert_eq!(
            result.send,
            Some(Message::Accept {
                follow: "R1".to_owned()
            })
        );
    }

    #[test]
    fn accepting_and_rejecting_need_a_received_request() {
        let accepted = command(Some(&received_link()), Command::Accept).unwrap();
        assert_eq!(accepted.link, link(State::Linked, None, Some("R1")));
        assert_eq!(
            accepted.send,
            Some(Message::Accept {
                follow: "R1".to_owned()
            })
        );

        let refused = command(Some(&received_link()), Command::Reject).unwrap();
        assert_eq!(refused.link, link(State::Rejected, None, Some("R1")));
        assert_eq!(
            refused.send,
            Some(Message::Reject {
                follow: "R1".to_owned()
            })
        );

        for other in [
            None,
            Some(requested_link()),
            Some(linked_by_us()),
            Some(link(State::Rejected, None, Some("R1"))),
            Some(link(State::Removed, None, Some("R1"))),
        ] {
            assert_eq!(
                command(other.as_ref(), Command::Accept),
                Err(Refused::NotReceived)
            );
            assert_eq!(
                command(other.as_ref(), Command::Reject),
                Err(Refused::NotReceived)
            );
        }
    }

    #[test]
    fn removing_ends_a_link_the_way_the_side_that_started_it_may() {
        // We asked: we take our Follow back.
        let result = command(Some(&linked_by_us()), Command::Remove).unwrap();
        assert_eq!(result.link.state, State::Removed);
        assert_eq!(
            result.send,
            Some(Message::Undo {
                follow: "L1".to_owned()
            })
        );
        // The partner asked and we accepted: we refuse its Follow.
        let result = command(Some(&linked_by_them()), Command::Remove).unwrap();
        assert_eq!(result.link.state, State::Removed);
        assert_eq!(
            result.send,
            Some(Message::Reject {
                follow: "R1".to_owned()
            })
        );
        // Crossing requests know both Follows; ours is taken back.
        let both = link(State::Linked, Some("L1"), Some("R1"));
        assert_eq!(
            command(Some(&both), Command::Remove).unwrap().send,
            Some(Message::Undo {
                follow: "L1".to_owned()
            })
        );
    }

    #[test]
    fn a_pending_request_can_be_withdrawn() {
        let result = command(Some(&requested_link()), Command::Remove).unwrap();
        assert_eq!(result.link.state, State::Removed);
        assert_eq!(
            result.send,
            Some(Message::Undo {
                follow: "L1".to_owned()
            })
        );
    }

    #[test]
    fn nothing_else_can_be_removed() {
        for other in [
            None,
            Some(received_link()),
            Some(link(State::Rejected, Some("L1"), None)),
            Some(link(State::Removed, Some("L1"), None)),
        ] {
            assert_eq!(
                command(other.as_ref(), Command::Remove),
                Err(Refused::NothingToRemove)
            );
        }
    }

    #[test]
    fn a_follow_of_a_stranger_or_a_former_partner_is_a_request_for_the_users() {
        for start in [
            None,
            Some(link(State::Rejected, Some("L1"), None)),
            Some(link(State::Removed, Some("L1"), Some("R0"))),
        ] {
            let result = receive(start.as_ref(), follow("R1")).unwrap();
            assert_eq!(result.link, link(State::Received, None, Some("R1")));
            assert_eq!(result.send, None);
            assert_eq!(result.notice, Some(Notice::Requested));
        }
    }

    #[test]
    fn a_repeated_follow_does_not_notify_again() {
        let same = receive(Some(&received_link()), follow("R1")).unwrap();
        assert_eq!(same.link, received_link());
        assert_eq!(same.notice, None);
        // A new Follow replaces the old id.
        let newer = receive(Some(&received_link()), follow("R2")).unwrap();
        assert_eq!(newer.link, link(State::Received, None, Some("R2")));
        assert_eq!((newer.send, newer.notice), (None, None));
    }

    #[test]
    fn crossing_requests_make_a_link_on_both_sides() {
        let result = receive(Some(&requested_link()), follow("R1")).unwrap();
        assert_eq!(result.link, link(State::Linked, Some("L1"), Some("R1")));
        assert_eq!(
            result.send,
            Some(Message::Accept {
                follow: "R1".to_owned()
            })
        );
        assert_eq!(result.notice, Some(Notice::Linked));
        // The partner's Accept for our Follow arrives afterwards: nothing changes.
        assert_eq!(receive(Some(&result.link), accepted("L1")), None);
    }

    #[test]
    fn a_follow_of_a_linked_partner_is_answered_silently() {
        let result = receive(Some(&linked_by_us()), follow("R9")).unwrap();
        assert_eq!(result.link, link(State::Linked, Some("L1"), Some("R9")));
        assert_eq!(
            result.send,
            Some(Message::Accept {
                follow: "R9".to_owned()
            })
        );
        assert_eq!(result.notice, None);
    }

    #[test]
    fn the_partner_accepting_makes_the_link() {
        let result = receive(Some(&requested_link()), accepted("L1")).unwrap();
        assert_eq!(result.link, linked_by_us());
        assert_eq!(result.send, None);
        assert_eq!(result.notice, Some(Notice::Linked));
    }

    #[test]
    fn an_accept_of_another_follow_or_in_another_state_is_ignored() {
        assert_eq!(receive(Some(&requested_link()), accepted("L0")), None);
        assert_eq!(receive(None, accepted("L1")), None);
        for state in [
            link(State::Received, None, Some("R1")),
            link(State::Linked, Some("L1"), None),
            link(State::Rejected, Some("L1"), None),
            link(State::Removed, Some("L1"), None),
        ] {
            assert_eq!(receive(Some(&state), accepted("L1")), None);
        }
    }

    #[test]
    fn the_partner_rejecting_refuses_or_ends() {
        let refused = receive(Some(&requested_link()), rejected("L1")).unwrap();
        assert_eq!(refused.link.state, State::Rejected);
        assert_eq!(refused.notice, Some(Notice::Rejected));
        assert_eq!(refused.send, None);

        let ended = receive(Some(&linked_by_us()), rejected("L1")).unwrap();
        assert_eq!(ended.link.state, State::Removed);
        assert_eq!(ended.notice, Some(Notice::Ended));
    }

    #[test]
    fn a_reject_of_another_follow_or_in_another_state_is_ignored() {
        assert_eq!(receive(Some(&requested_link()), rejected("L0")), None);
        assert_eq!(receive(Some(&linked_by_them()), rejected("R1")), None);
        assert_eq!(receive(Some(&received_link()), rejected("R1")), None);
        assert_eq!(receive(None, rejected("L1")), None);
        for state in [State::Rejected, State::Removed] {
            assert_eq!(
                receive(Some(&link(state, Some("L1"), None)), rejected("L1")),
                None
            );
        }
    }

    #[test]
    fn the_partner_taking_its_follow_back_withdraws_or_ends() {
        let withdrawn = receive(Some(&received_link()), undone("R1")).unwrap();
        assert_eq!(withdrawn.link.state, State::Removed);
        assert_eq!(withdrawn.notice, Some(Notice::Withdrawn));

        let ended = receive(Some(&linked_by_them()), undone("R1")).unwrap();
        assert_eq!(ended.link.state, State::Removed);
        assert_eq!(ended.notice, Some(Notice::Ended));
        assert_eq!(ended.send, None);
    }

    #[test]
    fn an_undo_of_another_follow_or_in_another_state_is_ignored() {
        assert_eq!(receive(Some(&received_link()), undone("R0")), None);
        assert_eq!(receive(Some(&linked_by_them()), undone("R0")), None);
        // The partner cannot take back a Follow it did not send.
        assert_eq!(receive(Some(&linked_by_us()), undone("L1")), None);
        assert_eq!(receive(Some(&requested_link()), undone("L1")), None);
        assert_eq!(receive(None, undone("R1")), None);
        for state in [State::Rejected, State::Removed] {
            assert_eq!(
                receive(Some(&link(state, None, Some("R1"))), undone("R1")),
                None
            );
        }
    }

    #[test]
    fn a_crossing_link_ends_with_either_message() {
        let both = link(State::Linked, Some("L1"), Some("R1"));
        assert_eq!(
            receive(Some(&both), undone("R1")).unwrap().link.state,
            State::Removed
        );
        assert_eq!(
            receive(Some(&both), rejected("L1")).unwrap().link.state,
            State::Removed
        );
    }

    #[test]
    fn a_removed_link_can_be_made_again_by_either_side() {
        let removed = receive(Some(&linked_by_them()), undone("R1")).unwrap().link;
        let again = receive(Some(&removed), follow("R2")).unwrap();
        assert_eq!(again.link, link(State::Received, None, Some("R2")));
        // A late Undo of the old Follow does not touch the new request.
        assert_eq!(receive(Some(&again.link), undone("R1")), None);

        let removed = command(Some(&linked_by_us()), Command::Remove)
            .unwrap()
            .link;
        let again = command(Some(&removed), request()).unwrap();
        assert_eq!(again.link, link(State::Requested, Some("L2"), None));
        // A late Reject of the old Follow does not touch the new request.
        assert_eq!(receive(Some(&again.link), rejected("L1")), None);
    }

    #[test]
    fn a_whole_handshake_runs_through_on_two_sides() {
        // A asks, B accepts, A ends the link, B asks again, A rejects.
        let a = command(None, request()).unwrap();
        let Some(Message::Follow { id }) = a.send.clone() else {
            panic!("a Follow is sent")
        };
        let b = receive(None, Incoming::Follow { id }).unwrap();
        assert_eq!(b.notice, Some(Notice::Requested));
        let b = command(Some(&b.link), Command::Accept).unwrap();
        let Some(Message::Accept { follow }) = b.send.clone() else {
            panic!("an Accept is sent")
        };
        let a = receive(Some(&a.link), Incoming::Accept { follow }).unwrap();
        assert_eq!(a.link.state, State::Linked);
        assert_eq!(b.link.state, State::Linked);

        let a = command(Some(&a.link), Command::Remove).unwrap();
        let Some(Message::Undo { follow }) = a.send.clone() else {
            panic!("an Undo is sent")
        };
        let b = receive(Some(&b.link), Incoming::Undo { follow }).unwrap();
        assert_eq!(b.link.state, State::Removed);
        assert_eq!(b.notice, Some(Notice::Ended));

        let b = command(
            Some(&b.link),
            Command::Request {
                follow_id: "B2".to_owned(),
            },
        )
        .unwrap();
        let a = receive(
            Some(&a.link),
            Incoming::Follow {
                id: "B2".to_owned(),
            },
        )
        .unwrap();
        let a = command(Some(&a.link), Command::Reject).unwrap();
        let Some(Message::Reject { follow }) = a.send.clone() else {
            panic!("a Reject is sent")
        };
        let b = receive(Some(&b.link), Incoming::Reject { follow }).unwrap();
        assert_eq!(a.link.state, State::Rejected);
        assert_eq!(b.link.state, State::Rejected);
        assert_eq!(b.notice, Some(Notice::Rejected));
    }
}
