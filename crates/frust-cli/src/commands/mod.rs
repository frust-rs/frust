//! Command dispatch.

pub mod build;
pub mod clean;
pub mod create;
pub mod devices;
pub mod doctor;
pub mod plugin;
pub mod run;
pub mod tui;

use crate::cli::{Cli, Command, PluginCommand};
use anyhow::{Context, Result};
use frust_drive::process::RealProcessRunner;

/// Runs the given subcommand, returning the process exit code.
///
/// The real [`RealProcessRunner`] is constructed here, in one place, and
/// injected into every drive-touching handler's `run_in` core (the CLI's
/// sole `Real` construction site); `create` takes no runner (it only writes
/// files).
///
/// Takes the already-resolved `Command` rather than `Cli` (whose `command`
/// field is `Option<Command>`): `main` resolves bare `frust`'s `None` (TUI
/// on a TTY, help + exit 2 otherwise) before ever calling `dispatch`, so the
/// resolved command arrives here as a plain `Command`, not an `Option` —
/// this is the single dispatch site for every `Command`, including the
/// bare-`frust` default. The rest of `cli` (`verbose`, `device_id`) is still
/// read from `&Cli`. Note `cli.command` has itself been `.take()`n by `main`
/// before this call and is always `None` inside `dispatch`; handlers must
/// read the `command` parameter, never `cli.command`.
pub fn dispatch(command: Command, cli: &Cli) -> Result<u8> {
    let verbose = cli.verbose > 0;
    let runner: std::sync::Arc<dyn frust_drive::process::ProcessRunner + Send + Sync> =
        std::sync::Arc::new(RealProcessRunner);
    match command {
        Command::Doctor => doctor::run_in(&*runner, verbose),
        Command::Devices => devices::run_in(&*runner, verbose),
        Command::Create {
            dir,
            org,
            project_name,
            description,
            overwrite,
            template_dir,
            frust_path,
            deeplink_scheme,
            deeplink_host,
            deeplink_https_host,
            arch,
            platforms,
            design_system,
        } => create::run(create::CreateArgs {
            dir,
            org,
            project_name,
            description,
            overwrite,
            template_dir,
            frust_path,
            deeplink_scheme,
            deeplink_host,
            deeplink_https_host,
            arch: arch.map(|a| a.as_str().to_string()),
            platforms,
            design_system,
        }),
        Command::Clean => {
            let cwd = std::env::current_dir().context("reading current directory")?;
            clean::run_in(&*runner, &cwd)
        }
        Command::Plugin { command } => {
            let cwd = std::env::current_dir().context("reading current directory")?;
            match command {
                PluginCommand::Add { id, features } => plugin::add(&*runner, &cwd, &id, &features),
                PluginCommand::List => plugin::list(&*runner, &cwd),
                PluginCommand::Sync => plugin::sync(&*runner, &cwd),
            }
        }
        Command::Tui => tui::run(),
        Command::Run {
            build,
            watch,
            no_hot,
            no_open,
        } => run::run_in(
            &*runner,
            build,
            cli.device_id.clone(),
            watch,
            no_hot,
            verbose,
            no_open,
        ),
        Command::Build { target } => {
            let cwd = std::env::current_dir().context("reading current directory")?;
            build::run_in(&*runner, &cwd, target)
        }
    }
}

/// Fixtures shared by the command modules' tests.
#[cfg(test)]
pub(crate) mod test_support {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A new, empty temporary directory whose name carries `tag`.
    pub(crate) fn unique_project_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("frust-cli-test-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Writes into `dir` a `Cargo.toml` and a lockfile resolving `frust-ui`
    /// at `version`: the app fixture of the version-warning tests.
    pub(crate) fn write_locked_app(dir: &Path, version: &str) {
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"app\"\n\n[workspace]\n\n[dependencies]\n\
             frust = { package = \"frust-ui\", version = \"0.6\" }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("Cargo.lock"),
            format!(
                "version = 4\n\n[[package]]\nname = \"frust-ui\"\nversion = \"{version}\"\n\
                 source = \"registry+https://github.com/rust-lang/crates.io-index\"\n"
            ),
        )
        .unwrap();
    }
}
