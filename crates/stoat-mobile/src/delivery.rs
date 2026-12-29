//! Keep uncertain submissions outside editable drafts. Never infer delivery
//! from matching transcript text or replay an operation after reconnecting.
use super::{Local, MAX_MESSAGE, Mobile, Reply, Request, Response, Task, model::Delivery};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

#[derive(Default)]
pub(super) struct Receipts {
    sending: Option<u64>,
    late: Vec<Receiver<Reply>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Outcome {
    Accepted,
    Rejected,
    Unknown,
}

impl Local {
    // The marker follows a migrated pane. Any fresh edit drops the marker,
    // even if the user eventually types the original text again.
    fn settle(&mut self, ticket: u64, outcome: Outcome) {
        let Some(index) = self.deliveries.iter().position(|d| d.ticket == ticket) else {
            return;
        };
        let mut retained_draft = false;
        if let Some(p) = self
            .panes
            .values_mut()
            .find(|p| p.submitted == Some(ticket))
        {
            p.submitted = None;
            if p.draft == self.deliveries[index].text {
                if outcome == Outcome::Rejected {
                    retained_draft = true;
                } else {
                    p.draft.clear();
                    if p.recipient.is_empty() {
                        p.mirror = Default::default();
                    }
                    p.recipient.clear();
                }
            }
        }
        if outcome == Outcome::Accepted || retained_draft {
            self.deliveries.remove(index);
        }
    }

    pub(super) fn recover_submissions(&mut self) {
        // A process restart loses the channel that could prove delivery.
        let interrupted: Vec<_> = self.panes.values().filter_map(|p| p.submitted).collect();
        for ticket in interrupted {
            self.settle(ticket, Outcome::Unknown);
        }
    }
}

impl Mobile {
    pub(super) fn send_chat(&mut self, source: String, text: String) {
        if self.mutation_pending || text.trim().is_empty() {
            return;
        }
        if text.len() > MAX_MESSAGE {
            self.error("消息过长。", "Message too long.");
            return;
        }
        let Some(current) = self.local.panes.get_mut(&source) else {
            return;
        };
        let directed = !current.recipient.is_empty();
        let target = if directed {
            current.recipient.clone()
        } else {
            source.clone()
        };
        if self
            .local
            .deliveries
            .iter()
            .any(|d| d.target == target && d.text == text)
        {
            self.error(
                "请先核对上一条消息的发送结果。",
                "Check the previous delivery before sending this message again.",
            );
            return;
        }
        current.mirror.pending = false;
        let expected_editor = if directed {
            None
        } else {
            current.mirror.original.clone()
        };
        current.draft.clone_from(&text);
        self.save();
        let Some(agent) = self.sessions.iter().find(|s| {
            s.id == target
                && s.online
                && s.kind != "terminal"
                && !matches!(s.status.as_str(), "running" | "waiting")
        }) else {
            self.error(
                "目标会话暂时无法接收消息，请查看当前状态。",
                "This session cannot receive a message right now.",
            );
            return;
        };
        let Some(pane) = self.panes.get(&target).cloned() else {
            return;
        };
        let expected_agent = agent.kind.clone();
        let host = self
            .data
            .hosts
            .iter()
            .find(|h| h.name == agent.host)
            .map(|h| h.label.as_str())
            .filter(|label| !label.is_empty())
            .unwrap_or(if agent.host.is_empty() {
                &self.data.computer
            } else {
                &agent.host
            });
        let caption = format!(
            "{} · {} · {} · {}",
            agent.title, agent.kind, host, agent.cwd
        );
        let Some(ticket) = self.local.last_ticket.checked_add(1) else {
            self.error(
                "无法保存发送记录，消息未发送。",
                "Cannot save the delivery record. Message not sent.",
            );
            return;
        };
        self.local.last_ticket = ticket;
        self.local.deliveries.push(Delivery {
            ticket,
            target,
            caption,
            text: text.clone(),
        });
        self.local.panes.get_mut(&source).unwrap().submitted = Some(ticket);
        if !self.store.checkpoint(&self.local) {
            self.local.settle(ticket, Outcome::Rejected);
            self.error(
                "无法保存发送记录，消息未发送。",
                "Cannot save the delivery record. Message not sent.",
            );
            return;
        }
        let request = Request::Send {
            pane,
            text,
            expected_agent,
            expected_editor,
        };
        if self.queue(Task::Send(ticket), request) {
            self.receipts.sending = Some(ticket);
        } else {
            self.local.settle(ticket, Outcome::Rejected);
            self.save();
        }
    }

    pub(super) fn finish_send(&mut self, ticket: u64, outcome: Outcome) {
        if self.receipts.sending != Some(ticket) {
            return;
        }
        self.receipts.sending = None;
        self.local.settle(ticket, outcome);
        self.refresh_recoveries();
        self.save();
        self.next_list = Instant::now();
        self.next_read = Instant::now();
    }

    pub(super) fn interrupt_send(&mut self) {
        if let Some(ticket) = self.receipts.sending {
            if let Some(worker) = self.worker.take() {
                self.receipts.late.push(worker.retire());
            }
            self.finish_send(ticket, Outcome::Unknown);
        }
    }

    pub(super) fn awaiting_receipt(&self) -> bool {
        !self.receipts.late.is_empty()
    }

    pub(super) fn late_receipts(&mut self) {
        let mut changed = false;
        self.receipts.late.retain(|replies| {
            loop {
                match replies.try_recv() {
                    Ok(Reply::Data(Task::Send(ticket), Ok(Response::Ok))) => {
                        // Never apply old session snapshots or restore text into the new editor.
                        self.local.settle(ticket, Outcome::Accepted);
                        changed = true;
                        return false;
                    }
                    Ok(_) => continue,
                    Err(TryRecvError::Disconnected) => return false,
                    Err(TryRecvError::Empty) => return true,
                }
            }
        });
        if changed {
            self.save();
        }
    }

    pub(super) fn review(&self) -> Option<&Delivery> {
        if self.data.connection != "connected" {
            return None;
        }
        self.local
            .deliveries
            .iter()
            .find(|d| Some(d.ticket) != self.receipts.sending)
    }

    pub(super) fn review_action(&mut self, ticket: u64, dismiss: bool) {
        let Some(entry) = self.review().filter(|d| d.ticket == ticket) else {
            return;
        };
        if dismiss {
            self.local.deliveries.retain(|d| d.ticket != ticket);
            self.save();
        } else if self.panes.contains_key(&entry.target)
            && self
                .sessions
                .iter()
                .any(|p| p.id == entry.target && p.online)
        {
            let target = entry.target.clone();
            self.query.clear();
            self.select(target);
            self.save();
        } else {
            self.error(
                "原收件会话已关闭或离线。",
                "The original recipient is offline or closed.",
            );
        }
    }
}
