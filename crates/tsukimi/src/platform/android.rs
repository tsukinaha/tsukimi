use std::{
    ffi::{
        CString,
        c_char,
        c_int,
    },
    fs,
    io,
    path::Path,
};

use clap::Parser;
use gettextrs::{
    LocaleCategory,
    bind_textdomain_codeset,
    bindtextdomain,
    setlocale,
    textdomain,
};
use tracing::{
    Level,
    info,
    warn,
};
use tracing_subscriber::fmt::MakeWriter;

use crate::{
    config::{
        GETTEXT_PACKAGE,
        LOCALEDIR,
    },
    ui::Window,
};

const ANDROID_LOG_VERBOSE: c_int = 2;
const ANDROID_LOG_DEBUG: c_int = 3;
const ANDROID_LOG_INFO: c_int = 4;
const ANDROID_LOG_WARN: c_int = 5;
const ANDROID_LOG_ERROR: c_int = 6;
const ANDROID_LOG_FATAL: c_int = 7;

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

fn logcat_write(prio: c_int, msg: &str) {
    let trimmed = msg.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return;
    }
    let sanitized = if trimmed.contains('\0') {
        trimmed.replace('\0', " ")
    } else {
        trimmed.to_owned()
    };
    if let Ok(c_msg) = CString::new(sanitized) {
        unsafe {
            __android_log_write(prio, c"Tsukimi".as_ptr(), c_msg.as_ptr());
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct AndroidLogMakeWriter;

pub struct AndroidLogWriter {
    prio: c_int,
    buf: Vec<u8>,
}

impl io::Write for AndroidLogWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.buf.is_empty() {
            let text = String::from_utf8_lossy(&self.buf);
            logcat_write(self.prio, &text);
            self.buf.clear();
        }
        Ok(())
    }
}

impl Drop for AndroidLogWriter {
    fn drop(&mut self) {
        let _ = io::Write::flush(self);
    }
}

impl<'a> MakeWriter<'a> for AndroidLogMakeWriter {
    type Writer = AndroidLogWriter;

    fn make_writer(&'a self) -> Self::Writer {
        AndroidLogWriter {
            prio: ANDROID_LOG_INFO,
            buf: Vec::new(),
        }
    }

    fn make_writer_for(&'a self, meta: &tracing::Metadata<'_>) -> Self::Writer {
        let prio = match *meta.level() {
            Level::ERROR => ANDROID_LOG_ERROR,
            Level::WARN => ANDROID_LOG_WARN,
            Level::INFO => ANDROID_LOG_INFO,
            Level::DEBUG => ANDROID_LOG_DEBUG,
            Level::TRACE => ANDROID_LOG_VERBOSE,
        };
        AndroidLogWriter {
            prio,
            buf: Vec::new(),
        }
    }
}

pub fn log_writer() -> AndroidLogMakeWriter {
    AndroidLogMakeWriter
}

pub fn log_panic(msg: &str) {
    logcat_write(ANDROID_LOG_FATAL, msg);
}

fn load_android_root_certs() -> Vec<reqwest::Certificate> {
    let mut certs = Vec::with_capacity(webpki_root_certs::TLS_SERVER_ROOT_CERTS.len());
    for der in webpki_root_certs::TLS_SERVER_ROOT_CERTS {
        if let Ok(cert) = reqwest::Certificate::from_der(der.as_ref()) {
            certs.push(cert);
        }
    }

    // Also include user-installed CA certificates (e.g. self-signed LAN Jellyfin/Emby servers).
    let user_ca_dir = Path::new("/data/misc/user/0/cacerts-added");
    if let Ok(entries) = fs::read_dir(user_ca_dir) {
        for entry in entries.flatten() {
            let Ok(bytes) = fs::read(entry.path()) else {
                continue;
            };
            if let Ok(bundle) = reqwest::Certificate::from_pem_bundle(&bytes) {
                certs.extend(bundle);
            } else if let Ok(cert) = reqwest::Certificate::from_der(&bytes) {
                certs.push(cert);
            }
        }
    }

    certs
}

/// Configure `reqwest::ClientBuilder` on Android to use bundled Mozilla roots
/// (plus any user-installed Android CAs) via `tls_certs_only`.
///
/// Without this, `reqwest` 0.13 defaults to `rustls-platform-verifier`, which
/// panics on the first HTTPS request when its Kotlin `CertificateVerifier` /
/// JNI context has not been initialized.
pub fn configure_reqwest_builder(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    builder.tls_certs_only(load_android_root_certs())
}

pub fn parse_args() -> crate::Args {
    // Android launches through the JVM/GDK glue rather than a CLI; tolerate any
    // unexpected argv instead of exiting the process.
    crate::Args::try_parse().unwrap_or_default()
}

pub fn init_env(xdg_cache_home: Option<&str>) {
    if let Some(xdg_cache_home) = xdg_cache_home {
        info!("Android: Setting XDG_CACHE_HOME to {xdg_cache_home}");
        unsafe { std::env::set_var("XDG_CACHE_HOME", xdg_cache_home) };
    }
}

pub fn default_gsk_renderer() -> Option<&'static str> {
    // Let GTK4's Android backend select its native GLES renderer.
    None
}

pub fn init_i18n() {
    unsafe { setlocale(LocaleCategory::LcAll, String::new()) };
    if let Err(err) = bind_textdomain_codeset(GETTEXT_PACKAGE, "UTF-8") {
        warn!("Failed to set textdomain codeset on Android: {err}");
    }
    if let Err(err) = bindtextdomain(GETTEXT_PACKAGE, LOCALEDIR) {
        warn!("Failed to bindtextdomain on Android: {err}");
    }
    if let Err(err) = textdomain(GETTEXT_PACKAGE) {
        warn!("Failed to set textdomain on Android: {err}");
    }
}

pub fn register_gio_resources() {
    gtk::gio::resources_register_include!("tsukimi.gresource")
        .expect("Failed to register embedded resources.");
}

pub fn prevent_suspend(_window: &Window) {}

pub fn allow_suspend(_window: &Window) {}

/// C-ABI entry point invoked by the Android Pixiewood `main()` shim (`android/src/main.c`).
#[unsafe(no_mangle)]
pub extern "C" fn tsukimi_android_main(_argc: c_int, _argv: *mut *mut c_char) -> c_int {
    let code: u8 = crate::run().into();
    c_int::from(code)
}
