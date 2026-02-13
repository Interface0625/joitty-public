use std::path::Path;

use mlua::{Lua, LuaSerdeExt, StdLib, Value};

use crate::config::Config;
use crate::error::ConfigError;

/// Load and evaluate a Lua config file, returning a Config.
/// If the file doesn't exist, returns the default Config.
pub fn load_config(path: &Path) -> Result<Config, ConfigError> {
    if !path.exists() {
        tracing::info!(?path, "config file not found, using defaults");
        return Ok(Config::default());
    }

    tracing::info!(?path, "loading config");
    let source = std::fs::read_to_string(path)?;
    eval_config(&source)
}

/// Evaluate a Lua config string and return a Config.
fn eval_config(source: &str) -> Result<Config, ConfigError> {
    // Create a sandboxed Lua VM with only safe standard libraries.
    let lua = unsafe {
        Lua::unsafe_new_with(
            StdLib::STRING | StdLib::TABLE | StdLib::MATH | StdLib::UTF8,
            Default::default(),
        )
    };

    // Set memory limit (10MB).
    let _ = lua.set_memory_limit(10 * 1024 * 1024);

    // Register the joitty module with safe APIs.
    register_joitty_module(&lua)?;

    // Evaluate the config file.
    let result: Value = lua.load(source).eval()?;

    match result {
        Value::Table(table) => {
            // Convert Lua table to Config via serde.
            let mut config: Config = lua.from_value(Value::Table(table))?;
            config.validate();
            tracing::info!("config loaded successfully");
            Ok(config)
        }
        Value::Nil => {
            // Config file returned nothing, use defaults.
            tracing::info!("config returned nil, using defaults");
            Ok(Config::default())
        }
        _ => Err(ConfigError::NotATable),
    }
}

/// Register the `joitty` module in the Lua VM.
fn register_joitty_module(lua: &Lua) -> Result<(), ConfigError> {
    let joitty = lua.create_table()?;

    // joitty.hostname() -> string
    let hostname_fn = lua.create_function(|_, ()| {
        let hostname = hostname::get()
            .map(|h| h.to_string_lossy().to_string())
            .unwrap_or_else(|_| "unknown".to_string());
        Ok(hostname)
    })?;
    joitty.set("hostname", hostname_fn)?;

    // joitty.target_triple -> string
    joitty.set(
        "target_triple",
        format!(
            "{}-{}-{}",
            std::env::consts::ARCH,
            std::env::consts::OS,
            std::env::consts::FAMILY
        ),
    )?;

    // joitty.env(name) -> string|nil (whitelisted env vars)
    let env_fn = lua.create_function(|_, name: String| {
        // Only allow safe env vars.
        let allowed = [
            "HOME",
            "USER",
            "SHELL",
            "TERM",
            "LANG",
            "LC_ALL",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_SESSION_TYPE",
            "WAYLAND_DISPLAY",
            "DISPLAY",
        ];
        if allowed.contains(&name.as_str()) {
            Ok(std::env::var(&name).ok())
        } else {
            Ok(None)
        }
    })?;
    joitty.set("env", env_fn)?;

    // Register as a global.
    lua.globals().set("joitty", joitty)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty_config() {
        let config = eval_config("return {}").unwrap();
        assert_eq!(config.font.family, "Monospace");
        assert_eq!(config.scrollback_limit, 10_000);
    }

    #[test]
    fn test_nil_config() {
        let config = eval_config("-- empty config").unwrap();
        assert_eq!(config.font.family, "Monospace");
    }

    #[test]
    fn test_custom_font() {
        let config = eval_config(
            r#"
            return {
                font = {
                    family = "JetBrains Mono",
                    size = 14.0,
                },
            }
            "#,
        )
        .unwrap();
        assert_eq!(config.font.family, "JetBrains Mono");
        assert_eq!(config.font.size, 14.0);
    }

    #[test]
    fn test_window_config() {
        let config = eval_config(
            r#"
            return {
                window = {
                    width = 120,
                    height = 40,
                    opacity = 0.95,
                },
            }
            "#,
        )
        .unwrap();
        assert_eq!(config.window.width, 120);
        assert_eq!(config.window.height, 40);
        assert!((config.window.opacity - 0.95).abs() < 0.001);
    }

    #[test]
    fn test_joitty_module() {
        let config = eval_config(
            r#"
            local host = joitty.hostname()
            local home = joitty.env("HOME")
            return {
                window = {
                    title = host,
                },
            }
            "#,
        )
        .unwrap();
        assert!(!config.window.title.is_empty());
    }

    #[test]
    fn test_conditional_config() {
        let config = eval_config(
            r#"
            local config = {
                font = {
                    size = 13.0,
                },
            }
            if joitty.hostname() == "nonexistent-host-12345" then
                config.font.size = 16.0
            end
            return config
            "#,
        )
        .unwrap();
        assert_eq!(config.font.size, 13.0);
    }

    #[test]
    fn test_invalid_return_type() {
        let result = eval_config("return 42");
        assert!(result.is_err());
    }

    #[test]
    fn test_sandboxed_no_io() {
        let result = eval_config(r#"io.open("/etc/passwd")"#);
        assert!(result.is_err());
    }

    #[test]
    fn test_sandboxed_no_os() {
        let result = eval_config(r#"os.execute("ls")"#);
        assert!(result.is_err());
    }

    #[test]
    fn test_codepoint_map_config() {
        let config = eval_config(
            r#"
            return {
                font = {
                    codepoint_map = {
                        { range = {0xE000, 0xF1AF0}, family = "Symbols Nerd Font" },
                    },
                },
            }
            "#,
        )
        .unwrap();
        assert_eq!(config.font.codepoint_map.len(), 1);
        assert_eq!(config.font.codepoint_map[0].family, "Symbols Nerd Font");
        assert_eq!(config.font.codepoint_map[0].range, (0xE000, 0xF1AF0));
    }
}
