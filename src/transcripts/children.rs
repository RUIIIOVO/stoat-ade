//! Follow the selected child only. Child events never attach or write to a PTY.
use super::{Cursor, Entry, Transcripts};
use stoat_herdr::Terminal;

#[derive(Clone, Debug)]
pub(crate) struct Watch {
    pub window: u64,
    pub address: String,
    pub created: u64,
    pub key: String,
}

#[derive(Default)]
pub(crate) struct ChildReader {
    current: Option<(u64, Cursor)>,
}

impl ChildReader {
    pub(crate) fn reset(&mut self) {
        self.current = None;
    }
    pub(crate) fn catching_up(&self) -> bool {
        self.current.as_ref().is_some_and(|(_, c)| c.more)
    }
    pub(crate) fn update(
        &mut self,
        watch: &Watch,
        t: &Terminal,
        parents: &Transcripts,
    ) -> Option<Vec<Entry>> {
        let parent = parents.cursors.get(&t.address)?;
        if t.created_ms != watch.created
            || parent.created != watch.created
            || t.address != watch.address
            || parent.launch != t.launch_id()?
            || parent.thread != t.thread
        {
            return None;
        }
        if !parent
            .log
            .entries
            .iter()
            .any(|e| matches!(e,Entry::Agent{id,..} if id==&watch.key))
        {
            return None;
        }
        let native = match t.agent.as_deref()? {
            "codex" => &watch.key,
            "claude" => parent.log.agent_ids.get(&watch.key)?,
            _ => return None,
        };
        if self.current.as_ref().is_none_or(|(window, cursor)| {
            *window != watch.window
                || cursor.created != watch.created
                || cursor.child.as_ref() != Some(native)
        }) {
            let path = t.child_log(native)?;
            self.current = Some((
                watch.window,
                Cursor {
                    created: t.created_ms,
                    launch: parent.launch.clone(),
                    agent: parent.agent.clone(),
                    path,
                    thread: (parent.agent == "codex").then(|| native.clone()),
                    child: Some(native.clone()),
                    ..Default::default()
                },
            ));
        }
        let (_, cursor) = self.current.as_mut()?;
        match cursor.read_updates() {
            Ok(true) => Some(cursor.log.entries.clone()),
            Ok(false) => None,
            Err(_) => {
                self.reset();
                Some(Vec::new())
            }
        }
    }
}
