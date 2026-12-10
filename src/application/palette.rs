use super::{Command, CommandScope, Key, Named};
use crate::domain::{ProviderId, ResourceTarget};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaletteEntry {
    pub id: &'static str,
    pub recent: bool,
    pub command: Command,
    pub key: String,
    pub description: String,
    pub scope_label: String,
    /// Character indices, rather than byte offsets, for terminal highlighting.
    pub matched_description: Vec<usize>,
    pub matched_id: Vec<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandPalette {
    pub target: String,
    pub(super) provider_id: Option<ProviderId>,
    pub(super) resource_target: Option<ResourceTarget>,
    pub scope: CommandScope,
    pub query: String,
    pub selected: usize,
    pub total: usize,
    pub entries: Vec<PaletteEntry>,
}

impl CommandPalette {
    pub(super) fn edit(&mut self, key: Key) {
        match key {
            key if key == Key::named(Named::Up) => self.selected = self.selected.saturating_sub(1),
            key if key == Key::named(Named::Down) => {
                self.selected = (self.selected + 1).min(self.entries.len().saturating_sub(1))
            }
            key if key == Key::named(Named::Tab) => {
                if let Some(entry) = self.entries.get(self.selected) {
                    self.query = entry.description.clone();
                    self.selected = 0;
                }
            }
            key if key == Key::named(Named::Backspace) => {
                self.query.pop();
                self.selected = 0;
            }
            key => {
                if let Some(character) = key.text_character() {
                    self.query.push(character);
                    self.selected = 0;
                }
            }
        }
    }

    pub(super) fn search(&mut self, entries: Vec<PaletteEntry>) {
        self.total = entries.len();
        let mut ranked = entries
            .into_iter()
            .filter_map(|mut entry| {
                let description = fuzzy_match(&entry.description, &self.query);
                let id = fuzzy_match(entry.id, &self.query);
                let rank = description
                    .as_ref()
                    .map(|(rank, _)| *rank)
                    .into_iter()
                    .chain(id.as_ref().map(|(rank, _)| *rank))
                    .min()?;
                entry.matched_description = description
                    .map(|(_, positions)| positions)
                    .unwrap_or_default();
                entry.matched_id = id.map(|(_, positions)| positions).unwrap_or_default();
                Some((rank, entry))
            })
            .collect::<Vec<_>>();
        ranked.sort_by_key(|(rank, _)| *rank);
        self.entries = ranked.into_iter().map(|(_, entry)| entry).collect();
        self.selected = self.selected.min(self.entries.len().saturating_sub(1));
    }
}

/// Compare every possible start, preferring prefixes, then word starts, then
/// other subsequences. Within a tier prefer compact matches and earlier starts.
fn fuzzy_match(text: &str, query: &str) -> Option<((u8, usize, usize), Vec<usize>)> {
    let text = text.chars().collect::<Vec<_>>();
    let query = query.chars().collect::<Vec<_>>();
    if query.is_empty() {
        return Some(((0, 0, 0), Vec::new()));
    }
    (0..text.len())
        .filter_map(|start| {
            if !text[start].eq_ignore_ascii_case(&query[0]) {
                return None;
            }
            let mut positions = vec![start];
            let mut cursor = start + 1;
            for character in &query[1..] {
                let next = (cursor..text.len())
                    .find(|index| text[*index].eq_ignore_ascii_case(character))?;
                positions.push(next);
                cursor = next + 1;
            }
            let gaps = positions.last()? - start + 1 - query.len();
            let tier = if start == 0 && gaps == 0 {
                0
            } else if start == 0 || !text[start - 1].is_alphanumeric() {
                1
            } else {
                2
            };
            Some(((tier, gaps, start), positions))
        })
        .min_by_key(|(rank, _)| *rank)
}
