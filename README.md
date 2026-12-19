# friendly-crash

Offer a prefilled GitHub issue after a Rust panic. Users see the details first, choose whether to open their browser, then review and submit on GitHub. No server, app token or automatic submission.

## Add to a binary

Set the binary package's `repository` to its own HTTPS GitHub URL in Cargo.toml. Users need permission to file issues there. While this repository is private, builds require GitHub access.

```toml
[dependencies]
friendly-crash = { git = "https://github.com/hongkongkiwi-libs/friendly-crash" }
```

Wrap the entry point once. The macro reads the calling package's name, version and repository. For an async application, wrap the synchronous call that runs the runtime.

```rust
fn main() {
    friendly_crash::run!(|| {
        // Start the application here.
    });
}
```

For a separate public issue tracker use `friendly_crash::Reporter::new("my-app", "1.2.0", "https://github.com/owner/issues").run(app)`. Missing or unsupported URLs disable the browser action. Very long URLs fall back to a blank issue.

## Try it locally

Run `FRIENDLY_CRASH_DEBUG=1 cargo run --example crash` in a terminal. The example intentionally panics. Press **p** to inspect the URL, **y** to open the draft or Enter to exit. The failure exit status is intentional.

- Enable the `clipboard` feature for **c** to copy the draft body. Paste before exiting on platforms where clipboard ownership ends with the process.
- Enable the `desktop` feature and call `friendly_crash::builder!().desktop(true).restart(true).run(app)` on the main thread for native dialogs. Restart is optional, drops arguments and is suppressed in the relaunched process. Try `FRIENDLY_CRASH_DEBUG=1 cargo run --features desktop --example desktop`.
- Use `.interactive(false)` for services. CI environments with the `CI` variable skip prompts. Terminal prompts require both stdin and stderr to be terminals. Restore any TUI raw mode during unwinding.
- Debug builds bypass reporting unless `FRIENDLY_CRASH_DEBUG=1` is set.

## Privacy and limits

The draft contains package name and version, OS family and architecture, source filename with line and column, and a grouping ID derived from the package name and location. Treat those fields as public. Opening a draft sends those fields to GitHub and can leave them in browser history. No raw panic payload, full path, arguments, environment dump, log or backtrace is added to the URL.

Reports persist in the OS temporary directory until removed. Optional `.local_backtrace(true)` adds a potentially sensitive trace to the file only. The previous panic hook still runs and may print private details on stderr. Review files before sharing.

Use unwinding panics. The wrapper resumes the panic after reporting. It handles panics escaping the wrapped call, excluding caught panics, detached thread failures, aborts, native faults and ordinary Result errors. It installs a process-wide hook once. Replacing that hook later may lose location data. A crash inside the reporter or a compromised process can prevent reporting.
