//! Account-scoped preference synchronization, shared by desktop, iOS and Android.
//!
//! Create an Engine with a device-private [Record]. Call [Engine::poll] after
//! account, visibility or setting changes and at [Engine::next_wake]. Invoke
//! [Engine::request] on "Sync now", and use a [Review]'s ID for decisions.
//! Persist the record with the local settings after changes. Before uploading,
//! service [Engine::pending_checkpoint] and report the storage receipt with
//! [Engine::finish_checkpoint]. Only [View] is for display. Never put the
//! record into exports or a second device's state.
mod history;
mod merge;
use crate::{
    cloud::{self, Account, Action, Error, Reply},
    preferences::Preferences,
};
use history::History;
pub use history::{HistoryAction, HistoryView};
pub use merge::{Change, Device, Import, Reason, Review, Side, Value};
use merge::{Head, Plan};
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::TryRecvError,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

static NEXT_REVIEW: AtomicU64 = AtomicU64::new(1);
const DEBOUNCE: Duration = Duration::from_secs(3);
const RETRY_SECONDS: [u64; 3] = [15, 60, 300];

/// Local only. Use one slot per installation/workspace, never a shared backup.
/// A re-login can only reuse this after a successful server authentication.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    owner: String,
    platform: String,
    automatic: bool,
    shortcuts: bool,
    base: Option<Baseline>,
    // The next revision a write from this installation may have created.
    // Never replay the request after a restart. Compare the live head first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_revision: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Baseline {
    prefs: Preferences,
    revision: u64,
    synced_at: u64,
}

impl Record {
    fn valid_for(&self, owner: &str, device: Device) -> bool {
        self.owner == owner
            && self.platform == device.platform()
            && (!self.shortcuts || device.supports_keys())
            && self
                .pending_revision
                .is_none_or(|n| (1..1_000_000_000_000_000).contains(&n))
            && self.base.as_ref().is_none_or(|b| {
                b.revision > 0
                    && b.revision < 1_000_000_000_000_000
                    && b.prefs.valid()
                    && b.prefs
                        .shortcuts
                        .keys()
                        .all(|os| self.shortcuts && os == device.platform())
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    SignedOut,
    Idle,
    Checking,
    Uploading,
    Review,
    Synced,
    Changed,
    Offline,
    Limited,
    Invalid,
    Expired,
    ApplyFailed,
    Recheck,
    Outdated,
}

/// No account IDs, other platforms' keys, credentials or local paths.
#[derive(Serialize)]
pub struct View<'a> {
    pub status: Status,
    pub revision: Option<u64>,
    pub synced_at: Option<u64>,
    pub automatic: bool,
    pub shortcuts: bool,
    pub pending_local: bool,
    pub review: Option<&'a Review>,
    pub can_confirm: bool,
    pub history: Option<HistoryView<'a>>,
}

struct Job {
    result: cloud::Job,
    cancel: Option<tokio::task::AbortHandle>,
}
impl Drop for Job {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.abort();
        }
    }
}

enum Read {
    Compare,
    Recheck,
    Confirm(Box<Plan>),
    Restore { snapshot: Head, expected: u64 },
}
enum Request {
    Fetch(Read),
    Store {
        revision: u64,
        result: Preferences,
        unresolved_keys: bool,
        stale: bool,
        restoring: bool,
    },
}

impl Request {
    fn restoring(&self) -> bool {
        match self {
            Self::Fetch(Read::Restore { .. }) => true,
            Self::Fetch(Read::Confirm(plan)) => plan.history.is_some(),
            Self::Store { restoring, .. } => *restoring,
            _ => false,
        }
    }
}
enum Stage {
    Rest(Status),
    Queued(Read),
    Checkpoint {
        ticket: Option<u64>,
        action: Box<Action>,
        request: Request,
    },
    Waiting {
        job: Job,
        request: Request,
    },
    Review(Box<Plan>),
}

pub struct Engine {
    device: Device,
    session: Option<Arc<Account>>,
    record: Option<Record>,
    local: Option<Preferences>,
    stage: Stage,
    history: Option<History>,
    foreground: bool,
    due: Option<Instant>,
    retries: usize,
    recheck: bool,
}

impl Engine {
    pub fn new(device: Device, saved: Option<Record>) -> Self {
        Self {
            device,
            session: None,
            record: saved,
            local: None,
            stage: Stage::Rest(Status::SignedOut),
            history: None,
            foreground: false,
            due: None,
            retries: 0,
            recheck: false,
        }
    }

    /// Return this to device-local storage. If None, delete any saved copy.
    pub fn record(&self) -> Option<&Record> {
        self.record.as_ref()
    }

    /// After poll(), persist this record and the current local settings
    /// atomically in their existing store. Start one save per ticket, even
    /// when the previous attempt targeted the same revision. Do not use a
    /// queued write as a receipt. No cloud write is sent while this is pending.
    pub fn pending_checkpoint(&self) -> Option<(u64, &Record)> {
        if let Stage::Checkpoint {
            ticket: Some(id), ..
        } = &self.stage
        {
            Some((*id, self.record.as_ref()?))
        } else {
            None
        }
    }

    /// Report the durable save result, then poll() again with the latest
    /// account, visibility and preferences. Reject duplicate or stale receipts.
    pub fn finish_checkpoint(&mut self, id: u64, saved: bool) -> bool {
        let Stage::Checkpoint { ticket, .. } = &mut self.stage else {
            return false;
        };
        if *ticket != Some(id) {
            return false;
        }
        if saved {
            *ticket = None;
        } else {
            self.stage = Stage::Rest(Status::ApplyFailed);
            self.due = None;
        }
        true
    }

    /// Call explicitly on sign-out even when offline or restoration failed.
    pub fn clear(&mut self) {
        *self = Self::new(self.device, None);
    }
    fn bind(&mut self, owner: &str) {
        if self
            .record
            .as_ref()
            .is_none_or(|r| !r.valid_for(owner, self.device))
        {
            self.record = Some(Record {
                owner: owner.into(),
                platform: self.device.platform().into(),
                automatic: false,
                shortcuts: self.device.supports_keys(),
                base: None,
                pending_revision: None,
            });
        }
        self.stage = Stage::Rest(Status::Idle);
        self.history = None;
        self.local = None;
        self.foreground = false;
        self.retries = 0;
        self.recheck = false;
        self.due = None;
    }
    fn baseline(&self) -> Option<&Baseline> {
        self.record.as_ref().and_then(|r| r.base.as_ref())
    }
    fn device(&self) -> Device {
        self.device
            .scope(self.record.as_ref().is_some_and(|r| r.shortcuts))
    }
    fn automatic(&self) -> bool {
        self.record.as_ref().is_some_and(|r| r.automatic)
    }

    pub fn status(&self) -> Status {
        match &self.stage {
            Stage::Rest(s) => *s,
            Stage::Checkpoint { .. }
            | Stage::Waiting {
                request: Request::Store { .. },
                ..
            } => Status::Uploading,
            Stage::Queued(_) | Stage::Waiting { .. } => Status::Checking,
            Stage::Review(_) => Status::Review,
        }
    }
    pub fn review(&self) -> Option<&Review> {
        if let Stage::Review(plan) = &self.stage {
            Some(&plan.review)
        } else {
            None
        }
    }
    pub fn view(&self) -> View<'_> {
        let bound = !matches!(self.status(), Status::SignedOut | Status::Expired);
        let base = self.baseline().filter(|_| bound);
        View {
            status: self.status(),
            revision: base.map(|b| b.revision),
            synced_at: base.map(|b| b.synced_at),
            automatic: bound && self.automatic(),
            shortcuts: bound && self.device().supports_keys(),
            pending_local: bound && base.is_some_and(|b| self.local.as_ref() != Some(&b.prefs)),
            review: self.review(),
            can_confirm: self.review().is_some_and(Review::ready),
            history: self.history.as_ref().map(History::view),
        }
    }

    /// Only running requests and finite timers need a wake-up. Entering the
    /// foreground is an explicit event. There is no periodic network poll.
    pub fn next_wake(&self) -> Option<Duration> {
        if !self.foreground {
            return None;
        }
        if let Some(history) = &self.history {
            return history.next_wake();
        }
        match self.stage {
            Stage::Queued(_) | Stage::Checkpoint { ticket: None, .. } => Some(Duration::ZERO),
            Stage::Checkpoint {
                ticket: Some(_), ..
            } => None,
            Stage::Waiting { .. } => Some(Duration::from_millis(150)),
            Stage::Rest(_) => self
                .due
                .map(|t| t.saturating_duration_since(Instant::now())),
            Stage::Review(_) => None,
        }
    }

    fn queue(&mut self, action: Read) {
        self.due = None;
        self.stage = Stage::Queued(action);
    }

    /// A policy change must not turn a history restore into a normal sync.
    fn rebase(&mut self) {
        let mode = match &self.stage {
            Stage::Review(plan)
            | Stage::Queued(Read::Confirm(plan))
            | Stage::Waiting {
                request: Request::Fetch(Read::Confirm(plan)),
                ..
            } if plan.history.is_some() => Read::Restore {
                snapshot: plan.history.clone().unwrap(),
                expected: plan.review.revision,
            },
            Stage::Queued(Read::Restore { snapshot, expected })
            | Stage::Waiting {
                request: Request::Fetch(Read::Restore { snapshot, expected }),
                ..
            } => Read::Restore {
                snapshot: snapshot.clone(),
                expected: *expected,
            },
            _ => Read::Recheck,
        };
        self.queue(mode);
    }

    /// Start a comparison on the next foreground poll. A second button tap
    /// cannot run a parallel write or clear a pending decision.
    pub fn request(&mut self) -> bool {
        if self.history.is_some()
            || !matches!(self.stage, Stage::Rest(_))
            || matches!(self.status(), Status::SignedOut | Status::Expired)
        {
            return false;
        }
        self.retries = 0;
        self.queue(Read::Compare);
        true
    }

    /// Stage an already decoded historical snapshot for explicit review.
    /// The version shown in the history list must still be the current head.
    /// Pass the session used to fetch the historical data, not whichever
    /// account is visible when the response happens to arrive.
    pub(crate) fn restore(
        &mut self,
        account: &Arc<Account>,
        snapshot: Preferences,
        version: u64,
        head: u64,
    ) -> bool {
        account.is_active()
            && self
                .session
                .as_ref()
                .is_some_and(|a| a.same_session(account))
            && self.queue_restore(snapshot, version, head)
    }
    fn queue_restore(&mut self, snapshot: Preferences, version: u64, head: u64) -> bool {
        if self.history.is_some()
            || !snapshot.valid()
            || version == 0
            || version >= head
            || !matches!(self.stage, Stage::Rest(_))
            || matches!(self.status(), Status::SignedOut | Status::Expired)
        {
            return false;
        }
        self.queue(Read::Restore {
            snapshot: Head {
                revision: version,
                prefs: snapshot,
            },
            expected: head,
        });
        true
    }

    pub fn set_automatic(&mut self, enabled: bool) -> bool {
        if self.history.is_some() || matches!(self.status(), Status::SignedOut | Status::Expired) {
            return false;
        }
        let Some(r) = &mut self.record else {
            return false;
        };
        if r.automatic == enabled {
            return false;
        }
        r.automatic = enabled;
        self.retries = 0;
        self.due = None;
        if enabled && matches!(self.stage, Stage::Rest(_)) {
            self.request();
        }
        if !enabled && matches!(self.status(), Status::Checking | Status::Uploading) {
            self.cancel();
        }
        true
    }

    /// A disabled OS group is removed from both directions and from the
    /// checkpoint. Re-enabling it compares against the current cloud copy.
    pub fn set_shortcuts(&mut self, enabled: bool) -> bool {
        if self.history.is_some()
            || !self.device.supports_keys()
            || matches!(
                self.status(),
                Status::SignedOut | Status::Expired | Status::Uploading
            )
        {
            return false;
        }
        let Some(record) = &mut self.record else {
            return false;
        };
        if enabled == record.shortcuts {
            return false;
        }
        record.shortcuts = enabled;
        if let Some(b) = &mut record.base {
            b.prefs.shortcuts.clear();
        }
        self.local = None;
        if !matches!(self.stage, Stage::Rest(_)) || record.automatic {
            self.rebase();
        }
        true
    }

    /// None applies one decision to all offered fields. Missing cloud values
    /// cannot overwrite current local settings.
    pub fn choose(&mut self, id: u64, field: Option<&str>, side: Side) -> bool {
        let Stage::Review(plan) = &mut self.stage else {
            return false;
        };
        plan.review.id == id && plan.select(field, side)
    }
    pub fn confirm(&mut self, id: u64) -> bool {
        if !self.review().is_some_and(|r| r.id == id && r.ready()) {
            return false;
        }
        let Stage::Review(plan) = std::mem::replace(&mut self.stage, Stage::Rest(Status::Idle))
        else {
            unreachable!()
        };
        // Re-read before applying a download-only choice too. If-Match alone
        // protects only the paths that result in a PUT.
        self.queue(Read::Confirm(plan));
        true
    }
    pub fn cancel(&mut self) {
        if matches!(self.stage, Stage::Rest(_)) {
            self.due = None;
            return;
        }
        self.due = None;
        self.stage = Stage::Rest(if self.status() == Status::Uploading {
            self.recheck = true;
            Status::Recheck
        } else {
            Status::Idle
        });
    }

    /// Feed the current authenticated session and current local settings.
    /// The callback must atomically apply *only* the supplied fields and
    /// return true on success. Absent shortcut groups must be left untouched.
    /// Changes made during a network request invalidate its application.
    /// Returns true on observable activity (including record changes).
    pub fn poll(
        &mut self,
        account: Option<&Arc<Account>>,
        local: &Preferences,
        foreground: bool,
        apply: impl FnOnce(&Preferences) -> bool,
    ) -> bool {
        let Some(account) = account.filter(|v| v.is_active()) else {
            if self.session.is_some() {
                self.clear();
                return true;
            }
            return false;
        };
        let attached = self
            .session
            .as_ref()
            .is_none_or(|a| !a.same_session(account));
        if attached {
            if self.session.is_some() {
                self.clear();
            }
            self.bind(&account.profile().id);
            self.session = Some(account.clone());
        }
        let history_changed = foreground && self.poll_history();
        let changed = self.advance(
            Instant::now(),
            local,
            foreground,
            |action| {
                let (result, handle) = cloud::start_cancellable(account, action)?;
                Ok(Job {
                    result,
                    cancel: Some(handle),
                })
            },
            |p| account.is_active() && apply(p),
        );
        if !account.is_active() || self.status() == Status::Expired {
            self.clear();
            self.stage = Stage::Rest(Status::Expired);
            return true;
        }
        attached || changed || history_changed
    }

    fn advance(
        &mut self,
        now: Instant,
        raw: &Preferences,
        foreground: bool,
        start: impl FnOnce(Action) -> Result<Job, Error>,
        apply: impl FnOnce(&Preferences) -> bool,
    ) -> bool {
        let entered = foreground && !self.foreground;
        let suspended = !foreground && self.foreground;
        self.foreground = foreground;
        if suspended && matches!(self.stage, Stage::Waiting { .. }) {
            // An old GET may be hours out of date when this app returns.
            // Restart reads on resume. Wait for an in-flight PUT before
            // checking its outcome, without applying an obsolete snapshot.
            let prior = std::mem::replace(&mut self.stage, Stage::Rest(Status::Idle));
            self.stage = match prior {
                Stage::Waiting {
                    request: Request::Fetch(read),
                    ..
                } => Stage::Queued(read),
                Stage::Waiting { job, mut request } => {
                    if let Request::Store { stale, .. } = &mut request {
                        *stale = true;
                    }
                    Stage::Waiting { job, request }
                }
                _ => unreachable!(),
            }
        }
        let device = self.device();
        let local = device.project(raw);
        let changed = self.local.as_ref() != Some(local.as_ref());
        let edited = changed && self.local.is_some();
        if (suspended || edited) && matches!(self.stage, Stage::Checkpoint { .. }) {
            // Even a successful save receipt must not release an obsolete plan.
            self.cancel();
        }
        if changed {
            if !local.valid() {
                if self.status() == Status::Invalid && self.local.is_none() {
                    return false;
                }
                self.stage = Stage::Rest(Status::Invalid);
                self.due = None;
                self.local = None;
                return true;
            }
            self.local = Some(local.as_ref().clone());
            if let Stage::Waiting {
                request: Request::Store { stale, .. },
                ..
            } = &mut self.stage
            {
                // Serialize the next GET after the PUT finishes. Its result
                // must never overwrite edits made while it was in flight.
                *stale = true;
                self.recheck = true;
            } else if matches!(self.stage, Stage::Review(_))
                || matches!(&self.stage, Stage::Waiting { request, .. } if request.restoring())
            {
                self.rebase();
            } else if edited && matches!(self.stage, Stage::Waiting { .. }) {
                self.recheck = true;
                self.stage = Stage::Rest(Status::Recheck);
                self.due = Some(now + DEBOUNCE);
            } else if matches!(self.stage, Stage::Rest(_)) {
                self.stage = Stage::Rest(match self.baseline() {
                    _ if self.pending_revision().is_some() => Status::Recheck,
                    Some(b) if &b.prefs == local.as_ref() => Status::Synced,
                    Some(_) => Status::Changed,
                    None => Status::Idle,
                });
                if edited && (self.automatic() || self.due.is_some()) {
                    self.due = Some(now + DEBOUNCE);
                }
            }
        }
        if !foreground {
            return changed || suspended;
        }
        if entered && self.automatic() && matches!(self.stage, Stage::Rest(_)) && self.due.is_none()
        {
            self.due = Some(now);
        }
        if self.history.is_some() {
            return changed;
        }
        if self.due.is_some_and(|due| now >= due) && matches!(self.stage, Stage::Rest(_)) {
            self.queue(Read::Compare);
        }
        if matches!(
            self.stage,
            Stage::Rest(_)
                | Stage::Review(_)
                | Stage::Checkpoint {
                    ticket: Some(_),
                    ..
                }
        ) {
            return changed;
        }
        let stage = std::mem::replace(&mut self.stage, Stage::Rest(Status::Idle));
        match stage {
            Stage::Queued(mode) => self.launch(Request::Fetch(mode), start(Action::Download), now),
            Stage::Checkpoint {
                ticket: None,
                action,
                request,
            } => self.launch(request, start(*action), now),
            Stage::Waiting { job, request } => {
                let result = match job.result.try_recv() {
                    Ok(value) => value,
                    Err(TryRecvError::Disconnected) => Err(Error::Offline),
                    Err(TryRecvError::Empty) => {
                        self.stage = Stage::Waiting { job, request };
                        return changed;
                    }
                };
                match (request, result) {
                    (
                        Request::Fetch(mode),
                        Ok(Reply {
                            revision,
                            preferences: Some(prefs),
                        }),
                    ) if revision > 0 && prefs.valid() => {
                        self.compare(
                            mode,
                            local.into_owned(),
                            Some(Head { prefs, revision }),
                            apply,
                        );
                    }
                    (Request::Fetch(mode), Err(Error::Missing)) => {
                        self.compare(mode, local.into_owned(), None, apply);
                    }
                    (Request::Store { stale: true, .. }, Ok(_)) => self.queue(Read::Recheck),
                    (
                        Request::Store {
                            revision,
                            result,
                            unresolved_keys,
                            ..
                        },
                        Ok(response),
                    ) if response.revision == revision && response.preferences.is_none() => {
                        self.complete(&local, result, revision, unresolved_keys, apply);
                    }
                    (request, Err(e)) if request.restoring() => {
                        // Never turn a rejected restore into an ordinary write.
                        self.recheck = true;
                        self.fail(e, now);
                        self.due = None;
                    }
                    (Request::Store { .. }, Err(Error::Conflict)) => self.queue(Read::Recheck),
                    (request, Err(e)) => {
                        self.recheck |= !matches!(request, Request::Fetch(Read::Compare));
                        self.fail(e, now);
                    }
                    _ => self.fail(Error::Invalid, now),
                }
            }
            _ => unreachable!(),
        }
        true
    }

    fn launch(&mut self, request: Request, job: Result<Job, Error>, now: Instant) {
        match job {
            Ok(job) => self.stage = Stage::Waiting { request, job },
            Err(e) => {
                self.recheck |= !matches!(request, Request::Fetch(Read::Compare));
                self.fail(e, now);
                if request.restoring() {
                    self.due = None;
                }
            }
        }
    }

    fn fail(&mut self, error: Error, now: Instant) {
        self.due = None;
        if error == Error::Offline
            && self.automatic()
            && let Some(seconds) = RETRY_SECONDS.get(self.retries)
        {
            self.retries += 1;
            self.due = Some(now + Duration::from_secs(*seconds));
        }
        self.stage = Stage::Rest(match error {
            Error::Code => Status::Expired,
            Error::Offline => Status::Offline,
            Error::Limited => Status::Limited,
            Error::Invalid => Status::Invalid,
            Error::Conflict | Error::Missing => Status::Outdated,
        });
    }

    fn pending_revision(&self) -> Option<u64> {
        self.record.as_ref()?.pending_revision
    }

    fn compare(
        &mut self,
        mode: Read,
        local: Preferences,
        head: Option<Head>,
        apply: impl FnOnce(&Preferences) -> bool,
    ) {
        let n = head.as_ref().map_or(0, |h| h.revision);
        let base = self.baseline();
        if n != 0 && base.is_some_and(|b| n < b.revision) {
            self.stage = Stage::Rest(Status::Outdated);
            return;
        }
        let mut recheck =
            self.recheck || self.pending_revision().is_some() || matches!(mode, Read::Recheck);
        let history = match mode {
            Read::Confirm(plan) => {
                if plan.local == local
                    && n == plan.review.revision
                    && plan.head.as_ref().map(|h| &h.prefs) == head.as_ref().map(|h| &h.prefs)
                {
                    self.commit(*plan, apply);
                    return;
                }
                if plan.review.history_revision.is_some() {
                    self.stage = Stage::Rest(Status::Outdated);
                    return;
                }
                recheck = true;
                None
            }
            Read::Restore { snapshot, expected } => {
                if expected != n {
                    self.stage = Stage::Rest(Status::Outdated);
                    return;
                }
                Some(snapshot)
            }
            Read::Compare | Read::Recheck => None,
        };
        let review_id = NEXT_REVIEW.fetch_add(1, Ordering::Relaxed);
        let mut plan = Plan::new(
            self.device(),
            local,
            head,
            base.map(|b| &b.prefs),
            history,
            review_id,
        );
        if recheck
            && !plan.review.changes.is_empty()
            && n != 0
            && plan.review.history_revision.is_none()
        {
            plan.review.reason = Reason::Changed;
        }
        let ordinary = plan.review.reason == Reason::Conflict;
        let same = plan.review.changes.is_empty() && plan.review.reason != Reason::Restore;
        if (ordinary || same) && plan.review.ready() {
            self.commit(plan, apply);
        } else {
            self.stage = Stage::Review(Box::new(plan));
        }
    }

    fn commit(&mut self, plan: Plan, apply: impl FnOnce(&Preferences) -> bool) {
        let prefs = plan.candidate();
        let version = plan.review.revision;
        if let Some(payload) = plan.upload(&prefs) {
            let action = if let Some(source) = &plan.history {
                Action::Restore {
                    preferences: payload,
                    source: source.revision,
                    head: version,
                }
            } else if version == 0 {
                Action::Create(payload)
            } else {
                Action::Upload(payload, version)
            };
            self.record.as_mut().expect("bound record").pending_revision = Some(version + 1);
            self.stage = Stage::Checkpoint {
                ticket: Some(NEXT_REVIEW.fetch_add(1, Ordering::Relaxed)),
                action: Box::new(action),
                request: Request::Store {
                    revision: version + 1,
                    result: prefs,
                    unresolved_keys: plan.unresolved_keys(),
                    stale: false,
                    restoring: plan.history.is_some(),
                },
            };
        } else {
            self.complete(&plan.local, prefs, version, plan.unresolved_keys(), apply)
        }
    }

    fn complete(
        &mut self,
        before: &Preferences,
        prefs: Preferences,
        revision: u64,
        unresolved_keys: bool,
        apply: impl FnOnce(&Preferences) -> bool,
    ) {
        if &prefs != before {
            // Unchanged keys are never part of the local write, including
            // when an archive omitted this device's platform entirely.
            let mut updates = prefs.clone();
            if updates.shortcuts == before.shortcuts {
                updates.shortcuts.clear();
            }
            if !apply(&updates) {
                self.recheck = true;
                self.stage = Stage::Rest(Status::ApplyFailed);
                return;
            }
        }
        let mut agreed = prefs.clone();
        if unresolved_keys {
            agreed.shortcuts.clear();
        }
        self.local = Some(prefs);
        let synced_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        // Store the new baseline and retire its intent in one local snapshot.
        // A GET at the old revision can race a delayed PUT: retain protection
        // until that revision is superseded, even if both copies agree today.
        let record = self.record.as_mut().expect("bound record");
        record.pending_revision = record.pending_revision.filter(|n| *n > revision);
        record.base = Some(Baseline {
            prefs: agreed,
            revision,
            synced_at,
        });
        self.stage = Stage::Rest(if unresolved_keys {
            Status::Changed
        } else {
            Status::Synced
        });
        self.recheck = false;
        self.retries = 0;
        self.due = None;
    }
}

#[cfg(test)]
mod tests;
