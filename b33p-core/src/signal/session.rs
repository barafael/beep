//! A linked session's actor, [`Session`]: it takes the commands from the UI and what
//! [`Receiver`] receives, deletes disappearing messages when due, and takes stories off the
//! list once their day is over, one at a time. It alone changes what the session knows of its
//! conversations ([`Ctx`]'s maps). Beside it run the workers it hands work to: the outbox, the
//! commands taken in order (each on a copy of the maps), the jobs of
//! [`Background`](super::Background), the avatars; and the storage service's follower. What
//! those find that changes the maps comes back as [`ForSession`].

use std::{cell::RefCell, panic::AssertUnwindSafe, rc::Rc, time::Duration};

use futures::{FutureExt as _, pin_mut};
use tokio::{sync::mpsc, task::JoinHandle, time::Instant};
use tracing::{info, warn};

use crate::{Command, Event, attachments, scrub};

use super::{
    Ctx, ForSession, Mgr,
    avatars::AvatarRequests,
    commands::{command_failed, handle, outgoing},
    conversations::send_conversations,
    history::sweep_expired,
    lifecycle::{CommandRx, Notice, unlink},
    receive::{Incoming, Kept, Receiver, Repairs, handle_incoming},
    storage_sync::take_verifications,
    stories::{send_stories, stories_over},
};

/// How [`Session::event_loop`] ended.
pub(super) enum Ended {
    /// The UI went away.
    Gone,
    /// Signal removed this device; it has to be linked again.
    Removed,
    /// [`Command::Unlink`]: removed from the account here; the data is to be deleted.
    Unlinked,
}

pub(super) struct Session {
    manager: Mgr,
    ctx: Ctx,
    downloads: Rc<attachments::Downloads>,
    avatars: AvatarRequests,
    /// What handling what is received keeps from one message to the next.
    kept: Kept,
    /// Kept across restarts of receiving: the limits it keeps must outlive one.
    repairs: Repairs,
    /// Where commands go that are taken in order, each with its copy; see [`outgoing`].
    in_order: mpsc::UnboundedSender<(Command, Ctx)>,
    /// This build has expired (`crate::expiry`): nothing is received or sent any more.
    expired: bool,
}

impl Session {
    pub(super) fn new(
        manager: Mgr,
        ctx: Ctx,
        downloads: Rc<attachments::Downloads>,
        avatars: AvatarRequests,
        in_order: mpsc::UnboundedSender<(Command, Ctx)>,
    ) -> Self {
        Self {
            manager,
            ctx,
            downloads,
            avatars,
            kept: Kept::default(),
            repairs: Repairs::default(),
            in_order,
            expired: false,
        }
    }

    /// Takes `pending` first, then `commands` as they come, what is received, and what the
    /// workers beside it hand it, until the UI goes away, this device is unlinked, or Signal
    /// removes it. A new device name is put in `device_name`, for the next link. `story_over`
    /// is when the first story is over, as [`send_stories`] said.
    pub(super) async fn event_loop(
        mut self,
        pending: Vec<Command>,
        commands: &mut CommandRx,
        mut for_session: mpsc::UnboundedReceiver<ForSession>,
        device_name: &RefCell<String>,
        story_over: Option<u64>,
    ) -> (Self, Ended) {
        // This build's expiry, when it has one; and whether the server called it too old.
        // Checked before opening a receiving connection so an expired build never connects.
        let expires = crate::expiry::this_build_expires();
        let expiry = tokio::time::sleep(
            expires
                .and_then(|at| at.duration_since(std::time::SystemTime::now()).ok())
                .unwrap_or_default(),
        );
        pin_mut!(expiry);
        let called_too_old = matches!(
            self.ctx.tables.expired_build().await,
            Ok(Some(build)) if build == crate::expiry::this_build()
        );
        let (mut incoming, mut receiving) = if called_too_old
            || crate::expiry::this_build_has_expired(std::time::SystemTime::now())
        {
            self.expire(false).await;
            let (tx, rx) = mpsc::channel(1);
            drop(tx);
            let idle = tokio::task::spawn_local(std::future::pending());
            (rx, idle)
        } else {
            self.start_receiving(Duration::ZERO)
        };
        let mut failures = 0u32;
        // Disappearing messages are deleted when due, and stories come off the list after
        // their day, in between what else the session does.
        let sweep = tokio::time::sleep(Duration::ZERO);
        pin_mut!(sweep);
        let stories_due = tokio::time::sleep_until(stories_over(story_over));
        pin_mut!(stories_due);

        let mut pending = pending.into_iter();
        let ended = loop {
            let command = match pending.next() {
                Some(command) => command,
                None => tokio::select! {
                    // Commands first, then what is due: neither is held up by catching up.
                    biased;
                    command = commands.recv() => match command {
                        Some(command) => command,
                        None => break Ended::Gone,
                    },
                    () = &mut sweep => match sweep_expired(&mut self.manager.store().clone(), &self.ctx).await {
                        Some(wait) => {
                            sweep.as_mut().reset(Instant::now() + wait);
                            continue;
                        }
                        None => break Ended::Gone,
                    },
                    () = self.ctx.expiring.notified() => {
                        sweep.as_mut().reset(Instant::now());
                        continue;
                    }
                    () = &mut expiry, if expires.is_some() && !self.expired => {
                        self.expire(false).await;
                        incoming.close();
                        continue;
                    }
                    () = &mut stories_due => {
                        let next = send_stories(&self.manager, &self.ctx).await;
                        stories_due.as_mut().reset(stories_over(next));
                        continue;
                    }
                    // It may be over before the first one known, or be the first one.
                    () = self.ctx.story_kept.notified() => {
                        stories_due.as_mut().reset(Instant::now());
                        continue;
                    }
                    Some(asked) = for_session.recv() => {
                        self.on_asked(asked).await;
                        continue;
                    }
                    arrived = incoming.recv(), if !self.expired => match arrived {
                        Some(Incoming::Removed) => break Ended::Removed,
                        Some(Incoming::Expired) => {
                            self.expire(true).await;
                            continue;
                        }
                        Some(arrived) => {
                            failures = 0;
                            if !self.on_incoming(arrived).await {
                                break Ended::Gone;
                            }
                            continue;
                        }
                        // `Receiver` ends on its own only after `Removed`, else it failed.
                        None => {
                            let error = match (&mut receiving).await {
                                Ok(_) => break Ended::Removed,
                                Err(error) => error,
                            };
                            // Start over, rather than look connected while nothing arrives;
                            // later and later should it keep failing.
                            warn!(error = %scrub::chain(&error), "receiving failed");
                            self.receiving_failed();
                            failures += 1;
                            let after = Duration::from_secs(5 << failures.min(6));
                            (incoming, receiving) = self.start_receiving(after);
                            continue;
                        }
                    },
                },
            };
            if let Command::Unlink = command {
                info!("unlinking this device");
                // Receiving stops with its channel closed.
                incoming.close();
                unlink(self.manager.clone()).await;
                break Ended::Unlinked;
            }
            if let Command::SetDeviceName(name) = command {
                // For the next link; the account keeps the name it was linked with.
                *device_name.borrow_mut() = name;
                continue;
            }
            self.on_command(command).await;
        };
        // Receiving stops with its channel closed.
        incoming.close();
        (self, ended)
    }

    /// Stops talking to Signal: this build has expired, by its date or because the server
    /// called it too old (remembered, for this build only). Says so.
    async fn expire(&mut self, by_server: bool) {
        warn!(
            by_server,
            "this build has expired; no more receiving or sending"
        );
        self.expired = true;
        if by_server
            && let Err(error) = self
                .ctx
                .tables
                .set_expired_build(crate::expiry::this_build())
                .await
        {
            warn!(error = %scrub::chain(&error), "failed to remember that this build expired");
        }
        self.ctx.events.send(Event::Error(Notice::Expired.into()));
    }

    async fn on_command(&mut self, command: Command) {
        // Expired, nothing goes out: Signal would refuse it, or take what it no longer should.
        if self.expired && outgoing(&command) {
            if let Command::Send {
                conversation,
                timestamp,
                ..
            } = &command
            {
                self.ctx.events.send(Event::SendFailed {
                    conversation: conversation.clone(),
                    timestamp: *timestamp,
                    retryable: false,
                });
            }
            self.ctx.events.send(Event::Error(Notice::Expired.into()));
            return;
        }
        if outgoing(&command) {
            // Kept from here until it went out: should b33p stop before, it shows as failed.
            if let Err(error) = self.ctx.tables.keep_unsent(&command).await {
                warn!(error = %scrub::chain(&error), "failed to keep a message until it is sent");
            }
            // It fails only if the task taking them in order panicked: then say the message
            // failed rather than show it as on its way. It is kept, so it shows as failed at
            // the next start too.
            if let Err(mpsc::error::SendError((command, _))) =
                self.in_order.send((command, self.ctx.copy_for_command()))
            {
                if let Command::Send {
                    conversation,
                    timestamp,
                    ..
                } = &command
                {
                    self.ctx.events.send(Event::SendFailed {
                        conversation: conversation.clone(),
                        timestamp: *timestamp,
                        retryable: false,
                    });
                }
                command_failed(
                    &self.ctx.events,
                    Notice::OrderedSendingStopped.into(),
                    command,
                );
            }
            return;
        }
        handle(&mut self.manager, &self.ctx, &self.downloads, command).await;
    }

    /// Stops the jobs of [`Background`](super::Background) still running.
    pub(super) fn stop_background(&self) {
        self.ctx.background.stop();
    }

    async fn on_asked(&mut self, asked: ForSession) {
        match asked {
            // Contacts come from the storage service now (presage reads them at linking and
            // when the phone says it changed): new ones, named anew, with avatars to fetch.
            ForSession::Conversations => {
                self.kept.forget_names();
                send_conversations(&self.manager, &self.ctx).await;
                self.avatars.send(self.ctx.threads_now()).ok();
            }
            ForSession::Verifications(verifications) => {
                take_verifications(&self.manager, &self.ctx, verifications).await;
            }
        }
    }

    /// Returns `false` once the UI has gone away.
    async fn on_incoming(&mut self, arrived: Incoming) -> bool {
        let handling = handle_incoming(
            &self.manager,
            &self.ctx,
            &mut self.kept,
            &mut self.repairs,
            arrived,
        );
        // Something it couldn't handle stops only this, as it did when it was handled where
        // it was received.
        match AssertUnwindSafe(handling).catch_unwind().await {
            Ok(handled) => handled,
            Err(payload) => {
                let reason = payload
                    .downcast_ref::<&str>()
                    .copied()
                    .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                    .unwrap_or("unknown panic");
                warn!(
                    panic = %scrub::scrub(reason),
                    "handling what was received panicked"
                );
                self.receiving_failed();
                true
            }
        }
    }

    fn receiving_failed(&self) {
        self.ctx
            .events
            .send(Event::Error(Notice::ReceivingFailed.into()));
    }

    /// Starts a [`Receiver`], after `after`.
    fn start_receiving(&self, after: Duration) -> (mpsc::Receiver<Incoming>, JoinHandle<Receiver>) {
        let (incoming, arrived) = mpsc::channel(1);
        let receiver = Receiver::new(self.manager.clone()).event_loop(incoming, after);
        (arrived, tokio::task::spawn_local(receiver))
    }
}
