mod shell_users;
use super::{
    CommandPalette, ConfigurationChange, ConfigurationDraft, ConfigurationReview, Named,
    PaletteEntry, ResourceConfiguration,
};
use std::collections::HashMap;

use super::workspace::{DetailCompletion, ProviderWorkspaceState};
use super::{
    Command, CommandRegistry, CommandScope, Key, NUMBERED_RESOURCE_PANEL_CAPACITY, PaneBoundary,
    ProviderRequest, ProviderRequestId, ResourceCommand, ResourceDetails, ResourceShellControls,
    ResourceShellEffect, ResourceShellPresentation, ResourceShellSession, ResourceShellSessionId,
    ResourceShellSessionLifecycle, WorkspaceError, WorkspaceSnapshot,
};
use crate::domain::{DetailViewId, Provider, ProviderId, ResourceState, ResourceTarget};

/// Facts the application receives: provider discovery, the refresh clock, and
/// asynchronous completions.
///
/// User intentions are [`Command`]s, resolved from keys, not events. Keeping
/// the two separate means a keypress never looks like a completed refresh.
pub enum AppEvent {
    ShellUserVerified {
        request_id: ProviderRequestId,
        result: Result<super::ResourceShellProcess, WorkspaceError>,
    },
    ShellAccountsDiscovered {
        request_id: ProviderRequestId,
        result: Result<Option<Vec<String>>, WorkspaceError>,
    },
    ResourceConfigurationApplied {
        request_id: ProviderRequestId,
        provider_id: ProviderId,
        target: ResourceTarget,
        outcome: super::ConfigurationOutcome,
    },
    ResourceConfigurationCompleted {
        request_id: ProviderRequestId,
        provider_id: ProviderId,
        target: ResourceTarget,
        result: Result<ResourceConfiguration, WorkspaceError>,
    },
    ProviderDiscovered {
        provider: Provider,
        error: Option<WorkspaceError>,
    },
    RefreshTimerElapsed,
    /// The result of an earlier [`ProviderRequest::RefreshWorkspace`].
    ///
    /// The application verifies the request is still pending before accepting
    /// this event.
    RefreshCompleted {
        request_id: ProviderRequestId,
        provider_id: ProviderId,
        result: Result<WorkspaceSnapshot, WorkspaceError>,
    },
    /// The host created the live PTY runtime for this application-owned
    /// Resource Shell Session identity.
    ResourceShellStarted {
        session_id: ResourceShellSessionId,
    },
    /// The host could not create the PTY or provider process. The session
    /// remains visible so Enter can retry it.
    ResourceShellStartFailed {
        session_id: ResourceShellSessionId,
        reason: String,
    },
    /// The private child process ended after it had started.
    ResourceShellExited {
        session_id: ResourceShellSessionId,
    },
    ResourceCommandCompleted {
        request_id: ProviderRequestId,
        provider_id: ProviderId,
        target: ResourceTarget,
        command: ResourceCommand,
        result: Result<(), WorkspaceError>,
    },
    /// The result of an earlier [`ProviderRequest::LoadResourceDetails`].
    ///
    /// Accepted only while its request is still the pending one for the visible
    /// Resource and view, so a result the user has navigated away from is
    /// dropped rather than rendered.
    ResourceDetailsCompleted {
        request_id: ProviderRequestId,
        provider_id: ProviderId,
        target: ResourceTarget,
        view_id: DetailViewId,
        result: Result<ResourceDetails, WorkspaceError>,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FocusedPane {
    Providers,
    /// The focused Resource Panel is owned by the Active Workspace.
    #[default]
    Resources,
    Details,
}

/// How far one scroll Command moves through a detail view. Rendering owns the
/// layout, so a fixed step is the honest one: the application has no viewport
/// height to take a page from.
const DETAIL_SCROLL_LINES: isize = 10;

/// One sentence for every operation Tuivir asked a Provider for and did not
/// get.
///
/// Lifecycle Commands and Resource Shell Sessions fail in different places and are
/// worded by different code, but they identify their target the same way, so
/// the user reads one sentence rather than two dialects of one.
fn operation_failure(
    provider_name: &str,
    operation: &str,
    resource_name: &str,
    target: &ResourceTarget,
    reason: &str,
) -> String {
    format!("{provider_name} {operation} failed for {resource_name} ({target}): {reason}")
}

#[derive(Default)]
pub struct AppState {
    pub default_shell_users: Vec<super::DefaultShellUser>,
    pub shell_user_picker: Option<super::ShellUserPicker>,
    pub theme: super::Theme,
    pub configuration_drafts: HashMap<(ProviderId, ResourceTarget), ConfigurationDraft>,
    pub providers: Vec<ProviderWorkspaceState>,
    pub focused_pane: FocusedPane,
    /// Index into `providers` of the currently active provider — the one
    /// whose Provider Workspace is visible and being refreshed.
    ///
    /// `None` represents startup before any installed provider is discovered.
    pub active_provider: Option<usize>,
    /// Where the Resource Panels give way to the Details Pane.
    ///
    /// One share for the whole run, so moving between Provider Workspaces finds
    /// the Panes the size the user left them.
    pub pane_boundary: PaneBoundary,
    pub command_palette: Option<CommandPalette>,
    pub confirmation: Option<Confirmation>,
    pub command_error: Option<String>,
    /// Stable Resource Shell Session identities and user-visible lifecycles.
    /// The host owns all live terminal and process objects keyed by these IDs.
    pub resource_shell_sessions: Vec<ResourceShellSession>,
    /// The presentation of the one Resource Shell Session currently visible.
    /// Session lifetime stays in `resource_shell_sessions`; moving this value
    /// never starts or stops a host runtime.
    pub resource_shell_presentation: ResourceShellPresentation,
    /// Effective Resource Shell Session controls projected into render state so
    /// visible hints use the same configuration as host input routing.
    pub resource_shell_controls: ResourceShellControls,
    /// Dispatched Resource Commands that have not completed yet, in dispatch
    /// order.
    ///
    /// Each entry stays attached to the Provider and Resource it was
    /// dispatched for until completion, so navigating to another Resource or
    /// Provider Workspace never discards one, and the shell can show a global
    /// progress status that identifies the original target.
    pub running_commands: Vec<RunningResourceCommand>,
    /// The first effective binding for each Command whose key is shown inline,
    /// derived from the same registry that drives dispatch and help so the
    /// rendered hints cannot drift. `None` means the Command is unbound and its
    /// hint is omitted.
    pub hints: KeyHints,
    /// A compact, scope-correct subset of Commands shown at the bottom of the
    /// screen. The Command palette remains the complete reference.
    pub command_bar: Vec<HelpEntry>,
    #[doc(hidden)]
    pub pending_details_copy: Option<String>,
}

impl AppState {
    fn selected_details_text(&self) -> Option<String> {
        if self.configuration_selected() {
            self.selected_configuration()
                .and_then(ConfigurationDraft::selected_value_text)
        } else {
            self.active_workspace()
                .and_then(ProviderWorkspaceState::selected_detail_text)
        }
    }

    pub fn selected_configuration(&self) -> Option<&ConfigurationDraft> {
        let workspace = self.active_workspace()?;
        let target = workspace.selected_resource_target()?;
        self.configuration_drafts
            .get(&(workspace.id().clone(), target))
    }

    pub fn configuration_selected(&self) -> bool {
        self.active_workspace().is_some_and(|workspace| {
            let super::WorkspacePresentation::Ready(view) = workspace.presentation() else {
                return false;
            };
            view.selected_detail_view
                .is_some_and(super::DetailView::is_configuration)
        })
    }

    /// Returns the single Provider Workspace currently visible to the user.
    pub fn active_workspace(&self) -> Option<&ProviderWorkspaceState> {
        self.active_provider
            .and_then(|active| self.providers.get(active))
    }

    /// The session whose Shell Detail View Tab is currently visible, if it has
    /// already been explicitly started.
    pub fn visible_resource_shell_session(&self) -> Option<&ResourceShellSession> {
        if let Some(session) = self.enlarged_resource_shell_session() {
            return Some(session);
        }
        let workspace = self.active_workspace()?;
        if !workspace.selected_resource_shell_tab() {
            return None;
        }
        let target = workspace.selected_resource_target()?;
        self.resource_shell_sessions
            .iter()
            .find(|session| session.provider_id == *workspace.id() && session.target == target)
    }

    /// The visible session only while its host runtime can accept input and
    /// provide terminal cells for the current frame.
    pub fn visible_running_resource_shell_session(&self) -> Option<&ResourceShellSession> {
        self.visible_resource_shell_session()
            .filter(|session| session.lifecycle == ResourceShellSessionLifecycle::Running)
    }

    pub fn modal_owns_input(&self) -> bool {
        self.shell_user_picker.is_some()
            || self.confirmation.is_some()
            || self.command_error.is_some()
            || self.command_palette.is_some()
    }

    /// The running visible session that owns keyboard input. A Shell Detail
    /// View stays visible while a Resource Panel has focus, but it must not
    /// intercept that panel's navigation Commands.
    pub fn keyboard_running_resource_shell_session(&self) -> Option<&ResourceShellSession> {
        if self.modal_owns_input() {
            return None;
        }
        if self.enlarged_resource_shell_session().is_some()
            || self.focused_pane == FocusedPane::Details
        {
            self.visible_running_resource_shell_session()
        } else {
            None
        }
    }

    /// The session occupying Tuivir's enlarged presentation, if any.
    pub fn enlarged_resource_shell_session(&self) -> Option<&ResourceShellSession> {
        let ResourceShellPresentation::Enlarged(session_id) = self.resource_shell_presentation
        else {
            return None;
        };
        self.resource_shell_sessions
            .iter()
            .find(|session| session.id == session_id)
    }

    /// Human-facing identity for the session in the enlarged presentation.
    pub fn enlarged_resource_shell_identity(&self) -> Option<String> {
        let session = self.enlarged_resource_shell_session()?;
        let provider = self
            .providers
            .iter()
            .find(|provider| provider.id() == &session.provider_id)?;
        let resource_name = provider.resource(&session.target).map_or_else(
            || session.target.to_string(),
            |resource| resource.name.clone(),
        );
        Some(format!("{} / {resource_name}", provider.name()))
    }

    /// Resource Shell Sessions whose private runtime can still receive input.
    pub fn live_resource_shell_sessions(&self) -> impl Iterator<Item = &ResourceShellSession> {
        self.resource_shell_sessions.iter().filter(|session| {
            matches!(
                session.lifecycle,
                ResourceShellSessionLifecycle::Starting | ResourceShellSessionLifecycle::Running
            )
        })
    }

    fn active_workspace_mut(&mut self) -> Option<&mut ProviderWorkspaceState> {
        self.active_provider
            .and_then(|active| self.providers.get_mut(active))
    }
}

/// First effective bindings projected for inline display.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct KeyHints {
    pub help: Option<String>,
    pub confirm: Option<String>,
    pub cancel: Option<String>,
    pub copy_details: Option<String>,
    pub clear_configuration_selection: Option<String>,
    pub scroll_details_up: Option<String>,
    pub scroll_details_down: Option<String>,
    pub focus_providers: Option<String>,
    pub focus_resource_panels: Vec<Option<String>>,
    pub focus_details: Option<String>,
}

impl KeyHints {
    fn from_registry(registry: &CommandRegistry) -> Self {
        let confirmation_keys = |command| {
            registry
                .in_scope(CommandScope::Confirmation)
                .find(|entry| entry.command == command)
                .map(|entry| {
                    entry
                        .keys
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("/")
                })
        };
        Self {
            help: registry
                .first_key(Command::ToggleCommandPalette)
                .map(|key| key.to_string()),
            confirm: confirmation_keys(Command::Confirm),
            cancel: confirmation_keys(Command::Cancel),
            copy_details: registry
                .first_key(Command::CopyDetails)
                .map(|key| key.to_string()),
            clear_configuration_selection: registry
                .first_key(Command::ClearDetailsSelection)
                .map(|key| key.to_string()),
            scroll_details_up: registry
                .first_key(Command::ScrollDetailsUp)
                .map(|key| key.to_string()),
            scroll_details_down: registry
                .first_key(Command::ScrollDetailsDown)
                .map(|key| key.to_string()),
            focus_providers: registry
                .first_key(Command::FocusProviders)
                .map(|key| key.to_string()),
            focus_resource_panels: (0..NUMBERED_RESOURCE_PANEL_CAPACITY)
                .map(|index| {
                    registry
                        .first_key(Command::FocusResourcePanel(index))
                        .map(|key| key.to_string())
                })
                .collect(),
            focus_details: registry
                .first_key(Command::FocusDetails)
                .map(|key| key.to_string()),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// One dispatched Resource Command awaiting its completion.
pub struct RunningResourceCommand {
    pub request_id: ProviderRequestId,
    pub provider_id: ProviderId,
    pub provider_name: String,
    pub target: ResourceTarget,
    pub resource_name: String,
    pub command: ResourceCommand,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HelpEntry {
    pub key: String,
    pub description: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceCommandInvocation {
    pub provider_id: ProviderId,
    pub provider_name: String,
    pub target: ResourceTarget,
    pub resource_name: String,
    pub command: ResourceCommand,
    /// What the Resource was doing when the Command was invoked, so the prompt
    /// can say what confirming will really do and the request can carry it on.
    pub state: Option<ResourceState>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// The deliberate operation awaiting the user's confirmation.
pub enum Confirmation {
    ReplaceResourceShell(super::VerifiedShellUser),
    ResourceConfiguration(ConfigurationReview),
    ResourceCommand(ResourceCommandInvocation),
    QuitResourceShellSessions,
}

pub struct App {
    pending_shell_verification: Option<super::shell_user::ShellUserVerification>,
    pending_shell_user_save: bool,
    state: AppState,
    commands: CommandRegistry,
    /// Monotonically allocates request IDs in the main event loop.
    next_request_id: u64,
    /// Refresh requests whose snapshots may still update their Provider
    /// Workspace.
    ///
    /// Removing an entry invalidates a background snapshot without needing
    /// shared mutable state or cancellation handles in `AppState`. Navigating
    /// away from a Provider Workspace drops its entries so a stale snapshot
    /// cannot overwrite newer application state.
    pending_refreshes: HashMap<ProviderRequestId, ProviderId>,
    /// The preference at the start of the current drag, if any.
    pane_boundary_before_drag: Option<PaneBoundary>,
    /// A completed user resize for the host to persist outside application
    /// state, following the same effect-taking pattern as clipboard work.
    pending_pane_boundary_save: Option<PaneBoundary>,
    next_resource_shell_session_id: u64,
    pending_resource_shell_effects: Vec<ResourceShellEffect>,
    quit_is_ready: bool,
    recent_commands: Vec<Command>,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self::with_registry(CommandRegistry::default())
    }

    /// Builds the application around an effective registry, projecting its
    /// first bindings into the state the renderer reads.
    pub fn with_registry(commands: CommandRegistry) -> Self {
        Self::with_registry_and_pane_boundary(commands, PaneBoundary::default())
    }

    /// Builds the application with the durable Pane Boundary restored by the
    /// host before it owns the terminal.
    pub fn with_registry_and_pane_boundary(
        commands: CommandRegistry,
        pane_boundary: PaneBoundary,
    ) -> Self {
        let hints = KeyHints::from_registry(&commands);
        let state = AppState {
            hints,
            pane_boundary,
            resource_shell_controls: commands.resource_shell_controls().clone(),
            ..AppState::default()
        };
        Self {
            state,
            commands,
            next_request_id: 1,
            pending_refreshes: HashMap::new(),
            pane_boundary_before_drag: None,
            pending_pane_boundary_save: None,
            next_resource_shell_session_id: 1,
            pending_resource_shell_effects: Vec::new(),
            quit_is_ready: false,
            pending_shell_verification: None,
            pending_shell_user_save: false,
            recent_commands: Vec::new(),
        }
    }

    pub fn set_theme(&mut self, theme: super::Theme) {
        self.state.theme = theme;
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Confirms that a debounced Detail View Tab request still describes the
    /// visible load before the host starts Provider work for it.
    pub fn detail_request_is_current(&self, request: &ProviderRequest) -> bool {
        let ProviderRequest::LoadResourceDetails {
            request_id,
            provider_id,
            target,
            view_id,
        } = request
        else {
            return false;
        };
        self.state.active_workspace().is_some_and(|workspace| {
            workspace.is_loading_detail(*request_id, provider_id, target, view_id)
        })
    }

    /// Applies one application event and returns any provider work to run.
    ///
    /// This method performs no I/O; the runtime executes returned requests and
    /// feeds their completions back as events.
    pub fn update(&mut self, event: AppEvent) -> Vec<ProviderRequest> {
        let mut requests = self.apply(event);
        requests.extend(self.sync_details());
        self.refresh_palette();
        self.update_command_bar();
        requests
    }

    fn apply(&mut self, event: AppEvent) -> Vec<ProviderRequest> {
        match event {
            AppEvent::ShellUserVerified { request_id, result } => {
                self.apply_shell_user_verified(request_id, result)
            }
            AppEvent::ShellAccountsDiscovered { request_id, result } => {
                if let Some(picker) = self
                    .state
                    .shell_user_picker
                    .as_mut()
                    .filter(|p| p.request_id == request_id)
                {
                    picker.loading = false;
                    match result {
                        Ok(accounts) => picker.accounts = accounts,
                        Err(error) => picker.error = Some(error.message),
                    }
                }
                Vec::new()
            }
            AppEvent::ResourceConfigurationApplied {
                request_id,
                provider_id,
                target,
                outcome,
            } => {
                let Some(draft) = self
                    .state
                    .configuration_drafts
                    .get_mut(&(provider_id.clone(), target))
                else {
                    return Vec::new();
                };
                if draft.request_id != Some(request_id) {
                    return Vec::new();
                }
                draft.request_id = None;
                draft.applying = false;
                draft.error = outcome.error;
                if let Some(actual) = outcome.actual {
                    draft.reconcile(actual);
                }
                vec![self.start_refresh(provider_id)]
            }
            AppEvent::ResourceConfigurationCompleted {
                request_id,
                provider_id,
                target,
                result,
            } => {
                if let Some(draft) = self
                    .state
                    .configuration_drafts
                    .get_mut(&(provider_id, target))
                    && draft.request_id == Some(request_id)
                {
                    draft.request_id = None;
                    match result {
                        Ok(actual) => {
                            draft.reconcile(actual);
                            draft.error = None;
                        }
                        Err(error) => draft.error = Some(error.message),
                    }
                }
                Vec::new()
            }
            AppEvent::ProviderDiscovered { provider, error } => {
                self.handle_provider_discovered(provider, error)
            }
            AppEvent::RefreshTimerElapsed => self.refresh_active_provider(),
            AppEvent::ResourceShellStarted { session_id } => {
                self.apply_resource_shell_started(session_id);
                Vec::new()
            }
            AppEvent::ResourceShellStartFailed { session_id, reason } => {
                self.apply_resource_shell_start_failed(session_id, reason)
            }
            AppEvent::ResourceShellExited { session_id } => {
                self.apply_resource_shell_exited(session_id)
            }
            AppEvent::RefreshCompleted {
                request_id,
                provider_id,
                result,
            } => self.apply_refresh_completed(request_id, provider_id, result),
            AppEvent::ResourceCommandCompleted {
                request_id,
                provider_id,
                target,
                command,
                result,
            } => {
                self.apply_resource_command_result(request_id, provider_id, target, command, result)
            }
            AppEvent::ResourceDetailsCompleted {
                request_id,
                provider_id,
                target,
                view_id,
                result,
            } => {
                self.apply_details_completed(request_id, provider_id, target, view_id, result);
                Vec::new()
            }
        }
    }

    /// The structural Command Scope the interface is in right now.
    ///
    /// A modal replaces the ordinary workspace scope; otherwise the focused
    /// panel selects the workspace scope.
    pub fn active_scope(&self) -> CommandScope {
        if self.state.confirmation.is_some() {
            CommandScope::Confirmation
        } else if self.state.shell_user_picker.is_some() {
            CommandScope::ShellUserPicker
        } else if self.state.command_error.is_some() {
            CommandScope::CommandFailure
        } else if self.state.command_palette.is_some() {
            CommandScope::CommandPalette
        } else if self.state.configuration_selected()
            && self.state.focused_pane == FocusedPane::Details
        {
            if self
                .state
                .selected_configuration()
                .is_some_and(|draft| draft.editing)
            {
                CommandScope::ConfigurationInput
            } else {
                CommandScope::ConfigurationForm
            }
        } else {
            match &self.state.focused_pane {
                FocusedPane::Providers => CommandScope::ProviderSelector,
                FocusedPane::Resources => self
                    .state
                    .active_workspace()
                    .and_then(ProviderWorkspaceState::focused_resource_panel_index)
                    .map_or(CommandScope::ResourceView, CommandScope::ResourcePanel),
                FocusedPane::Details => CommandScope::Details,
            }
        }
    }

    /// Resolves one pressed key against the effective registry in the active
    /// scope. The caller normalizes the terminal event into the registry's
    /// [`Key`] type, so this never sees a crossterm event.
    pub fn resolve_command(&self, key: Key) -> Option<Command> {
        if self.active_scope() == CommandScope::ShellUserPicker
            && let Some(character) = key.text_character()
        {
            return self
                .commands
                .resolve(CommandScope::ShellUserPicker, key)
                .or(Some(Command::ShellUserCharacter(character)));
        }
        if self.state.command_palette.is_some() {
            return Some(Command::PaletteKey(key));
        }
        if self.active_scope() == CommandScope::ConfigurationInput
            && let Some(character) = key.text_character()
        {
            return Some(Command::ConfigurationCharacter(character));
        }
        self.commands.resolve(self.active_scope(), key)
    }

    /// Resolves a key the registry reserves no matter the scope or the
    /// configuration — only the emergency Quit.
    pub fn reserved(&self, key: Key) -> Option<Command> {
        self.commands.reserved(key)
    }

    /// Takes the exact selected text a Details Copy Command asked the host to
    /// place on the clipboard. The application never performs clipboard I/O.
    pub fn take_pending_details_copy(&mut self) -> Option<String> {
        self.state.pending_details_copy.take()
    }

    /// Takes a completed Pane Boundary preference for the host to persist.
    pub fn take_pending_pane_boundary_save(&mut self) -> Option<PaneBoundary> {
        self.pending_pane_boundary_save.take()
    }

    /// Takes all host work requested by application-owned Resource Shell
    /// Session transitions.
    pub fn take_resource_shell_effects(&mut self) -> Vec<ResourceShellEffect> {
        std::mem::take(&mut self.pending_resource_shell_effects)
    }

    /// Whether the host may restore its terminal and exit after it completes
    /// every pending Resource Shell Session cleanup effect.
    pub fn quit_is_ready(&self) -> bool {
        self.quit_is_ready
    }

    /// Records a clipboard-adapter failure through the ordinary UI error path.
    pub fn report_details_copy_failure(&mut self, reason: String) {
        self.state.command_error = Some(format!("copy selected Details failed: {reason}"));
    }

    /// Records a state-write failure through the ordinary in-app error path.
    pub fn report_pane_boundary_persistence_failure(&mut self, reason: String) {
        self.state.command_error = Some(format!("saving Pane Boundary failed: {reason}"));
    }

    /// Carries out one resolved user intention and returns any provider work.
    pub fn invoke(&mut self, command: Command) -> Vec<ProviderRequest> {
        let mut requests = self.dispatch(command);
        requests.extend(self.sync_details());
        self.refresh_palette();
        self.update_command_bar();
        requests
    }

    fn configuration_command_available(&self, command: Command) -> bool {
        match command {
            Command::EditConfigurationField
            | Command::ApplyConfiguration
            | Command::NextConfigurationField
            | Command::PreviousConfigurationField => self
                .state
                .selected_configuration()
                .and_then(|draft| draft.actual.as_ref())
                .is_some_and(|actual| {
                    actual
                        .fields
                        .iter()
                        .any(super::ConfigurationField::editable)
                }),
            Command::ClearDetailsSelection => self
                .state
                .selected_configuration()
                .is_some_and(|draft| draft.selection.is_some()),
            _ => true,
        }
    }

    fn update_command_bar(&mut self) {
        if self.state.command_palette.is_some() {
            self.state.command_bar.clear();
            return;
        }
        let scope = self.active_scope();
        let resource = self
            .state
            .active_workspace()
            .and_then(|workspace| workspace.selected_resource());
        let commands =
            self.commands
                .in_scope(scope)
                .filter(|entry| match entry.command {
                    Command::OpenShellAs => self.shell_user_selection_supported(),
                    Command::Resource(command) => resource
                        .is_some_and(|resource| resource.available_commands.contains(&command)),
                    _ => true,
                })
                .filter(|entry| self.configuration_command_available(entry.command))
                .filter(|entry| entry.command != Command::ToggleCommandPalette)
                .collect::<Vec<_>>();
        self.state.command_bar = commands
            .iter()
            .filter(|entry| matches!(entry.command, Command::Resource(_)))
            .chain(
                commands
                    .iter()
                    .filter(|entry| !matches!(entry.command, Command::Resource(_))),
            )
            .take(4)
            .filter_map(|entry| {
                entry.keys.first().map(|key| HelpEntry {
                    key: key.to_string(),
                    description: entry.description.to_owned(),
                })
            })
            .collect();
    }

    /// Makes one Provider Workspace active.
    ///
    /// The Workspace being left keeps its navigation, but its in-flight detail
    /// work is abandoned: a result for a Workspace the user has left is refused
    /// rather than shown.
    fn activate_provider(&mut self, index: usize) -> Vec<ProviderRequest> {
        if self.state.active_provider == Some(index) {
            return Vec::new();
        }
        if let Some(active) = self.state.active_provider {
            let previous = self.state.providers[active].id().clone();
            self.state.providers[active].invalidate_pending_detail();
            self.pending_refreshes
                .retain(|_, provider_id| provider_id != &previous);
        }
        self.state.active_provider = Some(index);
        self.refresh_active_provider()
    }

    /// Resizes the Panes and nothing else. No Provider has work to do: the
    /// Panes are drawn from state the shell already holds.
    fn move_pane_boundary(
        &mut self,
        moved: impl FnOnce(PaneBoundary) -> PaneBoundary,
    ) -> Vec<ProviderRequest> {
        self.state.pane_boundary = moved(self.state.pane_boundary);
        Vec::new()
    }

    fn resize_pane_boundary(
        &mut self,
        moved: impl FnOnce(PaneBoundary) -> PaneBoundary,
    ) -> Vec<ProviderRequest> {
        let before = self.state.pane_boundary.resources_percent();
        let requests = self.move_pane_boundary(moved);
        if before != self.state.pane_boundary.resources_percent() {
            self.pending_pane_boundary_save = Some(self.state.pane_boundary);
        }
        requests
    }

    fn scroll_resource_panel(&mut self, panel: usize, delta: isize) -> Vec<ProviderRequest> {
        if let Some(workspace) = self.state.active_workspace_mut() {
            workspace.move_resource_selection_at(panel, delta);
        }
        Vec::new()
    }

    fn dispatch(&mut self, command: Command) -> Vec<ProviderRequest> {
        if !matches!(
            command,
            Command::CopyDetails
                | Command::ToggleCommandPalette
                | Command::PaletteKey(_)
                | Command::ClearDetailsSelection
                | Command::BeginDetailsSelection { .. }
                | Command::ExtendDetailsSelection { .. }
                | Command::ExtendDetailsSelectionAtEdge { .. }
        ) && let Some(workspace) = self.state.active_workspace_mut()
        {
            workspace.clear_detail_selection();
        }
        match command {
            Command::ApplyConfiguration => {
                if !self.state.configuration_selected() {
                    return Vec::new();
                }
                let workspace = self.state.active_workspace().unwrap();
                let target = workspace.selected_resource_target().unwrap();
                let Some(draft) = self.state.selected_configuration() else {
                    return Vec::new();
                };
                if draft.request_id.is_some() || draft.validation_error().is_some() {
                    return Vec::new();
                }
                let Some(actual) = &draft.actual else {
                    return Vec::new();
                };
                let changes = actual
                    .fields
                    .iter()
                    .zip(&draft.proposed)
                    .filter(|(field, proposed)| !field.matches(proposed))
                    .map(|(field, proposed)| ConfigurationChange {
                        field: field.clone(),
                        proposed: proposed.clone(),
                    })
                    .collect::<Vec<_>>();
                if changes.is_empty() {
                    return Vec::new();
                }
                self.state.confirmation =
                    Some(Confirmation::ResourceConfiguration(ConfigurationReview {
                        provider_id: workspace.id().clone(),
                        resource_name: workspace.resource(&target).unwrap().name.clone(),
                        target,
                        actual: actual.clone(),
                        changes,
                    }));
                Vec::new()
            }
            Command::EditConfigurationField
            | Command::NextConfigurationField
            | Command::PreviousConfigurationField
            | Command::ConfigurationCharacter(_)
            | Command::ConfigurationBackspace
            | Command::ClearConfigurationField
            | Command::FinishConfigurationField => {
                if let Some(workspace) = self.state.active_workspace() {
                    let key = (
                        workspace.id().clone(),
                        workspace.selected_resource_target().unwrap(),
                    );
                    if let Some(draft) = self.state.configuration_drafts.get_mut(&key) {
                        if draft.request_id.is_some() {
                            return Vec::new();
                        }
                        draft.scroll = 0;
                        draft.selection = None;
                        match command {
                            Command::EditConfigurationField => {
                                draft.editing = draft
                                    .actual
                                    .as_ref()
                                    .and_then(|actual| actual.fields.get(draft.selected_field))
                                    .is_some_and(super::ConfigurationField::editable)
                            }
                            Command::FinishConfigurationField => draft.editing = false,
                            Command::NextConfigurationField => {
                                if let Some(actual) = &draft.actual
                                    && let Some(index) = (draft.selected_field + 1
                                        ..actual.fields.len())
                                        .find(|index| actual.fields[*index].editable())
                                {
                                    draft.selected_field = index;
                                }
                            }
                            Command::PreviousConfigurationField => {
                                if let Some(actual) = &draft.actual
                                    && let Some(index) = (0..draft.selected_field)
                                        .rev()
                                        .find(|index| actual.fields[*index].editable())
                                {
                                    draft.selected_field = index;
                                }
                            }
                            _ if draft.editing => {
                                if let Some(value) = draft.proposed.get_mut(draft.selected_field) {
                                    match command {
                                        Command::ConfigurationCharacter(character) => {
                                            value.push(character)
                                        }
                                        Command::ConfigurationBackspace => {
                                            value.pop();
                                        }
                                        Command::ClearConfigurationField => value.clear(),
                                        _ => {}
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Vec::new()
            }
            Command::PaletteKey(key) => {
                if key == Key::named(Named::Enter) {
                    self.refresh_palette();
                    let selected = self
                        .state
                        .command_palette
                        .as_ref()
                        .and_then(|palette| palette.entries.get(palette.selected))
                        .map(|entry| entry.command);
                    if let Some(command) = selected {
                        self.state.command_palette = None;
                        self.recent_commands.retain(|recent| *recent != command);
                        self.recent_commands.insert(0, command);
                        self.recent_commands.truncate(5);
                        return self.dispatch(command);
                    }
                    return Vec::new();
                }
                if key == Key::named(Named::Esc) {
                    self.state.command_palette = None;
                } else if let Some(palette) = &mut self.state.command_palette {
                    palette.edit(key);
                }
                Vec::new()
            }
            Command::Quit => self.request_quit(),
            Command::ToggleCommandPalette => {
                self.toggle_command_palette();
                Vec::new()
            }
            Command::Refresh => {
                let mut requests = self.refresh_active_provider();
                if let Some(request) = self.start_configuration_load(true) {
                    requests.push(request);
                }
                requests
            }
            Command::MovePaneBoundaryLeft => self.resize_pane_boundary(PaneBoundary::moved_left),
            Command::MovePaneBoundaryRight => self.resize_pane_boundary(PaneBoundary::moved_right),
            Command::GrabPaneBoundary(column) => {
                self.pane_boundary_before_drag = Some(self.state.pane_boundary);
                self.move_pane_boundary(|boundary| boundary.grabbed_at(column))
            }
            Command::SetPaneBoundary(share) => {
                self.move_pane_boundary(|boundary| boundary.dragged_to(share))
            }
            Command::ReleasePaneBoundary => {
                let requests = self.move_pane_boundary(PaneBoundary::released);
                if self.pane_boundary_before_drag.take().is_some_and(|before| {
                    before.resources_percent() != self.state.pane_boundary.resources_percent()
                }) {
                    self.pending_pane_boundary_save = Some(self.state.pane_boundary);
                }
                requests
            }
            Command::FocusProviders => {
                // The provider row switches Active Workspaces but is not a
                // keyboard Pane. Keep navigation in the Resource Panels.
                self.state.focused_pane = FocusedPane::Resources;
                Vec::new()
            }
            Command::FocusResourcePanel(index) => {
                self.focus_resource_panel(index);
                Vec::new()
            }
            Command::FocusDetails => {
                self.state.focused_pane = FocusedPane::Details;
                Vec::new()
            }
            Command::FocusNextPane => {
                self.cycle_focus(1);
                Vec::new()
            }
            Command::FocusPreviousPane => {
                self.cycle_focus(-1);
                Vec::new()
            }
            Command::SelectNext => self.select_by_focus(1),
            Command::SelectPrevious => self.select_by_focus(-1),
            Command::SelectNextFast => {
                self.move_resource_selection(5);
                Vec::new()
            }
            Command::SelectPreviousFast => {
                self.move_resource_selection(-5);
                Vec::new()
            }
            Command::NextWorkspace => self.move_provider_selection(1),
            Command::PreviousWorkspace => self.move_provider_selection(-1),
            Command::NextDetailView => {
                self.move_detail_view(1);
                Vec::new()
            }
            Command::PreviousDetailView => {
                self.move_detail_view(-1);
                Vec::new()
            }
            Command::ScrollDetailsDown => {
                self.scroll_details(DETAIL_SCROLL_LINES);
                Vec::new()
            }
            Command::ScrollDetailsUp => {
                self.scroll_details(-DETAIL_SCROLL_LINES);
                Vec::new()
            }
            Command::ClearDetailsSelection => {
                if let Some(workspace) = self.state.active_workspace_mut() {
                    workspace.clear_detail_selection();
                }
                if let Some(draft) = self.selected_configuration_mut() {
                    draft.selection = None;
                }
                Vec::new()
            }
            Command::CopyDetails => {
                self.state.pending_details_copy = self.state.selected_details_text();
                Vec::new()
            }
            Command::BeginDetailsSelection { point } => {
                self.state.focused_pane = FocusedPane::Details;
                match point {
                    super::DetailSelectionPoint::ConfigurationValue { field, offset }
                        if self.state.configuration_selected() =>
                    {
                        if let Some(draft) = self.selected_configuration_mut() {
                            draft.select_value(field, offset);
                        }
                    }
                    super::DetailSelectionPoint::Text { line, column } => {
                        if self.state.configuration_selected() {
                            if let Some(draft) = self.selected_configuration_mut() {
                                draft.selection = None;
                            }
                        } else if let Some(workspace) = self.state.active_workspace_mut() {
                            workspace.begin_detail_selection(line, column);
                        }
                    }
                    _ => {}
                }
                Vec::new()
            }
            Command::ExtendDetailsSelection { point, scroll } => {
                match point {
                    super::DetailSelectionPoint::ConfigurationValue { field, offset }
                        if self.state.configuration_selected() =>
                    {
                        if let Some(draft) = self.selected_configuration_mut()
                            && draft.selection.is_some()
                        {
                            draft.extend_selection(field, offset);
                            self.scroll_details(isize::from(scroll));
                        }
                    }
                    super::DetailSelectionPoint::Text { line, column }
                        if !self.state.configuration_selected() =>
                    {
                        if let Some(workspace) = self.state.active_workspace_mut() {
                            workspace.extend_detail_selection(line, column);
                        }
                    }
                    _ => {}
                }
                Vec::new()
            }
            Command::ExtendDetailsSelectionAtEdge {
                above,
                column,
                visible_rows,
            } => {
                if let Some(workspace) = self.state.active_workspace_mut() {
                    workspace.scroll_details(if above { -1 } else { 1 });
                    workspace.extend_detail_selection(
                        if above {
                            0
                        } else {
                            visible_rows.saturating_sub(1)
                        },
                        column,
                    );
                }
                Vec::new()
            }
            Command::OpenShell => self.request_resource_shell(true, false),
            Command::OpenShellInDetails => self.request_resource_shell(false, false),
            Command::StartResourceShell => {
                if self
                    .state
                    .active_workspace()
                    .is_some_and(ProviderWorkspaceState::selected_resource_shell_tab)
                {
                    self.request_resource_shell(false, false)
                } else {
                    Vec::new()
                }
            }
            Command::OpenShellAs => self.request_resource_shell(true, true),
            Command::ShellUserCharacter(c) => {
                self.edit_shell_user(Some(c));
                Vec::new()
            }
            Command::ShellUserBackspace => {
                self.edit_shell_user(None);
                Vec::new()
            }
            Command::NextShellUser => {
                self.move_shell_user(1);
                Vec::new()
            }
            Command::PreviousShellUser => {
                self.move_shell_user(-1);
                Vec::new()
            }
            Command::ToggleResourceShellSize => {
                self.toggle_resource_shell_size();
                Vec::new()
            }
            Command::Confirm => self.confirm_or_dismiss(),
            Command::Cancel => {
                self.cancel_or_dismiss();
                Vec::new()
            }
            Command::Resource(command) => self.handle_resource_command(command),
            Command::ActivateProviderWorkspace(index) => {
                if index >= self.state.providers.len() {
                    return Vec::new();
                }
                self.state.focused_pane = FocusedPane::Resources;
                self.activate_provider(index)
            }
            Command::SelectResource { panel, resource } => {
                if let Some(workspace) = self.state.active_workspace_mut()
                    && workspace.focus_resource_panel_at(panel)
                {
                    workspace.select_resource_at(resource);
                    self.state.focused_pane = FocusedPane::Resources;
                }
                Vec::new()
            }
            Command::ActivateDetailView(index) => {
                self.state.focused_pane = FocusedPane::Details;
                if let Some(workspace) = self.state.active_workspace_mut() {
                    workspace.select_detail_view_at(index);
                }
                Vec::new()
            }
            // The wheel scrolls what is under the pointer, so it never touches
            // the focused Pane.
            Command::ScrollResourcePanelUp(panel) => self.scroll_resource_panel(panel, -1),
            Command::ScrollResourcePanelDown(panel) => self.scroll_resource_panel(panel, 1),
        }
    }

    /// Moves the selection in whichever panel has focus.
    fn select_by_focus(&mut self, delta: isize) -> Vec<ProviderRequest> {
        match &self.state.focused_pane {
            FocusedPane::Providers => self.move_provider_selection(delta),
            FocusedPane::Resources => {
                self.move_resource_selection(delta);
                Vec::new()
            }
            FocusedPane::Details => Vec::new(),
        }
    }

    /// Accepts the open modal: confirms a Resource Command, or dismisses a
    /// reported failure.
    fn confirm_or_dismiss(&mut self) -> Vec<ProviderRequest> {
        if self.state.confirmation.is_none() && self.state.shell_user_picker.is_some() {
            return self.submit_shell_user();
        }
        match self.state.confirmation.take() {
            Some(Confirmation::ReplaceResourceShell(selected)) => {
                self.start_verified_shell(selected);
                Vec::new()
            }
            Some(Confirmation::ResourceConfiguration(review)) => {
                let request_id = ProviderRequestId::new(self.next_request_id);
                self.next_request_id += 1;
                let Some(draft) = self
                    .state
                    .configuration_drafts
                    .get_mut(&(review.provider_id.clone(), review.target.clone()))
                else {
                    return Vec::new();
                };
                if draft.request_id.is_some() {
                    return Vec::new();
                }
                draft.request_id = Some(request_id);
                draft.applying = true;
                draft.editing = false;
                draft.error = None;
                self.pending_refreshes
                    .retain(|_, id| id != &review.provider_id);
                vec![ProviderRequest::ApplyResourceConfiguration { request_id, review }]
            }
            Some(Confirmation::ResourceCommand(confirmation)) => {
                self.dispatch_resource_command(confirmation)
            }
            Some(Confirmation::QuitResourceShellSessions) => {
                self.pending_resource_shell_effects.extend(
                    self.live_resource_shell_session_ids()
                        .into_iter()
                        .map(|session_id| ResourceShellEffect::Stop { session_id }),
                );
                self.quit_is_ready = true;
                Vec::new()
            }
            None => {
                self.state.command_error = None;
                Vec::new()
            }
        }
    }

    /// Cancels or returns from the open modal.
    fn cancel_or_dismiss(&mut self) {
        if self.state.confirmation.is_some() {
            self.state.confirmation = None;
        } else if self.state.shell_user_picker.is_some() {
            self.state.shell_user_picker = None;
            self.pending_shell_verification = None;
        } else if self.state.command_error.is_some() {
            self.state.command_error = None;
        } else if self.state.command_palette.is_some() {
            self.state.command_palette = None;
        }
    }

    fn handle_provider_discovered(
        &mut self,
        provider: Provider,
        error: Option<WorkspaceError>,
    ) -> Vec<ProviderRequest> {
        let activates_provider = self.state.active_provider.is_none();
        let should_refresh_active_provider = activates_provider && error.is_none();
        let provider_id = provider.id().clone();
        self.state
            .providers
            .push(ProviderWorkspaceState::new(provider, error));
        if activates_provider {
            self.state.active_provider = Some(self.state.providers.len() - 1);
        }

        if should_refresh_active_provider {
            vec![self.start_refresh(provider_id)]
        } else {
            Vec::new()
        }
    }

    fn apply_refresh_completed(
        &mut self,
        request_id: ProviderRequestId,
        provider_id: ProviderId,
        result: Result<WorkspaceSnapshot, WorkspaceError>,
    ) -> Vec<ProviderRequest> {
        if self.pending_refreshes.remove(&request_id) != Some(provider_id.clone()) {
            return Vec::new();
        }
        let Some(provider) = self
            .state
            .providers
            .iter_mut()
            .find(|provider| provider.id() == &provider_id)
        else {
            return Vec::new();
        };
        match result {
            Ok(snapshot) if snapshot.panels.len() > NUMBERED_RESOURCE_PANEL_CAPACITY => {
                provider.reject_snapshot(WorkspaceError::new(format!(
                    "{} returned {} Resource Panels; Tuivir supports at most \
                     {NUMBERED_RESOURCE_PANEL_CAPACITY} Resource Panels so each retains a \
                     numbered focus Command",
                    provider.name(),
                    snapshot.panels.len(),
                )));
            }
            Ok(snapshot) => {
                provider.reconcile_snapshot(snapshot.clone());
                self.stop_sessions_for_missing_resources(&provider_id, &snapshot);
            }
            Err(error) => provider.record_load_error(error),
        }
        Vec::new()
    }

    /// Ends sessions whose stable Resource identity is no longer present in an
    /// accepted snapshot. A failed refresh deliberately does not pass here:
    /// uncertainty must never kill a live user session.
    fn stop_sessions_for_missing_resources(
        &mut self,
        provider_id: &ProviderId,
        snapshot: &WorkspaceSnapshot,
    ) {
        self.retire_resource_shell_sessions(|session| {
            &session.provider_id == provider_id && snapshot.resource(&session.target).is_none()
        });
    }

    /// Removes the selected session identities from application state and asks
    /// the host to retire their private runtimes. Any enlarged presentation of
    /// a retired session returns to Details before it can outlive its identity.
    fn retire_resource_shell_sessions(
        &mut self,
        should_retire: impl Fn(&ResourceShellSession) -> bool,
    ) {
        let retired_session_ids = self
            .state
            .resource_shell_sessions
            .iter()
            .filter(|session| should_retire(session))
            .map(|session| session.id)
            .collect::<Vec<_>>();
        if matches!(
            self.state.resource_shell_presentation,
            ResourceShellPresentation::Enlarged(session_id) if retired_session_ids.contains(&session_id)
        ) {
            self.state.resource_shell_presentation = ResourceShellPresentation::Details;
        }
        self.state
            .resource_shell_sessions
            .retain(|session| !should_retire(session));
        self.pending_resource_shell_effects.extend(
            retired_session_ids
                .into_iter()
                .map(|session_id| ResourceShellEffect::Stop { session_id }),
        );
    }

    /// Brings the loaded detail view into line with what is on screen.
    ///
    /// Called after every event and Command, this is the single place a detail
    /// load starts: a target that already matches asks for nothing, and a
    /// target that changed replaces the pending request, which is what makes
    /// the previous one's result unwelcome.
    fn start_configuration_load(&mut self, reload: bool) -> Option<ProviderRequest> {
        if !self.state.configuration_selected() {
            return None;
        }
        let workspace = self.state.active_workspace()?;
        let key = (
            workspace.id().clone(),
            workspace.selected_resource_target()?,
        );
        if !reload && self.state.configuration_drafts.contains_key(&key) {
            return None;
        }
        let draft = self
            .state
            .configuration_drafts
            .entry(key.clone())
            .or_default();
        if draft.request_id.is_some() {
            return None;
        }
        let request_id = ProviderRequestId::new(self.next_request_id);
        self.next_request_id += 1;
        draft.request_id = Some(request_id);
        draft.editing = false;
        Some(ProviderRequest::LoadResourceConfiguration {
            request_id,
            provider_id: key.0,
            target: key.1,
        })
    }

    fn sync_details(&mut self) -> Vec<ProviderRequest> {
        if self.state.configuration_selected() {
            return self.start_configuration_load(false).into_iter().collect();
        }
        let request_id = ProviderRequestId::new(self.next_request_id);
        let Some(provider) = self.state.active_workspace_mut() else {
            return Vec::new();
        };
        let Some(load) = provider.start_visible_detail_load(request_id) else {
            return Vec::new();
        };
        self.next_request_id += 1;
        let (request_id, provider_id, target, view_id) = load.into_request_parts();
        vec![ProviderRequest::LoadResourceDetails {
            request_id,
            provider_id,
            target,
            view_id,
        }]
    }

    fn apply_details_completed(
        &mut self,
        request_id: ProviderRequestId,
        provider_id: ProviderId,
        target: ResourceTarget,
        view_id: DetailViewId,
        result: Result<ResourceDetails, WorkspaceError>,
    ) {
        let Some(provider) = self
            .state
            .providers
            .iter_mut()
            .find(|provider| provider.id() == &provider_id)
        else {
            return;
        };
        provider.complete_detail_load(DetailCompletion::new(
            request_id,
            provider_id,
            target,
            view_id,
            result,
        ));
    }

    fn start_refresh(&mut self, provider_id: ProviderId) -> ProviderRequest {
        let request_id = ProviderRequestId(self.next_request_id);
        self.next_request_id += 1;
        self.pending_refreshes
            .insert(request_id, provider_id.clone());
        ProviderRequest::RefreshWorkspace {
            request_id,
            provider_id,
        }
    }

    fn apply_resource_command_result(
        &mut self,
        request_id: ProviderRequestId,
        provider_id: ProviderId,
        target: ResourceTarget,
        command: ResourceCommand,
        result: Result<(), WorkspaceError>,
    ) -> Vec<ProviderRequest> {
        let Some(running) = self
            .state
            .running_commands
            .iter()
            .position(|running| {
                running.request_id == request_id
                    && running.provider_id == provider_id
                    && running.target == target
                    && running.command == command
            })
            .map(|index| self.state.running_commands.remove(index))
        else {
            return Vec::new();
        };
        if let Err(error) = result {
            self.state.command_error = Some(operation_failure(
                &running.provider_name,
                &running.command.to_string(),
                &running.resource_name,
                &running.target,
                &error.message,
            ));
            return Vec::new();
        }
        self.state.command_error = None;
        if !self.is_active_provider(&running.provider_id) {
            return Vec::new();
        }
        self.refresh_active_provider()
    }

    fn apply_resource_shell_started(&mut self, session_id: ResourceShellSessionId) {
        if let Some(session) = self
            .state
            .resource_shell_sessions
            .iter_mut()
            .find(|session| session.id == session_id)
            && session.lifecycle == ResourceShellSessionLifecycle::Starting
        {
            session.lifecycle = ResourceShellSessionLifecycle::Running;
        }
    }

    fn apply_resource_shell_start_failed(
        &mut self,
        session_id: ResourceShellSessionId,
        reason: String,
    ) -> Vec<ProviderRequest> {
        let Some(session) = self.state.resource_shell_sessions.iter_mut().find(|s| {
            s.id == session_id
                && matches!(
                    s.lifecycle,
                    ResourceShellSessionLifecycle::Starting
                        | ResourceShellSessionLifecycle::Running
                )
        }) else {
            return Vec::new();
        };
        session.lifecycle = ResourceShellSessionLifecycle::StartFailed(reason.clone());
        let Some(username) = session.username.clone() else {
            return Vec::new();
        };
        let Some(workspace) = self
            .state
            .providers
            .iter()
            .find(|p| p.id() == &session.provider_id)
        else {
            return Vec::new();
        };
        let key = super::ShellUserKey {
            provider_id: session.provider_id.clone(),
            target_environment: workspace.target_environment().cloned(),
            target: session.target.clone(),
        };
        let enlarged = matches!(self.state.resource_shell_presentation, ResourceShellPresentation::Enlarged(id) if id == session_id);
        let requests = self.open_shell_user_picker_for(key, enlarged);
        if let Some(picker) = self.state.shell_user_picker.as_mut() {
            picker.input = username;
            picker.error = Some(reason);
        }
        requests
    }

    fn apply_resource_shell_exited(
        &mut self,
        session_id: ResourceShellSessionId,
    ) -> Vec<ProviderRequest> {
        let Some(session) = self
            .state
            .resource_shell_sessions
            .iter_mut()
            .find(|session| session.id == session_id)
        else {
            return Vec::new();
        };
        let provider_id = session.provider_id.clone();
        session.lifecycle = ResourceShellSessionLifecycle::Exited;
        if self.is_active_provider(&provider_id) {
            self.refresh_active_provider()
        } else {
            Vec::new()
        }
    }

    fn is_active_provider(&self, provider_id: &ProviderId) -> bool {
        self.state
            .active_workspace()
            .is_some_and(|provider| provider.id() == provider_id)
    }

    fn handle_resource_command(&mut self, command: ResourceCommand) -> Vec<ProviderRequest> {
        let Some(provider) = self.state.active_workspace() else {
            return Vec::new();
        };
        let Some(target) = provider.selected_resource_target() else {
            return Vec::new();
        };
        let Some(resource) = provider.selected_resource() else {
            return Vec::new();
        };
        if !resource.available_commands.contains(&command) {
            return Vec::new();
        }
        let provider_id = provider.id().clone();
        let provider_name = provider.name().to_owned();
        let resource_name = resource.name.clone();
        let target = ResourceCommandInvocation {
            provider_id,
            provider_name,
            target,
            resource_name,
            command,
            state: resource.state,
        };
        if command == ResourceCommand::Delete {
            self.state.confirmation = Some(Confirmation::ResourceCommand(target));
            return Vec::new();
        }
        self.dispatch_resource_command(target)
    }

    fn request_quit(&mut self) -> Vec<ProviderRequest> {
        if matches!(
            self.state.confirmation,
            Some(Confirmation::QuitResourceShellSessions)
        ) {
            return Vec::new();
        }
        let session_count = self.state.live_resource_shell_sessions().count();
        if session_count == 0 {
            self.quit_is_ready = true;
        } else {
            self.state.confirmation = Some(Confirmation::QuitResourceShellSessions);
        }
        Vec::new()
    }

    fn live_resource_shell_session_ids(&self) -> Vec<ResourceShellSessionId> {
        self.state
            .live_resource_shell_sessions()
            .map(|session| session.id)
            .collect()
    }

    fn dispatch_resource_command(
        &mut self,
        target: ResourceCommandInvocation,
    ) -> Vec<ProviderRequest> {
        self.state.command_error = None;
        let request_id = ProviderRequestId(self.next_request_id);
        self.next_request_id += 1;
        self.state.running_commands.push(RunningResourceCommand {
            request_id,
            provider_id: target.provider_id.clone(),
            provider_name: target.provider_name,
            target: target.target.clone(),
            resource_name: target.resource_name.clone(),
            command: target.command,
        });

        vec![ProviderRequest::ExecuteResourceCommand {
            request_id,
            provider_id: target.provider_id,
            target: target.target,
            command: target.command,
            state: target.state,
        }]
    }

    /// Opens the selected Resource's Shell Detail View Tab in its enlarged
    /// presentation.
    ///
    /// A Resource whose Provider offers no shell asks for nothing, so an
    /// unsupported operation stays unsupported rather than being attempted and
    /// refused.
    fn open_shell(&mut self) {
        let started = self
            .state
            .active_workspace_mut()
            .is_some_and(ProviderWorkspaceState::select_resource_shell_tab);
        if started {
            self.state.focused_pane = FocusedPane::Details;
            if let Some(session_id) = self.start_selected_resource_shell() {
                self.state.resource_shell_presentation =
                    ResourceShellPresentation::Enlarged(session_id);
            }
        }
    }

    /// Opens the selected Resource's Shell Detail View Tab in Details.
    fn open_shell_in_details(&mut self) {
        let started = self
            .state
            .active_workspace_mut()
            .is_some_and(ProviderWorkspaceState::select_resource_shell_tab);
        if started {
            self.state.focused_pane = FocusedPane::Details;
            self.start_selected_resource_shell();
        }
    }

    fn start_selected_resource_shell(&mut self) -> Option<ResourceShellSessionId> {
        let provider = self.state.active_workspace()?;
        if !provider.selected_resource_shell_tab() {
            return None;
        }
        let provider_id = provider.id().clone();
        let target = provider.selected_resource_target()?;
        let resource = provider.selected_resource()?;
        let process = resource.shell.clone()?;
        if let Some(session) = self.state.resource_shell_sessions.iter().find(|session| {
            session.provider_id == provider_id
                && session.target == target
                && matches!(
                    session.lifecycle,
                    ResourceShellSessionLifecycle::Starting
                        | ResourceShellSessionLifecycle::Running
                )
        }) {
            return Some(session.id);
        }
        self.retire_resource_shell_sessions(|session| {
            session.provider_id == provider_id
                && session.target == target
                && session.lifecycle == ResourceShellSessionLifecycle::Exited
        });
        Some(self.start_resource_shell(provider_id, target, None, process))
    }

    fn start_resource_shell(
        &mut self,
        provider_id: ProviderId,
        target: ResourceTarget,
        username: Option<String>,
        process: super::ResourceShellProcess,
    ) -> ResourceShellSessionId {
        let session = ResourceShellSession {
            id: ResourceShellSessionId(self.next_resource_shell_session_id),
            provider_id,
            target,
            username,
            lifecycle: ResourceShellSessionLifecycle::Starting,
        };
        self.next_resource_shell_session_id += 1;
        let session_id = session.id;
        self.state.resource_shell_sessions.push(session.clone());
        self.pending_resource_shell_effects
            .push(ResourceShellEffect::Start { session, process });
        session_id
    }

    fn toggle_resource_shell_size(&mut self) {
        if matches!(
            self.state.resource_shell_presentation,
            ResourceShellPresentation::Enlarged(_)
        ) {
            self.state.resource_shell_presentation = ResourceShellPresentation::Details;
            return;
        }
        let session_id = self
            .state
            .visible_resource_shell_session()
            .map(|session| session.id);
        if let Some(session_id) = session_id {
            self.state.resource_shell_presentation =
                ResourceShellPresentation::Enlarged(session_id);
        }
    }

    fn toggle_command_palette(&mut self) {
        if self.state.command_palette.take().is_some() {
            return;
        }
        let scope = self.active_scope();
        let target = self
            .selected_resource()
            .map(|resource| resource.name.clone())
            .or_else(|| {
                self.state
                    .active_workspace()
                    .map(|workspace| workspace.name().to_owned())
            })
            .unwrap_or_else(|| "Tuivir".to_owned());
        self.state.command_palette = Some(CommandPalette {
            provider_id: self
                .state
                .active_workspace()
                .map(|workspace| workspace.id().clone()),
            resource_target: self
                .state
                .active_workspace()
                .and_then(ProviderWorkspaceState::selected_resource_target),
            target,
            scope,
            query: String::new(),
            selected: 0,
            total: 0,
            entries: Vec::new(),
        });
    }

    fn refresh_palette(&mut self) {
        let Some(mut palette) = self.state.command_palette.take() else {
            return;
        };
        if palette.scope != self.active_scope() {
            return;
        }
        if palette.provider_id
            != self
                .state
                .active_workspace()
                .map(|workspace| workspace.id().clone())
            || palette.resource_target
                != self
                    .state
                    .active_workspace()
                    .and_then(ProviderWorkspaceState::selected_resource_target)
        {
            return;
        }
        let entries = self
            .commands
            .all_in_scope(palette.scope)
            .filter(|entry| self.palette_command_available(entry.command))
            .map(|entry| PaletteEntry {
                id: entry.id,
                recent: false,
                command: entry.command,
                key: entry
                    .keys
                    .first()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                description: entry.description.to_owned(),
                scope_label: match entry.command {
                    Command::Resource(_)
                    | Command::OpenShell
                    | Command::OpenShellInDetails
                    | Command::OpenShellAs
                    | Command::StartResourceShell => palette.target.clone(),
                    _ => self
                        .state
                        .active_workspace()
                        .map(|workspace| workspace.name().to_owned())
                        .unwrap_or_else(|| "Tuivir".to_owned()),
                },
                matched_description: Vec::new(),
                matched_id: Vec::new(),
            })
            .collect();
        palette.search(entries);
        if palette.query.is_empty() {
            for entry in &mut palette.entries {
                entry.recent = self.recent_commands.contains(&entry.command);
            }
            palette.entries.sort_by_key(|entry| {
                self.recent_commands
                    .iter()
                    .position(|command| *command == entry.command)
                    .unwrap_or(usize::MAX)
            });
        }
        self.state.command_palette = Some(palette);
    }

    fn palette_command_available(&self, command: Command) -> bool {
        if !self.configuration_command_available(command) {
            return false;
        }
        match command {
            Command::ToggleCommandPalette => false,
            Command::CopyDetails => self.state.selected_details_text().is_some(),
            Command::FocusResourcePanel(index) => self
                .state
                .active_workspace()
                .and_then(ProviderWorkspaceState::resource_panel_count)
                .is_some_and(|count| index < count),
            Command::Resource(command) => self
                .selected_resource()
                .is_some_and(|resource| resource.available_commands.contains(&command)),
            Command::OpenShell | Command::OpenShellInDetails => self
                .selected_resource()
                .is_some_and(|resource| resource.shell.is_some()),
            Command::OpenShellAs => self.shell_user_selection_supported(),
            Command::StartResourceShell => {
                self.state
                    .active_workspace()
                    .is_some_and(ProviderWorkspaceState::selected_resource_shell_tab)
                    && self
                        .selected_resource()
                        .is_some_and(|resource| resource.shell.is_some())
            }
            _ => true,
        }
    }

    fn selected_resource(&self) -> Option<&super::Resource> {
        self.state.active_workspace()?.selected_resource()
    }

    fn refresh_active_provider(&mut self) -> Vec<ProviderRequest> {
        let Some(provider_id) = self
            .state
            .active_workspace()
            .map(|provider| provider.id().clone())
        else {
            return Vec::new();
        };
        if self
            .pending_refreshes
            .values()
            .any(|pending| pending == &provider_id)
        {
            return Vec::new();
        }
        vec![self.start_refresh(provider_id)]
    }

    fn focus_resource_panel(&mut self, index: usize) {
        let Some(provider) = self.state.active_workspace_mut() else {
            return;
        };
        if provider.focus_resource_panel_at(index) {
            self.state.focused_pane = FocusedPane::Resources;
        }
    }

    fn cycle_focus(&mut self, delta: isize) {
        let Some(provider) = self.state.active_workspace() else {
            self.state.focused_pane = FocusedPane::Resources;
            return;
        };
        let Some(panel_count) = provider.resource_panel_count() else {
            self.state.focused_pane = FocusedPane::Resources;
            return;
        };
        let current = match self.state.focused_pane {
            FocusedPane::Resources => provider.focused_resource_panel_index().unwrap_or(0),
            FocusedPane::Details => panel_count,
            FocusedPane::Providers => 0,
        };
        let pane_count = panel_count + 1;
        let next = (current as isize + delta).rem_euclid(pane_count as isize) as usize;
        match next {
            next if next < panel_count => self.focus_resource_panel(next),
            _ => self.state.focused_pane = FocusedPane::Details,
        }
    }

    fn move_resource_selection(&mut self, delta: isize) {
        if let Some(provider) = self.state.active_workspace_mut() {
            provider.move_resource_selection(delta);
        }
    }

    /// Accepts the host's measured Settings content limit and clamps scrolling after resize.
    pub fn set_configuration_scroll_limit(&mut self, limit: u16) {
        if let Some(draft) = self.selected_configuration_mut() {
            draft.scroll_limit = limit;
            draft.scroll = draft.scroll.min(limit);
        }
    }

    fn selected_configuration_mut(&mut self) -> Option<&mut ConfigurationDraft> {
        let workspace = self.state.active_workspace()?;
        let target = workspace.selected_resource_target()?;
        let key = (workspace.id().clone(), target);
        self.state.configuration_drafts.get_mut(&key)
    }

    fn scroll_details(&mut self, delta: isize) {
        if self.state.configuration_selected() {
            if let Some(draft) = self.selected_configuration_mut() {
                draft.scroll = (usize::from(draft.scroll).saturating_add_signed(delta))
                    .min(usize::from(draft.scroll_limit)) as u16;
            }
        } else if let Some(provider) = self.state.active_workspace_mut() {
            provider.scroll_details(delta);
        }
    }

    /// Moves through the views the selected Resource's panel offers.
    ///
    /// The views are a ring: three tabs are few enough that walking off one end
    /// is a request for the other, not a mistake to clamp.
    fn move_detail_view(&mut self, delta: isize) {
        if let Some(provider) = self.state.active_workspace_mut() {
            provider.move_detail_view(delta);
        }
    }

    fn move_provider_selection(&mut self, delta: isize) -> Vec<ProviderRequest> {
        let provider_count = self.state.providers.len();
        if provider_count < 2 {
            return Vec::new();
        }
        let Some(active_provider) = self.state.active_provider else {
            return Vec::new();
        };
        let next = (active_provider as isize + delta).rem_euclid(provider_count as isize) as usize;
        self.activate_provider(next)
    }
}
