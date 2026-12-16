//! Meeting clipboard copies on their own worker.

use std::thread;

use color_eyre::Result;

pub(super) fn spawn_clipboard_copy(
    what: &'static str,
    render: impl FnOnce() -> Result<String> + Send + 'static,
) {
    let spawned = thread::Builder::new()
        .name("hex-meeting-copy".into())
        .spawn(move || {
            let copied = objc2::rc::autoreleasepool(|_| {
                let markdown = render()?;
                arboard::Clipboard::new()?.set_text(markdown)?;
                Ok::<(), color_eyre::Report>(())
            });
            if let Err(error) = copied {
                tracing::warn!(%error, "could not copy {what}");
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not spawn worker to copy {what}");
    }
}
