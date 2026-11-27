//! `sdl` entry point: takes the one-copy lock, makes the pipeline's runner, hands its handle to
//! the screen and, when the screen ends, waits for the runner to leave (F11).

use color_eyre::Section as _;
use color_eyre::eyre::Result;
use sdl_core::{Command, Config, ConfigError};
use sdl_store::Store;
use sdl_tasks::{Parts, Runner};

#[tokio::main]
async fn main() -> Result<()> {
    color_eyre::config::HookBuilder::default()
        .display_location_section(false)
        .display_env_section(false)
        .install()?;
    // One copy at a time (F11): the lock is held until the process ends.
    let Some(_lock) = sdl_core::config::take_lock()? else {
        eprintln!("sdl is already running");
        std::process::exit(1);
    };
    // A missing or malformed config file is reported before anything else, with what to do.
    let config = Config::load().map_err(|error| {
        let advice = config_advice(&error);
        color_eyre::Report::from(error).suggestion(advice)
    })?;
    let folder = Config::path()?
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_default();
    let store = Store::open(&folder.join("sdl.db"))?;
    let outside = std::sync::Arc::new(sdl_tasks::outside::Live::new(&config.client_id));
    let animations = config.animations;
    let mut parts = Parts::new(config, store, outside);
    parts.config_dir = Some(folder);
    parts.players = sdl_devices::players().await?;
    let (screen, pipeline) = sdl_core::connect();
    let commands = screen.commands.clone();
    let runner = Runner::start(parts, pipeline).await?;
    let result = sdl::screen::run(screen, animations).await;
    // Whatever ended the screen, the pipeline leaves the same way; if it already has, the send
    // finds nobody and there is nothing more to do.
    let _ = commands.send(Command::Quit);
    runner.finished().await;
    result
}

fn config_advice(error: &ConfigError) -> &'static str {
    match error {
        ConfigError::NoHome => "Set HOME, then start sdl again.",
        ConfigError::Read { .. } => {
            "Copy config.example.toml from the sdl folder to that path and fill in client_id."
        }
        ConfigError::Parse { .. } => {
            "Fix the line shown above; config.example.toml lists every setting."
        }
        ConfigError::LibraryName { .. } => {
            "Give my_library a plain folder name such as Me, or delete the line."
        }
    }
}
