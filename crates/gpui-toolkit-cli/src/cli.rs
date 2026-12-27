//! Command-line parser and dispatch.
//!
//! [`Cli`] is the clap-derived parser; [`run_command`] executes one
//! subcommand and renders both human-readable text and the typed JSON
//! envelope. Keeping the parser in the library (instead of the binary)
//! lets tests walk the real command tree for manifest and drift checks.

// Rust guideline compliant 2026-02-21

use crate::layout::{layout_expand_to_file_with_nodes, render_layout_expand_text_with_nodes};
use crate::{
    COMPONENT_BATCH_TYPE, COMPONENT_DETAIL_TYPE, COMPONENT_LIST_TYPE, COMPONENT_PROPS_TYPE,
    DEFAULT_LAYOUT_FN, DOCTOR_TYPE, EJECT_TYPE, ErrorCode, GAP_REPORT_TYPE, InitOptions,
    LAYOUT_CHECK_TYPE, LAYOUT_EXPAND_TYPE, LAYOUT_GRAMMAR_TYPE, LayoutExpand, SEARCH_TYPE,
    TEMPLATE_COPY_TYPE, TEMPLATE_LIST_TYPE, TEMPLATE_SHOW_TYPE, TEMPLATE_SKELETON_TYPE,
    THEME_BUILD_TYPE, THEME_CHECK_TYPE, THEME_LIST_TYPE, THEME_TARGETS_TYPE, ToolkitError,
    UPGRADE_DETECT_TYPE, UPGRADE_LIST_TYPE, build_manifest, component_batch, component_detail,
    component_list, component_props, eject_component, gap_report, layout_check, layout_expand,
    layout_grammar, load_config, render_batch_text, render_detail_text, render_doctor_text,
    render_eject_text, render_gap_text, render_json, render_json_compact, render_layout_check_text,
    render_list_text, render_props_text, render_search_text, render_template_copy_text,
    render_template_list_text, render_theme_build_text, render_theme_check_text,
    render_theme_list_text, render_theme_targets_text, render_upgrade_detect_text,
    render_upgrade_list_text, run_doctor, run_init, search, success_envelope, template_copy,
    template_list, template_show, template_skeleton, theme_build, theme_check, theme_list,
    theme_targets, upgrade_detect, upgrade_list,
};
use crate::{DEFAULT_SEARCH_LIMIT, DetailLevel};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use std::fmt::{Display, Formatter};
use std::path::PathBuf;

/// Unified agent-ready CLI for gpui-toolkit.
#[derive(Debug, Parser)]
#[command(
    name = "gpui-toolkit",
    version,
    about = "Unified agent-ready CLI for gpui-toolkit"
)]
pub struct Cli {
    /// Print machine-readable typed JSON envelopes.
    #[arg(long, global = true)]
    pub json: bool,

    /// Token-efficient output: terse text, single-line JSON.
    #[arg(long, global = true)]
    pub dense: bool,

    /// List detail level; single-item views always return everything.
    #[arg(long, global = true, value_enum, default_value_t = DetailArg::Brief)]
    pub detail: DetailArg,

    /// Subcommand to run.
    #[command(subcommand)]
    pub command: Commands,
}

/// List detail levels accepted on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DetailArg {
    /// Names only.
    Brief,
    /// Names plus one-line titles.
    Compact,
    /// Names, titles, and descriptions.
    Full,
}

impl Display for DetailArg {
    /// Renders the flag spelling consumed by clap.
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::Brief => "brief",
            Self::Compact => "compact",
            Self::Full => "full",
        };
        f.write_str(text)
    }
}

/// Available subcommands.
#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Print the CLI capability manifest.
    Manifest,
    /// Write the managed component catalog into agent docs.
    Init {
        /// Project directory receiving the catalog.
        #[arg(long, value_name = "DIR", default_value = ".")]
        dir: PathBuf,
        /// Agent doc file name inside the directory.
        #[arg(long, value_name = "FILE", default_value = "AGENTS.md")]
        agents_file: String,
    },
    /// List components, print documents, or batch-read several names.
    Component {
        /// Story ids or titles; omit to list, pass several for one batch read.
        names: Vec<String>,
        /// Print only the props table; requires a name.
        #[arg(long)]
        props: bool,
    },
    /// Search components by free text.
    Search {
        /// Query matched against ids, titles, and descriptions.
        query: String,
        /// Maximum hits returned.
        #[arg(long, value_name = "N")]
        limit: Option<usize>,
    },
    /// List templates, or show and copy one template.
    Template {
        /// Template id; omit to list templates.
        id: Option<String>,
        /// Include hidden templates when listing.
        #[arg(long)]
        all: bool,
        /// Print the structural skeleton instead of the source.
        #[arg(long, conflicts_with = "out")]
        skeleton: bool,
        /// Write the source into this directory instead of printing it.
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,
        /// Output file name; defaults to `<id_with_underscores>.rs`.
        #[arg(long, value_name = "FILE", requires = "out")]
        file: Option<String>,
    },
    /// Copy component source into a directory to own it.
    Eject {
        /// Component name, such as `Button`.
        component: String,
        /// Directory receiving the ejected sources.
        #[arg(long, value_name = "DIR")]
        into: PathBuf,
    },
    /// Work with theme presets.
    Theme {
        /// Theme action to run.
        #[command(subcommand)]
        action: ThemeAction,
    },
    /// Run read-only health checks; exits 1 on failure.
    Doctor {
        /// Directory to diagnose; defaults to the working directory.
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
    },
    /// List registered migration notes, or detect deprecated patterns.
    Upgrade {
        /// Scan a tree for deprecated patterns instead of listing notes.
        #[arg(long)]
        detect: bool,
        /// Directory to scan; defaults to the working directory.
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
        /// Explicit toolkit.toml; otherwise discovered by walking up.
        #[arg(long, value_name = "FILE")]
        config: Option<PathBuf>,
    },
    /// Render a prefilled missing-capability report.
    GapReport {
        /// Report area: component, template, theme, layout, cli, other.
        #[arg(long, value_name = "AREA")]
        area: String,
        /// Issue title.
        title: String,
        /// Explicit toolkit.toml; otherwise discovered by walking up.
        #[arg(long, value_name = "FILE")]
        config: Option<PathBuf>,
    },
    /// Work with layout expressions.
    Layout {
        /// Layout action to run.
        #[command(subcommand)]
        action: LayoutAction,
    },
}

/// Available layout actions.
#[derive(Debug, Subcommand)]
pub enum LayoutAction {
    /// Validate an expression and echo its canonical form.
    Check {
        /// Layout expression to validate.
        expr: String,
        /// Explicit toolkit.toml; otherwise discovered by walking up.
        #[arg(long, value_name = "FILE")]
        config: Option<PathBuf>,
    },
    /// Expand an expression to a Rust unit.
    Expand {
        /// Layout expression to expand.
        expr: String,
        /// Generated function name.
        #[arg(long, value_name = "NAME")]
        function: Option<String>,
        /// Write the unit into this directory instead of printing it.
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,
        /// Output file name; defaults to `<function>.rs`.
        #[arg(long, value_name = "FILE", requires = "out")]
        file: Option<String>,
        /// Explicit toolkit.toml; otherwise discovered by walking up.
        #[arg(long, value_name = "FILE")]
        config: Option<PathBuf>,
    },
    /// Print the normative grammar reference.
    Grammar,
}

/// Available theme actions.
#[derive(Debug, Subcommand)]
pub enum ThemeAction {
    /// List available theme presets.
    List,
    /// Export a preset to Style Dictionary JSON.
    Build {
        /// Preset id, such as `dark`.
        preset: String,
        /// Directory receiving the export.
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
        /// Output file name; defaults to `<preset>.tokens.json`.
        #[arg(long, value_name = "FILE")]
        file: Option<String>,
        /// Check freshness without writing anything.
        #[arg(long)]
        check: bool,
    },
    /// List the token surface of a preset.
    Targets {
        /// Preset id, such as `dark`.
        preset: String,
    },
}

/// Selects which representation(s) [`run_command_with_format`] renders.
///
/// Using [`OutputFormat::Text`] skips JSON serialization completely; using
/// [`OutputFormat::Json`] skips human-readable text rendering completely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    /// Render only human-readable text; [`CommandOutput::json`] is left empty.
    Text,
    /// Render only the typed JSON envelope; [`CommandOutput::text`] is left empty.
    Json,
    /// Render both human-readable text and JSON (used by [`run_command`]).
    Both,
}

impl OutputFormat {
    /// Returns `true` when human-readable text must be rendered.
    const fn wants_text(self) -> bool {
        matches!(self, Self::Text | Self::Both)
    }

    /// Returns `true` when the typed JSON envelope must be rendered.
    const fn wants_json(self) -> bool {
        matches!(self, Self::Json | Self::Both)
    }
}

/// Human-readable and JSON renderings of one command result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    /// Terminal-oriented rendering.
    pub text: String,
    /// Typed JSON envelope rendering.
    pub json: String,
    /// Process exit code; nonzero only for failing reports.
    pub exit_code: i32,
}

impl CommandOutput {
    /// Reported result with an explicit exit code.
    fn with_code(text: String, json: String, exit_code: i32) -> Self {
        Self {
            text,
            json,
            exit_code,
        }
    }
}

/// Converts a command-line detail flag into a list level.
fn detail_level(arg: DetailArg) -> DetailLevel {
    match arg {
        DetailArg::Brief => DetailLevel::Brief,
        DetailArg::Compact => DetailLevel::Compact,
        DetailArg::Full => DetailLevel::Full,
    }
}

/// Renders a payload envelope, honoring dense output.
fn render_typed<T: serde::Serialize>(
    kind: &str,
    data: &T,
    dense: bool,
) -> Result<String, ToolkitError> {
    let envelope = success_envelope(kind, data);
    let render = if dense {
        render_json_compact(&envelope)
    } else {
        render_json(&envelope)
    };
    render.map_err(|error| {
        ToolkitError::new(
            ErrorCode::Unknown,
            format!("failed to render {kind}: {error}"),
        )
    })
}

/// Lazily renders only the representation(s) selected by `format`.
fn format_output<T: serde::Serialize>(
    format: OutputFormat,
    dense: bool,
    exit_code: i32,
    kind: &str,
    data: &T,
    render_text: impl FnOnce() -> String,
) -> Result<CommandOutput, ToolkitError> {
    let text = if format.wants_text() {
        render_text()
    } else {
        String::new()
    };
    let json = if format.wants_json() {
        render_typed(kind, data, dense)?
    } else {
        String::new()
    };
    Ok(CommandOutput::with_code(text, json, exit_code))
}

/// Runs the parsed subcommand and renders both outputs.
///
/// For callers that only need one format (such as the CLI binary), prefer
/// [`run_command_with_format`] to skip formatting the unused representation.
///
/// # Errors
///
/// Returns the subcommand's [`ToolkitError`] unchanged; callers decide
/// how to present it (human text on stderr or a JSON error envelope).
///
/// # Examples
///
/// ```rust
/// use clap::Parser;
/// use gpui_toolkit_cli::{Cli, run_command};
///
/// let cli = Cli::try_parse_from(["gpui-toolkit", "manifest"]).unwrap();
/// let output = run_command(&cli).unwrap();
/// assert!(output.json.contains("\"type\": \"manifest\""));
/// ```
pub fn run_command(cli: &Cli) -> Result<CommandOutput, ToolkitError> {
    run_command_with_format(cli, OutputFormat::Both)
}

/// Runs the parsed subcommand and renders only the requested [`OutputFormat`].
///
/// # Errors
///
/// Returns the subcommand's [`ToolkitError`] unchanged; callers decide
/// how to present it (human text on stderr or a JSON error envelope).
pub fn run_command_with_format(
    cli: &Cli,
    format: OutputFormat,
) -> Result<CommandOutput, ToolkitError> {
    match &cli.command {
        Commands::Manifest => {
            let command = Cli::command();
            let manifest = build_manifest(&command);
            format_output(
                format,
                cli.dense,
                0,
                crate::MANIFEST_TYPE,
                &manifest,
                || {
                    use std::fmt::Write as _;

                    let mut text = format!(
                        "{} {} — {}\n",
                        manifest.name, manifest.version, manifest.description
                    );
                    for entry in &manifest.commands {
                        let _ = write!(text, "\n{} — {}\n", entry.name, entry.description);
                        for example in &entry.examples {
                            let _ = writeln!(text, "  {example}");
                        }
                    }
                    text
                },
            )
        }
        Commands::Init { dir, agents_file } => {
            let receipt = run_init(&InitOptions {
                dir: dir.clone(),
                agents_file: agents_file.clone(),
            })?;
            format_output(format, cli.dense, 0, crate::INIT_TYPE, &receipt, || {
                let action = if receipt.created {
                    "created"
                } else if receipt.updated {
                    "refreshed managed block in"
                } else {
                    "appended catalog to"
                };
                format!(
                    "Wrote {} stories to {} ({})",
                    receipt.stories,
                    receipt.path.display(),
                    action,
                )
            })
        }
        Commands::Component { names, props } => match names.as_slice() {
            [] if *props => Err(ToolkitError::new(
                ErrorCode::InvalidArgument,
                "component --props requires a name",
            )),
            [] => {
                let list = component_list(detail_level(cli.detail))?;
                format_output(format, cli.dense, 0, COMPONENT_LIST_TYPE, &list, || {
                    render_list_text(&list, cli.dense)
                })
            }
            [name] if *props => {
                let props = component_props(name)?;
                format_output(format, cli.dense, 0, COMPONENT_PROPS_TYPE, &props, || {
                    render_props_text(&props, cli.dense)
                })
            }
            [name] => {
                let detail = component_detail(name)?;
                format_output(format, cli.dense, 0, COMPONENT_DETAIL_TYPE, &detail, || {
                    render_detail_text(&detail, cli.dense)
                })
            }
            _ => {
                let batch = component_batch(names, *props)?;
                format_output(format, cli.dense, 0, COMPONENT_BATCH_TYPE, &batch, || {
                    render_batch_text(&batch, cli.dense)
                })
            }
        },
        Commands::Search { query, limit } => {
            let results = search(query, limit.unwrap_or(DEFAULT_SEARCH_LIMIT))?;
            format_output(format, cli.dense, 0, SEARCH_TYPE, &results, || {
                render_search_text(&results, cli.dense)
            })
        }
        Commands::Template {
            id,
            all,
            skeleton,
            out,
            file,
        } => match (id, out) {
            (None, None) => {
                let list = template_list(*all);
                format_output(format, cli.dense, 0, TEMPLATE_LIST_TYPE, &list, || {
                    render_template_list_text(&list, cli.dense)
                })
            }
            (None, Some(_)) => Err(ToolkitError::new(
                ErrorCode::InvalidArgument,
                "template --out requires a template id",
            )),
            (Some(id), Some(out)) => {
                let copy = template_copy(id, out, file.as_deref())?;
                format_output(format, cli.dense, 0, TEMPLATE_COPY_TYPE, &copy, || {
                    render_template_copy_text(&copy)
                })
            }
            (Some(id), None) if *skeleton => {
                let skeleton = template_skeleton(id)?;
                let json = if format.wants_json() {
                    render_typed(TEMPLATE_SKELETON_TYPE, &skeleton, cli.dense)?
                } else {
                    String::new()
                };
                let text = if format.wants_text() {
                    skeleton.skeleton
                } else {
                    String::new()
                };
                Ok(CommandOutput::with_code(text, json, 0))
            }
            (Some(id), None) => {
                let shown = template_show(id)?;
                let json = if format.wants_json() {
                    render_typed(TEMPLATE_SHOW_TYPE, &shown, cli.dense)?
                } else {
                    String::new()
                };
                let text = if format.wants_text() {
                    shown.source
                } else {
                    String::new()
                };
                Ok(CommandOutput::with_code(text, json, 0))
            }
        },
        Commands::Eject { component, into } => {
            let receipt = eject_component(component, into)?;
            format_output(format, cli.dense, 0, EJECT_TYPE, &receipt, || {
                render_eject_text(&receipt, cli.dense)
            })
        }
        Commands::Theme { action } => match action {
            ThemeAction::List => {
                let list = theme_list();
                format_output(format, cli.dense, 0, THEME_LIST_TYPE, &list, || {
                    render_theme_list_text(&list, cli.dense)
                })
            }
            ThemeAction::Build {
                preset,
                out,
                file,
                check,
            } => {
                if *check {
                    let checked = theme_check(preset, out, file.as_deref())?;
                    let exit_code = i32::from(!checked.up_to_date);
                    format_output(
                        format,
                        cli.dense,
                        exit_code,
                        THEME_CHECK_TYPE,
                        &checked,
                        || render_theme_check_text(&checked),
                    )
                } else {
                    let build = theme_build(preset, out, file.as_deref())?;
                    format_output(format, cli.dense, 0, THEME_BUILD_TYPE, &build, || {
                        render_theme_build_text(&build)
                    })
                }
            }
            ThemeAction::Targets { preset } => {
                let targets = theme_targets(preset)?;
                format_output(format, cli.dense, 0, THEME_TARGETS_TYPE, &targets, || {
                    render_theme_targets_text(&targets, cli.dense)
                })
            }
        },
        Commands::Doctor { dir } => {
            let dir = match dir {
                Some(dir) => dir.clone(),
                None => std::env::current_dir().map_err(|error| {
                    ToolkitError::new(
                        ErrorCode::Unknown,
                        format!("cannot determine working directory: {error}"),
                    )
                })?,
            };
            let report = run_doctor(&dir);
            let exit_code = i32::from(report.failed());
            format_output(format, cli.dense, exit_code, DOCTOR_TYPE, &report, || {
                render_doctor_text(&report, cli.dense)
            })
        }
        Commands::Upgrade {
            detect,
            dir,
            config,
        } => {
            if !detect {
                let list = upgrade_list();
                return format_output(format, cli.dense, 0, UPGRADE_LIST_TYPE, &list, || {
                    render_upgrade_list_text(&list, cli.dense)
                });
            }
            let dir = match dir {
                Some(dir) => dir.clone(),
                None => std::env::current_dir().map_err(|error| {
                    ToolkitError::new(
                        ErrorCode::Unknown,
                        format!("cannot determine working directory: {error}"),
                    )
                })?,
            };
            let loaded = load_config(config.as_deref())?;
            let report = upgrade_detect(&dir, &loaded.upgrade_rules()?)?;
            let exit_code = i32::from(report.count > 0);
            format_output(
                format,
                cli.dense,
                exit_code,
                UPGRADE_DETECT_TYPE,
                &report,
                || render_upgrade_detect_text(&report, cli.dense),
            )
        }
        Commands::GapReport {
            area,
            title,
            config,
        } => {
            let loaded = load_config(config.as_deref())?;
            let issues_url = loaded.config.project.issues_url.as_deref();
            let report = gap_report(area, title, issues_url)?;
            format_output(format, cli.dense, 0, GAP_REPORT_TYPE, &report, || {
                render_gap_text(&report, cli.dense)
            })
        }
        Commands::Layout { action } => match action {
            LayoutAction::Check { expr, config } => {
                let loaded = load_config(config.as_deref())?;
                let checked = layout_check(expr, &loaded.customs()?)?;
                format_output(format, cli.dense, 0, LAYOUT_CHECK_TYPE, &checked, || {
                    render_layout_check_text(&checked, cli.dense)
                })
            }
            LayoutAction::Expand {
                expr,
                function,
                out,
                file,
                config,
            } => {
                let loaded = load_config(config.as_deref())?;
                let customs = loaded.customs()?;
                if let Some(out) = out {
                    let (expanded, nodes) = layout_expand_to_file_with_nodes(
                        expr,
                        function.as_deref(),
                        out,
                        file.as_deref(),
                        &customs,
                    )?;
                    format_output(format, cli.dense, 0, LAYOUT_EXPAND_TYPE, &expanded, || {
                        render_layout_expand_text_with_nodes(&expanded, nodes)
                    })
                } else {
                    let rust = layout_expand(expr, function.as_deref(), &customs)?;
                    if !format.wants_json() {
                        return Ok(CommandOutput::with_code(rust, String::new(), 0));
                    }
                    let expanded = LayoutExpand {
                        expr: expr.clone(),
                        function: function
                            .clone()
                            .unwrap_or_else(|| DEFAULT_LAYOUT_FN.to_owned()),
                        bytes: rust.len(),
                        rust,
                        path: None,
                    };
                    let json = render_typed(LAYOUT_EXPAND_TYPE, &expanded, cli.dense)?;
                    let text = if format.wants_text() {
                        expanded.rust
                    } else {
                        String::new()
                    };
                    Ok(CommandOutput::with_code(text, json, 0))
                }
            }
            LayoutAction::Grammar => {
                let grammar = layout_grammar();
                let json = if format.wants_json() {
                    render_typed(LAYOUT_GRAMMAR_TYPE, &grammar, cli.dense)?
                } else {
                    String::new()
                };
                let text = if format.wants_text() {
                    grammar.grammar
                } else {
                    String::new()
                };
                Ok(CommandOutput::with_code(text, json, 0))
            }
        },
    }
}
