use super::*;

thread_local! {
    pub(super) static RENDER_CACHE: RefCell<Option<RenderCache>> = const { RefCell::new(None) };
}

pub(super) struct RenderCache {
    pub(super) surface: RenderSurface,
    pub(super) text: TextRenderer,
    // Declared last so device resources drop before the COM apartment reference.
    _com: ComGuard,
}

impl RenderCache {
    pub(super) fn new(width: u32, height: u32) -> Result<Self, String> {
        let com = ComGuard::new();
        let surface = RenderSurface::new(width, height)?;
        let text = TextRenderer::new()?;
        Ok(Self {
            surface,
            text,
            _com: com,
        })
    }
}

pub(crate) fn shutdown_render_cache() {
    RENDER_CACHE.with(|slot| {
        *slot.borrow_mut() = None;
    });
}
