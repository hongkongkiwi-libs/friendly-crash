//! Offer a GitHub issue draft when a panic escapes the application's entry point.
//! See [`run!`] for terminal apps and [`builder!`] for configuration.
use std::{
    backtrace::Backtrace,
    cell::RefCell,
    io::{self, IsTerminal, Write},
    panic::{self, UnwindSafe},
    sync::Once,
};

/// Read metadata from the calling binary's Cargo manifest.
#[macro_export]
macro_rules! builder {
    () => {
        $crate::Reporter::new(
            env!("CARGO_PKG_NAME"),
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_REPOSITORY"),
        )
    };
}

/// Wrap the main function body. Returns the application's original return value.
///
/// ```
/// fn main() -> Result<(), std::io::Error> {
///     friendly_crash::run!(|| Ok(()))
/// }
/// ```
#[macro_export]
macro_rules! run {
    ($app:expr $(,)?) => {
        $crate::builder!().run($app)
    };
}

struct Snapshot {
    site: String,
    trace: Option<Backtrace>,
}
thread_local! {
    static SNAPSHOT: RefCell<Option<Snapshot>> = const { RefCell::new(None) };
    static ACTIVE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn install() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if let Ok(Some(trace)) = ACTIVE.try_with(|flag| flag.get()) {
                let site = info
                    .location()
                    .map(|loc| {
                        let file = loc.file().rsplit(['/', '\\']).next().unwrap_or("");
                        format!("{file}:{}:{}", loc.line(), loc.column())
                    })
                    .unwrap_or_else(|| "unknown".into());
                SNAPSHOT.with(|slot| {
                    slot.replace(Some(Snapshot {
                        site,
                        trace: trace.then(Backtrace::force_capture),
                    }))
                });
            }
            previous(info);
        }));
    });
}

/// Configure once at the outermost application boundary.
pub struct Reporter {
    name: String,
    version: String,
    repo: String,
    trace: bool,
    interactive: bool,
    #[cfg(feature = "desktop")]
    desktop: bool,
    #[cfg(feature = "desktop")]
    restart: bool,
}

impl Reporter {
    /// Supply trusted, public build metadata and a GitHub HTTPS repository URL.
    pub fn new(name: &str, version: &str, repo: &str) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            repo: repo.into(),
            trace: false,
            interactive: true,
            #[cfg(feature = "desktop")]
            desktop: false,
            #[cfg(feature = "desktop")]
            restart: false,
        }
    }

    /// Include a potentially sensitive backtrace in the local file only.
    pub fn local_backtrace(mut self, enabled: bool) -> Self {
        self.trace = enabled;
        self
    }

    /// Disable prompts for unattended applications.
    pub fn interactive(mut self, enabled: bool) -> Self {
        self.interactive = enabled;
        self
    }

    /// Use a native dialog on the main thread. The default is terminal mode.
    #[cfg(feature = "desktop")]
    pub fn desktop(mut self, enabled: bool) -> Self {
        self.desktop = enabled;
        self
    }

    /// Offer a single user-initiated relaunch without arguments in desktop mode.
    #[cfg(feature = "desktop")]
    pub fn restart(mut self, enabled: bool) -> Self {
        self.restart = enabled;
        self
    }

    /// Run the application, report escaped panics and resume unwinding.
    /// Debug builds bypass reporting unless FRIENDLY_CRASH_DEBUG=1.
    pub fn run<T>(self, app: impl FnOnce() -> T + UnwindSafe) -> T {
        if cfg!(debug_assertions) && std::env::var("FRIENDLY_CRASH_DEBUG").as_deref() != Ok("1") {
            return app();
        }
        install();
        if ACTIVE.with(|flag| flag.get().is_some()) {
            return app();
        }
        ACTIVE.with(|flag| flag.set(Some(self.trace)));
        let result = panic::catch_unwind(app);
        ACTIVE.with(|flag| flag.set(None));
        let snapshot = SNAPSHOT.with(|slot| slot.take());
        match result {
            Ok(value) => value,
            Err(payload) => {
                let _ = panic::catch_unwind(move || self.report(snapshot));
                panic::resume_unwind(payload)
            }
        }
    }

    fn report(&self, snapshot: Option<Snapshot>) {
        let Snapshot { site, trace } = snapshot.unwrap_or(Snapshot {
            site: "unknown".into(),
            trace: None,
        });
        let draft = self.draft(&site);
        let mut local = draft.body.clone();
        if let Some(trace) = trace {
            local.push_str(&format!(
                "\nLocal backtrace (review before sharing)\n{trace}"
            ));
        }
        let path = save(&local).ok();
        let mut message = format!("{} quit unexpectedly.\n{}", self.name, draft.details);
        if let Some(path) = path {
            message.push_str(&format!("\nLocal report saved to {}", path.display()));
        }
        let _ = writeln!(io::stderr(), "{message}");
        if !self.interactive || std::env::var_os("CI").is_some() {
            return;
        }
        #[cfg(feature = "desktop")]
        if self.desktop {
            self.dialog(&message, &draft);
            return;
        }
        if io::stdin().is_terminal() && io::stderr().is_terminal() {
            terminal(&draft);
        }
    }

    fn draft(&self, site: &str) -> Draft {
        // Stable FNV-1a grouping hint, independent of version and filesystem root.
        let id = self
            .name
            .bytes()
            .chain([0])
            .chain(site.bytes())
            .fold(2166136261u32, |n, b| {
                (n ^ u32::from(b)).wrapping_mul(16777619)
            });
        let title = format!("[Crash {id:08x}] {} at {site}", self.name);
        let details = format!(
            "- Application: {} {}\n- Platform: {} ({})\n- Panic location: {site}\n- Crash ID: {id:08x}\n",
            self.name,
            self.version,
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        let body = format!(
            "### What were you doing?\n\nPlease add reproduction steps here.\n\n### Crash details\n\n{details}"
        );
        let url = repository(&self.repo).map(|repo| {
            let base = format!("https://github.com/{repo}/issues/new");
            let full = format!(
                "{base}?title={}&body={}",
                urlencoding::encode(&title),
                urlencoding::encode(&body)
            );
            if full.len() > 1900 { base } else { full }
        });
        Draft { url, body, details }
    }
}

struct Draft {
    url: Option<String>,
    body: String,
    details: String,
}

fn repository(url: &str) -> Option<&str> {
    let path = url
        .strip_prefix("https://github.com/")?
        .trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, repo) = path.split_once('/')?;
    [owner, repo]
        .iter()
        .all(|s| {
            !s.is_empty()
                && !matches!(*s, "." | "..")
                && s.len() <= 100
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
        .then_some(path)
}

fn save(body: &str) -> io::Result<std::path::PathBuf> {
    let mut file = tempfile::Builder::new()
        .prefix("friendly-crash-")
        .suffix(".txt")
        .tempfile()?;
    file.write_all(body.as_bytes())?;
    Ok(file.keep()?.1)
}

fn terminal(draft: &Draft) {
    let Some(url) = &draft.url else {
        return;
    };
    let mut stderr = io::stderr();
    #[cfg(feature = "clipboard")]
    let mut clipboard = None;
    loop {
        let _ = writeln!(
            stderr,
            "Open GitHub with the crash details above? You review before submitting."
        );
        #[cfg(feature = "clipboard")]
        let _ = writeln!(stderr, "[c] Copy details (paste before exiting)");
        let _ = write!(stderr, "[y] Open draft  [p] Print link  [Enter] Exit  ");
        if stderr.flush().is_err() {
            return;
        }
        let mut answer = String::new();
        if io::stdin().read_line(&mut answer).is_err() {
            return;
        }
        match answer.trim() {
            "p" | "P" => {
                let _ = writeln!(stderr, "{url}");
            }
            "y" | "Y" => {
                if open::that(url).is_err() {
                    let _ = writeln!(stderr, "Open this link manually: {url}");
                }
                return;
            }
            #[cfg(feature = "clipboard")]
            "c" | "C" => {
                let result = arboard::Clipboard::new().and_then(|mut c| {
                    c.set_text(&draft.body)?;
                    clipboard = Some(c);
                    Ok(())
                });
                let _ = writeln!(
                    stderr,
                    "{}",
                    if result.is_ok() {
                        "Copied."
                    } else {
                        "Clipboard unavailable."
                    }
                );
            }
            _ => return,
        }
    }
}

#[cfg(feature = "desktop")]
impl Reporter {
    fn dialog(&self, message: &str, draft: &Draft) {
        use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
        let dialog = |text: &str| {
            MessageDialog::new()
                .set_title(&self.name)
                .set_level(MessageLevel::Error)
                .set_description(text)
        };
        if let Some(url) = &draft.url {
            let prompt = format!(
                "{message}\n\nOpen a GitHub draft with the crash details? The local file stays on this device."
            );
            if dialog(&prompt).set_buttons(MessageButtons::YesNo).show() == MessageDialogResult::Yes
                && open::that(url).is_err()
            {
                dialog(&format!(
                    "Could not open browser. Visit {}/issues/new",
                    self.repo.trim_end_matches('/')
                ))
                .show();
            }
        } else {
            dialog(message).show();
        }
        if self.restart
            && std::env::var_os("FRIENDLY_CRASH_RESTARTED").is_none()
            && dialog("Restart without command-line arguments?")
                .set_buttons(MessageButtons::YesNo)
                .show()
                == MessageDialogResult::Yes
        {
            let result = std::env::current_exe().and_then(|exe| {
                std::process::Command::new(exe)
                    .env("FRIENDLY_CRASH_RESTARTED", "1")
                    .spawn()
            });
            if result.is_err() {
                dialog("Could not restart the application.").show();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_destinations() {
        assert_eq!(
            repository("https://github.com/team/app.git/"),
            Some("team/app")
        );
        for bad in [
            "",
            "https://github.com.evil.org/team/app",
            "https://github.com/o/a?b",
            "https://github.com/o/..",
            "https://github.com/o/a/b",
            "https://github.com//a",
        ] {
            assert_eq!(repository(bad), None);
        }
    }
    #[test]
    fn draft_round_trip() {
        let app = Reporter::new("app", "1.0+test", "https://github.com/team/app");
        let draft = app.draft("a & b.rs:1:2");
        let url = draft.url.unwrap();
        assert!(url.starts_with("https://github.com/team/app/issues/new?title="));
        assert_eq!(url.matches('&').count(), 1);
        assert_eq!(
            urlencoding::decode(url.split_once("&body=").unwrap().1).unwrap(),
            draft.body
        );
        assert!(draft.body.contains("a & b.rs:1:2"));
        assert_eq!(
            app.draft(&"x".repeat(2000)).url.unwrap(),
            "https://github.com/team/app/issues/new"
        );
    }
}
