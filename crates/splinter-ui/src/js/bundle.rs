//! What a shell supplies: its script, its stylesheet and its fonts.

use std::sync::Arc;

use blitz_dom::FontContext;

use super::JsResult;

/// A shell's built UI. The caller reads the files; nothing here knows where they are.
pub struct Bundle {
    /// One ES module without imports, exporting `start`, `dispatch`, `runTimers` and `runFrame`,
    /// plus `busReceive` if it uses the bus.
    pub js: String,
    /// The author stylesheet, added after the host's base rules.
    pub css: String,
}

/// The system's fonts plus the given font files.
pub fn font_context(files: impl IntoIterator<Item = Vec<u8>>) -> JsResult<FontContext> {
    let mut fonts = FontContext::new();
    for (index, bytes) in files.into_iter().enumerate() {
        let registered = fonts
            .collection
            .register_fonts(fontique::Blob::new(Arc::new(bytes)), None);
        if registered.is_empty() {
            return Err(format!("font file {index} contained no readable font"));
        }
    }
    Ok(fonts)
}
