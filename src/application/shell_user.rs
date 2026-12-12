use crate::domain::{ProviderId, ResourceTarget, TargetEnvironment};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ShellUserKey {
    pub provider_id: ProviderId,
    pub target_environment: Option<TargetEnvironment>,
    pub target: ResourceTarget,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DefaultShellUser {
    pub key: ShellUserKey,
    pub username: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShellUserPicker {
    pub key: ShellUserKey,
    pub input: String,
    pub accounts: Option<Vec<String>>,
    pub selected: usize,
    pub loading: bool,
    pub verifying: bool,
    pub error: Option<String>,
    pub(crate) request_id: super::ProviderRequestId,
    pub(crate) enlarged: bool,
}

impl ShellUserPicker {
    /// Listed accounts that match the input, best first, with the matched
    /// character indices for highlighting. Uses the Command palette's ranking.
    pub fn matches(&self) -> Vec<(&str, Vec<usize>)> {
        let mut ranked: Vec<_> = self
            .accounts
            .iter()
            .flatten()
            .filter_map(|name| {
                let (rank, positions) = super::fuzzy::fuzzy_match(name, &self.input)?;
                Some((rank, name.as_str(), positions))
            })
            .collect();
        ranked.sort_by_key(|(rank, _, _)| *rank);
        ranked
            .into_iter()
            .map(|(_, name, positions)| (name, positions))
            .collect()
    }

    pub fn candidates(&self) -> Vec<&str> {
        self.matches().into_iter().map(|(name, _)| name).collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedShellUser {
    pub key: ShellUserKey,
    pub username: String,
    pub(crate) process: super::ResourceShellProcess,
    pub(crate) enlarged: bool,
}

pub(crate) struct ShellUserVerification {
    pub request_id: super::ProviderRequestId,
    pub key: ShellUserKey,
    pub username: String,
    pub enlarged: bool,
}
