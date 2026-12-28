//! A single history browser per sync engine. Actions execute only on the next
//! foreground poll, after checking that the sign-in session has not changed.
//! A preview becomes a normal Engine review. Only confirm(review.id) writes.
use super::{Engine, NEXT_REVIEW, Stage, Status};
use crate::cloud::{
    Error,
    history::{self, Catalog, Job, Preview, Version},
};
use serde::Serialize;
use std::sync::{atomic::Ordering, mpsc::TryRecvError};
use std::time::Duration;

/// Pass the exact catalog ID shown when the user chose the action.
/// ConfirmDisableAndErase requires a separate destructive confirmation.
#[derive(Clone, Copy)]
pub enum HistoryAction {
    List,
    Enable { id: u64 },
    ConfirmDisableAndErase { id: u64 },
    Preview { id: u64, revision: u64 },
    Close,
}

/// No historical preferences or account identifiers enter this view.
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum HistoryView<'a> {
    Loading,
    Updating,
    Previewing,
    Ready {
        id: u64,
        enabled: bool,
        current_revision: u64,
        versions: &'a [Version],
    },
    Failed {
        error: Status,
    },
}

pub(super) enum History {
    Queued(HistoryAction, Option<Catalog>),
    Loading(Job<Catalog>),
    Updating(Job<Catalog>),
    Previewing(Job<Preview>),
    Ready(u64, Catalog),
    Failed(Status),
}

impl History {
    pub(super) fn view(&self) -> HistoryView<'_> {
        match self {
            Self::Queued(HistoryAction::List, _) | Self::Loading(_) => HistoryView::Loading,
            Self::Queued(HistoryAction::Preview { .. }, _) | Self::Previewing(_) => {
                HistoryView::Previewing
            }
            Self::Queued(..) | Self::Updating(_) => HistoryView::Updating,
            Self::Ready(id, data) => HistoryView::Ready {
                id: *id,
                enabled: data.enabled(),
                current_revision: data.current_revision(),
                versions: data.versions(),
            },
            Self::Failed(error) => HistoryView::Failed { error: *error },
        }
    }

    pub(super) fn next_wake(&self) -> Option<Duration> {
        match self {
            Self::Queued(..) => Some(Duration::ZERO),
            Self::Ready(..) | Self::Failed(_) => None,
            _ => Some(Duration::from_millis(150)),
        }
    }
}

impl Engine {
    /// Call List on opening the history UI and Close on leaving. A selected
    /// preview closes history automatically and yields a Review with both
    /// local and cloud changes. Ordinary sync waits until the UI closes.
    pub fn history(&mut self, action: HistoryAction) -> bool {
        use HistoryAction::*;
        if matches!(action, Close) {
            // A policy update may already have committed. Read the result.
            if matches!(self.history, Some(History::Updating(_))) {
                return false;
            }
            return self.history.take().is_some();
        }
        if !self.foreground
            || !self.session.as_ref().is_some_and(|a| a.is_active())
            || !matches!(self.stage, Stage::Rest(_))
        {
            return false;
        }
        let catalog = match action {
            List if self
                .history
                .as_ref()
                .is_none_or(|h| h.next_wake().is_none()) =>
            {
                None
            }
            Enable { id } | ConfirmDisableAndErase { id } | Preview { id, .. } => {
                let Some(History::Ready(current, data)) = &self.history else {
                    return false;
                };
                if *current != id || !data.belongs_to(self.session.as_ref().unwrap()) {
                    return false;
                }
                match action {
                    Enable { .. } if data.enabled() => return false,
                    ConfirmDisableAndErase { .. } if !data.enabled() => return false,
                    Preview { revision, .. }
                        if !data.versions().iter().any(|v| v.revision == revision) =>
                    {
                        return false;
                    }
                    _ => {}
                }
                Some(data.clone())
            }
            _ => return false,
        };
        self.history = Some(History::Queued(action, catalog));
        true
    }

    pub(super) fn poll_history(&mut self) -> bool {
        let Some(state) = &self.history else {
            return false;
        };
        let account = self
            .session
            .as_ref()
            .expect("authenticated history")
            .clone();
        let result = match state {
            History::Queued(action, catalog) => match (action, catalog) {
                (HistoryAction::List, _) => history::list(&account).map(History::Loading),
                (HistoryAction::Enable { .. }, Some(c)) => {
                    c.enable(&account).map(History::Updating)
                }
                (HistoryAction::ConfirmDisableAndErase { .. }, Some(c)) => {
                    c.confirm_disable_and_erase(&account).map(History::Updating)
                }
                (HistoryAction::Preview { revision, .. }, Some(c)) => {
                    c.preview(&account, *revision).map(History::Previewing)
                }
                _ => Err(Error::Invalid),
            },
            History::Loading(job) | History::Updating(job) => match job.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => Err(Error::Offline),
                Ok(Err(e)) => Err(e),
                Ok(Ok(c)) if c.belongs_to(&account) => Ok(History::Ready(
                    NEXT_REVIEW.fetch_add(1, Ordering::Relaxed),
                    c,
                )),
                Ok(Ok(_)) => Err(Error::Conflict),
            },
            History::Previewing(job) => match job.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => Err(Error::Offline),
                Ok(Err(e)) => Err(e),
                Ok(Ok(p)) if p.belongs_to(&account) => {
                    self.history = None;
                    if self.restore(
                        &account,
                        p.preferences().clone(),
                        p.version().revision,
                        p.current_revision(),
                    ) {
                        return true;
                    }
                    Err(Error::Conflict)
                }
                Ok(Ok(_)) => Err(Error::Conflict),
            },
            History::Ready(..) | History::Failed(_) => return false,
        };
        self.history = Some(result.unwrap_or_else(|e| {
            History::Failed(match e {
                Error::Offline => Status::Offline,
                Error::Limited => Status::Limited,
                Error::Invalid => Status::Invalid,
                Error::Missing | Error::Conflict => Status::Outdated,
                Error::Code => Status::Expired,
            })
        }));
        true
    }
}
