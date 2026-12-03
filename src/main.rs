//! Magically open igv:// links in IGV desktop, starting IGV when it is not running.
use std::io::IsTerminal;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::builder::styling::{AnsiColor, Effects, Style, Styles};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use igvlink::igv::{igv_port, open_link, which};
use igvlink::link::{LinkRequest, WEB_OPENER, make_link, to_port_paths};
use igvlink::register::{register, unregister};

/// Cargo's color style.
const STYLES: Styles = Styles::styled()
    .header(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .usage(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .literal(AnsiColor::Cyan.on_default().effects(Effects::BOLD))
    .placeholder(AnsiColor::Cyan.on_default())
    .error(AnsiColor::Red.on_default().effects(Effects::BOLD))
    .valid(AnsiColor::Cyan.on_default().effects(Effects::BOLD))
    .invalid(AnsiColor::Yellow.on_default().effects(Effects::BOLD));

/// The one-line description at the top of the help, in the same color as the [`FOOTER`].
const TITLE: Style = AnsiColor::Magenta.on_default();

/// The license and attribution at the bottom of the help.
const FOOTER: Style = AnsiColor::Magenta.on_default();

/// Magically open igv:// links in IGV desktop, starting IGV when it is not running.
///
/// An igv:// link maps onto IGV's batch port, so `igv://goto?locus=TP53`
/// becomes `http://127.0.0.1:60151/goto?locus=TP53`. Run `igvlink register`
/// once so your browser and operating system open igv:// links with igvlink.
///
/// EXAMPLES
///
///   igvlink register
///   igvlink open 'igv://goto?locus=TP53'
///   igvlink link sample.bam --genome hg38 --locus TP53
///   igvlink link --web --locus TP53
#[expect(
    clippy::doc_markdown,
    reason = "the doc comment is help text with literal links"
)]
#[derive(Debug, Parser)]
#[command(
    author,
    version,
    styles = STYLES,
    verbatim_doc_comment,
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Carry out an igv:// link in IGV, starting IGV if it is not running.
    Open {
        /// The igv:// link, such as `igv://goto?locus=TP53`.
        link: String,
        /// Fail instead of starting IGV when it is not running.
        #[arg(long)]
        no_start: bool,
        /// Seconds to wait for IGV to start, and then to carry out the link.
        #[arg(long, default_value_t = 120)]
        timeout: u64,
        /// Print the URL that would be sent to IGV, and stop.
        #[arg(long)]
        dry_run: bool,
        /// Report errors as desktop notifications as well as on standard error.
        #[arg(long)]
        notify: bool,
    },
    /// Build an igv:// link that loads files or goes to a locus.
    Link {
        /// Paths or URLs of files to load; local paths are made absolute.
        files: Vec<String>,
        /// A locus, gene, or space-separated loci to go to.
        #[arg(long)]
        locus: Option<String>,
        /// A genome ID such as hg38, or the path or URL of a genome.
        #[arg(long)]
        genome: Option<String>,
        /// Index files, one per file.
        #[arg(long, num_args = 1..)]
        index: Vec<String>,
        /// Track names, comma-separated.
        #[arg(long)]
        name: Option<String>,
        /// Add to the current session (true), replace it (false), or ask.
        #[arg(long, value_parser = ["true", "false", "ask"])]
        merge: Option<String>,
        /// Print a web link that opens the igv:// link, for GitHub, Slack, and email.
        #[arg(long)]
        web: bool,
    },
    /// Make igvlink the handler of igv:// links for the current user.
    Register,
    /// Stop igvlink handling igv:// links for the current user.
    Unregister,
}

/// Paint `text` with `style`, or leave it plain when `color` is off.
fn paint(style: Style, text: &str, color: bool) -> String {
    if color {
        format!("{}{text}{}", style.render(), style.render_reset())
    } else {
        text.to_string()
    }
}

/// Paint the first line of `text` in the [`TITLE`] color.
fn title_first_line(text: &str, color: bool) -> String {
    match text.split_once('\n') {
        Some((first, rest)) => format!("{}\n{rest}", paint(TITLE, first, color)),
        None => paint(TITLE, text, color),
    }
}

/// Build the command line with a colored title and a license footer on every help page.
fn command(color: bool) -> clap::Command {
    let footer = paint(FOOTER, "MIT License 2026 · Clint Valentine", color);
    let mut command = Cli::command().color(if color {
        clap::ColorChoice::Always
    } else {
        clap::ColorChoice::Never
    });
    if let Some(about) = command.get_about().map(ToString::to_string) {
        command = command.about(title_first_line(&about, color));
    }
    if let Some(long_about) = command.get_long_about().map(ToString::to_string) {
        command = command.long_about(title_first_line(&long_about, color));
    }
    command
        .after_help(footer.clone())
        .after_long_help(footer.clone())
        .mut_subcommands(|sub| {
            sub.after_help(footer.clone())
                .after_long_help(footer.clone())
        })
}

fn main() -> ExitCode {
    let color = std::env::var_os("NO_COLOR").is_none();
    let cli = Cli::from_arg_matches(&command(color).get_matches()).unwrap_or_else(|e| e.exit());
    match cli.command {
        Commands::Open {
            link,
            no_start,
            timeout,
            dry_run,
            notify,
        } => open(
            &link,
            !no_start,
            Duration::from_secs(timeout),
            dry_run,
            notify,
        ),
        Commands::Link {
            files,
            locus,
            genome,
            index,
            name,
            merge,
            web,
        } => {
            for missing in files.iter().filter(|file| is_missing_local_path(file)) {
                eprintln!("igvlink: warning: {missing} is not a URL or an existing local file");
            }
            let link = make_link(&LinkRequest {
                files,
                index,
                locus,
                genome,
                name,
                merge,
            });
            let link = link.map(|link| {
                if web {
                    format!("{WEB_OPENER}{link}")
                } else {
                    link
                }
            });
            let terminal = std::io::stdout().is_terminal();
            report(link.map(|link| if terminal { hyperlink(&link) } else { link }))
        }
        Commands::Register => report(register()),
        Commands::Unregister => report(unregister()),
    }
}

/// Print a successful result, or the error, and return the exit code.
fn report(result: anyhow::Result<String>) -> ExitCode {
    match result {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("igvlink: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn open(link: &str, start: bool, timeout: Duration, dry_run: bool, notify: bool) -> ExitCode {
    if dry_run {
        return report(to_port_paths(link).map(|paths| {
            let port = igv_port(None);
            let urls: Vec<String> = paths
                .iter()
                .map(|path| format!("http://127.0.0.1:{port}{path}"))
                .collect();
            urls.join("\n")
        }));
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    match open_link(link, start, timeout) {
        Ok(response) => {
            let response = if response.is_empty() { "OK" } else { &response };
            println!("{stamp} {link} {response}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{stamp} {link} failed: {error:#}");
            if notify {
                show_notification(&format!("{error:#}"));
            }
            ExitCode::FAILURE
        }
    }
}

/// Return whether `file` looks like a local path but does not exist.
fn is_missing_local_path(file: &str) -> bool {
    !file.contains("://") && !Path::new(file).exists()
}

/// Wrap a link in an OSC 8 escape sequence, so terminals make it clickable even though they do
/// not recognize the igv scheme.
fn hyperlink(link: &str) -> String {
    format!("\x1b]8;;{link}\x1b\\{link}\x1b]8;;\x1b\\")
}

/// Show a desktop notification, if the platform offers a way to.
fn show_notification(message: &str) {
    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("osascript");
        let _ = command.args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 1 of argv) with title \"igvlink\"",
            "-e",
            "end run",
            message,
        ]);
        command
    } else if which("notify-send").is_some() {
        let mut command = Command::new("notify-send");
        let _ = command.args(["igvlink", message]);
        command
    } else {
        return;
    };
    let _ = command.output();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_links_for_terminals() {
        assert_eq!(
            hyperlink("igv://goto?locus=TP53"),
            "\x1b]8;;igv://goto?locus=TP53\x1b\\igv://goto?locus=TP53\x1b]8;;\x1b\\"
        );
    }

    #[test]
    fn spots_missing_local_paths() {
        assert!(is_missing_local_path("register"));
        assert!(!is_missing_local_path("Cargo.toml"));
        assert!(!is_missing_local_path("gs://bucket/a.bam"));
    }
}
