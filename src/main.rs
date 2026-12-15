use localsend_gui::cli::{self, Parsed, USAGE};
use localsend_gui::config::{self, Config};
use localsend_gui::gui::{self, Launch};
use localsend_gui::identity::Identity;

fn main() {
    let args = match cli::parse(std::env::args().skip(1)) {
        Ok(Parsed::Run(args)) => args,
        Ok(Parsed::Help) => {
            print!("{USAGE}");
            return;
        }
        Ok(Parsed::Version) => {
            println!("localsend-gui {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Err(e) => {
            eprintln!("localsend-gui: {e}\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    for file in &args.files {
        if !file.exists() {
            eprintln!("localsend-gui: {}: no such file or folder", file.display());
            std::process::exit(2);
        }
    }

    // winit panics without a display; say it plainly instead.
    #[cfg(all(unix, not(target_os = "macos")))]
    if ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"].iter().all(|v| std::env::var_os(v).is_none()) {
        eprintln!("localsend-gui: no display: start it from a Wayland or X11 session.");
        std::process::exit(1);
    }

    let config_dir = args.config_dir.clone().unwrap_or_else(config::config_dir);
    let cfg = Config::load(&config_dir).unwrap_or_else(|e| {
        eprintln!("localsend-gui: {e:#}");
        std::process::exit(1);
    });
    let identity = Identity::load_or_generate(&config_dir).unwrap_or_else(|e| {
        eprintln!("localsend-gui: {e:#}");
        std::process::exit(1);
    });

    // The engine (the LocalSend core) runs on this runtime; iced runs the UI.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime");
    let _guard = runtime.enter();

    let (events_tx, events_rx) = tokio::sync::mpsc::unbounded_channel();
    let launch = Launch {
        cfg,
        config_dir,
        identity,
        args,
        events_tx,
        events_rx,
        screenshot: std::env::var_os("LOCALSEND_GUI_SCREENSHOT").map(Into::into),
        demo: std::env::var("LOCALSEND_GUI_DEMO").ok(),
    };
    if let Err(e) = gui::run(launch) {
        eprintln!("localsend-gui: {e}");
        std::process::exit(1);
    }
}
