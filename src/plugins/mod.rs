use crate::config::schema::{PluginEntryConfig, PluginsConfig};
use serde::{Deserialize, Serialize};

/// A configured knowledge-work plugin marketplace source.
///
/// Each marketplace points at a GitHub repository (optionally scoped to a
/// sub-path) that contains plugin manifests.  ZeroClaw reads those manifests
/// to build its in-memory plugin catalogue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginMarketplace {
    /// Human-readable label for the marketplace (e.g. `"anthropics/knowledge-work-plugins"`).
    pub name: String,
    /// GitHub repository in `owner/repo` format (e.g. `"anthropics/knowledge-work-plugins"`).
    pub repo: String,
    /// Optional sub-path inside the repository where plugin manifests live.
    /// Defaults to the repository root when absent.
    pub path: Option<String>,
}

/// Metadata describing a single plugin discovered from a marketplace.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginDescriptor {
    /// Stable identifier used in config (`enabled_plugins` list) and CLI output.
    pub id: String,
    /// Display name of the plugin.
    pub name: String,
    /// Short description of what the plugin does.
    pub description: String,
    /// Version string from the plugin manifest.
    pub version: String,
    /// Skills (capability names) this plugin exposes.
    pub skills: Vec<String>,
    /// Name of the marketplace this plugin was discovered from.
    pub marketplace: String,
}

/// In-memory model of all discovered marketplaces and their plugins.
///
/// Built once from the active [`PluginsConfig`] at startup (or CLI invocation)
/// and passed through the integration layer so extension points can query
/// which plugins are available and enabled for the current workspace.
#[derive(Debug, Default)]
pub struct PluginRegistry {
    /// All configured marketplaces.
    pub marketplaces: Vec<PluginMarketplace>,
    /// All plugins discovered across all marketplaces.
    pub plugins: Vec<PluginDescriptor>,
    /// IDs of plugins that are enabled for the current workspace.
    pub enabled: Vec<String>,
}

impl PluginRegistry {
    /// Return `true` if the given plugin ID is enabled for this workspace.
    pub fn is_enabled(&self, plugin_id: &str) -> bool {
        self.enabled.iter().any(|id| id == plugin_id)
    }

    /// Return all plugins that are currently enabled.
    pub fn enabled_plugins(&self) -> Vec<&PluginDescriptor> {
        self.plugins
            .iter()
            .filter(|p| self.is_enabled(&p.id))
            .collect()
    }
}

/// Build a [`PluginRegistry`] from the provided [`PluginsConfig`].
///
/// Marketplace discovery is intentionally local-only in this implementation:
/// it reads the declared marketplaces and constructs descriptors from the
/// `known_plugins` list embedded in config (or defaults when none are listed).
/// Full remote discovery (fetching GitHub manifests) is left as a future
/// extension — the primitives here are already wired to receive it.
pub fn load_registry(config: &PluginsConfig) -> PluginRegistry {
    let marketplaces: Vec<PluginMarketplace> = config
        .marketplaces
        .iter()
        .map(|m| PluginMarketplace {
            name: m.name.clone(),
            repo: m.repo.clone(),
            path: m.path.clone(),
        })
        .collect();

    // Build plugin descriptors from config-declared plugins.
    let mut plugins: Vec<PluginDescriptor> = Vec::new();
    for marketplace in &marketplaces {
        let declared: Vec<&PluginEntryConfig> = config
            .known_plugins
            .iter()
            .filter(|p| p.marketplace == marketplace.name)
            .collect();

        for entry in declared {
            plugins.push(PluginDescriptor {
                id: entry.id.clone(),
                name: entry.name.clone().unwrap_or_else(|| entry.id.clone()),
                description: entry
                    .description
                    .clone()
                    .unwrap_or_else(|| String::from("No description provided.")),
                version: entry
                    .version
                    .clone()
                    .unwrap_or_else(|| String::from("0.1.0")),
                skills: entry.skills.clone(),
                marketplace: marketplace.name.clone(),
            });
        }
    }

    // Any plugin in `enabled_plugins` that has no descriptor gets a minimal stub
    // so the registry faithfully reflects what the user declared.
    for enabled_id in &config.enabled_plugins {
        if !plugins.iter().any(|p| &p.id == enabled_id) {
            plugins.push(PluginDescriptor {
                id: enabled_id.clone(),
                name: enabled_id.clone(),
                description: String::from("Plugin declared in config but not yet discovered."),
                version: String::from("unknown"),
                skills: Vec::new(),
                marketplace: String::from("unknown"),
            });
        }
    }

    PluginRegistry {
        marketplaces,
        plugins,
        enabled: config.enabled_plugins.clone(),
    }
}

/// Handle the `plugins` CLI subcommand.
pub fn handle_command(
    command: PluginCommands,
    config: &crate::config::Config,
) -> anyhow::Result<()> {
    match command {
        PluginCommands::List => {
            let registry = load_registry(&config.plugins);

            if registry.marketplaces.is_empty() {
                println!("No plugin marketplaces configured.");
                println!();
                println!("Add a marketplace to your config.toml under [plugins]:");
                println!();
                println!("  [[plugins.marketplaces]]");
                println!("  name = \"anthropics/knowledge-work-plugins\"");
                println!("  repo = \"anthropics/knowledge-work-plugins\"");
                println!();
                println!("Then run `zeroclaw plugins list` again to see available plugins.");
                return Ok(());
            }

            println!("Plugin Marketplaces");
            println!("{}", "─".repeat(60));
            for m in &registry.marketplaces {
                let path_display = m
                    .path
                    .as_deref()
                    .map(|p| format!(" (path: {p})"))
                    .unwrap_or_default();
                println!("  • {} → github:{}{}", m.name, m.repo, path_display);
            }

            println!();
            if registry.plugins.is_empty() {
                println!("No plugins discovered from configured marketplaces.");
                println!();
                println!("Populate [plugins.known_plugins] in config.toml to declare plugins,");
                println!("or wait for remote discovery support in a future release.");
                return Ok(());
            }

            println!("Available Plugins");
            println!("{}", "─".repeat(60));
            for plugin in &registry.plugins {
                let status = if registry.is_enabled(&plugin.id) {
                    "[enabled]"
                } else {
                    "[disabled]"
                };
                let skills_display = if plugin.skills.is_empty() {
                    String::from("(none)")
                } else {
                    plugin.skills.join(", ")
                };
                println!(
                    "  {} {} v{} — {}",
                    status, plugin.id, plugin.version, plugin.description
                );
                println!(
                    "      marketplace: {}  skills: {}",
                    plugin.marketplace, skills_display
                );
            }

            println!();
            let enabled_count = registry.enabled_plugins().len();
            let total_count = registry.plugins.len();
            println!("{enabled_count}/{total_count} plugin(s) enabled for this workspace.");

            Ok(())
        }
    }
}

/// `zeroclaw plugins` subcommands.
#[derive(clap::Subcommand, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum PluginCommands {
    /// List configured marketplaces and discovered plugins with their enabled state
    #[command(long_about = "\
List configured plugin marketplaces and all discovered plugins.

Shows each marketplace source, all known plugins, and which plugins are
currently enabled for this workspace via the `plugins.enabled_plugins`
config key.

Examples:
  zeroclaw plugins list")]
    List,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::schema::{PluginEntryConfig, PluginMarketplaceConfig, PluginsConfig};

    fn make_config(
        marketplaces: Vec<PluginMarketplaceConfig>,
        known_plugins: Vec<PluginEntryConfig>,
        enabled: Vec<String>,
    ) -> PluginsConfig {
        PluginsConfig {
            marketplaces,
            known_plugins,
            enabled_plugins: enabled,
        }
    }

    #[test]
    fn empty_config_produces_empty_registry() {
        let cfg = make_config(vec![], vec![], vec![]);
        let registry = load_registry(&cfg);
        assert!(registry.marketplaces.is_empty());
        assert!(registry.plugins.is_empty());
        assert!(registry.enabled.is_empty());
    }

    #[test]
    fn marketplace_appears_in_registry() {
        let cfg = make_config(
            vec![PluginMarketplaceConfig {
                name: String::from("zeroclaw_project/test-plugins"),
                repo: String::from("zeroclaw_project/test-plugins"),
                path: None,
            }],
            vec![],
            vec![],
        );
        let registry = load_registry(&cfg);
        assert_eq!(registry.marketplaces.len(), 1);
        assert_eq!(
            registry.marketplaces[0].name,
            "zeroclaw_project/test-plugins"
        );
    }

    #[test]
    fn known_plugin_appears_in_registry_with_correct_marketplace() {
        let cfg = make_config(
            vec![PluginMarketplaceConfig {
                name: String::from("zeroclaw_project/test-plugins"),
                repo: String::from("zeroclaw_project/test-plugins"),
                path: None,
            }],
            vec![PluginEntryConfig {
                id: String::from("research-assistant"),
                marketplace: String::from("zeroclaw_project/test-plugins"),
                name: Some(String::from("Research Assistant")),
                description: Some(String::from("Helps with research tasks.")),
                version: Some(String::from("1.0.0")),
                skills: vec![String::from("search"), String::from("summarize")],
            }],
            vec![],
        );
        let registry = load_registry(&cfg);
        assert_eq!(registry.plugins.len(), 1);
        let plugin = &registry.plugins[0];
        assert_eq!(plugin.id, "research-assistant");
        assert_eq!(plugin.marketplace, "zeroclaw_project/test-plugins");
        assert_eq!(plugin.skills, vec!["search", "summarize"]);
        assert!(!registry.is_enabled("research-assistant"));
    }

    #[test]
    fn enabled_plugin_is_reported_as_enabled() {
        let cfg = make_config(
            vec![PluginMarketplaceConfig {
                name: String::from("zeroclaw_project/test-plugins"),
                repo: String::from("zeroclaw_project/test-plugins"),
                path: None,
            }],
            vec![PluginEntryConfig {
                id: String::from("writing-assistant"),
                marketplace: String::from("zeroclaw_project/test-plugins"),
                name: None,
                description: None,
                version: None,
                skills: vec![],
            }],
            vec![String::from("writing-assistant")],
        );
        let registry = load_registry(&cfg);
        assert!(registry.is_enabled("writing-assistant"));
        assert_eq!(registry.enabled_plugins().len(), 1);
    }

    #[test]
    fn enabled_plugin_with_no_descriptor_gets_stub() {
        let cfg = make_config(vec![], vec![], vec![String::from("mystery-plugin")]);
        let registry = load_registry(&cfg);
        assert_eq!(registry.plugins.len(), 1);
        assert_eq!(registry.plugins[0].id, "mystery-plugin");
        assert_eq!(registry.plugins[0].marketplace, "unknown");
        assert!(registry.is_enabled("mystery-plugin"));
    }

    #[test]
    fn is_enabled_returns_false_for_unknown_id() {
        let cfg = make_config(vec![], vec![], vec![]);
        let registry = load_registry(&cfg);
        assert!(!registry.is_enabled("nonexistent"));
    }
}
