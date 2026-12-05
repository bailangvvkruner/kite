//! The Kite command line interface.
//!
//! Two commands so far. `version` is the one whose output can be diffed against
//! the Go binary on day one, so it came first; `serve` now hands out the same
//! admin the Go binary does, which is the first thing a user would notice.

use clap::{CommandFactory, Parser, Subcommand};

mod api;
// The index of themes and plugins, and installing from it.
mod apps;
// `kite apps`: find themes and plugins in the index, and keep them up to date.
mod appscmd;
// Zip archives, read here rather than by a crate, because the bytes in them
// are what a theme's files are and the reader is where they are checked.
mod archive;
// Who is using the studio: the menu the editor draws once it has a session.
mod account;
mod auth;
// `kite auth`: the three things a person does to the studio account.
mod authcmd;
// The site, written to disk: the same reading a server does, done once.
mod build;
mod content_types;
mod contents;
// The first route that writes an item: where its bytes go, and what they say.
mod create;
mod db;
// A draft is the body every write takes, and the word count is the first route
// that reads one.
mod draft;
// A theme or a plugin: the two kinds of package an index lists.
mod kind;
// The wrapper scripts a project carries, which run the release `kite.lock` pins.
mod kitew;
// `kite.lock`: what a site has installed, and where each package came from.
mod lock;
// The first run of a folder with no site in it: `kite init` asked in a browser.
mod first_site;
// The files an item keeps beside it: the first read that looks at the content
// directory rather than at the index.
mod media;
mod meta;
// One item, written from the command line by the same rules a save uses.
mod new;

mod init;
// Importing content from Hexo sites (CLI) or uploaded Markdown/ZIP archives (API).
mod import;
// `kite doctor`: what the project's own files say is wrong with it.
mod doctor;
// The site as a deployment would get it, in a zip: the one answer that hands the
// whole build over rather than a page of it.
mod export;
// A body of parts: the one shape an upload arrives in.
mod multipart;
// A plugin's descriptor, read for what a running studio has to know.
mod packcmd;
// `POST /api/v1/site/pin`, and the release it records.
mod pin;
// What a theme or a plugin says about itself in other languages, which is not
// the same set of files as the words its pages are drawn with.
mod packs;
mod plugin;
mod plugincmd;
// The plugins a site has, as the admin lists and describes them.
mod plugins;
// What a draft will look like, drawn by the same renderer a build uses.
mod preview;
// The whole site drawn with a theme or settings being tried, at an address of
// its own.
mod previews;
// Writing a theme or a plugin into a project, and recording where it came from.
mod package;
// What a package says it needs of Kite, in the version ranges a theme or a
// plugin writes.
mod project;
mod published;
mod requires;
// Where the content has got to: the repository, and what a publish would carry.
mod publish;
// `kite publish`: that module's own answer, printed for a person.
mod publishcmd;
mod query;
mod release;
mod reload;
mod render;
mod serve;
mod sessions;
mod settings;
mod setup;
mod site;
mod taxonomies;
mod terms;
mod theme;
// Which themes a site can choose, and whether the one it named can be drawn.
mod themecmd;
// The same themes as the admin lists and describes them.
mod themes;
mod trash;
mod update;
mod url;
// `kite github`: link the site to a repository on GitHub.
mod githubcmd;
// `kite completion`: the script a shell needs to complete these commands.
mod completioncmd;
// `kite help`: the help a `--help` flag would have printed, as a command.
mod helpcmd;
// Where a state-changing request came from, which is the half of the door a
// session cannot answer: a cookie travels with a request whoever caused it.
mod indexcmd;
mod openapi;
mod openapicmd;
// `kite ping`: tell update services that the site has changed.
mod origin;
mod ping;
mod version;
mod wasm;
mod web;
mod wire;
mod wordcount;
// `kite wrapper`: the pin a deploy builds with, and the scripts that run it.
mod wrapper;

#[derive(Debug, Parser)]
#[command(
    name = "kite",
    about = "A modern open-source publishing platform",
    long_about = "Kite manages your content. Where it is deployed is a property of\n\
                  the content, not a different product.",
    disable_version_flag = true,
    disable_help_subcommand = true
)]
pub(crate) struct Cli {
    /// emit machine readable output
    #[arg(short = 'j', long = "json", global = true)]
    json: bool,

    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Print version information
    Version,

    /// Create a content item
    New(new::New),

    /// Create a new Kite project
    Init(init::Init),

    /// Check the project for problems
    Doctor(doctor::Doctor),

    /// Render the site into static files
    Build(build::Build),

    /// Serve the admin and the read model API
    Serve(serve::Serve),

    /// Start writing: serve the site, drafts included, and open it
    Run(serve::Run),

    /// Work with the themes a site can be drawn with
    Theme {
        #[command(subcommand)]
        cmd: packcmd::ThemeCmd,
    },

    /// Work with the plugins a site can be extended with
    Plugin {
        #[command(subcommand)]
        cmd: packcmd::PluginCmd,
    },

    /// Update the derived content index
    Index(indexcmd::Index),

    /// List content from the index
    List(indexcmd::List),

    /// Pin the Kite release the site builds with, and write kitew
    Wrapper(wrapper::Wrapper),

    /// Commit content, and push it when asked to
    Publish(publishcmd::Publish),

    /// Tell update services that the site has changed
    Ping(ping::Ping),

    /// Print the API description
    Openapi(openapicmd::Openapi),

    /// Manage the account that guards the studio
    Auth(authcmd::Auth),

    /// Link the site to a repository on GitHub
    #[command(name = "github")]
    GitHub(githubcmd::GitHub),

    /// Help about any command
    Help(helpcmd::Help),

    /// Generate the autocompletion script for the specified shell
    Completion(completioncmd::Completion),

    /// Find themes and plugins in the index, and keep them up to date
    Apps(appscmd::Apps),

    /// Import content from another platform into a Kite site
    Import {
        #[command(subcommand)]
        cmd: import::ImportCmd,
    },
}

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();

    // No subcommand prints help and succeeds, which is what the Go binary does
    // for a root command that has no Run of its own. clap's default in this
    // situation is a usage error, so the behaviour is written out.
    let Some(cmd) = cli.cmd else {
        let mut out = Cli::command();
        let _ = out.print_help();
        println!();
        return std::process::ExitCode::SUCCESS;
    };

    match cmd {
        Cmd::Version => version::run(cli.json),
        Cmd::New(cmd) => new::run(cmd, cli.json),
        Cmd::Init(cmd) => init::run(cmd, cli.json),
        Cmd::Doctor(cmd) => doctor::run(cmd, cli.json),
        Cmd::Build(cmd) => build::run(cmd, cli.json),
        Cmd::Serve(serve) => {
            // Only this command needs a runtime, and only this command should
            // pay for one being started.
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(err) => {
                    eprintln!("kite: {err}");
                    return std::process::ExitCode::FAILURE;
                }
            };
            match runtime.block_on(serve.run()) {
                Ok(()) => std::process::ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("kite: {err:#}");
                    std::process::ExitCode::FAILURE
                }
            }
        }
        Cmd::Run(run) => {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(err) => {
                    eprintln!("kite: {err}");
                    return std::process::ExitCode::FAILURE;
                }
            };
            match runtime.block_on(run.into_serve().run()) {
                Ok(()) => std::process::ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("kite: {err:#}");
                    std::process::ExitCode::FAILURE
                }
            }
        }
        Cmd::Theme { cmd } => packcmd::run_theme(cmd, cli.json),
        Cmd::Plugin { cmd } => packcmd::run_plugin(cmd, cli.json),
        Cmd::Index(cmd) => indexcmd::run(cmd, cli.json),
        Cmd::List(cmd) => indexcmd::run_list(cmd, cli.json),
        Cmd::Wrapper(cmd) => wrapper::run(cmd, cli.json),
        Cmd::Publish(cmd) => publishcmd::run(cmd, cli.json),
        Cmd::Ping(cmd) => ping::run(cmd, cli.json),
        Cmd::Openapi(cmd) => openapicmd::run(cmd, cli.json),
        Cmd::Auth(cmd) => authcmd::run(cmd, cli.json),
        Cmd::GitHub(cmd) => githubcmd::run(cmd, cli.json),
        Cmd::Help(cmd) => helpcmd::run(cmd, cli.json),
        Cmd::Completion(cmd) => completioncmd::run(cmd, cli.json),
        Cmd::Apps(cmd) => appscmd::run(cmd, cli.json),
        Cmd::Import { cmd } => import::run(cmd, cli.json),
    }
}
