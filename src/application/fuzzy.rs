//! Ranking shared by every fuzzy-searchable list, so typing behaves the same
//! in the Command palette and the Shell account picker.

/// Compare every possible start, preferring prefixes, then word starts, then
/// other subsequences. Within a tier prefer compact matches and earlier starts.
pub(super) fn fuzzy_match(text: &str, query: &str) -> Option<((u8, usize, usize), Vec<usize>)> {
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
