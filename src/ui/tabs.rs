//! The open tabs, scratches before files. There is always at least one.

use std::io;
use std::path::PathBuf;

use super::document::{Document, Origin, SAMPLE};
use super::playground::Playground;
use super::session::SavedTab;

pub type TabId = u64;

pub struct Tab {
    pub id: TabId,
    pub document: Document,
    pub playground: Playground,
}

pub struct Tabs {
    list: Vec<Tab>,
    active: usize,
    next_id: TabId,
}

impl Tabs {
    /// `None` when there is nothing to restore.
    pub fn restore(saved: Vec<SavedTab>, active: usize) -> Option<Self> {
        let mut tabs = Self::empty();
        for tab in saved {
            tabs.add(Document::restore(tab));
        }
        tabs.active = active.min(tabs.list.len().checked_sub(1)?);
        Some(tabs)
    }

    /// Opens `files`, plus the sample when that leaves nothing to show.
    pub fn first_launch(files: Vec<PathBuf>) -> (Self, Vec<(PathBuf, io::Error)>) {
        let mut tabs = Self::empty();
        let failed = tabs.open(files);
        if tabs.list.is_empty() {
            tabs.add_scratch(SAMPLE);
        }
        (tabs, failed)
    }

    fn empty() -> Self {
        Self {
            list: Vec::new(),
            active: 0,
            next_id: 0,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Tab> {
        self.list.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Tab> {
        self.list.iter_mut()
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn active(&self) -> &Tab {
        &self.list[self.active]
    }

    pub fn active_mut(&mut self) -> &mut Tab {
        &mut self.list[self.active]
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.list.iter_mut().find(|tab| tab.id == id)
    }

    fn add(&mut self, document: Document) {
        let id = self.next_id;
        self.next_id += 1;
        self.list.push(Tab {
            id,
            document,
            playground: Playground::new(),
        });
        self.arrange();
        self.select_id(id);
    }

    /// Call it when a scratch may have become a file. The same tab stays active.
    pub fn arrange(&mut self) {
        let active = self.list[self.active].id;
        self.list.sort_by_key(|tab| tab.document.path().is_some());
        self.select_id(active);
    }

    pub fn add_scratch(&mut self, text: &str) {
        let taken = |number| {
            let is = |tab: &Tab| matches!(tab.document.origin, Origin::Scratch(n) if n == number);
            self.list.iter().any(is)
        };
        let free = (1..).find(|number| !taken(*number));
        self.add(Document::scratch(free.unwrap_or(1), text));
    }

    /// Opens each file, or goes to its tab when it is open already. Returns the ones that failed.
    pub fn open(&mut self, paths: Vec<PathBuf>) -> Vec<(PathBuf, io::Error)> {
        let mut failed = Vec::new();
        for path in paths {
            let path = std::path::absolute(&path).unwrap_or(path);
            let open = |tab: &Tab| tab.document.path() == Some(&path);
            if let Some(index) = self.list.iter().position(open) {
                self.active = index;
                continue;
            }
            match Document::open(path.clone()) {
                Ok(document) => self.add(document),
                Err(error) => failed.push((path, error)),
            }
        }
        failed
    }

    pub fn close(&mut self, id: TabId) {
        let Some(index) = self.list.iter().position(|tab| tab.id == id) else {
            return;
        };
        self.list.remove(index);
        if index < self.active || self.active == self.list.len() {
            self.active = self.active.saturating_sub(1);
        }
        if self.list.is_empty() {
            self.add_scratch("");
        }
    }

    pub fn select(&mut self, index: usize) {
        if index < self.list.len() {
            self.active = index;
        }
    }

    pub fn select_id(&mut self, id: TabId) {
        if let Some(index) = self.list.iter().position(|tab| tab.id == id) {
            self.active = index;
        }
    }

    pub fn next(&mut self) {
        self.active = (self.active + 1) % self.list.len();
    }

    pub fn previous(&mut self) {
        self.active = (self.active + self.list.len() - 1) % self.list.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratches(count: usize) -> Tabs {
        let mut tabs = Tabs::empty();
        for _ in 0..count {
            tabs.add_scratch("");
        }
        tabs
    }

    fn titles(tabs: &Tabs) -> Vec<String> {
        tabs.iter().map(|tab| tab.document.title()).collect()
    }

    fn close(tabs: &mut Tabs, index: usize) {
        tabs.close(tabs.list[index].id);
    }

    #[test]
    fn closing_keeps_a_neighbour_active() {
        let mut tabs = scratches(3);
        tabs.select(1);
        close(&mut tabs, 0);
        assert_eq!(tabs.active().document.title(), "Untitled 2");
        close(&mut tabs, 0);
        assert_eq!(tabs.active().document.title(), "Untitled 3");
        close(&mut tabs, 0);
        assert_eq!(titles(&tabs), ["Untitled 1"]);
    }

    #[test]
    fn new_tabs_reuse_free_numbers() {
        let mut tabs = scratches(3);
        close(&mut tabs, 1);
        tabs.add_scratch("");
        assert_eq!(titles(&tabs), ["Untitled 1", "Untitled 3", "Untitled 2"]);
    }

    #[test]
    fn next_and_previous_wrap_around() {
        let mut tabs = scratches(3);
        tabs.next();
        assert_eq!(tabs.active_index(), 0);
        tabs.previous();
        assert_eq!(tabs.active_index(), 2);
        tabs.select(9);
        assert_eq!(tabs.active_index(), 2);
    }

    #[test]
    fn a_file_opens_once_and_a_missing_one_is_reported() {
        let path = std::env::temp_dir().join(format!("rust-runjs-{}-once.js", std::process::id()));
        std::fs::write(&path, "1").unwrap();
        let missing = path.with_extension("missing");
        let (mut tabs, failed) = Tabs::first_launch(vec![path.clone(), missing.clone()]);
        assert_eq!(tabs.iter().count(), 1);
        assert_eq!(failed[0].0, missing);

        tabs.add_scratch("");
        assert!(tabs.open(vec![path.clone()]).is_empty());
        assert_eq!(tabs.iter().count(), 2);
        assert_eq!(tabs.active().document.path(), Some(path.as_path()));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn scratches_come_before_files() {
        let path = std::env::temp_dir().join(format!("rust-runjs-{}-order.js", std::process::id()));
        std::fs::write(&path, "1").unwrap();
        let (mut tabs, _) = Tabs::first_launch(vec![path.clone()]);
        tabs.add_scratch("a");
        tabs.add_scratch("b");
        let titles =
            |tabs: &Tabs| -> Vec<_> { tabs.iter().map(|tab| tab.document.title()).collect() };
        let name = path.file_name().unwrap().to_str().unwrap();
        assert_eq!(titles(&tabs), ["Untitled 1", "Untitled 2", name]);

        tabs.select(0);
        tabs.active_mut().document.save_as(path.clone()).unwrap();
        tabs.arrange();
        assert_eq!(titles(&tabs), ["Untitled 2", name, name]);
        assert_eq!(tabs.active().document.text, "a");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_session_survives_a_round_trip() {
        let (mut tabs, _) = Tabs::first_launch(vec![]);
        tabs.add_scratch("mine");
        tabs.select(0);
        let saved: Vec<_> = tabs.iter().map(|tab| tab.document.to_saved()).collect();
        let restored = Tabs::restore(saved.clone(), 0).unwrap();
        assert_eq!(restored.active().document.text, SAMPLE);
        let again: Vec<_> = restored.iter().map(|tab| tab.document.to_saved()).collect();
        assert_eq!(again, saved);
        assert!(Tabs::restore(vec![], 0).is_none());
    }
}
