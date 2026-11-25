//! `sdl` entry point. The join lane wires the pipeline's runner to the screen; until then the
//! screen is handed the screen end of a handle whose pipeline end stays here.

use color_eyre::Section as _;
use color_eyre::eyre::Result;
use sdl_core::{Config, ConfigError};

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
    let (screen, _pipeline) = sdl_core::connect();
    sdl::screen::run(screen, config.animations).await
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
