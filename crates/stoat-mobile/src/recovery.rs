//! Unmatched drafts stay in this pairing's private store. Only the author can
//! inspect or discard one. They are never made selectable as live terminals.
use super::{Mobile, model::DraftPreview};

impl Mobile {
    pub(super) fn refresh_recoveries(&mut self) {
        let ids: Vec<_> = self
            .local
            .panes
            .iter()
            .filter(|(id, p)| {
                !id.contains('/')
                    && p.submitted.is_none()
                    && !p.draft.is_empty()
                    && !self.panes.contains_key(*id)
            })
            .map(|(id, _)| id.clone())
            .collect();
        if ids != self.data.recoverable {
            self.data.recoverable = ids;
            if self
                .data
                .preview
                .as_ref()
                .is_some_and(|p| !self.data.recoverable.contains(&p.id))
            {
                self.data.preview = None;
            }
            self.changed();
        }
    }
    pub(super) fn review_draft(&mut self, id: String, discard: bool) {
        let prior = self.data.preview.take();
        if self.data.connection == "connected"
            && self.data.recoverable.contains(&id)
            && !self.panes.contains_key(&id)
            && let Some(saved) = self.local.panes.get(&id)
        {
            if !discard {
                self.data.preview = Some(DraftPreview {
                    id,
                    text: saved.draft.clone(),
                });
            } else if prior.is_some_and(|old| old.id == id && old.text == saved.draft) {
                self.local.panes.remove(&id);
                self.refresh_recoveries();
                self.save();
            }
        }
        self.changed();
    }
}
