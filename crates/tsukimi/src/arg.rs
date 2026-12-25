use std::{
    env,
    fs::File,
    sync::Mutex,
};

#[cfg(not(target_os = "android"))]
use std::io;

use clap::Parser;
use tracing::{
    error,
    info,
};
use tracing_subscriber::{
    EnvFilter,
    fmt::time::ChronoLocal,
};

use crate::dyn_event;

#[derive(Parser, Debug, Default)]
#[command(version, about, long_about = None)]
pub struct Args {
    /// File to write the log to. If not specified, logs will be written to
    /// stderr.
    #[clap(long, short = 'f')]
    log_file: Option<String>,

    /// Log level. Possible values are: error, warn, info, debug, trace.
    #[clap(long, short)]
    log_level: Option<String>,

    /// GSK renderer to use. Possible values are: gl, ngl, vulkan and cairo (CPU rendering).
    #[clap(long, short)]
    gsk_renderer: Option<String>,

    /// XDG_CACHE_HOME override.
    #[clap(long)]
    xdg_cache_home: Option<String>,
}

impl Args {
    /// Build the tracing subscriber using parameters from the command line
    /// arguments
    ///
    /// ## Panics
    ///
    /// Panics if the log file cannot be opened.
    fn init_tracing_subscriber(&self) {
        let level = match self.log_level.as_deref() {
            Some(level) if ["error", "warn", "info", "debug", "trace"].contains(&level) => level,
            _ => "info",
        };
        let filter = EnvFilter::builder().parse_lossy(format!("{level},glycin=error"));
        let builder = tracing_subscriber::fmt()
            .with_timer(ChronoLocal::rfc_3339())
            .with_env_filter(filter);

        match &self.log_file {
            None => {
                #[cfg(target_os = "android")]
                builder
                    .with_ansi(false)
                    .without_time()
                    .with_writer(crate::platform::android_log_writer())
                    .init();
                #[cfg(not(target_os = "android"))]
                builder.with_writer(io::stderr).init();
            }
            Some(f) => {
                let tracing_writer = match File::create(f) {
                    Ok(f) => f,
                    Err(e) => {
                        error!("Failed to create tracing file {}", e);
                        return;
                    }
                };

                info!("Logging to file {}", f);
                builder
                    .with_ansi(false)
                    .with_writer(Mutex::new(tracing_writer))
                    .init()
            }
        }
    }

    /// Set the GSK renderer environment variable
    fn init_gsk_renderer(&self) {
        if let Some(renderer) = self.gsk_renderer.as_deref() {
            info!("Setting GSK_RENDERER to {}", renderer);
            unsafe { std::env::set_var("GSK_RENDERER", renderer) };
            return;
        }

        if std::env::var("GSK_RENDERER").is_err()
            && let Some(default_renderer) = crate::platform::default_gsk_renderer()
        {
            info!("Falling back to default GSK_RENDERER: {}", default_renderer);
            unsafe { std::env::set_var("GSK_RENDERER", default_renderer) };
        }
    }

    pub fn init_rec2100_pq() {
        if crate::ui::SETTINGS.rec2100_pq_enabled() {
            mutsumi::enable_gdk_hdr();
            info!("Rec. 2100 enabled");
        }
    }

    fn init_glib_to_tracing(&self) {
        gtk::glib::log_set_writer_func(|level, x| {
            let domain = x
                .iter()
                .find(|&it| it.key() == "GLIB_DOMAIN")
                .and_then(|it| it.value_str());
            let Some(message) = x
                .iter()
                .find(|&it| it.key() == "MESSAGE")
                .and_then(|it| it.value_str())
            else {
                return gtk::glib::LogWriterOutput::Unhandled;
            };

            match domain {
                Some(domain) => {
                    dyn_event!(level, domain = %domain, message);
                }
                None => {
                    dyn_event!(level, message);
                }
            }
            gtk::glib::LogWriterOutput::Handled
        });

        info!("Glib logging redirected to tracing");
    }

    pub fn init(&self) {
        self.init_tracing_subscriber();
        self.init_gsk_renderer();
        self.init_glib_to_tracing();
        crate::platform::init_env(self.xdg_cache_home.as_deref());

        std::panic::set_hook(Box::new(|info| {
            let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
                *s
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.as_str()
            } else {
                "Box<dyn Any>"
            };
            if let Some(loc) = info.location() {
                crate::platform::log_panic(&format!(
                    "Panic: {payload} at {}:{}",
                    loc.file(),
                    loc.line()
                ));
            } else {
                crate::platform::log_panic(&format!("Panic: {payload}"));
            }
        }));

        info!("Args: {:?}", self);

        info!(
            "Application Version: {}, Platform: {} {}, CPU Architecture: {}",
            crate::config::version(),
            env::consts::OS,
            env::consts::FAMILY,
            env::consts::ARCH
        );
    }
}
