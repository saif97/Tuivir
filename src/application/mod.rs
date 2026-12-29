mod configuration;
pub use configuration::{
    ConfigurationChange, ConfigurationDraft, ConfigurationField, ConfigurationOutcome,
    ConfigurationReview, ConfigurationSelection, ConfigurationUpdate, FieldConstraint, MemoryGiB,
    ResourceConfiguration,
};
mod app;
mod command;
mod fuzzy;
mod key;
mod keybinding;
mod palette;
mod pane_boundary;
pub use palette::{CommandPalette, PaletteEntry};
mod provider;
mod resource_shell_controls;
mod shell;
mod text_selection;
mod theme;
pub use theme::Theme;
mod workspace;
pub use text_selection::{DetailSelectionPoint, TextSelection};

pub use app::{
    App, AppEvent, AppState, Confirmation, FocusedPane, HelpEntry, KeyHints,
    ResourceCommandInvocation, RunningResourceCommand,
};
pub use command::{
    Command, CommandRegistry, CommandScope, EffectiveCommand, NUMBERED_RESOURCE_PANEL_CAPACITY,
    ResourceCommand,
};
pub use key::{InvalidKey, Key, Named};
pub use keybinding::KeybindingError;
pub use pane_boundary::PaneBoundary;
pub use provider::{
    DetailView, LifecycleCommandPolicy, ProviderRequest, ProviderRequestId, Resource,
    ResourceDetails, ResourcePanel, WorkspaceError, WorkspaceSnapshot, lifecycle_commands,
};
pub use resource_shell_controls::ResourceShellControls;
pub use shell::{
    ResourceShellEffect, ResourceShellPresentation, ResourceShellProcess, ResourceShellSession,
    ResourceShellSessionId, ResourceShellSessionLifecycle,
};
pub use workspace::{
    DetailCompletion, DetailContent, DetailLoad, DetailPosition, DetailSelection,
    ProviderWorkspaceState, ResourceDetailsView, ResourcePanelView, WorkspaceLoadState,
    WorkspacePresentation, WorkspaceView,
};

mod shell_user;
pub use shell_user::{DefaultShellUser, ShellUserKey, ShellUserPicker, VerifiedShellUser};
