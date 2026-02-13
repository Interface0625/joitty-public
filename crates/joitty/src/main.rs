mod terminal_widget;

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Application, ApplicationWindow};
use tracing_subscriber::EnvFilter;

use joitty_config::Config;

const APP_ID: &str = "dev.joitty.Joitty";

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    tracing::info!("joitty starting");

    // Parse CLI flags before GTK consumes argv.
    let cli = parse_cli_args();

    if cli.version {
        println!("joitty {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if cli.help {
        print_help();
        return Ok(());
    }

    // Load config from XDG config path.
    let config_path = joitty_config::default_config_path();
    let mut config_error: Option<String> = None;
    let mut config = match config_path.as_ref() {
        Some(path) => match joitty_config::load_config(path) {
            Ok(config) => {
                tracing::info!("config loaded from {:?}", path);
                config
            }
            Err(e) => {
                tracing::warn!("config error: {}, using defaults", e);
                config_error = Some(format!("Config error: {e}"));
                Config::default()
            }
        },
        None => Config::default(),
    };

    // Apply CLI overrides.
    apply_cli_overrides(&mut config, &cli);

    let config = Rc::new(RefCell::new(config));

    let app = Application::builder().application_id(APP_ID).build();

    let config_clone = config.clone();
    let config_path_clone = config_path.clone();
    let config_error_clone = config_error.clone();
    app.connect_activate(move |app| {
        build_ui(
            app,
            &config_clone.borrow(),
            config_path_clone.clone(),
            config_error_clone.clone(),
        );
    });

    // Pass empty args to GTK — we handle all CLI parsing ourselves.
    // Passing std::env::args() would cause GTK to reject unknown flags like -e.
    app.run_with_args::<&str>(&[]);

    Ok(())
}

/// Parsed CLI arguments.
struct CliArgs {
    shell: Option<String>,
    working_directory: Option<String>,
    title: Option<String>,
    font_family: Option<String>,
    font_size: Option<f64>,
    scrollback: Option<usize>,
    columns: Option<u16>,
    rows: Option<u16>,
    execute: Option<Vec<String>>,
    version: bool,
    help: bool,
}

fn parse_cli_args() -> CliArgs {
    let mut cli = CliArgs {
        shell: None,
        working_directory: None,
        title: None,
        font_family: None,
        font_size: None,
        scrollback: None,
        columns: None,
        rows: None,
        execute: None,
        version: false,
        help: false,
    };

    let args: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--shell" => {
                i += 1;
                cli.shell = args.get(i).cloned();
            }
            "--working-directory" | "-d" => {
                i += 1;
                cli.working_directory = args.get(i).cloned();
            }
            "--title" | "-T" => {
                i += 1;
                cli.title = args.get(i).cloned();
            }
            "--font-family" => {
                i += 1;
                cli.font_family = args.get(i).cloned();
            }
            "--font-size" => {
                i += 1;
                cli.font_size = args.get(i).and_then(|s| s.parse().ok());
            }
            "--scrollback" => {
                i += 1;
                cli.scrollback = args.get(i).and_then(|s| s.parse().ok());
            }
            "--columns" => {
                i += 1;
                cli.columns = args.get(i).and_then(|s| s.parse().ok());
            }
            "--rows" => {
                i += 1;
                cli.rows = args.get(i).and_then(|s| s.parse().ok());
            }
            "-e" | "--execute" => {
                // Everything after -e is the command and its arguments.
                i += 1;
                if i < args.len() {
                    cli.execute = Some(args[i..].to_vec());
                }
                break;
            }
            "--version" | "-V" => {
                cli.version = true;
            }
            "--help" | "-h" => {
                cli.help = true;
            }
            _ => {
                // Ignore unknown flags (GTK may add its own).
            }
        }
        i += 1;
    }
    cli
}

fn apply_cli_overrides(config: &mut Config, cli: &CliArgs) {
    if let Some(ref shell) = cli.shell {
        config.shell = Some(shell.clone());
    }
    if let Some(ref dir) = cli.working_directory {
        config.working_directory = Some(dir.clone());
    }
    if let Some(ref title) = cli.title {
        config.window.title = title.clone();
    }
    if let Some(ref family) = cli.font_family {
        config.font.family = family.clone();
    }
    if let Some(size) = cli.font_size {
        config.font.size = size;
    }
    if let Some(scrollback) = cli.scrollback {
        config.scrollback_limit = scrollback;
    }
    if let Some(cols) = cli.columns {
        config.window.width = cols;
    }
    if let Some(rows) = cli.rows {
        config.window.height = rows;
    }
    if let Some(ref cmd) = cli.execute {
        config.execute = Some(cmd.clone());
    }
}

fn print_help() {
    println!(
        "\
joitty - A GPU-accelerated terminal emulator for Linux

USAGE:
    joitty [OPTIONS] [-e COMMAND...]

OPTIONS:
    --shell <SHELL>              Shell to run (overrides config)
    -d, --working-directory <DIR>  Starting directory
    -T, --title <TITLE>          Window title
    --font-family <FAMILY>       Font family
    --font-size <SIZE>           Font size in points
    --scrollback <LINES>         Scrollback buffer size
    --columns <COLS>             Initial column count
    --rows <ROWS>                Initial row count
    -e, --execute <COMMAND...>   Execute command instead of shell
    -V, --version                Print version
    -h, --help                   Print help"
    );
}

fn build_ui(
    app: &Application,
    config: &Config,
    config_path: Option<std::path::PathBuf>,
    config_error: Option<String>,
) {
    let terminal = match terminal_widget::TerminalWidget::new(config, config_path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("joitty: failed to initialize terminal: {e}");
            let dialog = gtk4::MessageDialog::new(
                None::<&gtk4::Window>,
                gtk4::DialogFlags::MODAL,
                gtk4::MessageType::Error,
                gtk4::ButtonsType::Close,
                format!("Failed to start terminal:\n{e}"),
            );
            dialog.connect_response(|d, _| d.close());
            dialog.present();
            return;
        }
    };

    let title = if config.window.title.is_empty() {
        "Joitty"
    } else {
        &config.window.title
    };

    let window = ApplicationWindow::builder()
        .application(app)
        .title(title)
        .child(&terminal.widget())
        .build();

    // Send SIGHUP to the child process when the user closes the window,
    // giving the shell a chance to save history and clean up.
    let child_pid = terminal.child_pid();
    window.connect_close_request(move |_win| {
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        const SIGHUP: i32 = 1;
        unsafe {
            kill(child_pid, SIGHUP);
        }
        glib::Propagation::Proceed
    });

    // Show startup config error as a notification toast.
    if let Some(err) = config_error {
        terminal.notify(err);
    }

    if config.window.opacity < 1.0 {
        window.set_opacity(config.window.opacity);
    }

    window.present();
}
