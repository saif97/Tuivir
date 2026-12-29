use std::{future::Future, pin::Pin};

use serde::Deserialize;

use crate::{
    application::{LifecycleCommandPolicy, ResourceShellProcess, lifecycle_commands},
    infrastructure::process::{CliRunner, ProcessError, ProcessSpec},
    infrastructure::provider::{
        DetailView, DetailViewId, Provider, ProviderDiscovery, ProviderId, ProviderWorkspace,
        Resource, ResourceCommand, ResourceDetails, ResourceId, ResourcePanel, ResourcePanelId,
        ResourceState, ResourceTarget, TargetEnvironment, WorkspaceError, WorkspaceSnapshot,
        provider_cli_error, require_resource_state,
    },
};

const PROVIDER_ID: &str = "incus";
const PROVIDER_NAME: &str = "Incus";
/// What a user can run to check the Target Environment a refresh could not read.
const REFRESH_HELP: &str = "Run `incus list` to verify access to the current Target Environment.";
const STORAGE_POOL_REFRESH_HELP: &str =
    "Run `incus storage list` to verify access to storage pools.";
const VOLUME_REFRESH_HELP: &str =
    "Run `incus storage volume list <pool>` to verify access to custom Volumes.";
const IMAGE_REFRESH_HELP: &str =
    "Run `incus image list` to verify access to images in the current Target Environment.";
const IMAGES_PANEL_ID: &str = "images";
const INSTANCES_PANEL_ID: &str = "instances";
const VOLUMES_PANEL_ID: &str = "volumes";
const INFO_VIEW_ID: &str = "info";
const CONFIG_VIEW_ID: &str = "config";
const CONSOLE_LOG_VIEW_ID: &str = "console-log";
/// Incus gives a VM's root disk this size when neither the instance nor its
/// storage pool sets one.
const DEFAULT_VM_ROOT_DISK_BYTES: u64 = 10 << 30;

pub struct IncusWorkspace;

#[derive(Deserialize)]
struct InstanceRow {
    name: String,
    status: String,
    #[serde(rename = "type")]
    instance_type: String,
    architecture: String,
    location: String,
}

#[derive(Deserialize)]
struct StoragePoolRow {
    name: String,
}

#[derive(Deserialize)]
struct StorageVolumeRow {
    name: String,
    #[serde(rename = "type")]
    volume_type: String,
    content_type: String,
    description: String,
    project: String,
    location: String,
}

#[derive(Deserialize)]
struct ImageAlias {
    name: String,
}

#[derive(Deserialize)]
struct ImageRow {
    fingerprint: String,
    aliases: Vec<ImageAlias>,
    properties: std::collections::BTreeMap<String, String>,
    architecture: String,
    #[serde(rename = "type")]
    image_type: String,
    size: u64,
    public: bool,
    uploaded_at: String,
}

fn image_resources(output: &str) -> Result<Vec<Resource>, WorkspaceError> {
    let rows: Vec<ImageRow> = serde_json::from_str(output).map_err(|error| {
        WorkspaceError::with_help(
            format!("Incus returned malformed image data: {error}"),
            IMAGE_REFRESH_HELP,
        )
    })?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let aliases = row
                .aliases
                .into_iter()
                .map(|alias| alias.name)
                .collect::<Vec<_>>()
                .join(", ");
            Resource {
                id: ResourceId::new(&row.fingerprint),
                name: if aliases.is_empty() {
                    row.fingerprint.clone()
                } else {
                    aliases
                },
                secondary_text: None,
                status: None,
                state: None,
                fields: vec![
                    ("Fingerprint", row.fingerprint),
                    (
                        "Description",
                        row.properties
                            .get("description")
                            .cloned()
                            .unwrap_or_default(),
                    ),
                    ("Architecture", row.architecture),
                    ("Type", row.image_type),
                    ("Size", format!("{:.1} MiB", row.size as f64 / 1_048_576.0)),
                    ("Public", if row.public { "yes" } else { "no" }.into()),
                    ("Uploaded", row.uploaded_at),
                ],
                snapshot_details: Vec::new(),
                available_commands: &[],
                shell: None,
            }
        })
        .collect())
}

fn instance_resources(output: &str) -> Result<Vec<Resource>, WorkspaceError> {
    let rows: Vec<InstanceRow> =
        serde_json::from_str(output).map_err(|error| WorkspaceError::new(error.to_string()))?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let state = incus_resource_state(&row.status);
            Resource {
                id: ResourceId::new(&row.name),
                shell: instance_shell(state, &row.name),
                name: row.name,
                secondary_text: None,
                status: Some(row.status),
                state: Some(state),
                fields: vec![
                    ("Type", row.instance_type),
                    ("Architecture", row.architecture),
                    ("Location", row.location),
                ],
                snapshot_details: Vec::new(),
                available_commands: lifecycle_commands(
                    state,
                    LifecycleCommandPolicy::RestartAndResume,
                ),
            }
        })
        .collect())
}

async fn custom_volume_resources(
    cli: &dyn CliRunner,
    pools_output: &str,
) -> Result<Vec<Resource>, WorkspaceError> {
    let pools: Vec<StoragePoolRow> = serde_json::from_str(pools_output).map_err(|error| {
        storage_pool_refresh_error(format!(
            "Incus returned malformed storage pool data: {error}"
        ))
    })?;
    let mut resources = Vec::new();
    for pool in pools {
        let output = cli
            .run(ProcessSpec::new(
                "incus",
                &[
                    "storage",
                    "volume",
                    "list",
                    pool.name.as_str(),
                    "type=custom",
                    "--format=json",
                ],
            ))
            .await
            .map_err(|error| {
                volume_refresh_failure(
                    error,
                    &format!("Incus could not list custom Volumes in pool {}", pool.name),
                )
            })?;
        let rows: Vec<StorageVolumeRow> =
            serde_json::from_str(&output.stdout).map_err(|error| {
                volume_refresh_error(format!(
                    "Incus returned malformed Volume data for pool {}: {error}",
                    pool.name
                ))
            })?;
        resources.extend(rows.into_iter().filter_map(|row| {
            if row.volume_type != "custom" || row.name.contains('/') {
                return None;
            }
            Some(Resource {
                id: ResourceId::new(format!("{}/{}", pool.name, row.name)),
                name: row.name,
                secondary_text: Some(pool.name.clone()),
                status: None,
                state: None,
                fields: vec![
                    ("Pool", pool.name.clone()),
                    ("Content Type", row.content_type),
                    ("Description", row.description),
                    ("Project", row.project),
                    ("Location", row.location),
                ],
                snapshot_details: Vec::new(),
                available_commands: &[ResourceCommand::Delete],
                shell: None,
            })
        }));
    }
    resources.sort_by(|left, right| {
        left.secondary_text
            .cmp(&right.secondary_text)
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(resources)
}

impl ProviderWorkspace for IncusWorkspace {
    fn shell_accounts<'a>(
        &'a self,
        cli: &'a dyn CliRunner,
        target: &'a ResourceTarget,
    ) -> super::ShellAccountsFuture<'a> {
        Box::pin(async move {
            super::shell_users::discover(
                cli,
                ProcessSpec::new(
                    "incus",
                    &[
                        "exec",
                        &target.resource_id().0,
                        "--",
                        "/bin/sh",
                        "-c",
                        super::shell_users::DISCOVER,
                    ],
                ),
            )
            .await
        })
    }

    fn shell_as<'a>(
        &'a self,
        cli: &'a dyn CliRunner,
        target: &'a ResourceTarget,
        username: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<ResourceShellProcess, WorkspaceError>> + Send + 'a>>
    {
        Box::pin(async move {
            use super::shell_users::{READY, START_LOGIN, VERIFY, verify};
            let id = &target.resource_id().0;
            verify(
                cli,
                ProcessSpec::new(
                    "incus",
                    &["exec", id, "--", "su", "-l", "--", username, "-c", VERIFY],
                ),
            )
            .await?;
            Ok(ResourceShellProcess::new(
                "incus",
                &[
                    "exec",
                    id,
                    "--",
                    "su",
                    "-l",
                    "--",
                    username,
                    "-c",
                    START_LOGIN,
                ],
            )
            .with_startup_marker(READY))
        })
    }

    fn write_configuration<'a>(
        &'a self,
        cli: &'a dyn CliRunner,
        target: &'a ResourceTarget,
        actual: &'a crate::application::ResourceConfiguration,
        changes: &'a [crate::application::ConfigurationChange],
    ) -> Pin<Box<dyn Future<Output = Result<(), WorkspaceError>> + Send + 'a>> {
        Box::pin(async move {
            let stop = actual.state == ResourceState::Running
                && changes
                    .iter()
                    .any(|change| change.field.update.requires_stop(&change.proposed));
            if stop {
                self.execute_command(cli, target, ResourceCommand::Stop, Some(actual.state))
                    .await?;
            }
            let result = async {
                let instance = &target.resource_id().0;
                for change in changes {
                    if let Some(root) = RootDisk::from_field_id(&change.field.id) {
                        root.resize(cli, instance, &change.proposed).await?;
                        continue;
                    }
                    match change.field.id.as_str() {
                        "limits.cpu" | "limits.memory" => {
                            set_limit(cli, instance, &change.field.id, &change.proposed).await?
                        }
                        _ => {
                            return Err(WorkspaceError::new(
                                "Unsupported Incus configuration field",
                            ));
                        }
                    }
                }
                Ok(())
            }
            .await;
            if stop
                && let Err(restart) = self
                    .execute_command(
                        cli,
                        target,
                        ResourceCommand::Start,
                        Some(ResourceState::Stopped),
                    )
                    .await
            {
                return Err(WorkspaceError::new(match result {
                    Ok(()) => {
                        format!("Settings saved, but restart failed: {}", restart.message)
                    }
                    Err(error) => {
                        format!("{}; restart failed: {}", error.message, restart.message)
                    }
                }));
            }
            result
        })
    }

    fn load_configuration<'a>(
        &'a self,
        cli: &'a dyn CliRunner,
        target: &'a ResourceTarget,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<crate::application::ResourceConfiguration, WorkspaceError>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            if target.panel_id().0 != INSTANCES_PANEL_ID {
                return Err(WorkspaceError::new(
                    "Incus configuration editing is only available for instances",
                ));
            }
            let (output, server) = tokio::try_join!(
                cli.run(ProcessSpec::new(
                    "incus",
                    &["list", &target.resource_id().0, "--format=json"]
                )),
                cli.run(ProcessSpec::new("incus", &["query", "/1.0"])),
            )
            .map_err(|error| {
                WorkspaceError::new(provider_cli_error(
                    PROVIDER_NAME,
                    &error,
                    "Could not load instance configuration and capabilities",
                ))
            })?;
            let server: serde_json::Value =
                serde_json::from_str(&server.stdout).map_err(|error| {
                    WorkspaceError::new(format!("Malformed Incus capabilities: {error}"))
                })?;
            let extensions = server["api_extensions"]
                .as_array()
                .ok_or_else(|| WorkspaceError::new("Incus omitted server capabilities"))?;
            let supports = |extension: &str| {
                extensions
                    .iter()
                    .any(|value| value.as_str() == Some(extension))
            };
            let rows: Vec<serde_json::Value> =
                serde_json::from_str(&output.stdout).map_err(|error| {
                    WorkspaceError::new(format!("Malformed Incus configuration: {error}"))
                })?;
            let row = rows
                .iter()
                .find(|row| row["name"].as_str() == Some(&target.resource_id().0))
                .ok_or_else(|| WorkspaceError::new("Incus instance no longer exists"))?;
            let vm = row["type"].as_str() == Some("virtual-machine");
            let config = row["expanded_config"]
                .as_object()
                .ok_or_else(|| WorkspaceError::new("Incus omitted effective configuration"))?;
            use crate::application::{
                ConfigurationField, ConfigurationUpdate, FieldConstraint, ResourceConfiguration,
            };
            let value = |key: &str, default: &str| {
                config
                    .get(key)
                    .and_then(|value| value.as_str())
                    .unwrap_or(default)
                    .to_string()
            };
            let enabled =
                |key: &str, default: bool| match value(key, "").to_ascii_lowercase().as_str() {
                    "true" | "yes" | "1" | "on" => true,
                    "false" | "no" | "0" | "off" => false,
                    _ => default,
                };
            let cpu = value("limits.cpu", if vm { "1" } else { "" });
            let cpu_update = if !vm {
                ConfigurationUpdate::Live
            } else if !supports("cpu_hotplug")
                || cpu.parse::<u32>().ok().is_none_or(|count| count > 64)
            {
                ConfigurationUpdate::Stopped
            } else {
                ConfigurationUpdate::CpuHotplug { maximum: 64 }
            };
            let memory_update = if vm
                && (!supports("memory_hotplug")
                    || !enabled("limits.memory.hotplug", true)
                    || enabled("limits.memory.hugepages", false))
            {
                ConfigurationUpdate::Stopped
            } else {
                ConfigurationUpdate::Live
            };
            let mut configuration = ResourceConfiguration {
                stop_preserves_resource: row["ephemeral"].as_bool() != Some(true),
                fields: vec![
                    ConfigurationField {
                        id: "limits.cpu".into(),
                        update: cpu_update,
                        label: if vm && supports("instance_limits_cpu_topology") {
                            "CPU count, IDs or topology"
                        } else {
                            "CPU count or IDs"
                        }
                        .into(),
                        value: value("limits.cpu", if vm { "1" } else { "" }),
                        constraint: FieldConstraint::CpuSelection {
                            topology: vm && supports("instance_limits_cpu_topology"),
                        },
                    },
                    ConfigurationField {
                        id: "limits.memory".into(),
                        update: memory_update,
                        label: "Memory limit (GiB or %)".into(),
                        value: {
                            let native = value("limits.memory", if vm { "1GiB" } else { "" });
                            if native.ends_with('%') {
                                native
                            } else {
                                native_gib(&native, "memory")?
                                    .map(|size| size.to_string())
                                    .unwrap_or_default()
                            }
                        },
                        constraint: FieldConstraint::MemoryGiB {
                            minimum_bytes: 1,
                            maximum_bytes: None,
                            step_bytes: 1,
                            unlimited: false,
                            percent: true,
                        },
                    },
                ],
                state: incus_resource_state(row["status"].as_str().unwrap_or("unknown")),
                notice:
                    "Edits set overrides on the selected instance; shared profiles stay unchanged."
                        .into(),
            };
            let root = RootDisk::of(row);
            if let Some(root) = &root {
                configuration.fields.push(root.field(vm));
            }
            for (id, label, value) in [
                ("kind", "Kind", row["type"].as_str()),
                ("architecture", "Architecture", row["architecture"].as_str()),
            ] {
                if let Some(value) = value {
                    configuration
                        .fields
                        .push(ConfigurationField::read_only(id, label, value));
                }
            }
            if let Some(profiles) = row["profiles"].as_array() {
                configuration.fields.push(ConfigurationField::read_only(
                    "profiles",
                    "Profiles",
                    profiles
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", "),
                ));
            }
            let mut excluded = vec![
                "/name",
                "/status",
                "/type",
                "/architecture",
                "/profiles",
                "/config",
                "/expanded_config/limits.cpu",
                "/expanded_config/limits.memory",
            ];
            if row.get("expanded_devices").is_some() {
                excluded.push("/devices");
            }
            let root_size_path = root
                .as_ref()
                .map(|root| format!("/expanded_devices/{}/size", root.device));
            if let Some(path) = &root_size_path {
                excluded.push(path);
            }
            super::configuration::append_native_fields(&mut configuration.fields, row, &excluded);
            Ok(configuration)
        })
    }

    fn id(&self) -> ProviderId {
        ProviderId::new(PROVIDER_ID)
    }

    fn discover<'a>(
        &'a self,
        cli: &'a dyn CliRunner,
    ) -> Pin<Box<dyn Future<Output = Option<ProviderDiscovery>> + Send + 'a>> {
        Box::pin(async move {
            let (remote, project) = tokio::join!(
                cli.run(ProcessSpec::new("incus", &["remote", "get-default"])),
                cli.run(ProcessSpec::new("incus", &["project", "get-current"])),
            );
            let remote = match remote {
                Err(ProcessError::ExecutableNotFound) => return None,
                Err(error) => {
                    return Some(discovery_error(
                        provider_cli_error(
                            PROVIDER_NAME,
                            &error,
                            "Incus could not report its default remote",
                        ),
                        "incus remote get-default",
                    ));
                }
                Ok(output) => output.stdout.trim().to_owned(),
            };
            let project = match project {
                Err(error) => {
                    return Some(discovery_error(
                        provider_cli_error(
                            PROVIDER_NAME,
                            &error,
                            "Incus could not report the current project",
                        ),
                        "incus project get-current",
                    ));
                }
                Ok(output) => output.stdout.trim().to_owned(),
            };

            Some(ProviderDiscovery::new(
                Provider::new(
                    self.id(),
                    PROVIDER_NAME,
                    Some(TargetEnvironment::new(format!("{remote} / {project}"))),
                    None,
                ),
                None,
            ))
        })
    }

    fn refresh<'a>(
        &'a self,
        cli: &'a dyn CliRunner,
    ) -> Pin<Box<dyn Future<Output = Result<WorkspaceSnapshot, WorkspaceError>> + Send + 'a>> {
        Box::pin(async move {
            let (output, pools_output) = tokio::try_join!(
                async {
                    cli.run(ProcessSpec::new("incus", &["list", "--format=json"]))
                        .await
                        .map_err(refresh_failure)
                },
                async {
                    cli.run(ProcessSpec::new(
                        "incus",
                        &["storage", "list", "--format=json"],
                    ))
                    .await
                    .map_err(storage_pool_refresh_failure)
                }
            )?;
            let resources = instance_resources(&output.stdout)?;
            let volume_resources = custom_volume_resources(cli, &pools_output.stdout).await?;
            let images_output = cli
                .run(ProcessSpec::new(
                    "incus",
                    &["image", "list", "--format=json"],
                ))
                .await
                .map_err(|error| {
                    let message =
                        provider_cli_error(PROVIDER_NAME, &error, "Incus could not list images");
                    match error {
                        ProcessError::Exited(_) => {
                            WorkspaceError::with_help(message, IMAGE_REFRESH_HELP)
                        }
                        _ => WorkspaceError::new(message),
                    }
                })?;
            let images = image_resources(&images_output.stdout)?;

            Ok(WorkspaceSnapshot {
                panels: vec![
                    ResourcePanel {
                        id: ResourcePanelId::new(INSTANCES_PANEL_ID),
                        title: "Instances".to_owned(),
                        detail_views: instance_detail_views(),
                        resources,
                    },
                    ResourcePanel {
                        id: ResourcePanelId::new(VOLUMES_PANEL_ID),
                        title: "Volumes".to_owned(),
                        detail_views: vec![
                            DetailView::new(INFO_VIEW_ID, "Info"),
                            DetailView::new(CONFIG_VIEW_ID, "Config"),
                        ],
                        resources: volume_resources,
                    },
                    ResourcePanel {
                        id: ResourcePanelId::new(IMAGES_PANEL_ID),
                        title: "Images".to_owned(),
                        detail_views: vec![DetailView::new(INFO_VIEW_ID, "Info")],
                        resources: images,
                    },
                ],
            })
        })
    }

    fn execute_command<'a>(
        &'a self,
        cli: &'a dyn CliRunner,
        target: &'a ResourceTarget,
        command: ResourceCommand,
        state: Option<ResourceState>,
    ) -> Pin<Box<dyn Future<Output = Result<(), WorkspaceError>> + Send + 'a>> {
        Box::pin(async move {
            let panel_id = target.panel_id();
            let resource_id = target.resource_id();
            if panel_id.0 == VOLUMES_PANEL_ID && command == ResourceCommand::Delete {
                let (pool, name) = volume_address(resource_id)?;
                cli.run(ProcessSpec::new(
                    "incus",
                    &["storage", "volume", "delete", pool, name],
                ))
                .await
                .map_err(|error| {
                    WorkspaceError::new(provider_cli_error(
                        PROVIDER_NAME,
                        &error,
                        &format!("Incus could not delete Volume {name} in pool {pool}"),
                    ))
                })?;
                return Ok(());
            }
            if panel_id.0 != INSTANCES_PANEL_ID {
                return Err(WorkspaceError::new(format!(
                    "Incus has no {command} command for Resource Panel {panel_id}"
                )));
            }
            let verb = match command {
                ResourceCommand::Start => "start",
                ResourceCommand::Stop => "stop",
                ResourceCommand::Restart => "restart",
                ResourceCommand::Resume => "unfreeze",
                ResourceCommand::Delete => "delete",
            };
            let mut args = vec![verb];
            // Incus deletes an instance plainly only from a stopped state; a
            // running or frozen one needs the force the user already confirmed.
            let state =
                require_resource_state(state, PROVIDER_NAME, "instance", command, resource_id)?;
            if command == ResourceCommand::Delete && state != ResourceState::Stopped {
                args.push("--force");
            }
            args.push(resource_id.0.as_str());
            cli.run(ProcessSpec::new("incus", &args))
                .await
                .map_err(|error| {
                    WorkspaceError::new(provider_cli_error(
                        PROVIDER_NAME,
                        &error,
                        &format!("Incus could not {command} instance {resource_id}"),
                    ))
                })?;
            Ok(())
        })
    }

    fn load_details<'a>(
        &'a self,
        cli: &'a dyn CliRunner,
        target: &'a ResourceTarget,
        view_id: &'a DetailViewId,
    ) -> Pin<Box<dyn Future<Output = Result<ResourceDetails, WorkspaceError>> + Send + 'a>> {
        Box::pin(async move {
            let panel_id = target.panel_id();
            let resource_id = target.resource_id();
            if panel_id.0 == IMAGES_PANEL_ID && view_id.0 == INFO_VIEW_ID {
                let output = cli
                    .run(ProcessSpec::new(
                        "incus",
                        &["image", "info", resource_id.0.as_str()],
                    ))
                    .await
                    .map_err(|error| {
                        WorkspaceError::new(provider_cli_error(
                            PROVIDER_NAME,
                            &error,
                            &format!("Incus could not load image information for {resource_id}"),
                        ))
                    })?;
                return Ok(ResourceDetails::from_output(&output.stdout));
            }
            if panel_id.0 == VOLUMES_PANEL_ID {
                let (pool, name) = volume_address(resource_id)?;
                let operation = match view_id.0.as_str() {
                    INFO_VIEW_ID => "info",
                    CONFIG_VIEW_ID => "show",
                    _ => {
                        return Err(WorkspaceError::new(format!(
                            "Incus has no {view_id} view for Volume {name} in pool {pool}"
                        )));
                    }
                };
                let output = cli
                    .run(ProcessSpec::new(
                        "incus",
                        &["storage", "volume", operation, pool, name],
                    ))
                    .await
                    .map_err(|error| {
                        WorkspaceError::new(provider_cli_error(
                            PROVIDER_NAME,
                            &error,
                            &format!(
                                "Incus could not load {view_id} for Volume {name} in pool {pool}"
                            ),
                        ))
                    })?;
                return Ok(ResourceDetails::from_output(&output.stdout));
            }
            if panel_id.0 != INSTANCES_PANEL_ID {
                return Err(WorkspaceError::new(format!(
                    "Incus has no {view_id} view for Resource Panel {panel_id}"
                )));
            }
            let Some(args) = instance_detail_command(view_id, resource_id.0.as_str()) else {
                return Err(WorkspaceError::new(format!(
                    "Incus has no {view_id} view for instance {resource_id}"
                )));
            };
            let output = cli
                .run(ProcessSpec::new("incus", &args))
                .await
                .map_err(|error| {
                    WorkspaceError::new(provider_cli_error(
                        PROVIDER_NAME,
                        &error,
                        &format!("Incus could not load {view_id} for instance {resource_id}"),
                    ))
                })?;
            Ok(ResourceDetails::from_output(&output.stdout))
        })
    }
}

/// Sets one `limits.*` key on the instance, converting a GiB memory size to bytes.
async fn set_limit(
    cli: &dyn CliRunner,
    instance: &str,
    key: &str,
    proposed: &str,
) -> Result<(), WorkspaceError> {
    let value = if key == "limits.memory" && !proposed.ends_with('%') {
        crate::application::MemoryGiB::parse(proposed)
            .ok_or_else(|| WorkspaceError::new("Invalid memory size in GiB"))?
            .bytes()
            .to_string()
    } else {
        proposed.to_owned()
    };
    cli.run(ProcessSpec::new(
        "incus",
        &["config", "set", instance, &format!("{key}={value}")],
    ))
    .await
    .map(|_| ())
    .map_err(|error| {
        WorkspaceError::new(provider_cli_error(
            PROVIDER_NAME,
            &error,
            "Incus could not update instance configuration",
        ))
    })
}

/// Reads an Incus size such as `512MiB` in GiB; an unset size stays unset.
fn native_gib(
    native: &str,
    quantity_name: &str,
) -> Result<Option<crate::application::MemoryGiB>, WorkspaceError> {
    if native.is_empty() {
        return Ok(None);
    }
    crate::application::MemoryGiB::from_native_quantity(native)
        .map(Some)
        .ok_or_else(|| {
            WorkspaceError::new(format!(
                "Incus returned an unsupported {quantity_name} size"
            ))
        })
}

/// An instance's Root Disk: the disk device mounted at `/`.
struct RootDisk<'a> {
    device: &'a str,
    /// The effective native size, empty when unset.
    size: &'a str,
    /// Whether the instance defines the device rather than inheriting it from
    /// a profile; `override` fails once the instance owns it.
    local: bool,
}

impl<'a> RootDisk<'a> {
    const FIELD_PREFIX: &'static str = "root-disk:";

    fn of(instance: &'a serde_json::Value) -> Option<Self> {
        let (device, config) = instance["expanded_devices"]
            .as_object()?
            .iter()
            .find(|(_, config)| config["type"] == "disk" && config["path"] == "/")?;
        Some(Self {
            device,
            size: config["size"].as_str().unwrap_or(""),
            local: instance["devices"].get(device).is_some(),
        })
    }

    /// The field id carries the device and its origin, so a write needs no
    /// second read and fails review if either changed since loading.
    fn field_id(&self) -> String {
        let origin = if self.local { "local" } else { "profile" };
        format!("{}{origin}:{}", Self::FIELD_PREFIX, self.device)
    }

    fn from_field_id(id: &'a str) -> Option<Self> {
        let (origin, device) = id.strip_prefix(Self::FIELD_PREFIX)?.split_once(':')?;
        Some(Self {
            device,
            size: "",
            local: origin == "local",
        })
    }

    fn field(&self, vm: bool) -> crate::application::ConfigurationField {
        use crate::application::{ConfigurationField, ConfigurationUpdate, FieldConstraint};
        let Ok(size) = native_gib(self.size, "disk") else {
            return ConfigurationField::read_only(self.field_id(), "Root disk size", self.size);
        };
        // Incus cannot shrink a VM's block volume.
        let minimum_bytes = if vm {
            size.map_or(DEFAULT_VM_ROOT_DISK_BYTES, |size| size.bytes())
        } else {
            1
        };
        ConfigurationField {
            id: self.field_id(),
            label: "Root disk size (GiB)".into(),
            value: size.map(|size| size.to_string()).unwrap_or_default(),
            constraint: FieldConstraint::MemoryGiB {
                minimum_bytes,
                maximum_bytes: None,
                step_bytes: 1,
                unlimited: false,
                percent: false,
            },
            update: ConfigurationUpdate::Live,
        }
    }

    /// Resizes the device on the instance itself, overriding an inherited
    /// device so shared profiles stay unchanged.
    async fn resize(
        &self,
        cli: &dyn CliRunner,
        instance: &str,
        proposed: &str,
    ) -> Result<(), WorkspaceError> {
        let bytes = crate::application::MemoryGiB::parse(proposed)
            .ok_or_else(|| WorkspaceError::new("Invalid disk size in GiB"))?
            .bytes();
        let verb = if self.local { "set" } else { "override" };
        cli.run(ProcessSpec::new(
            "incus",
            &[
                "config",
                "device",
                verb,
                instance,
                self.device,
                &format!("size={bytes}"),
            ],
        ))
        .await
        .map(|_| ())
        .map_err(|error| {
            WorkspaceError::new(provider_cli_error(
                PROVIDER_NAME,
                &error,
                "Incus could not resize the root disk",
            ))
        })
    }
}

/// The Incus command behind each declared view, or `None` for a view this
/// workspace never declared.
fn instance_detail_command<'a>(
    view_id: &DetailViewId,
    resource_id: &'a str,
) -> Option<Vec<&'a str>> {
    match view_id.0.as_str() {
        INFO_VIEW_ID => Some(vec!["info", resource_id]),
        CONFIG_VIEW_ID => Some(vec!["config", "show", resource_id]),
        CONSOLE_LOG_VIEW_ID => Some(vec!["console", "--show-log", resource_id]),
        _ => None,
    }
}

/// The views Incus itself offers for an instance, in the order the user moves
/// through them.
fn instance_detail_views() -> Vec<DetailView> {
    vec![
        DetailView::new(INFO_VIEW_ID, "Info"),
        DetailView::new(CONSOLE_LOG_VIEW_ID, "Console Log"),
        DetailView::configuration(),
    ]
}

fn volume_address(resource_id: &ResourceId) -> Result<(&str, &str), WorkspaceError> {
    resource_id
        .0
        .split_once('/')
        .filter(|(pool, name)| !pool.is_empty() && !name.is_empty())
        .ok_or_else(|| {
            WorkspaceError::new(format!(
                "Incus Volume identity {resource_id} does not contain a pool and name"
            ))
        })
}

/// Maps an Incus instance status onto the shared vocabulary.
///
/// Incus reports settled statuses (`Running`, `Stopped`, `Frozen`, `Error`)
/// alongside the transitional ones an operation passes through; anything else
/// is deliberately left `Unknown` rather than assumed to be stopped.
fn incus_resource_state(status: &str) -> ResourceState {
    if status.eq_ignore_ascii_case("running") {
        ResourceState::Running
    } else if status.eq_ignore_ascii_case("stopped") {
        ResourceState::Stopped
    } else if status.eq_ignore_ascii_case("frozen") {
        ResourceState::Paused
    } else if ["starting", "stopping", "freezing", "thawing"]
        .iter()
        .any(|transition| status.eq_ignore_ascii_case(transition))
    {
        ResourceState::Transitioning
    } else if status.eq_ignore_ascii_case("error") {
        ResourceState::Broken
    } else {
        ResourceState::Unknown
    }
}

/// The Resource Shell Session Incus offers inside an instance.
///
/// `incus exec` reaches only into a running instance, so every other state
/// offers none. An instance is a whole system rather than one packaged
/// process, so the shell worth giving the user is root's login shell: this is
/// what Incus's own `shell` alias expands to, spelled out here so it does not
/// depend on that alias surviving in the user's configuration.
fn instance_shell(state: ResourceState, name: &str) -> Option<ResourceShellProcess> {
    (state == ResourceState::Running).then(|| {
        ResourceShellProcess::new("incus", &["exec", name, "--", "su", "-l"]).with_user_selection()
    })
}

fn discovery_error(message: impl AsRef<str>, command: &str) -> ProviderDiscovery {
    ProviderDiscovery::new(
        Provider::new(ProviderId::new(PROVIDER_ID), PROVIDER_NAME, None, None),
        Some(WorkspaceError::with_help(
            message,
            &format!("Run `{command}` to verify the selected Target Environment."),
        )),
    )
}

/// A failed listing, carrying help only where it applies.
///
/// An Incus that is gone or would not start cannot answer `incus list`, so
/// suggesting it would send the user nowhere.
fn refresh_failure(error: ProcessError) -> WorkspaceError {
    let message = provider_cli_error(PROVIDER_NAME, &error, "Incus could not list instances");
    match error {
        ProcessError::Exited(_) => refresh_error(message),
        _ => WorkspaceError::new(message),
    }
}

fn refresh_error(message: impl AsRef<str>) -> WorkspaceError {
    WorkspaceError::with_help(message, REFRESH_HELP)
}

fn volume_refresh_failure(error: ProcessError, fallback: &str) -> WorkspaceError {
    let message = provider_cli_error(PROVIDER_NAME, &error, fallback);
    match error {
        ProcessError::Exited(_) => volume_refresh_error(message),
        _ => WorkspaceError::new(message),
    }
}

fn storage_pool_refresh_failure(error: ProcessError) -> WorkspaceError {
    let message = provider_cli_error(PROVIDER_NAME, &error, "Incus could not list storage pools");
    match error {
        ProcessError::Exited(_) => storage_pool_refresh_error(message),
        _ => WorkspaceError::new(message),
    }
}

fn storage_pool_refresh_error(message: impl AsRef<str>) -> WorkspaceError {
    WorkspaceError::with_help(message, STORAGE_POOL_REFRESH_HELP)
}

fn volume_refresh_error(message: impl AsRef<str>) -> WorkspaceError {
    WorkspaceError::with_help(message, VOLUME_REFRESH_HELP)
}
